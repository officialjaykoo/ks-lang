//! LLVM backend for KS-Lang.
//!
//! Stage 0 only: there is no front end yet. This crate proves the toolchain
//! works end to end by building a fixed module through LLVM, running the O3
//! pipeline for the host CPU, and writing a native object file.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::{
    CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine,
};
use inkwell::{AddressSpace, IntPredicate, OptimizationLevel};
use ks_mir::MirModule;

mod call_trees;
mod key;
mod lower;
mod parts;
mod pgo;
mod remarks;
mod store;

pub use pgo::{Pgo, ProfileFolder};
pub use remarks::{format_remarks_json, OptRemark, WhySlowMode};

/// Returns the deterministic number of input cases generated for a `@reference` check.
pub fn reference_case_count(check: &ks_mir::MirReferenceCheck) -> usize {
    lower::reference::build_reference_cases(check).len()
}

/// The value the smoke program prints: `sum_to(100)`.
pub const SMOKE_EXPECTED_OUTPUT: &str = "5050";

#[derive(Debug)]
pub struct CodegenError(String);

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CodegenError {}

fn err(context: &str, e: impl fmt::Display) -> CodegenError {
    CodegenError(format!("{context}: {e}"))
}

/// LLVM version linked into this compiler, as (major, minor, patch).
pub fn llvm_version() -> (u32, u32, u32) {
    inkwell::support::get_llvm_version()
}

/// Host target triple as LLVM reports it.
pub fn host_triple() -> String {
    TargetMachine::get_default_triple()
        .as_str()
        .to_string_lossy()
        .into_owned()
}

/// Chooses the LLVM relocation model for a target triple.
///
/// Modern Linux/BSD ELF toolchains link PIE executables by default, so non-PIC
/// object files fail with `R_X86_64_32 ... can not be used when making a PIE
/// object`. Keep `RelocMode::Default` on Windows (COFF) and Apple (Mach-O).
fn reloc_mode_for_triple(triple: &str) -> RelocMode {
    let is_windows =
        triple.contains("windows") || triple.contains("mingw") || triple.contains("msvc");
    let is_apple = triple.contains("apple") || triple.contains("darwin");
    if !is_windows && !is_apple {
        RelocMode::PIC
    } else {
        RelocMode::Default
    }
}

/// Target CPU microarchitecture selection (`--target-cpu=...`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TargetCpu {
    #[default]
    Native,
    X86_64,
    X86_64V2,
    X86_64V3,
    X86_64V4,
}

impl TargetCpu {
    pub fn parse_flag(val: &str) -> Result<Self, String> {
        match val {
            "native" => Ok(Self::Native),
            "x86-64" => Ok(Self::X86_64),
            "x86-64-v2" => Ok(Self::X86_64V2),
            "x86-64-v3" => Ok(Self::X86_64V3),
            "x86-64-v4" => Ok(Self::X86_64V4),
            other => Err(format!(
                "unknown --target-cpu `{other}` (expected `native`, `x86-64`, `x86-64-v2`, `x86-64-v3`, or `x86-64-v4`)"
            )),
        }
    }

    pub fn llvm_cpu_name(self) -> Option<&'static str> {
        match self {
            Self::Native => None,
            Self::X86_64 => Some("x86-64"),
            Self::X86_64V2 => Some("x86-64-v2"),
            Self::X86_64V3 => Some("x86-64-v3"),
            Self::X86_64V4 => Some("x86-64-v4"),
        }
    }

    pub fn has_avx2(self) -> bool {
        matches!(self, Self::X86_64V3 | Self::X86_64V4)
    }

    pub fn has_ssse3(self) -> bool {
        matches!(self, Self::X86_64V2 | Self::X86_64V3 | Self::X86_64V4)
    }

    pub fn has_avx512(self) -> bool {
        matches!(self, Self::X86_64V4)
    }
}

fn target_machine_for(target_cpu: TargetCpu) -> Result<(TargetMachine, String, String), CodegenError> {
    Target::initialize_native(&InitializationConfig::default())
        .map_err(|e| err("initializing native target", e))?;
    let triple = TargetMachine::get_default_triple();
    let triple_str = triple.as_str().to_string_lossy();
    let target = Target::from_triple(&triple).map_err(|e| err("looking up target", e))?;
    let (cpu, features) = match target_cpu.llvm_cpu_name() {
        None => (
            TargetMachine::get_host_cpu_name().to_string_lossy().into_owned(),
            TargetMachine::get_host_cpu_features().to_string_lossy().into_owned(),
        ),
        Some(name) => (name.to_string(), String::new()),
    };
    let tm = target
        .create_target_machine(
            &triple,
            &cpu,
            &features,
            OptimizationLevel::Aggressive,
            reloc_mode_for_triple(&triple_str),
            CodeModel::Default,
        )
        .ok_or_else(|| CodegenError(format!("could not create target machine for `{cpu}`")))?;
    Ok((tm, cpu, features))
}

/// Target machine for the host CPU with all its features (`-march=native`).
fn host_target_machine() -> Result<TargetMachine, CodegenError> {
    Ok(target_machine_for(TargetCpu::Native)?.0)
}

/// Builds the smoke module:
///
/// ```text
/// fn sum_to(n: i32) -> i32 { var acc = 0; for i in 1..n+1 { acc += i }; acc }
/// fn main() -> i32 { printf("%d\n", sum_to(100)); 0 }
/// ```
fn build_smoke_module<'ctx>(ctx: &'ctx Context) -> Result<Module<'ctx>, CodegenError> {
    let module = ctx.create_module("ks_smoke");
    let builder = ctx.create_builder();
    let i32_t = ctx.i32_type();
    let ptr_t = ctx.ptr_type(AddressSpace::default());

    // declare i32 @printf(ptr, ...)
    let printf = module.add_function("printf", i32_t.fn_type(&[ptr_t.into()], true), None);

    // define private i32 @sum_to(i32 %n)
    let sum_to = module.add_function(
        "sum_to",
        i32_t.fn_type(&[i32_t.into()], false),
        Some(Linkage::Private),
    );
    let n = sum_to.get_nth_param(0).unwrap().into_int_value();
    let entry = ctx.append_basic_block(sum_to, "entry");
    let header = ctx.append_basic_block(sum_to, "loop");
    let body = ctx.append_basic_block(sum_to, "body");
    let exit = ctx.append_basic_block(sum_to, "exit");

    let b = |e| err("building IR", e);
    builder.position_at_end(entry);
    builder.build_unconditional_branch(header).map_err(b)?;

    builder.position_at_end(header);
    let i = builder.build_phi(i32_t, "i").map_err(b)?;
    let acc = builder.build_phi(i32_t, "acc").map_err(b)?;
    let iv = i.as_basic_value().into_int_value();
    let accv = acc.as_basic_value().into_int_value();
    let done = builder
        .build_int_compare(IntPredicate::SGT, iv, n, "done")
        .map_err(b)?;
    builder.build_conditional_branch(done, exit, body).map_err(b)?;

    builder.position_at_end(body);
    let acc_next = builder.build_int_add(accv, iv, "acc.next").map_err(b)?;
    let i_next = builder
        .build_int_add(iv, i32_t.const_int(1, false), "i.next")
        .map_err(b)?;
    builder.build_unconditional_branch(header).map_err(b)?;

    i.add_incoming(&[(&i32_t.const_int(1, false), entry), (&i_next, body)]);
    acc.add_incoming(&[(&i32_t.const_zero(), entry), (&acc_next, body)]);

    builder.position_at_end(exit);
    builder.build_return(Some(&accv)).map_err(b)?;

    // define i32 @main()
    let main = module.add_function("main", i32_t.fn_type(&[], false), None);
    builder.position_at_end(ctx.append_basic_block(main, "entry"));
    let fmt = builder.build_global_string_ptr("%d\n", "fmt").map_err(b)?;
    let r = builder
        .build_call(sum_to, &[i32_t.const_int(100, false).into()], "r")
        .map_err(b)?
        .try_as_basic_value()
        .basic()
        .ok_or_else(|| CodegenError("sum_to returned no value".into()))?;
    builder
        .build_call(printf, &[fmt.as_pointer_value().into(), r.into()], "")
        .map_err(b)?;
    builder.build_return(Some(&i32_t.const_zero())).map_err(b)?;

    Ok(module)
}

/// DWARF debug info emission level (opt-in via `-g` / `-g1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DebugInfoLevel {
    #[default]
    None,
    LinesOnly,
    Full,
}

/// What integer `+`, `-`, `*` and negation do with a result that does not fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverflowMode {
    #[default]
    Wrap,
    /// The program stops, except in std.
    Stop,
    /// The program stops, in std too.
    StopInStd,
}

impl OverflowMode {
    /// `--check-overflow`, `--check-overflow=all` or `--check-overflow=off`.
    pub fn parse_flag(flag: &str) -> Result<Self, String> {
        match flag {
            "--check-overflow" => Ok(OverflowMode::Stop),
            "--check-overflow=all" => Ok(OverflowMode::StopInStd),
            "--check-overflow=off" => Ok(OverflowMode::Wrap),
            _ => Err(format!("unknown flag `{flag}`: there is `--check-overflow`, with `=all` or `=off`")),
        }
    }
}

/// Timings and pre-opt IR size stats for LLVM codegen (populated only when requested).
#[derive(Debug, Default, Clone)]
pub struct CodegenTimings {
    /// This and the next two are added up over all modules.
    pub ir_gen: Duration,
    pub llvm_opt: Duration,
    pub obj_emit: Duration,
    /// How long all of it took.
    pub wall: Duration,
    /// The modules that a large program is split into, and the threads that work on them.
    pub modules: usize,
    /// Those of them whose objects are from an earlier build.
    pub reused: usize,
    pub threads: usize,
    /// Top 10 functions by pre-optimization LLVM IR instruction count: `(llvm_name, inst_count)`.
    pub largest_fns: Vec<(String, usize)>,
}

/// Outputs of [`emit_smoke`] / [`emit_module`].
pub struct SmokeOutput {
    /// Optimized LLVM IR, for inspection.
    pub ir: String,
    /// Optional phase timings and pre-opt IR size stats (present when `--time-report` is enabled).
    pub timings: Option<CodegenTimings>,
    /// Captured LLVM optimization remarks (non-empty when `--why-slow` is enabled).
    pub remarks: Vec<OptRemark>,
    /// The object files that make up the program.
    pub objects: Vec<PathBuf>,
    /// Functions that are not the same as in the profile, but for those in parts of an earlier build.
    pub stale: usize,
}

/// What the modules of a program have in common.
struct Build<'a> {
    mir: &'a MirModule,
    module_name: &'a str,
    with_ir: bool,
    test_mode: bool,
    count_allocs: bool,
    sort_dispatch: bool,
    collect_timings: bool,
    debug: DebugInfoLevel,
    why_slow: WhySlowMode,
    target_cpu: TargetCpu,
    source_files: &'a [(String, String)],
    overflow: OverflowMode,
    pgo: &'a Pgo,
    facts: lower::StopFacts,
}

/// Lowers a verified `MirModule` to LLVM IR, optimizes it for `target_cpu` and writes a native object
/// file to `obj_path`. A large program is split into parts instead, which become object files next to
/// it: see `SmokeOutput::objects`. With `test_mode`, `main` runs all `@test` functions. The IR is only
/// in the result with `with_ir`: as text, that of a large program takes a while.
#[allow(clippy::too_many_arguments)]
pub fn emit_module(
    mir: &MirModule,
    module_name: &str,
    obj_path: &Path,
    with_ir: bool,
    test_mode: bool,
    count_allocs: bool,
    sort_dispatch: bool,
    collect_timings: bool,
    debug: DebugInfoLevel,
    why_slow: WhySlowMode,
    target_cpu: TargetCpu,
    source_files: &[(String, String)],
    overflow: OverflowMode,
    pgo: &Pgo,
) -> Result<SmokeOutput, CodegenError> {
    let start = Instant::now();
    if why_slow.is_enabled() {
        remarks::enable_llvm_remark_flags();
    }
    let debug = if why_slow.is_enabled() && debug == DebugInfoLevel::None { DebugInfoLevel::LinesOnly } else { debug };
    let facts = lower::StopFacts::new(mir, source_files, overflow == OverflowMode::StopInStd);
    let build = Build {
        mir,
        module_name,
        with_ir,
        test_mode,
        count_allocs,
        sort_dispatch,
        collect_timings,
        debug,
        why_slow,
        target_cpu,
        source_files,
        overflow,
        pgo,
        facts,
    };
    // The remarks are about the whole program.
    let plan = if why_slow.is_enabled() { None } else { parts::plan(mir, test_mode) };
    // These are options of all of LLVM, so they are set before there are threads.
    remarks::set_llvm_tuning_flags(plan.is_some());
    let mut out = match plan {
        None => build.emit(None, obj_path, None)?,
        Some(plan) => build.emit_parts(&plan, obj_path)?,
    };
    if let Some(t) = &mut out.timings {
        t.wall = start.elapsed();
    }
    Ok(out)
}

/// The stack of a thread that runs LLVM, some of whose passes are recursive.
const STACK: usize = 64 << 20;

impl Build<'_> {
    fn emit_parts(&self, plan: &parts::Plan, obj_path: &Path) -> Result<SmokeOutput, CodegenError> {
        let n = plan.parts.len();
        let objects: Vec<PathBuf> = (0..n).map(|p| obj_path.with_extension(format!("{p}.o"))).collect();
        let order = plan.by_size();
        let next = AtomicUsize::new(0);
        let done: Mutex<Vec<Option<Result<SmokeOutput, CodegenError>>>> = Mutex::new((0..n).map(|_| None).collect());
        let threads = std::thread::available_parallelism().map_or(1, usize::from).min(n);
        let store = store::Store::open().zip(store::compiler_id());
        let (_, cpu, features) = target_machine_for(self.target_cpu)?;
        let machine = (cpu, features);
        let work = || {
            while let Some(&p) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
                let out = self.reuse_or_emit(plan, p, &objects[p], &machine, store.as_ref());
                if out.is_err() {
                    next.store(n, Ordering::Relaxed);
                }
                done.lock().expect("no panic")[p] = Some(out);
            }
        };
        std::thread::scope(|s| {
            for _ in 0..threads {
                std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, work).map_err(|e| err("starting a thread", e))?;
            }
            Ok(())
        })?;
        if let Some((store, _)) = &store {
            store.trim();
        }

        let mut all = SmokeOutput { ir: String::new(), timings: None, remarks: Vec::new(), objects, stale: 0 };
        let mut sum = CodegenTimings { modules: n, threads, ..CodegenTimings::default() };
        // After an error the parts that nobody started are missing.
        for out in done.into_inner().expect("no panic").into_iter().flatten() {
            let out = out.inspect_err(|_| all.objects.iter().for_each(|o| drop(std::fs::remove_file(o))))?;
            all.ir.push_str(&out.ir);
            all.stale += out.stale;
            let Some(t) = out.timings else { continue };
            sum.ir_gen += t.ir_gen;
            sum.llvm_opt += t.llvm_opt;
            sum.obj_emit += t.obj_emit;
            sum.reused += t.reused;
            sum.largest_fns.extend(t.largest_fns);
        }
        if self.collect_timings {
            sort_largest(&mut sum.largest_fns);
            all.timings = Some(sum);
        }
        Ok(all)
    }

    /// Makes the object file of a part, or takes it from an earlier build.
    fn reuse_or_emit(&self, plan: &parts::Plan, p: usize, object: &Path, machine: &(String, String), store: Option<&(store::Store, key::Id)>) -> Result<SmokeOutput, CodegenError> {
        let write = |bytes: &[u8]| std::fs::write(object, bytes).map_err(|e| err("writing object file", e));
        let part = Some((plan, p));
        let Some((store, (key, cover))) = store.and_then(|(store, compiler)| Some((store, key::key(self, machine, compiler, plan, p)?))) else {
            return self.emit(part, object, None);
        };
        let kept = store.get(&key);
        let is_checked = store::is_checked();
        // The IR is not kept.
        if let Some(bytes) = kept.as_ref().filter(|_| !self.with_ir && !is_checked) {
            write(bytes)?;
            let timings = self.collect_timings.then(|| CodegenTimings { reused: 1, ..CodegenTimings::default() });
            return Ok(SmokeOutput { ir: String::new(), timings, remarks: Vec::new(), objects: Vec::new(), stale: 0 });
        }
        let mut out = self.emit(part, object, Some(&cover))?;
        let made = std::fs::read(object).map_err(|e| err("reading object file", e))?;
        if is_checked {
            let name = |f: usize| &self.mir.functions[f].name;
            if let Some(f) = cover.missed() {
                return Err(CodegenError(format!("the key of part {p} does not have `{}`", name(f))));
            }
            if kept.as_ref().is_some_and(|kept| *kept != made) {
                return Err(CodegenError(format!("the kept object of part {p}, with `{}`, is not the same", plan.parts[p].functions.first().map_or("", |&f| name(f)))));
            }
            if let Some(t) = &mut out.timings {
                t.reused = usize::from(kept.is_some());
            }
        }
        if cover.missed().is_none() && kept.is_none() {
            store.put(&key, made);
        }
        Ok(out)
    }

    /// Makes the object file of the program, or of a part of it.
    fn emit(&self, part: Option<(&parts::Plan, usize)>, obj_path: &Path, cover: Option<&key::Cover>) -> Result<SmokeOutput, CodegenError> {
        let t_ir = Instant::now();
        let (tm, cpu, features) = target_machine_for(self.target_cpu)?;
        let has_avx2 = match self.target_cpu {
            TargetCpu::Native => target_has_avx2(&features),
            other => other.has_avx2(),
        };
        let ctx = Context::create();
        let module = lower::build_module(
            &ctx,
            self.mir,
            self.module_name,
            self.test_mode,
            self.count_allocs,
            has_avx2,
            self.sort_dispatch,
            self.debug,
            self.target_cpu,
            &cpu,
            &features,
            self.source_files,
            self.overflow,
            &self.facts,
            part,
            cover,
        )?;
        let cpu_attr = ctx.create_string_attribute("target-cpu", &cpu);
        let feat_attr = ctx.create_string_attribute("target-features", &features);
        for func in module.get_functions() {
            if func.count_basic_blocks() > 0 {
                let fname = func.get_name().to_string_lossy();
                if fname.contains(".__mv_") {
                    continue;
                }
                func.add_attribute(inkwell::attributes::AttributeLoc::Function, cpu_attr);
                if !features.is_empty() {
                    func.add_attribute(inkwell::attributes::AttributeLoc::Function, feat_attr);
                }
            }
        }
        module.set_data_layout(&tm.get_target_data().get_data_layout());
        module
            .verify()
            .map_err(|e| err("module verification failed", e.to_string_lossy()))?;
        call_trees::split(&ctx, &module);
        let ir_gen = t_ir.elapsed();
        let largest_fns = if self.collect_timings { collect_largest_fns(&module) } else { Vec::new() };
        let t_opt = Instant::now();
        let opts = PassBuilderOptions::create();
        opts.set_loop_vectorization(true);
        opts.set_loop_slp_vectorization(true);
        opts.set_loop_unrolling(true);
        opts.set_loop_interleaving(true);
        let remark_cap = self
            .why_slow
            .is_enabled()
            .then(|| remarks::RemarkCapture::start(&ctx, &module, self.source_files));
        // The second pipeline finds a little more in small kernels. In a large program it takes a
        // quarter of the time, much of it for loops that it unrolls once more.
        let passes = if part.is_some() { "default<O3>" } else { "default<O3>,lto<O3>" };
        let stale = pgo::run_passes(self.pgo, &module, passes, &tm)?;
        if stale.is_none() {
            module
                .run_passes(passes, &tm, opts)
                .map_err(|e| err("running O3 pipeline", e.to_string_lossy()))?;
        }
        let remarks = match remark_cap {
            Some(cap) => cap.finish(&module, self.why_slow, self.mir, self.source_files),
            None => Vec::new(),
        };
        let llvm_opt = t_opt.elapsed();
        // Before the object file: writing it changes the module (LLVM merges stack slots in it), and
        // the text would then no longer be the same program.
        let ir = if self.with_ir { module.print_to_string().to_string() } else { String::new() };
        let t_obj = Instant::now();
        tm.write_to_file(&module, FileType::Object, obj_path)
            .map_err(|e| err("writing object file", e.to_string_lossy()))?;
        let timings = self.collect_timings.then(|| CodegenTimings {
            ir_gen,
            llvm_opt,
            obj_emit: t_obj.elapsed(),
            wall: Duration::ZERO,
            modules: 1,
            reused: 0,
            threads: 1,
            largest_fns,
        });
        Ok(SmokeOutput { ir, timings, remarks, objects: vec![obj_path.to_path_buf()], stale: stale.unwrap_or(0) })
    }
}

/// Returns `true` if LLVM's target feature string enables AVX2.
pub fn target_has_avx2(features: &str) -> bool {
    has_feature(features, "+avx2")
}

pub(crate) fn has_feature(features: &str, name: &str) -> bool {
    features.split(',').any(|f| f.trim() == name)
}

/// Lowers and runs `default<O3>` with an explicit `has_avx2` override (for tests).
pub fn emit_ir_with_avx2_override(
    mir: &MirModule,
    module_name: &str,
    has_avx2: bool,
) -> Result<String, CodegenError> {
    let ctx = Context::create();
    let module = lower::build_module(
        &ctx,
        mir,
        module_name,
        false,
        false,
        has_avx2,
        true,
        DebugInfoLevel::None,
        TargetCpu::Native,
        "",
        "",
        &[],
        OverflowMode::Wrap,
        &lower::StopFacts::new(mir, &[], false),
        None,
        None,
    )?;
    let tm = host_target_machine()?;
    let cpu = TargetMachine::get_host_cpu_name().to_string_lossy().into_owned();
    let raw_features = TargetMachine::get_host_cpu_features()
        .to_string_lossy()
        .into_owned();
    let features = if has_avx2 {
        raw_features
    } else {
        let mut filtered: Vec<&str> = raw_features
            .split(',')
            .filter(|f| {
                let t = f.trim();
                t != "+avx2" && !t.starts_with("+avx512")
            })
            .collect();
        filtered.push("-avx2");
        filtered.join(",")
    };
    let cpu_attr = ctx.create_string_attribute("target-cpu", &cpu);
    let feat_attr = ctx.create_string_attribute("target-features", &features);
    for func in module.get_functions() {
        if func.count_basic_blocks() > 0 {
            func.add_attribute(inkwell::attributes::AttributeLoc::Function, cpu_attr);
            func.add_attribute(inkwell::attributes::AttributeLoc::Function, feat_attr);
        }
    }
    module.set_data_layout(&tm.get_target_data().get_data_layout());
    module
        .verify()
        .map_err(|e| err("module verification failed", e.to_string_lossy()))?;
    remarks::set_llvm_tuning_flags(false);
    let opts = PassBuilderOptions::create();
    opts.set_loop_vectorization(true);
    opts.set_loop_slp_vectorization(true);
    opts.set_loop_unrolling(true);
    opts.set_loop_interleaving(true);
    module
        .run_passes("default<O3>", &tm, opts)
        .map_err(|e| err("running O3 pipeline", e.to_string_lossy()))?;
    Ok(module.print_to_string().to_string())
}

/// Lowers `mir` to verified, unoptimized LLVM IR (before LLVM passes run), for compiler IR tests.
pub fn emit_unoptimized_ir(mir: &MirModule, module_name: &str) -> Result<String, CodegenError> {
    let ctx = Context::create();
    let module = lower::build_module(
        &ctx,
        mir,
        module_name,
        false,
        false,
        false,
        true,
        DebugInfoLevel::None,
        TargetCpu::Native,
        "",
        "",
        &[],
        OverflowMode::Wrap,
        &lower::StopFacts::new(mir, &[], false),
        None,
        None,
    )?;
    module
        .verify()
        .map_err(|e| err("module verification failed", e.to_string_lossy()))?;
    Ok(module.print_to_string().to_string())
}

fn collect_largest_fns(module: &Module<'_>) -> Vec<(String, usize)> {
    let mut sizes: Vec<(String, usize)> = Vec::new();
    for func in module.get_functions() {
        if func.count_basic_blocks() == 0 {
            continue;
        }
        let mut count = 0usize;
        for bb in func.get_basic_blocks() {
            let mut inst = bb.get_first_instruction();
            while let Some(i) = inst {
                count += 1;
                inst = i.get_next_instruction();
            }
        }
        let name = func.get_name().to_string_lossy().into_owned();
        sizes.push((name, count));
    }
    sort_largest(&mut sizes);
    sizes
}

fn sort_largest(sizes: &mut Vec<(String, usize)>) {
    sizes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    sizes.truncate(10);
}

/// Builds the smoke module, verifies it, runs `default<O3>` for the host CPU
/// and writes a native object file to `obj_path`.
pub fn emit_smoke(obj_path: &Path) -> Result<SmokeOutput, CodegenError> {
    let ctx = Context::create();
    let module = build_smoke_module(&ctx)?;
    let tm = host_target_machine()?;
    let cpu = TargetMachine::get_host_cpu_name().to_string_lossy().into_owned();
    let features = TargetMachine::get_host_cpu_features()
        .to_string_lossy()
        .into_owned();
    let cpu_attr = ctx.create_string_attribute("target-cpu", &cpu);
    let feat_attr = ctx.create_string_attribute("target-features", &features);
    for func in module.get_functions() {
        if func.count_basic_blocks() > 0 {
            func.add_attribute(inkwell::attributes::AttributeLoc::Function, cpu_attr);
            func.add_attribute(inkwell::attributes::AttributeLoc::Function, feat_attr);
        }
    }
    module.set_triple(&tm.get_triple());
    module.set_data_layout(&tm.get_target_data().get_data_layout());
    module
        .verify()
        .map_err(|e| err("module verification failed", e.to_string_lossy()))?;
    remarks::set_llvm_tuning_flags(false);
    let opts = PassBuilderOptions::create();
    opts.set_loop_vectorization(true);
    opts.set_loop_slp_vectorization(true);
    opts.set_loop_unrolling(true);
    opts.set_loop_interleaving(true);
    module
        .run_passes("default<O3>,lto<O3>", &tm, opts)
        .map_err(|e| err("running O3+LTO pipeline", e.to_string_lossy()))?;
    tm.write_to_file(&module, FileType::Object, obj_path)
        .map_err(|e| err("writing object file", e.to_string_lossy()))?;
    Ok(SmokeOutput {
        ir: module.print_to_string().to_string(),
        timings: None,
        remarks: Vec::new(),
        objects: vec![obj_path.to_path_buf()],
        stale: 0,
    })
}
