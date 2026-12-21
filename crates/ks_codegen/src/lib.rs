//! LLVM backend for KS-Lang.
//!
//! Stage 0 only: there is no front end yet. This crate proves the toolchain
//! works end to end by building a fixed module through LLVM, running the O3
//! pipeline for the host CPU, and writing a native object file.

use std::fmt;
use std::path::Path;
use std::time::{Duration, Instant};

use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::{
    CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine,
};
use inkwell::{AddressSpace, IntPredicate, OptimizationLevel};
use ks_sema::HirModule;

mod lower;
mod remarks;

pub use remarks::{format_remarks_json, OptRemark, WhySlowMode};

/// Returns the deterministic number of input cases generated for a `@reference` check.
pub fn reference_case_count(check: &ks_sema::HirReferenceCheck) -> usize {
    lower::reference::build_reference_cases(check).len()
}

/// The value the smoke program prints: `sum_to(100)`.
pub const SMOKE_EXPECTED_OUTPUT: &str = "5050";

/// Portable C11 work-stealing thread pool runtime source, linked when `hir.uses_par_pool` is true.
pub const KS_POOL_C_SOURCE: &str = include_str!("runtime/ks_pool.c");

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

/// Wall-clock timings and pre-opt IR size stats for LLVM codegen (populated only when requested).
#[derive(Debug, Default, Clone)]
pub struct CodegenTimings {
    pub ir_gen: Duration,
    pub llvm_opt: Duration,
    pub obj_emit: Duration,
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
}

/// Lowers a typed [`HirModule`], verifies it, runs `default<O3>,lto<O3>` for the host CPU,
/// and writes a native object file to `obj_path`.
pub fn emit_module(
    hir: &HirModule,
    module_name: &str,
    obj_path: &Path,
) -> Result<SmokeOutput, CodegenError> {
    emit_module_inner(
        hir,
        module_name,
        obj_path,
        false,
        false,
        true,
        false,
        DebugInfoLevel::None,
        WhySlowMode::OFF,
        TargetCpu::Native,
        &[],
    )
}

/// Same as [`emit_module`], with explicit control over allocation counters.
pub fn emit_module_with_opts(
    hir: &HirModule,
    module_name: &str,
    obj_path: &Path,
    test_mode: bool,
    count_allocs: bool,
) -> Result<SmokeOutput, CodegenError> {
    emit_module_inner(
        hir,
        module_name,
        obj_path,
        test_mode,
        count_allocs,
        true,
        false,
        DebugInfoLevel::None,
        WhySlowMode::OFF,
        TargetCpu::Native,
        &[],
    )
}

/// Same as [`emit_module_with_opts`], with explicit control over type-dispatched sort paths.
pub fn emit_module_with_sort_opts(
    hir: &HirModule,
    module_name: &str,
    obj_path: &Path,
    test_mode: bool,
    count_allocs: bool,
    sort_dispatch: bool,
) -> Result<SmokeOutput, CodegenError> {
    emit_module_inner(
        hir,
        module_name,
        obj_path,
        test_mode,
        count_allocs,
        sort_dispatch,
        false,
        DebugInfoLevel::None,
        WhySlowMode::OFF,
        TargetCpu::Native,
        &[],
    )
}

/// Same as [`emit_module_with_sort_opts`], optionally collecting phase timings and pre-opt IR stats.
pub fn emit_module_with_timings(
    hir: &HirModule,
    module_name: &str,
    obj_path: &Path,
    test_mode: bool,
    count_allocs: bool,
    sort_dispatch: bool,
    collect_timings: bool,
) -> Result<SmokeOutput, CodegenError> {
    emit_module_inner(
        hir,
        module_name,
        obj_path,
        test_mode,
        count_allocs,
        sort_dispatch,
        collect_timings,
        DebugInfoLevel::None,
        WhySlowMode::OFF,
        TargetCpu::Native,
        &[],
    )
}

/// Full codegen entry point supporting timings, opt-in DWARF debug info (`-g` / `-g1`),
/// and LLVM optimization remarks (`--why-slow`).
#[allow(clippy::too_many_arguments)]
pub fn emit_module_with_debug(
    hir: &HirModule,
    module_name: &str,
    obj_path: &Path,
    test_mode: bool,
    count_allocs: bool,
    sort_dispatch: bool,
    collect_timings: bool,
    debug: DebugInfoLevel,
    why_slow: WhySlowMode,
    source_files: &[(String, String)],
) -> Result<SmokeOutput, CodegenError> {
    emit_module_inner(
        hir,
        module_name,
        obj_path,
        test_mode,
        count_allocs,
        sort_dispatch,
        collect_timings,
        debug,
        why_slow,
        TargetCpu::Native,
        source_files,
    )
}

/// Full codegen entry point with explicit `--target-cpu` selection.
#[allow(clippy::too_many_arguments)]
pub fn emit_module_with_target(
    hir: &HirModule,
    module_name: &str,
    obj_path: &Path,
    test_mode: bool,
    count_allocs: bool,
    sort_dispatch: bool,
    collect_timings: bool,
    debug: DebugInfoLevel,
    why_slow: WhySlowMode,
    target_cpu: TargetCpu,
    source_files: &[(String, String)],
) -> Result<SmokeOutput, CodegenError> {
    emit_module_inner(
        hir,
        module_name,
        obj_path,
        test_mode,
        count_allocs,
        sort_dispatch,
        collect_timings,
        debug,
        why_slow,
        target_cpu,
        source_files,
    )
}

/// Full codegen entry point with explicit `--target-cpu` and pre-verified `MirModule`.
#[allow(clippy::too_many_arguments)]
pub fn emit_module_with_mir(
    hir: &HirModule,
    mir: &ks_mir::MirModule,
    module_name: &str,
    obj_path: &Path,
    test_mode: bool,
    count_allocs: bool,
    sort_dispatch: bool,
    collect_timings: bool,
    debug: DebugInfoLevel,
    why_slow: WhySlowMode,
    target_cpu: TargetCpu,
    source_files: &[(String, String)],
) -> Result<SmokeOutput, CodegenError> {
    emit_module_inner_with_mir(
        hir,
        mir,
        module_name,
        obj_path,
        test_mode,
        count_allocs,
        sort_dispatch,
        collect_timings,
        debug,
        why_slow,
        target_cpu,
        source_files,
    )
}

/// Same as [`emit_module`], but emits a test runner `main` executing all `@test` functions
/// (with allocation counters enabled).
pub fn emit_test_module(
    hir: &HirModule,
    module_name: &str,
    obj_path: &Path,
) -> Result<SmokeOutput, CodegenError> {
    emit_module_inner(
        hir,
        module_name,
        obj_path,
        true,
        true,
        true,
        false,
        DebugInfoLevel::None,
        WhySlowMode::OFF,
        TargetCpu::Native,
        &[],
    )
}

/// Returns `true` if LLVM's target feature string enables AVX2.
pub fn target_has_avx2(features: &str) -> bool {
    features.split(',').any(|f| f.trim() == "+avx2")
}

fn lower_and_verify_mir(hir: &HirModule) -> Result<ks_mir::MirModule, CodegenError> {
    let m = ks_mir::lower_module(hir);
    if let Err(errs) = ks_mir::verify_module(&m) {
        let msg = errs
            .into_iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        return Err(err("MIR verification failed", msg));
    }
    Ok(m)
}

/// Lowers and runs `default<O3>` with an explicit `has_avx2` override (for tests).
pub fn emit_ir_with_avx2_override(
    hir: &HirModule,
    module_name: &str,
    has_avx2: bool,
) -> Result<String, CodegenError> {
    let mir = lower_and_verify_mir(hir)?;
    let ctx = Context::create();
    let module = lower::build_module(
        &ctx,
        hir,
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
        &mir,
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
    module.set_triple(&tm.get_triple());
    module.set_data_layout(&tm.get_target_data().get_data_layout());
    module
        .verify()
        .map_err(|e| err("module verification failed", e.to_string_lossy()))?;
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

/// Lowers `hir` to verified, unoptimized LLVM IR (before LLVM passes run), for compiler IR tests.
pub fn emit_unoptimized_ir(hir: &HirModule, module_name: &str) -> Result<String, CodegenError> {
    let mir = lower_and_verify_mir(hir)?;
    let ctx = Context::create();
    let module = lower::build_module(
        &ctx,
        hir,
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
        &mir,
    )?;
    module
        .verify()
        .map_err(|e| err("module verification failed", e.to_string_lossy()))?;
    Ok(module.print_to_string().to_string())
}

fn collect_largest_fns(module: &Module<'_>, limit: usize) -> Vec<(String, usize)> {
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
    sizes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    sizes.truncate(limit);
    sizes
}

#[allow(clippy::too_many_arguments)]
fn emit_module_inner(
    hir: &HirModule,
    module_name: &str,
    obj_path: &Path,
    test_mode: bool,
    count_allocs: bool,
    sort_dispatch: bool,
    collect_timings: bool,
    debug: DebugInfoLevel,
    why_slow: WhySlowMode,
    target_cpu: TargetCpu,
    source_files: &[(String, String)],
) -> Result<SmokeOutput, CodegenError> {
    let mir = lower_and_verify_mir(hir)?;
    emit_module_inner_with_mir(
        hir,
        &mir,
        module_name,
        obj_path,
        test_mode,
        count_allocs,
        sort_dispatch,
        collect_timings,
        debug,
        why_slow,
        target_cpu,
        source_files,
    )
}

#[allow(clippy::too_many_arguments)]
fn emit_module_inner_with_mir(
    hir: &HirModule,
    mir: &ks_mir::MirModule,
    module_name: &str,
    obj_path: &Path,
    test_mode: bool,
    count_allocs: bool,
    sort_dispatch: bool,
    collect_timings: bool,
    debug: DebugInfoLevel,
    why_slow: WhySlowMode,
    target_cpu: TargetCpu,
    source_files: &[(String, String)],
) -> Result<SmokeOutput, CodegenError> {
    let t_ir = collect_timings.then(Instant::now);
    let (tm, cpu, features) = target_machine_for(target_cpu)?;
    let has_avx2 = match target_cpu {
        TargetCpu::Native => target_has_avx2(&features),
        other => other.has_avx2(),
    };
    let effective_debug = if why_slow.is_enabled() && debug == DebugInfoLevel::None {
        DebugInfoLevel::LinesOnly
    } else {
        debug
    };
    if why_slow.is_enabled() {
        remarks::enable_llvm_remark_flags();
    }
    let ctx = Context::create();
    let module = lower::build_module(
        &ctx,
        hir,
        module_name,
        test_mode,
        count_allocs,
        has_avx2,
        sort_dispatch,
        effective_debug,
        target_cpu,
        &cpu,
        &features,
        source_files,
        mir,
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
    module.set_triple(&tm.get_triple());
    module.set_data_layout(&tm.get_target_data().get_data_layout());
    module
        .verify()
        .map_err(|e| err("module verification failed", e.to_string_lossy()))?;
    let ir_gen_dur = t_ir.map(|t| t.elapsed());
    let largest_fns = if collect_timings {
        collect_largest_fns(&module, 10)
    } else {
        Vec::new()
    };
    let t_opt = collect_timings.then(Instant::now);
    let opts = PassBuilderOptions::create();
    opts.set_loop_vectorization(true);
    opts.set_loop_slp_vectorization(true);
    opts.set_loop_unrolling(true);
    opts.set_loop_interleaving(true);
    let remark_cap = why_slow
        .is_enabled()
        .then(|| remarks::RemarkCapture::start(&ctx, &module, source_files));
    module
        .run_passes("default<O3>,lto<O3>", &tm, opts)
        .map_err(|e| err("running O3+LTO pipeline", e.to_string_lossy()))?;
    let remarks = match remark_cap {
        Some(cap) => cap.finish(&module, why_slow, hir, source_files),
        None => Vec::new(),
    };
    let llvm_opt_dur = t_opt.map(|t| t.elapsed());
    let t_obj = collect_timings.then(Instant::now);
    tm.write_to_file(&module, FileType::Object, obj_path)
        .map_err(|e| err("writing object file", e.to_string_lossy()))?;
    let obj_emit_dur = t_obj.map(|t| t.elapsed());
    let timings = if collect_timings {
        Some(CodegenTimings {
            ir_gen: ir_gen_dur.unwrap_or_default(),
            llvm_opt: llvm_opt_dur.unwrap_or_default(),
            obj_emit: obj_emit_dur.unwrap_or_default(),
            largest_fns,
        })
    } else {
        None
    };
    Ok(SmokeOutput {
        ir: module.print_to_string().to_string(),
        timings,
        remarks,
    })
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
    })
}
