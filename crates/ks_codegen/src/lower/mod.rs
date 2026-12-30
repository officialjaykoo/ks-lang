mod c_names;
mod debug;
mod stop;
mod drop;
mod harness;
mod layout;
mod mir;
pub(crate) mod reference;
mod runtime;
mod simd;

pub(crate) use self::simd::has_versions;
mod types;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::comdat::ComdatSelectionKind;
use inkwell::module::{Linkage, Module};
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum, StructType};
use inkwell::values::{BasicValue, BasicValueEnum, FunctionValue, GlobalValue, IntValue, PointerValue};
use inkwell::{AddressSpace, GlobalVisibility};

use ks_mir::{ListRoot, MirFn, MirModule, Ty};
use ks_syntax::ParamConv;

use crate::key::Cover;
use crate::parts::Plan;
use crate::CodegenError;

use self::layout::Layouts;
use self::runtime::SyncFns;

pub(super) fn b_err(e: impl std::fmt::Display) -> CodegenError {
    CodegenError(format!("LLVM IR builder error: {e}"))
}

pub(crate) use stop::StopFacts;

/// Lowers the program, or with `part` only that part of it.
#[allow(clippy::too_many_arguments)]
pub fn build_module<'ctx>(
    ctx: &'ctx Context,
    mir: &MirModule,
    name: &str,
    test_mode: bool,
    count_allocs: bool,
    has_avx2: bool,
    sort_dispatch: bool,
    debug_level: crate::DebugInfoLevel,
    target_cpu: crate::TargetCpu,
    base_cpu: &str,
    base_features: &str,
    source_files: &[(String, String)],
    overflow: crate::OverflowMode,
    facts: &StopFacts,
    part: Option<(&Plan, usize)>,
    cover: Option<&Cover>,
) -> Result<Module<'ctx>, CodegenError> {
    let module = ctx.create_module(name);
    // Lowering asks for it to choose instructions.
    module.set_triple(&inkwell::targets::TargetMachine::get_default_triple());
    let builder = ctx.create_builder();
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    let i32_t = ctx.i32_type();
    let i64_t = ctx.i64_type();
    let f64_t = ctx.f64_type();

    // Runtime C declarations
    let printf = module.add_function("printf", i32_t.fn_type(&[ptr_t.into()], true), None);
    let snprintf = module.add_function(
        "snprintf",
        i32_t.fn_type(&[ptr_t.into(), i64_t.into(), ptr_t.into()], true),
        None,
    );
    let strlen = module.add_function("strlen", i64_t.fn_type(&[ptr_t.into()], false), None);
    let fflush = module.add_function("fflush", i32_t.fn_type(&[ptr_t.into()], false), None);
    let llvm_sqrt_f64 =
        module.add_function("llvm.sqrt.f64", f64_t.fn_type(&[f64_t.into()], false), None);
    let llvm_cttz_i64 = module.add_function(
        "llvm.cttz.i64",
        i64_t.fn_type(&[i64_t.into(), ctx.bool_type().into()], false),
        None,
    );
    let llvm_ctlz_i64 = module.add_function(
        "llvm.ctlz.i64",
        i64_t.fn_type(&[i64_t.into(), ctx.bool_type().into()], false),
        None,
    );
    let llvm_cttz_i32 = module.add_function(
        "llvm.cttz.i32",
        i32_t.fn_type(&[i32_t.into(), ctx.bool_type().into()], false),
        None,
    );
    let llvm_trap = module.add_function("llvm.trap", ctx.void_type().fn_type(&[], false), None);
    // Outlined cold helper for flushing C stdio streams before `llvm.trap`.
    // Marked `cold noinline nounwind memory(inaccessiblemem: readwrite)` so LLVM knows
    // cold trap blocks cannot read or write KS program memory (preserving LICM,
    // vectorization, and unrolling in hot loops like matmul) while keeping side effects.
    let flush_before_trap = module.add_function(
        "__ks_flush_before_trap",
        ctx.void_type().fn_type(&[], false),
        Some(Linkage::Private),
    );
    {
        let cold_attr = Attribute::get_named_enum_kind_id("cold");
        let noinline_attr = Attribute::get_named_enum_kind_id("noinline");
        let nounwind_attr = Attribute::get_named_enum_kind_id("nounwind");
        let memory_attr = Attribute::get_named_enum_kind_id("memory");
        flush_before_trap.add_attribute(
            AttributeLoc::Function,
            ctx.create_enum_attribute(cold_attr, 0),
        );
        flush_before_trap.add_attribute(
            AttributeLoc::Function,
            ctx.create_enum_attribute(noinline_attr, 0),
        );
        flush_before_trap.add_attribute(
            AttributeLoc::Function,
            ctx.create_enum_attribute(nounwind_attr, 0),
        );
        // ModRef(3) << (Location::InaccessibleMem(1) * 2) = 12 -> `memory(inaccessiblemem: readwrite)`.
        if memory_attr != 0 {
            flush_before_trap.add_attribute(
                AttributeLoc::Function,
                ctx.create_enum_attribute(memory_attr, 12),
            );
        }
        let entry = ctx.append_basic_block(flush_before_trap, "entry");
        builder.position_at_end(entry);
        let null_ptr = ptr_t.const_null();
        builder
            .build_call(fflush, &[null_ptr.into()], "")
            .map_err(b_err)?;
        builder.build_return(None).map_err(b_err)?;
    }
    #[cfg(windows)]
    let os_write = module.add_function(
        "_write",
        i32_t.fn_type(&[i32_t.into(), ptr_t.into(), i32_t.into()], false),
        None,
    );
    #[cfg(not(windows))]
    let os_write = module.add_function(
        "write",
        i64_t.fn_type(&[i32_t.into(), ptr_t.into(), i64_t.into()], false),
        None,
    );
    let test_failure = test_mode.then(|| harness::TestFailure::new(ctx, &module));
    let calls = stop::StopCalls { flush: flush_before_trap, trap: llvm_trap, printf, snprintf, strlen, write: os_write };
    let stop_fn = stop::emit_stop_fn(ctx, &module, &builder, &calls, test_failure.as_ref().map(|t| t.current))?;
    let counts = count_allocs.then(|| runtime::Counts::new(ctx, &module));
    let sync_fns =
        runtime::emit_sync_fns(ctx, &module, &builder, stop_fn)?;

    // Private globals for CLI arguments
    let g_argc = module.add_global(i32_t, None, "__ks_argc");
    g_argc.set_linkage(Linkage::Private);
    g_argc.set_initializer(&i32_t.const_zero());

    let g_argv = module.add_global(ptr_t, None, "__ks_argv");
    g_argv.set_linkage(Linkage::Private);
    g_argv.set_initializer(&ptr_t.const_null());

    let g_hash_seed = module.add_global(i64_t, None, "__ks_hash_seed");
    g_hash_seed.set_linkage(Linkage::Private);
    g_hash_seed.set_initializer(&i64_t.const_int(0x2d358dccaa6c78a5u64, false));

    // Build LLVM struct and enum types
    let layouts = Layouts::new(mir);
    layouts.vectors_by_pointer.set(simd::has_versions(mir, target_cpu));
    let llvm_types = types::build_llvm_types(ctx, &layouts);

    let fns = Fns {
        ctx,
        module: &module,
        mir,
        layouts: &layouts,
        types: &llvm_types,
        facts,
        part,
        cover,
        values: RefCell::new(vec![None; mir.functions.len()]),
        open: RefCell::default(),
    };
    if part.is_none() {
        (0..mir.functions.len()).for_each(|id| {
            fns.get(id);
        });
    } else {
        // Before the C functions, one of which may be a function of the program with this name.
        let is_import = |f: &&MirFn| f.export_name.as_ref().is_some_and(|name| mir.extern_fns.iter().any(|e| e.name == *name));
        mir.functions.iter().filter(is_import).for_each(|f| {
            fns.get(f.fn_id);
        });
    }

    // Declare user `extern "C" fn` imports (reusing existing libc declarations when present).
    let mut extern_fn_values: Vec<FunctionValue<'ctx>> = Vec::with_capacity(mir.extern_fns.len());
    for ef in &mir.extern_fns {
        let fn_val = if let Some(existing) = module.get_function(&ef.name) {
            existing
        } else {
            let param_tys: Vec<BasicMetadataTypeEnum<'ctx>> = ef
                .params
                .iter()
                .map(|t| {
                    types::lower_basic_ty(ctx, t, mir, &llvm_types.structs, &llvm_types.enums)
                        .into()
                })
                .collect();
            let fn_type = if ef.ret_ty == Ty::Unit {
                ctx.void_type().fn_type(&param_tys, false)
            } else {
                types::lower_basic_ty(ctx, &ef.ret_ty, mir, &llvm_types.structs, &llvm_types.enums)
                    .fn_type(&param_tys, false)
            };
            let made = module.add_function(&ef.name, fn_type, None);
            extend(ctx, made, AttributeLoc::Return, &ef.ret_ty);
            for (i, t) in ef.params.iter().enumerate() {
                extend(ctx, made, AttributeLoc::Param(i as u32), t);
            }
            made
        };
        extern_fn_values.push(fn_val);
    }

    // Lower function bodies
    let mut lowerer = Lowerer {
        ctx,
        module: &module,
        builder: &builder,
        mir,
        struct_types: &llvm_types.structs,
        struct_field_indices: &llvm_types.struct_field_indices,
        enum_types: &llvm_types.enums,
        layouts: &layouts,
        fns: &fns,
        extern_fn_values: &extern_fn_values,
        env_drop_fns: HashMap::new(),
        drop_fns: HashMap::new(),
        drop_steps: HashMap::new(),
        printf,
        strlen,
        flush_before_trap,
        counts,
        sync_fns,
        llvm_sqrt_f64,
        llvm_cttz_i32,
        llvm_cttz_i64,
        llvm_ctlz_i64,
        stops: stop::Stops::new(stop_fn, facts),
        overflow,
        g_argc,
        g_argv,
        g_hash_seed,
        in_relaxed: false,
        list_param_alias_md: HashMap::new(),
        all_list_elem_scopes_md: None,
        list_scopes: Vec::new(),
        alias_scope_md_kind: ctx.get_kind_id("alias.scope"),
        noalias_md_kind: ctx.get_kind_id("noalias"),
        prof_md_kind: ctx.get_kind_id("prof"),
        has_avx2,
        has_ssse3: target_cpu.has_ssse3() || crate::has_feature(base_features, "+ssse3"),
        sort_dispatch,
        cur_mv_clone: None,
        mv_helper_clones: HashMap::new(),
        pending_mv_helpers: Vec::new(),
        debug: (debug_level != crate::DebugInfoLevel::None)
            .then(|| debug::DebugContext::new(ctx, &module, printf, debug_level, source_files)),
        test_failure,
        proof_check: mir::proofs::ProofCheck::new(ctx, &module, &builder, source_files)?,
        code_fn: None,
        in_place: Default::default(),
        code_at: Cell::new(ks_syntax::Span::new(0, 0)),
        code_block: Cell::new(0),
        code_wraps: Cell::new(false),
        poll: None,
        frames: HashMap::new(),
        task_runs: Vec::new(),
    };

    let versions: HashMap<usize, &[ks_mir::MvTarget]> = mir.multiversion_fns.iter().map(|m| (m.fn_id, m.targets.as_slice())).collect();
    let mut cpu_level_fn: Option<FunctionValue<'ctx>> = None;
    let mut lower = |lowerer: &mut Lowerer<'_, 'ctx>, id: usize| -> Result<(), CodegenError> {
        let mir = lowerer.mir;
        let active = versions.get(&id).map(|req| simd::active_mv_targets(req, target_cpu, cfg!(target_arch = "x86_64")));
        let Some(active) = active.filter(|a| !a.is_empty()) else {
            return lowerer.lower_plain_fn(id);
        };
        let level = match cpu_level_fn {
            Some(existing) => existing,
            None => *cpu_level_fn.insert(simd::emit_x86_cpu_level_fn(lowerer)?),
        };
        simd::lower_multiversion_fn(lowerer, id, &mir.functions[id], fns.get(id), &active, base_cpu, base_features, level)
    };

    let waiting = part.map_or(&mir.suspends.order, |(plan, p)| &plan.parts[p].waiting);
    for &id in waiting {
        let suspend = mir.suspends.get(id).expect("in the list");
        lowerer.lower_waiting_fn(&mir.functions[id], suspend, fns.get(id))?;
    }
    let has_entry = part.is_none_or(|(plan, p)| plan.main == p);
    match part {
        None => {
            for id in (0..mir.functions.len()).filter(|&id| mir.suspends.get(id).is_none()) {
                lower(&mut lowerer, id)?;
            }
            lowerer.emit_task_runs()?;
        }
        Some((plan, p)) => {
            plan.parts[p].functions.iter().for_each(|&id| {
                fns.get(id);
            });
            if test_mode && has_entry {
                (0..mir.functions.len()).filter(|&id| mir.functions[id].is_test).for_each(|id| {
                    fns.get(id);
                });
                mir.reference_checks.iter().flat_map(|c| [c.fast_fn_id, c.ref_fn_id]).for_each(|id| {
                    fns.get(id);
                });
            }
            // What a function calls is only known when it is lowered.
            loop {
                let Some(id) = fns.open.borrow_mut().pop_front() else {
                    if lowerer.task_runs.is_empty() {
                        break;
                    }
                    lowerer.emit_task_runs()?;
                    continue;
                };
                if mir.suspends.get(id).is_none() {
                    lower(&mut lowerer, id)?;
                } else if !waiting.contains(&id) {
                    return Err(CodegenError(format!("`{}` may wait, and its part does not know", mir.functions[id].name)));
                }
            }
        }
    }

    if let Some(ref dbg) = lowerer.debug {
        dbg.finalize();
    }

    if has_entry {
        let ref_runners = if test_mode && !mir.reference_checks.is_empty() {
            reference::emit_reference_runners(&mut lowerer)?
        } else {
            Vec::new()
        };
        let main = mir.functions.iter().rposition(|f| f.name == "main");
        let main = main.filter(|_| !test_mode).map(|id| fns.get(id));
        harness::emit_entry_point(
            ctx,
            &module,
            &builder,
            mir,
            &fns,
            main,
            printf,
            g_argc,
            g_argv,
            g_hash_seed,
            lowerer.test_failure.as_ref(),
            &ref_runners,
        )?;
    }
    if part.is_some() {
        share_state(&module)?;
    }

    Ok(module)
}

/// Variables of the runtime that all modules of a program have in common.
const SHARED_STATE: [&str; 8] = [
    "__ks_argc",
    "__ks_argv",
    "__ks_hash_seed",
    "__ks_test_name",
    "__ks_alloc_calls",
    "__ks_dealloc_calls",
    "__ks_stdin",
    "__ks_sched_state",
];

/// Those that hold what each module may find out for itself.
const OWN_STATE: [&str; 2] = ["__ks_cpu_level_cache", "__ks_mv_ptr_"];

/// Every module that uses a variable of the runtime defines it, and the linker keeps one of them.
fn share_state(module: &Module<'_>) -> Result<(), CodegenError> {
    for g in module.get_globals() {
        if g.is_constant() || g.get_initializer().is_none() {
            continue;
        }
        let name = g.get_name().to_string_lossy().into_owned();
        if SHARED_STATE.contains(&name.as_str()) {
            g.set_linkage(Linkage::LinkOnceODR);
            g.set_visibility(GlobalVisibility::Hidden);
            if !cfg!(target_os = "macos") {
                let comdat = module.get_or_insert_comdat(&name);
                comdat.set_selection_kind(ComdatSelectionKind::Any);
                g.set_comdat(comdat);
            }
        } else if !OWN_STATE.iter().any(|own| name.starts_with(own)) {
            return Err(CodegenError(format!("the variable `{name}` would exist once in each part of the program")));
        }
    }
    Ok(())
}

/// The functions of the program, as far as the module knows them.
pub(in crate::lower) struct Fns<'a, 'ctx> {
    ctx: &'ctx Context,
    module: &'a Module<'ctx>,
    mir: &'a MirModule,
    layouts: &'a Layouts<'a>,
    types: &'a types::LlvmTypes<'ctx>,
    facts: &'a StopFacts,
    /// The part of the program that the module is for, if it is not all of it.
    part: Option<(&'a Plan, usize)>,
    /// What the key of the part has.
    cover: Option<&'a Cover>,
    values: RefCell<Vec<Option<FunctionValue<'ctx>>>>,
    /// The functions of a part that need a body.
    open: RefCell<VecDeque<usize>>,
}

impl<'ctx> Fns<'_, 'ctx> {
    /// The function with this number. A part gets it when it first asks for it: what it does not share
    /// with other parts has its body here.
    pub(in crate::lower) fn get(&self, id: usize) -> FunctionValue<'ctx> {
        if let Some(f) = self.values.borrow()[id] {
            return f;
        }
        let f = &self.mir.functions[id];
        let mut symbol = None;
        if let Some((plan, part)) = self.part {
            symbol = plan.symbols.get(&id).map(String::as_str);
            let is_shared = symbol.is_some() || f.export_name.is_some();
            let is_made = !is_shared || plan.part_of[id].is_none_or(|p| p == part);
            if let Some(cover) = self.cover {
                cover.uses(id, is_made);
            }
            if is_made {
                self.open.borrow_mut().push_back(id);
            }
        }
        let f = self.declare(f, symbol);
        self.values.borrow_mut()[id] = Some(f);
        f
    }

    /// `symbol` is what other modules call it, if they do.
    fn declare(&self, f: &MirFn, symbol: Option<&str>) -> FunctionValue<'ctx> {
        let (ctx, mir) = (self.ctx, self.mir);
        let ptr_t = ctx.ptr_type(AddressSpace::default());
        let basic = |ty: &Ty| types::lower_basic_ty(ctx, ty, mir, &self.types.structs, &self.types.enums);
        let has_sret = types::fn_uses_sret(f, self.layouts);
        let mut param_tys: Vec<BasicMetadataTypeEnum<'ctx>> = Vec::with_capacity(f.params.len() + usize::from(has_sret));
        if has_sret {
            param_tys.push(ptr_t.into());
        }
        for p in &f.params {
            if !f.is_c_abi && (matches!(p.conv, ParamConv::Inout) || types::goes_by_pointer(&p.ty, self.layouts)) {
                param_tys.push(ptr_t.into());
            } else {
                param_tys.push(basic(&p.ty).into());
            }
        }
        if self.facts.has_caller[f.fn_id] {
            param_tys.push(ptr_t.into());
        }
        let fn_type = if has_sret || f.ret_ty == Ty::Unit {
            ctx.void_type().fn_type(&param_tys, false)
        } else {
            basic(&f.ret_ty).fn_type(&param_tys, false)
        };

        let renamed;
        let (llvm_name, linkage) = if let Some(ref exp) = f.export_name {
            (exp.as_str(), Linkage::External)
        } else if let Some(symbol) = symbol {
            (symbol, Linkage::External)
        } else if f.name == "main" {
            ("__ks_main", Linkage::Private)
        } else if c_names::is_known_to_llvm(&f.name) || mir.extern_fns.iter().any(|e| e.name == f.name) {
            // Calls of the C function must not end up here, and calls of this one are not calls of the C function.
            renamed = format!("{}.ks", f.name);
            (renamed.as_str(), Linkage::Private)
        } else {
            (f.name.as_str(), Linkage::Private)
        };
        let fn_val = self.module.add_function(llvm_name, fn_type, Some(linkage));
        if symbol.is_some() {
            fn_val.as_global_value().set_visibility(GlobalVisibility::Hidden);
        }
        let add = |name: &str| {
            let id = Attribute::get_named_enum_kind_id(name);
            fn_val.add_attribute(AttributeLoc::Function, ctx.create_enum_attribute(id, 0));
        };
        add("nounwind");
        // The result of `__alloc` and of those that it calls is new memory.
        if alias_facts() && f.mod_idx.is_none() && f.name.starts_with("__alloc") {
            let id = Attribute::get_named_enum_kind_id("noalias");
            fn_val.add_attribute(AttributeLoc::Return, ctx.create_enum_attribute(id, 0));
        }
        if f.is_cold {
            add("cold");
        }
        if f.is_cold || f.noinline {
            add("noinline");
        }
        if f.is_c_abi || f.export_name.is_some() {
            extend(ctx, fn_val, AttributeLoc::Return, &f.ret_ty);
        }
        add_param_attrs(ctx, f, fn_val, has_sret);
        fn_val
    }
}

#[derive(Clone, Copy)]
pub(super) enum EvalArg<'ctx> {
    Val(BasicValueEnum<'ctx>),
    Ptr(PointerValue<'ctx>),
}

impl<'ctx> EvalArg<'ctx> {
    pub(super) fn into_val(self) -> BasicValueEnum<'ctx> {
        match self {
            EvalArg::Val(v) => v,
            EvalArg::Ptr(p) => p.into(),
        }
    }

    pub(super) fn into_ptr(self) -> PointerValue<'ctx> {
        match self {
            EvalArg::Ptr(p) => p,
            EvalArg::Val(v) => v.into_pointer_value(),
        }
    }
}

pub(super) type BuiltinArgs<'b, 'ctx> = &'b [EvalArg<'ctx>];

pub(in crate::lower) struct Lowerer<'a, 'ctx> {
    pub(super) ctx: &'ctx Context,
    pub(super) module: &'a Module<'ctx>,
    pub(super) builder: &'a Builder<'ctx>,
    /// The program. Nothing here depends on the forms before MIR.
    pub(super) mir: &'a MirModule,
    pub(super) struct_types: &'a [StructType<'ctx>],
    pub(super) struct_field_indices: &'a [Vec<u32>],
    pub(super) enum_types: &'a [StructType<'ctx>],
    pub(super) layouts: &'a Layouts<'a>,
    pub(super) fns: &'a Fns<'a, 'ctx>,
    pub(super) extern_fn_values: &'a [FunctionValue<'ctx>],
    pub(super) env_drop_fns: HashMap<usize, FunctionValue<'ctx>>,
    pub(super) drop_fns: HashMap<Ty, FunctionValue<'ctx>>,
    pub(super) drop_steps: HashMap<Ty, u32>,
    pub(super) printf: FunctionValue<'ctx>,
    pub(super) strlen: FunctionValue<'ctx>,
    pub(super) flush_before_trap: FunctionValue<'ctx>,
    pub(super) counts: Option<runtime::Counts<'ctx>>,
    pub(super) sync_fns: SyncFns<'ctx>,
    pub(super) llvm_sqrt_f64: FunctionValue<'ctx>,
    pub(super) llvm_cttz_i32: FunctionValue<'ctx>,
    pub(super) llvm_cttz_i64: FunctionValue<'ctx>,
    pub(super) llvm_ctlz_i64: FunctionValue<'ctx>,
    pub(super) stops: stop::Stops<'a, 'ctx>,
    pub(super) overflow: crate::OverflowMode,
    pub(super) g_argc: GlobalValue<'ctx>,
    pub(super) g_argv: GlobalValue<'ctx>,
    pub(super) g_hash_seed: GlobalValue<'ctx>,
    pub(super) in_relaxed: bool,
    /// Proven-exclusive `List[T]` parameter / struct-field alias metadata:
    /// `ListRoot -> (alias.scope list, noalias list)`.
    pub(super) list_param_alias_md: HashMap<
        ListRoot,
        (inkwell::values::MetadataValue<'ctx>, inkwell::values::MetadataValue<'ctx>),
    >,
    /// Combined scope list of all proven-exclusive `List[T]` element buffers in the current fn
    /// (used as `!noalias` on `List` header `{ ptr, len }` loads so element stores never clobber headers).
    pub(super) all_list_elem_scopes_md: Option<inkwell::values::MetadataValue<'ctx>>,
    /// The type and the scope of each of these lists.
    pub(super) list_scopes: Vec<(&'a Ty, inkwell::values::MetadataValue<'ctx>)>,
    pub(super) alias_scope_md_kind: u32,
    pub(super) noalias_md_kind: u32,
    pub(super) prof_md_kind: u32,
    pub(super) has_avx2: bool,
    /// Of the whole program; a clone with AVX2 has it too.
    pub(super) has_ssse3: bool,
    pub(super) sort_dispatch: bool,
    pub(super) cur_mv_clone: Option<simd::MvCloneCtx>,
    pub(super) mv_helper_clones: HashMap<(usize, String), FunctionValue<'ctx>>,
    pub(super) pending_mv_helpers: Vec<(usize, FunctionValue<'ctx>, simd::MvCloneCtx)>,
    pub(super) debug: Option<debug::DebugContext<'ctx>>,
    pub(super) test_failure: Option<harness::TestFailure<'ctx>>,
    pub(super) proof_check: Option<mir::proofs::ProofCheck<'ctx>>,
    /// The function and the statement that code is made for.
    pub(super) code_fn: Option<&'a MirFn>,
    /// Which of its locals share memory.
    pub(super) in_place: ks_mir::passes::in_place::InPlace,
    pub(super) code_at: Cell<ks_syntax::Span>,
    /// The block of `code_fn` that code is made for.
    pub(super) code_block: Cell<usize>,
    /// True if the statement that code is made for may wrap: see `MirBody::wraps`.
    pub(super) code_wraps: Cell<bool>,
    /// Set while the code is for a function that may wait.
    pub(super) poll: Option<mir::poll::Poll<'a, 'ctx>>,
    /// The frames of the functions that may wait, as far as they are done.
    pub(super) frames: HashMap<usize, mir::poll::FrameLayout<'ctx>>,
    /// The closures that start as tasks of the scheduler in std.
    pub(super) task_runs: Vec<(usize, FunctionValue<'ctx>)>,
}

/// False with `KSC_NO_ALIAS_FACTS=1` in the environment of the compiler: LLVM is then told nothing
/// about which pointers stay apart. A program whose output changes with it relies on a false fact.
pub(super) fn alias_facts() -> bool {
    std::env::var_os("KSC_NO_ALIAS_FACTS").is_none_or(|v| v.is_empty())
}

/// `noalias` and `readonly` as MIR says, and `noalias` on the hidden result pointer.
/// A small number that goes to C or comes from there fills 32 bits: Clang relies on it.
fn extend<'ctx>(ctx: &'ctx Context, f: FunctionValue<'ctx>, at: AttributeLoc, ty: &Ty) {
    let name = match ty {
        Ty::I8 | Ty::I16 => "signext",
        Ty::U8 | Ty::U16 | Ty::Bool => "zeroext",
        _ => return,
    };
    f.add_attribute(at, ctx.create_enum_attribute(Attribute::get_named_enum_kind_id(name), 0));
}

pub(super) fn add_param_attrs<'ctx>(
    ctx: &'ctx Context,
    f: &MirFn,
    fn_val: FunctionValue<'ctx>,
    has_sret: bool,
) {
    if !alias_facts() {
        return;
    }
    let add = |pidx: u32, name: &str| {
        let id = Attribute::get_named_enum_kind_id(name);
        fn_val.add_attribute(AttributeLoc::Param(pidx), ctx.create_enum_attribute(id, 0));
    };
    if has_sret && !f.is_c_abi && f.export_name.is_none() {
        add(0, "noalias");
    }
    for (i, p) in f.params.iter().enumerate() {
        let pidx = i as u32 + u32::from(has_sret);
        if p.noalias {
            add(pidx, "noalias");
        }
        if p.readonly {
            add(pidx, "readonly");
        }
    }
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    fn lower_plain_fn(&mut self, id: usize) -> Result<(), CodegenError> {
        let f = &self.mir.functions[id];
        self.lower_mir_fn(f, &f.body, self.fns.get(id))
    }

    /// Attaches `!prof !{!"branch_weights", ...}`: the weights of the true and the false side of a
    /// conditional branch, or of the default and each case of a switch.
    pub(super) fn attach_branch_weights(
        &self,
        br: inkwell::values::InstructionValue<'ctx>,
        weights: &[u32],
    ) {
        let i32_t = self.ctx.i32_type();
        let mut parts = vec![self.ctx.metadata_string("branch_weights").into()];
        parts.extend(weights.iter().map(|&w| inkwell::values::BasicMetadataValueEnum::from(i32_t.const_int(w as u64, false))));
        let md = self.ctx.metadata_node(&parts);
        let _ = br.set_metadata(md, self.prof_md_kind);
    }

    pub(super) fn set_debug_loc(&self, span: ks_syntax::Span) {
        self.code_at.set(span);
        if let Some(ref dbg) = self.debug
            && let Some(loc) = dbg.location_for_span(self.ctx, span)
        {
            self.builder.set_current_debug_location(loc);
        }
    }

    pub(super) fn current_fn(&self) -> FunctionValue<'ctx> {
        self.builder
            .get_insert_block()
            .unwrap()
            .get_parent()
            .unwrap()
    }

    pub(super) fn current_block_terminated(&self) -> bool {
        self.builder
            .get_insert_block()
            .unwrap()
            .get_terminator()
            .is_some()
    }

    pub(super) fn build_entry_alloca(
        &self,
        ty: BasicTypeEnum<'ctx>,
        name: &str,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        let fn_val = self.current_fn();
        let entry = fn_val.get_first_basic_block().unwrap();
        let tmp_builder = self.ctx.create_builder();
        if let Some(first_inst) = entry.get_first_instruction() {
            tmp_builder.position_before(&first_inst);
        } else {
            tmp_builder.position_at_end(entry);
        }
        tmp_builder.build_alloca(ty, name).map_err(b_err)
    }

    pub(super) fn build_entry_alloca_for_ty(
        &self,
        ty: &Ty,
        name: &str,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        let llvm_ty = self.lower_ty(ty);
        let ptr = self.build_entry_alloca(llvm_ty, name)?;
        let align = self.ty_align(ty);
        if align > 1 {
            if let Some(iv) = ptr.as_instruction() {
                let _ = iv.set_alignment(align as u32);
            }
        }
        Ok(ptr)
    }

    pub(super) fn lower_ty(&self, ty: &Ty) -> BasicTypeEnum<'ctx> {
        types::lower_basic_ty(self.ctx, ty, self.mir, self.struct_types, self.enum_types)
    }

    pub(super) fn fat_ptr_type(&self) -> StructType<'ctx> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        self.ctx.struct_type(&[ptr_t.into(), i64_t.into()], false)
    }

    pub(super) fn boxed_fn_type(&self) -> StructType<'ctx> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        self.ctx
            .struct_type(&[ptr_t.into(), ptr_t.into(), ptr_t.into()], false)
    }

    pub(super) fn lower_shift_amount(
        &self,
        lhs: IntValue<'ctx>,
        rhs: IntValue<'ctx>,
        lhs_ty: &Ty,
        rhs_ty: &Ty,
    ) -> Result<IntValue<'ctx>, CodegenError> {
        let lhs_bits = lhs_ty.int_bits().unwrap();
        let rhs_bits = rhs_ty.int_bits().unwrap();
        let l_int_ty = lhs.get_type();
        let resized = if rhs_bits < lhs_bits {
            self.builder
                .build_int_z_extend(rhs, l_int_ty, "shamt.ext")
                .map_err(b_err)?
        } else if rhs_bits > lhs_bits {
            self.builder
                .build_int_truncate(rhs, l_int_ty, "shamt.trunc")
                .map_err(b_err)?
        } else {
            rhs
        };
        let mask = l_int_ty.const_int((lhs_bits - 1) as u64, false);
        self.builder.build_and(resized, mask, "shamt").map_err(b_err)
    }

    pub(super) fn build_fat_ptr(
        &self,
        ptr: PointerValue<'ctx>,
        len: IntValue<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let mut fat = self.fat_ptr_type().get_undef();
        fat = self
            .builder
            .build_insert_value(fat, ptr, 0, "fat.p")
            .map_err(b_err)?
            .into_struct_value();
        fat = self
            .builder
            .build_insert_value(fat, len, 1, "fat.l")
            .map_err(b_err)?
            .into_struct_value();
        Ok(fat.into())
    }

    /// Loads a small aggregate field-by-field into an SSA value via `insertvalue` so LLVM
    /// SROA sees only scalar accesses on the source alloca (never an unsplittable struct load).
    pub(super) fn load_scalarized(
        &mut self,
        llvm_ty: BasicTypeEnum<'ctx>,
        ptr: PointerValue<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        match llvm_ty {
            BasicTypeEnum::StructType(st) => {
                let mut agg = st.get_undef();
                for i in 0..st.count_fields() {
                    let fty = st.get_field_type_at_index(i).unwrap();
                    let fptr = self
                        .builder
                        .build_struct_gep(st, ptr, i, "ret.fp")
                        .map_err(b_err)?;
                    let fv = self.load_scalarized(fty, fptr)?;
                    agg = self
                        .builder
                        .build_insert_value(agg, fv, i, "ret.ins")
                        .map_err(b_err)?
                        .into_struct_value();
                }
                Ok(agg.into())
            }
            BasicTypeEnum::ArrayType(at) => {
                let mut agg = at.get_undef();
                let ety = at.get_element_type();
                let i64_t = self.ctx.i64_type();
                let zero = i64_t.const_zero();
                for i in 0..at.len() {
                    let idx = i64_t.const_int(i as u64, false);
                    let eptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(at, ptr, &[zero, idx], "ret.ep")
                            .map_err(b_err)?
                    };
                    let ev = self.load_scalarized(ety, eptr)?;
                    agg = self
                        .builder
                        .build_insert_value(agg, ev, i, "ret.ins")
                        .map_err(b_err)?
                        .into_array_value();
                }
                Ok(agg.into())
            }
            _ => self.builder.build_load(llvm_ty, ptr, "ret.fv").map_err(b_err),
        }
    }

    /// Stores a small SSA aggregate field-by-field via `extractvalue` so LLVM SROA sees only
    /// scalar stores on the destination alloca and `InstCombine` folds `extractvalue(insertvalue)`.
    pub(super) fn store_scalarized(
        &mut self,
        val: BasicValueEnum<'ctx>,
        dst: PointerValue<'ctx>,
    ) -> Result<(), CodegenError> {
        match val {
            BasicValueEnum::StructValue(sv) => {
                let st = sv.get_type();
                for i in 0..st.count_fields() {
                    let fv = self
                        .builder
                        .build_extract_value(sv, i, "st.ext")
                        .map_err(b_err)?;
                    let fptr = self
                        .builder
                        .build_struct_gep(st, dst, i, "st.fp")
                        .map_err(b_err)?;
                    self.store_scalarized(fv, fptr)?;
                }
                Ok(())
            }
            BasicValueEnum::ArrayValue(av) => {
                let at = av.get_type();
                let i64_t = self.ctx.i64_type();
                let zero = i64_t.const_zero();
                for i in 0..at.len() {
                    let ev = self
                        .builder
                        .build_extract_value(av, i, "st.ext")
                        .map_err(b_err)?;
                    let idx = i64_t.const_int(i as u64, false);
                    let eptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(at, dst, &[zero, idx], "st.ep")
                            .map_err(b_err)?
                    };
                    self.store_scalarized(ev, eptr)?;
                }
                Ok(())
            }
            _ => {
                self.builder.build_store(dst, val).map_err(b_err)?;
                Ok(())
            }
        }
    }


    /// Turns `exclusive_lists` into LLVM alias scopes.
    pub(super) fn populate_list_param_alias_md(&mut self, body: &'a ks_mir::MirBody, domain_key: &str) {
        self.list_param_alias_md.clear();
        self.list_scopes.clear();
        self.all_list_elem_scopes_md = None;
        let lists = &body.exclusive_lists;
        if lists.is_empty() || !alias_facts() {
            return;
        }

        // Build one LLVM alias.scope domain + one distinct scope MDNode per proven-exclusive List root.
        let dom_name = self.ctx.metadata_string(&format!("ks.list.domain.{domain_key}"));
        let domain = self.ctx.metadata_node(&[dom_name.into()]);
        let scopes: Vec<inkwell::values::MetadataValue<'ctx>> = lists
            .iter()
            .enumerate()
            .map(|(i, _)| {
                let sname = self
                    .ctx
                    .metadata_string(&format!("ks.list.root.{domain_key}.{i}"));
                self.ctx.metadata_node(&[sname.into(), domain.into()])
            })
            .collect();

        let all_scopes: Vec<inkwell::values::BasicMetadataValueEnum<'ctx>> =
            scopes.iter().map(|s| (*s).into()).collect();
        self.all_list_elem_scopes_md = Some(self.ctx.metadata_node(&all_scopes));

        for (i, list) in lists.iter().enumerate() {
            let my_scope_list = self.ctx.metadata_node(&[scopes[i].into()]);
            let other_scopes: Vec<inkwell::values::BasicMetadataValueEnum<'ctx>> = scopes
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, s)| (*s).into())
                .collect();
            let noalias_list = self.ctx.metadata_node(&other_scopes);
            self.list_param_alias_md
                .insert(list.root, (my_scope_list, noalias_list));
            self.list_scopes.push((&list.ty, scopes[i]));
        }
    }

    /// Marks a load of the pointer or the length in a list of type `container`: writes to the
    /// elements of the exclusive lists do not change it. A list of lists holds such headers in its
    /// elements, so its scope is left out for the type of its inner lists.
    pub(super) fn attach_list_header_md(&self, header: BasicValueEnum<'ctx>, container: &Ty) {
        let (Some(all), Some(inst)) = (self.all_list_elem_scopes_md, header.as_instruction_value())
        else {
            return;
        };
        let tables = self.mir.tables();
        let holds = |list: &Ty| ks_mir::list_elems_reach(list, container, tables);
        let md = if self.list_scopes.iter().any(|(ty, _)| holds(ty)) {
            let apart: Vec<inkwell::values::BasicMetadataValueEnum<'ctx>> = self
                .list_scopes
                .iter()
                .filter(|(ty, _)| !holds(ty))
                .map(|(_, scope)| (*scope).into())
                .collect();
            if apart.is_empty() {
                return;
            }
            self.ctx.metadata_node(&apart)
        } else {
            all
        };
        let _ = inst.set_metadata(md, self.noalias_md_kind);
    }

    pub(super) fn attach_list_elem_md(
        &self,
        inst: inkwell::values::InstructionValue<'ctx>,
        root: ListRoot,
    ) {
        if let Some(&(scope_md, noalias_md)) = self.list_param_alias_md.get(&root) {
            let _ = inst.set_metadata(scope_md, self.alias_scope_md_kind);
            let _ = inst.set_metadata(noalias_md, self.noalias_md_kind);
        }
    }

    /// Attaches LLVM `reassoc contract` fast-math flags to an FP instruction when inside `@relaxed`.
    /// Intentionally omits `nnan` and `ninf` (preserving NaN/Inf semantics), `nsz`, `arcp`, and `afn`.
    pub(super) fn apply_relaxed_fmf(&self, val: inkwell::values::FloatValue<'ctx>) {
        if !self.in_relaxed {
            return;
        }
        if let Some(iv) = val.as_instruction() {
            use inkwell::values::AsValueRef;
            unsafe {
                let vref = iv.as_value_ref();
                if llvm_sys::core::LLVMCanValueUseFastMathFlags(vref) != 0 {
                    llvm_sys::core::LLVMSetFastMathFlags(
                        vref,
                        llvm_sys::LLVMFastMathAllowReassoc | llvm_sys::LLVMFastMathAllowContract,
                    );
                }
            }
        }
    }

    pub(super) fn eval_builtin_val_opt(
        &mut self,
        args: BuiltinArgs<'_, 'ctx>,
        idx: usize,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        Ok(Some(args[idx].into_val()))
    }

    pub(super) fn eval_builtin_val(
        &mut self,
        args: BuiltinArgs<'_, 'ctx>,
        idx: usize,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        Ok(args[idx].into_val())
    }

    pub(super) fn eval_builtin_ptr(
        &mut self,
        args: BuiltinArgs<'_, 'ctx>,
        idx: usize,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        Ok(args[idx].into_ptr())
    }

    pub(super) fn eval_builtin_store_into(
        &mut self,
        args: BuiltinArgs<'_, 'ctx>,
        idx: usize,
        dst: PointerValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let v = args[idx].into_val();
        self.builder.build_store(dst, v).map_err(b_err)?;
        Ok(())
    }
}
