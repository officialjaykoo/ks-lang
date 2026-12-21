mod alloc;
mod bounds;
mod builtins;
mod closures;
mod control;
mod debug;
mod drop;
mod enums;
mod exprs;
mod harness;
mod mir;
mod multiversion;
mod par;
pub(crate) mod reference;
mod simd;
mod simd_val;
mod sync;
mod types;
mod vec_for;

use std::collections::HashMap;

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum, StructType};
use inkwell::values::{BasicValue, BasicValueEnum, FunctionValue, GlobalValue, IntValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_sema::{HirBlock, HirFn, HirModule, Ty};
use ks_syntax::ParamConv;

use crate::CodegenError;

use self::alloc::AllocFns;
use self::drop::{CleanupItem, ScopeFrame};
use self::par::PoolFns;
use self::sync::SyncFns;

pub(super) fn b_err(e: impl std::fmt::Display) -> CodegenError {
    CodegenError(format!("LLVM IR builder error: {e}"))
}

/// Returns `true` if values of `ty` can alias memory through raw pointers,
/// views, or C function pointers (directly or transitively through fields).
///
/// Exact `noalias` rule (DECISIONS.md):
/// LLVM `noalias` is emitted ONLY on parameters of internal (non-FFI, non-`@export`,
/// non-C-callback) KS-Lang functions where the checker has proven exclusive access:
///   1. Hidden `sret` output pointers (`!f.is_c_abi`).
///   2. `inout` parameters, and `let`/`sink` aggregate parameters passed by pointer,
///      ONLY when `!ty_can_alias(&p.ty, hir)`.
/// `noalias` is NEVER emitted on:
///   - `*T` raw pointers
///   - `extern "C" fn` declarations
///   - `@export` functions or KS functions passed as C callbacks (`f.is_c_abi`)
///   - `Slice[T]`, `SliceMut[T]`, `Str`, or any aggregate transitively containing `*T` or views.
/// Returns `true` if `ty` has synchronized interior mutability (`Atomic*`, `Mutex`, `RwLock`,
/// lock guards, or `ThreadScope`) so LLVM must never mark `let` pointers to it `readonly` or `noalias`.
pub(super) fn ty_has_interior_mutability(ty: &Ty, hir: &HirModule) -> bool {
    let mut visited_s = Vec::new();
    let mut visited_e = Vec::new();
    ty_has_interior_mutability_inner(ty, hir, &mut visited_s, &mut visited_e)
}

fn ty_has_interior_mutability_inner(
    ty: &Ty,
    hir: &HirModule,
    visited_s: &mut Vec<usize>,
    visited_e: &mut Vec<usize>,
) -> bool {
    match ty {
        Ty::Struct(sid) => {
            let name = hir.structs[*sid].name.as_str();
            if matches!(
                name,
                "AtomicI64" | "AtomicU64" | "AtomicUsize" | "AtomicBool" | "ThreadScope" | "TaskGroup"
            ) || name.starts_with("AtomicPtr__")
                || name.starts_with("Mutex__")
                || name.starts_with("RwLock__")
                || name.starts_with("MutexGuard__")
                || name.starts_with("RwLockReadGuard__")
                || name.starts_with("RwLockWriteGuard__")
                || name.starts_with("Rc__")
                || name.starts_with("RcWeak__")
                || name.starts_with("Arc__")
                || name.starts_with("ArcWeak__")
            {
                return true;
            }
            if visited_s.contains(sid) {
                return false;
            }
            visited_s.push(*sid);
            hir.structs[*sid]
                .fields
                .iter()
                .any(|(_, fty)| ty_has_interior_mutability_inner(fty, hir, visited_s, visited_e))
        }
        Ty::Enum(eid) => {
            if visited_e.contains(eid) {
                return false;
            }
            visited_e.push(*eid);
            hir.enums[*eid].variants.iter().any(|v| {
                v.fields.iter().any(|(_, fty)| {
                    ty_has_interior_mutability_inner(fty, hir, visited_s, visited_e)
                })
            })
        }
        Ty::Tuple(elems) => elems
            .iter()
            .any(|t| ty_has_interior_mutability_inner(t, hir, visited_s, visited_e)),
        Ty::Array { elem, .. } => {
            ty_has_interior_mutability_inner(elem, hir, visited_s, visited_e)
        }
        Ty::Closure(cid) => ty_has_interior_mutability_inner(
            &Ty::Struct(hir.closures[*cid].env_struct_id),
            hir,
            visited_s,
            visited_e,
        ),
        _ => false,
    }
}

pub(super) fn ty_can_alias(ty: &Ty, hir: &HirModule) -> bool {
    if ty_has_interior_mutability(ty, hir) {
        return true;
    }
    let mut visited_s = Vec::new();
    let mut visited_e = Vec::new();
    ty_can_alias_inner(ty, hir, &mut visited_s, &mut visited_e)
}

fn ty_can_alias_inner(
    ty: &Ty,
    hir: &HirModule,
    visited_s: &mut Vec<usize>,
    visited_e: &mut Vec<usize>,
) -> bool {
    match ty {
        Ty::Ptr(_)
        | Ty::Slice(_)
        | Ty::SliceMut(_)
        | Ty::Str
        | Ty::CFn { .. }
        | Ty::CapturePtr { .. }
        | Ty::BoxedFn { .. } => true,
        Ty::Struct(sid) => {
            let sname = &hir.structs[*sid].name;
            if sname == "Region"
                || sname.starts_with("RegionBox__")
                || sname.starts_with("RegionId__")
            {
                return true;
            }
            // Owned prelude containers uniquely own their backing buffer (`*T`)
            // and never alias another live container in safe KS-Lang.
            if sname.starts_with("List__")
                || sname.starts_with("Box__")
                || sname == "Bytes"
                || sname == "String"
                || sname.starts_with("Map__")
                || sname.starts_with("Set__")
                || sname.starts_with("Pool__")
            {
                return false;
            }
            if visited_s.contains(sid) {
                return false;
            }
            visited_s.push(*sid);
            hir.structs[*sid]
                .fields
                .iter()
                .any(|(_, fty)| ty_can_alias_inner(fty, hir, visited_s, visited_e))
        }
        Ty::Enum(eid) => {
            if visited_e.contains(eid) {
                return false;
            }
            visited_e.push(*eid);
            hir.enums[*eid].variants.iter().any(|v| {
                v.fields
                    .iter()
                    .any(|(_, fty)| ty_can_alias_inner(fty, hir, visited_s, visited_e))
            })
        }
        Ty::Tuple(elems) => elems
            .iter()
            .any(|t| ty_can_alias_inner(t, hir, visited_s, visited_e)),
        Ty::Array { elem, .. } => ty_can_alias_inner(elem, hir, visited_s, visited_e),
        Ty::Closure(cid) => ty_can_alias_inner(
            &Ty::Struct(hir.closures[*cid].env_struct_id),
            hir,
            visited_s,
            visited_e,
        ),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_module<'ctx>(
    ctx: &'ctx Context,
    hir: &HirModule,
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
    mir: Option<&ks_mir::MirModule>,
) -> Result<Module<'ctx>, CodegenError> {
    let module = ctx.create_module(name);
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
    let fopen = module.add_function("fopen", ptr_t.fn_type(&[ptr_t.into(), ptr_t.into()], false), None);
    let fwrite = module.add_function(
        "fwrite",
        i64_t.fn_type(&[ptr_t.into(), i64_t.into(), i64_t.into(), ptr_t.into()], false),
        None,
    );
    let fread = module.add_function(
        "fread",
        i64_t.fn_type(&[ptr_t.into(), i64_t.into(), i64_t.into(), ptr_t.into()], false),
        None,
    );
    let fseek = module.add_function(
        "fseek",
        i32_t.fn_type(&[ptr_t.into(), i64_t.into(), i32_t.into()], false),
        None,
    );
    let ftell = module.add_function("ftell", i64_t.fn_type(&[ptr_t.into()], false), None);
    let fclose = module.add_function("fclose", i32_t.fn_type(&[ptr_t.into()], false), None);
    let fflush = module.add_function("fflush", i32_t.fn_type(&[ptr_t.into()], false), None);
    let malloc = module.add_function("malloc", ptr_t.fn_type(&[i64_t.into()], false), None);
    let realloc = module.add_function(
        "realloc",
        ptr_t.fn_type(&[ptr_t.into(), i64_t.into()], false),
        None,
    );
    let free = module.add_function("free", ctx.void_type().fn_type(&[ptr_t.into()], false), None);
    let getchar = module.add_function("getchar", i32_t.fn_type(&[], false), None);
    let llvm_sqrt_f64 =
        module.add_function("llvm.sqrt.f64", f64_t.fn_type(&[f64_t.into()], false), None);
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
    let alloc_fns = alloc::emit_allocator_fns(
        ctx,
        &module,
        &builder,
        malloc,
        realloc,
        free,
        flush_before_trap,
        llvm_trap,
        count_allocs,
    )?;
    let sync_fns =
        sync::emit_sync_fns(ctx, &module, &builder, malloc, free, flush_before_trap, llvm_trap)?;
    let pool_fns = par::declare_pool_fns(ctx, &module);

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
    let llvm_types = types::build_llvm_types(ctx, hir);

    // Declare all functions
    let noalias_id = Attribute::get_named_enum_kind_id("noalias");
    let readonly_id = Attribute::get_named_enum_kind_id("readonly");
    let nounwind_id = Attribute::get_named_enum_kind_id("nounwind");
    let cold_id = Attribute::get_named_enum_kind_id("cold");
    let noinline_id = Attribute::get_named_enum_kind_id("noinline");
    let mut fn_values: Vec<FunctionValue<'ctx>> = Vec::with_capacity(hir.functions.len());
    let mut main_fn_val: Option<FunctionValue<'ctx>> = None;

    for f in &hir.functions {
        let has_sret = types::fn_uses_sret(f, hir);
        let mut param_tys: Vec<BasicMetadataTypeEnum<'ctx>> =
            Vec::with_capacity(f.params.len() + usize::from(has_sret));
        if has_sret {
            param_tys.push(ptr_t.into());
        }
        for p in &f.params {
            if !f.is_c_abi && (matches!(p.conv, ParamConv::Inout) || p.ty.is_aggregate()) {
                param_tys.push(ptr_t.into());
            } else {
                param_tys.push(
                    types::lower_basic_ty(ctx, &p.ty, hir, &llvm_types.structs, &llvm_types.enums)
                        .into(),
                );
            }
        }

        let fn_type = if has_sret || f.ret_ty == Ty::Unit {
            ctx.void_type().fn_type(&param_tys, false)
        } else {
            types::lower_basic_ty(ctx, &f.ret_ty, hir, &llvm_types.structs, &llvm_types.enums)
                .fn_type(&param_tys, false)
        };

        let (llvm_name, linkage) = if let Some(ref exp) = f.export_name {
            (exp.as_str(), Linkage::External)
        } else if f.name == "main" {
            ("__ks_main", Linkage::Private)
        } else {
            (f.name.as_str(), Linkage::Private)
        };
        let fn_val = module.add_function(llvm_name, fn_type, Some(linkage));
        fn_val.add_attribute(
            AttributeLoc::Function,
            ctx.create_enum_attribute(nounwind_id, 0),
        );
        if f.is_cold {
            fn_val.add_attribute(
                AttributeLoc::Function,
                ctx.create_enum_attribute(cold_id, 0),
            );
            fn_val.add_attribute(
                AttributeLoc::Function,
                ctx.create_enum_attribute(noinline_id, 0),
            );
        } else if llvm_name.contains("__ipn_sort_main")
            || llvm_name.contains("__ipn_median3_rec")
            || llvm_name.contains("__drift_sort_main")
        {
            fn_val.add_attribute(
                AttributeLoc::Function,
                ctx.create_enum_attribute(noinline_id, 0),
            );
        }

        if !f.is_c_abi && f.export_name.is_none() {
            let p_off = u32::from(has_sret);
            if has_sret {
                fn_val.add_attribute(
                    AttributeLoc::Param(0),
                    ctx.create_enum_attribute(noalias_id, 0),
                );
            }
            for (i, p) in f.params.iter().enumerate() {
                let pidx = i as u32 + p_off;
                if f.has_shared_ref_param && i == 1 {
                    // Shared reference behind `Rc`/`Arc` (`with_ref`): never mark `noalias` or `readonly`.
                    continue;
                }
                if matches!(p.conv, ParamConv::Inout) {
                    if !ty_can_alias(&p.ty, hir) {
                        let noalias = ctx.create_enum_attribute(noalias_id, 0);
                        fn_val.add_attribute(AttributeLoc::Param(pidx), noalias);
                    }
                } else if p.ty.is_aggregate() {
                    if !ty_can_alias(&p.ty, hir) {
                        let noalias = ctx.create_enum_attribute(noalias_id, 0);
                        fn_val.add_attribute(AttributeLoc::Param(pidx), noalias);
                    }
                    if matches!(p.conv, ParamConv::Let) && !ty_has_interior_mutability(&p.ty, hir) {
                        let readonly = ctx.create_enum_attribute(readonly_id, 0);
                        fn_val.add_attribute(AttributeLoc::Param(pidx), readonly);
                    }
                }
            }
        }

        if f.name == "main" {
            main_fn_val = Some(fn_val);
        }
        fn_values.push(fn_val);
    }

    // Declare user `extern "C" fn` imports (reusing existing libc declarations when present).
    let mut extern_fn_values: Vec<FunctionValue<'ctx>> = Vec::with_capacity(hir.extern_fns.len());
    for ef in &hir.extern_fns {
        let fn_val = if let Some(existing) = module.get_function(&ef.name) {
            existing
        } else {
            let param_tys: Vec<BasicMetadataTypeEnum<'ctx>> = ef
                .params
                .iter()
                .map(|t| {
                    types::lower_basic_ty(ctx, t, hir, &llvm_types.structs, &llvm_types.enums)
                        .into()
                })
                .collect();
            let fn_type = if ef.ret_ty == Ty::Unit {
                ctx.void_type().fn_type(&param_tys, false)
            } else {
                types::lower_basic_ty(ctx, &ef.ret_ty, hir, &llvm_types.structs, &llvm_types.enums)
                    .fn_type(&param_tys, false)
            };
            module.add_function(&ef.name, fn_type, None)
        };
        extern_fn_values.push(fn_val);
    }

    // Lower function bodies
    let mut lowerer = Lowerer {
        ctx,
        module: &module,
        builder: &builder,
        hir,
        struct_types: &llvm_types.structs,
        struct_field_indices: &llvm_types.struct_field_indices,
        enum_types: &llvm_types.enums,
        variant_types: &llvm_types.variants,
        fn_values: &fn_values,
        extern_fn_values: &extern_fn_values,
        env_drop_fns: HashMap::new(),
        printf,
        snprintf,
        strlen,
        fopen,
        fwrite,
        fread,
        fseek,
        ftell,
        fclose,
        flush_before_trap,
        malloc,
        free,
        alloc_fns,
        sync_fns,
        pool_fns,
        getchar,
        llvm_sqrt_f64,
        llvm_cttz_i32,
        llvm_trap,
        os_write,
        g_argc,
        g_argv,
        g_hash_seed,
        fmt_str: None,
        fmt_str_ln: None,
        locals: Vec::new(),
        local_tys: Vec::new(),
        local_names: Vec::new(),
        borrow_ptr_locals: Vec::new(),
        drop_flags: Vec::new(),
        scope_stack: Vec::new(),
        cur_ret_ty: Ty::Unit,
        cur_ret_is_result: false,
        in_relaxed: false,
        cur_sret_ptr: None,
        cur_ret_bb: None,
        loop_stack: Vec::new(),
        usize_for_depth: 0,
        bounds_env: bounds::BoundsEnv::default(),
        list_param_alias_md: HashMap::new(),
        all_list_elem_scopes_md: None,
        alias_scope_md_kind: ctx.get_kind_id("alias.scope"),
        noalias_md_kind: ctx.get_kind_id("noalias"),
        prof_md_kind: ctx.get_kind_id("prof"),
        has_avx2,
        sort_dispatch,
        cur_mv_clone: None,
        mv_helper_clones: HashMap::new(),
        pending_mv_helpers: Vec::new(),
        mir,
        debug: (debug_level != crate::DebugInfoLevel::None)
            .then(|| debug::DebugContext::new(ctx, &module, printf, debug_level, source_files)),
    };

    let is_x86_64 = cfg!(target_arch = "x86_64");
    let mv_map: HashMap<usize, &[ks_sema::MvTarget]> = hir
        .multiversion_fns
        .iter()
        .map(|m| (m.fn_id, m.targets.as_slice()))
        .collect();
    let mut cpu_level_fn: Option<FunctionValue<'ctx>> = None;

    for (idx, f) in hir.functions.iter().enumerate() {
        if let Some(req) = mv_map.get(&idx) {
            let active = multiversion::active_mv_targets(req, target_cpu, is_x86_64);
            if !active.is_empty() {
                let lvl_fn = match cpu_level_fn {
                    Some(existing) => existing,
                    None => {
                        let f_lvl = multiversion::emit_x86_cpu_level_fn(&lowerer)?;
                        cpu_level_fn = Some(f_lvl);
                        f_lvl
                    }
                };
                multiversion::lower_multiversion_fn(
                    &mut lowerer,
                    idx,
                    f,
                    fn_values[idx],
                    &active,
                    base_cpu,
                    base_features,
                    lvl_fn,
                )?;
                continue;
            }
        }
        if let Some(mir_mod) = mir
            && let ks_mir::MirFnBody::Mir(ref mir_body) = mir_mod.functions[idx].body
        {
            lowerer.lower_mir_fn(f, mir_body, fn_values[idx])?;
        } else {
            lowerer.lower_fn(f, fn_values[idx])?;
        }
    }

    if let Some(ref dbg) = lowerer.debug {
        dbg.finalize();
    }

    let ref_runners = if test_mode && !hir.reference_checks.is_empty() {
        reference::emit_reference_runners(&mut lowerer)?
    } else {
        Vec::new()
    };

    harness::emit_entry_point(
        ctx,
        &module,
        &builder,
        hir,
        &fn_values,
        main_fn_val,
        printf,
        g_argc,
        g_argv,
        g_hash_seed,
        test_mode,
        &ref_runners,
    )?;

    Ok(module)
}

pub(in crate::lower) struct Lowerer<'a, 'ctx> {
    pub(super) ctx: &'ctx Context,
    pub(super) module: &'a Module<'ctx>,
    pub(super) builder: &'a Builder<'ctx>,
    pub(super) hir: &'a HirModule,
    pub(super) struct_types: &'a [StructType<'ctx>],
    pub(super) struct_field_indices: &'a [Vec<u32>],
    pub(super) enum_types: &'a [StructType<'ctx>],
    pub(super) variant_types: &'a [Vec<StructType<'ctx>>],
    pub(super) fn_values: &'a [FunctionValue<'ctx>],
    pub(super) extern_fn_values: &'a [FunctionValue<'ctx>],
    pub(super) env_drop_fns: HashMap<usize, FunctionValue<'ctx>>,
    pub(super) printf: FunctionValue<'ctx>,
    pub(super) snprintf: FunctionValue<'ctx>,
    pub(super) strlen: FunctionValue<'ctx>,
    pub(super) fopen: FunctionValue<'ctx>,
    pub(super) fwrite: FunctionValue<'ctx>,
    pub(super) fread: FunctionValue<'ctx>,
    pub(super) fseek: FunctionValue<'ctx>,
    pub(super) ftell: FunctionValue<'ctx>,
    pub(super) fclose: FunctionValue<'ctx>,
    pub(super) flush_before_trap: FunctionValue<'ctx>,
    pub(super) malloc: FunctionValue<'ctx>,
    pub(super) free: FunctionValue<'ctx>,
    pub(super) alloc_fns: AllocFns<'ctx>,
    pub(super) sync_fns: SyncFns<'ctx>,
    pub(super) pool_fns: PoolFns<'ctx>,
    pub(super) getchar: FunctionValue<'ctx>,
    pub(super) llvm_sqrt_f64: FunctionValue<'ctx>,
    pub(super) llvm_cttz_i32: FunctionValue<'ctx>,
    pub(super) llvm_trap: FunctionValue<'ctx>,
    pub(super) os_write: FunctionValue<'ctx>,
    pub(super) g_argc: GlobalValue<'ctx>,
    pub(super) g_argv: GlobalValue<'ctx>,
    pub(super) g_hash_seed: GlobalValue<'ctx>,
    pub(super) fmt_str: Option<PointerValue<'ctx>>,
    pub(super) fmt_str_ln: Option<PointerValue<'ctx>>,
    pub(super) locals: Vec<PointerValue<'ctx>>,
    pub(super) local_tys: Vec<Ty>,
    pub(super) local_names: Vec<String>,
    pub(super) borrow_ptr_locals: Vec<bool>,
    pub(super) drop_flags: Vec<Option<PointerValue<'ctx>>>,
    pub(super) scope_stack: Vec<ScopeFrame<'a, 'ctx>>,
    pub(super) cur_ret_ty: Ty,
    pub(super) cur_ret_is_result: bool,
    pub(super) in_relaxed: bool,
    pub(super) cur_sret_ptr: Option<PointerValue<'ctx>>,
    /// Single return block for small register-returned aggregates (`<= 16 B`): every `return`
    /// and tail expression stores fields into `cur_sret_ptr` (`ret.slot`) and branches here,
    /// where fields are loaded scalar-by-scalar via `insertvalue` so SROA splits `ret.slot`
    /// into scalar PHIs and inlining never creates an aggregate `phi`.
    pub(super) cur_ret_bb: Option<BasicBlock<'ctx>>,
    pub(super) loop_stack: Vec<(BasicBlock<'ctx>, BasicBlock<'ctx>)>,
    pub(super) usize_for_depth: usize,
    pub(super) bounds_env: bounds::BoundsEnv,
    /// Proven-exclusive `List[T]` parameter / struct-field alias metadata:
    /// `AliasRoot -> (alias.scope list, noalias list)`.
    pub(super) list_param_alias_md: HashMap<
        AliasRoot,
        (inkwell::values::MetadataValue<'ctx>, inkwell::values::MetadataValue<'ctx>),
    >,
    /// Combined scope list of all proven-exclusive `List[T]` element buffers in the current fn
    /// (used as `!noalias` on `List` header `{ ptr, len }` loads so element stores never clobber headers).
    pub(super) all_list_elem_scopes_md: Option<inkwell::values::MetadataValue<'ctx>>,
    pub(super) alias_scope_md_kind: u32,
    pub(super) noalias_md_kind: u32,
    pub(super) prof_md_kind: u32,
    pub(super) has_avx2: bool,
    pub(super) sort_dispatch: bool,
    pub(super) cur_mv_clone: Option<multiversion::MvCloneCtx>,
    pub(super) mv_helper_clones: HashMap<(usize, String), FunctionValue<'ctx>>,
    pub(super) pending_mv_helpers: Vec<(usize, FunctionValue<'ctx>, multiversion::MvCloneCtx)>,
    pub(super) mir: Option<&'a ks_mir::MirModule>,
    pub(super) debug: Option<debug::DebugContext<'ctx>>,
}

/// Flushes all open C stdio streams via outlined cold `@__ks_flush_before_trap()` before
/// aborting via `llvm.trap` + `unreachable`. Must only be called in cold trap/failure blocks.
pub(super) fn emit_flush_and_trap_with<'ctx>(
    builder: &Builder<'ctx>,
    flush_before_trap: FunctionValue<'ctx>,
    llvm_trap: FunctionValue<'ctx>,
) -> Result<(), CodegenError> {
    builder
        .build_call(flush_before_trap, &[], "")
        .map_err(b_err)?;
    builder.build_call(llvm_trap, &[], "").map_err(b_err)?;
    builder.build_unreachable().map_err(b_err)?;
    Ok(())
}

/// Returns `true` if `block` unconditionally executes `cold_path()` at this block level
/// (without recursing into nested branches, loops, or closures).
pub(super) fn block_has_cold_path(block: &HirBlock) -> bool {
    block.stmts.iter().any(stmt_has_cold_path)
        || block.tail.as_deref().is_some_and(expr_has_cold_path)
}

fn stmt_has_cold_path(stmt: &ks_sema::HirStmt) -> bool {
    match stmt {
        ks_sema::HirStmt::Expr(e) => expr_has_cold_path(e),
        ks_sema::HirStmt::Let { value, .. } | ks_sema::HirStmt::Assign { value, .. } => {
            expr_has_cold_path(value)
        }
        _ => false,
    }
}

/// Returns `true` if `expr` unconditionally executes `cold_path()` at this branch level.
pub(super) fn expr_has_cold_path(expr: &ks_sema::HirExpr) -> bool {
    match &expr.kind {
        ks_sema::HirExprKind::Call {
            callee: ks_sema::HirCallee::Builtin(ks_sema::Builtin::ColdPath),
            ..
        } => true,
        ks_sema::HirExprKind::Block(b) | ks_sema::HirExprKind::Relaxed(b) => {
            block_has_cold_path(b)
        }
        _ => false,
    }
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Flushes all open C stdio streams via `@__ks_flush_before_trap()` before `llvm.trap`
    /// + `unreachable` in cold failure blocks (bounds checks, asserts, OOM, aborts).
    pub(super) fn emit_flush_and_trap(&self) -> Result<(), CodegenError> {
        emit_flush_and_trap_with(self.builder, self.flush_before_trap, self.llvm_trap)
    }

    /// Flushes all open C stdio streams via `@__ks_flush_before_trap()` before `llvm.trap`
    /// without terminating the current block (for inline trap sites that return a dummy value).
    pub(super) fn emit_flush_and_trap_no_unreachable(&self) -> Result<(), CodegenError> {
        self.builder
            .build_call(self.flush_before_trap, &[], "")
            .map_err(b_err)?;
        self.builder
            .build_call(self.llvm_trap, &[], "")
            .map_err(b_err)?;
        Ok(())
    }

    /// Attaches `!prof !{!"branch_weights", i32 true_w, i32 false_w}` to a conditional branch.
    pub(super) fn attach_branch_weights(
        &self,
        br: inkwell::values::InstructionValue<'ctx>,
        true_w: u32,
        false_w: u32,
    ) {
        let i32_t = self.ctx.i32_type();
        let md = self.ctx.metadata_node(&[
            self.ctx.metadata_string("branch_weights").into(),
            i32_t.const_int(true_w as u64, false).into(),
            i32_t.const_int(false_w as u64, false).into(),
        ]);
        let _ = br.set_metadata(md, self.prof_md_kind);
    }

    pub(super) fn set_debug_loc(&self, span: ks_syntax::Span) {
        if let Some(ref dbg) = self.debug
            && let Some(loc) = dbg.location_for_span(self.ctx, span)
        {
            self.builder.set_current_debug_location(loc);
        }
    }

    pub(super) fn declare_debug_local(&mut self, local_id: usize, span: ks_syntax::Span) {
        if let Some(ref mut dbg) = self.debug
            && let Some(bb) = self.builder.get_insert_block()
            && let Some(fn_val) = bb.get_parent()
        {
            let name = &self.local_names[local_id];
            let ty = &self.local_tys[local_id];
            let storage = self.locals[local_id];
            dbg.declare_local(self.ctx, self.hir, fn_val, name, ty, span, storage, bb);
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
        types::lower_basic_ty(self.ctx, ty, self.hir, self.struct_types, self.enum_types)
    }

    pub(super) fn fat_ptr_type(&self) -> StructType<'ctx> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        self.ctx.struct_type(&[ptr_t.into(), i64_t.into()], false)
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

    /// If the current function returns `Result[T, E]`, extracts `tag == 1` (`Err`).
    pub(super) fn result_err_cond(
        &self,
        val: Option<BasicValueEnum<'ctx>>,
    ) -> Result<Option<IntValue<'ctx>>, CodegenError> {
        if !self.cur_ret_is_result {
            return Ok(None);
        }
        let Some(v) = val else {
            return Ok(None);
        };
        let tag = self
            .builder
            .build_extract_value(v.into_struct_value(), 0, "ret.tag")
            .map_err(b_err)?
            .into_int_value();
        let is_err = self
            .builder
            .build_int_compare(
                IntPredicate::EQ,
                tag,
                self.ctx.i32_type().const_int(1, false),
                "ret.is_err",
            )
            .map_err(b_err)?;
        Ok(Some(is_err))
    }

    pub(super) fn populate_list_param_alias_md(&mut self, f: &HirFn, domain_key: &str) {
        if f.is_c_abi || f.export_name.is_some() || f.has_shared_ref_param {
            return;
        }
        // Collect `List[T]` parameters and `List[T]` fields of struct parameters that are
        // proven non-aliasing and never whole-list reassigned.
        let mut reassigned = std::collections::HashSet::new();
        collect_reassigned_roots(&f.body, &mut reassigned);

        let mut list_roots: Vec<AliasRoot> = Vec::new();
        for p in &f.params {
            if reassigned.contains(&AliasRoot::Param(p.local_id)) {
                continue;
            }
            if ty_can_alias(&p.ty, self.hir) {
                continue;
            }
            if let Ty::Struct(sid) = &p.ty {
                let sdef = &self.hir.structs[*sid];
                if let Some(elem_sid) = sdef.soa_elem {
                    let nfields = self.hir.structs[elem_sid].fields.len();
                    for fi in 0..nfields {
                        list_roots.push(AliasRoot::ParamSoaField(p.local_id, fi));
                    }
                } else if sdef.name.starts_with("List__") {
                    list_roots.push(AliasRoot::Param(p.local_id));
                } else {
                    for (fi, (_, fty)) in sdef.fields.iter().enumerate() {
                        let root = AliasRoot::ParamField(p.local_id, fi);
                        if reassigned.contains(&root) {
                            continue;
                        }
                        if let Ty::Struct(fsid) = fty
                            && self.hir.structs[*fsid].name.starts_with("List__")
                            && !ty_can_alias(fty, self.hir)
                        {
                            list_roots.push(root);
                        }
                    }
                }
            }
        }
        if list_roots.len() < 2 {
            return;
        }

        // Build one LLVM alias.scope domain + one distinct scope MDNode per proven-exclusive List root.
        let dom_name = self.ctx.metadata_string(&format!("ks.list.domain.{domain_key}"));
        let domain = self.ctx.metadata_node(&[dom_name.into()]);
        let scopes: Vec<inkwell::values::MetadataValue<'ctx>> = list_roots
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

        for (i, &root) in list_roots.iter().enumerate() {
            let my_scope_list = self.ctx.metadata_node(&[scopes[i].into()]);
            let other_scopes: Vec<inkwell::values::BasicMetadataValueEnum<'ctx>> = scopes
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, s)| (*s).into())
                .collect();
            let noalias_list = self.ctx.metadata_node(&other_scopes);
            self.list_param_alias_md
                .insert(root, (my_scope_list, noalias_list));
        }
    }

    pub(super) fn attach_place_alias_md(
        &self,
        inst: inkwell::values::InstructionValue<'ctx>,
        place: &ks_sema::HirPlace,
    ) {
        if self.list_param_alias_md.is_empty() {
            return;
        }
        if let Some(root) = list_index_alias_root(place, self.hir)
            && let Some(&(scope_md, noalias_md)) = self.list_param_alias_md.get(&root)
        {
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

    fn lower_fn(&mut self, f: &'a HirFn, fn_val: FunctionValue<'ctx>) -> Result<(), CodegenError> {
        self.lower_fn_with_name(f, fn_val, None, false)
    }

    pub(super) fn lower_fn_with_name(
        &mut self,
        f: &'a HirFn,
        fn_val: FunctionValue<'ctx>,
        llvm_name_override: Option<&str>,
        indirect_vec_abi: bool,
    ) -> Result<(), CodegenError> {
        let entry = self.ctx.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);
        if let Some(ref mut dbg) = self.debug {
            let llvm_name = if let Some(ov) = llvm_name_override {
                ov
            } else if let Some(ref exp) = f.export_name {
                exp.as_str()
            } else if f.name == "main" {
                "__ks_main"
            } else {
                f.name.as_str()
            };
            let entry_loc = dbg.begin_function(self.ctx, f, llvm_name, fn_val);
            self.builder.set_current_debug_location(entry_loc);
        }
        self.locals.clear();
        self.local_tys.clear();
        self.local_names.clear();
        self.borrow_ptr_locals.clear();
        self.drop_flags.clear();
        self.scope_stack.clear();
        self.loop_stack.clear();
        self.usize_for_depth = 0;
        self.bounds_env.clear();
        self.list_param_alias_md.clear();
        self.all_list_elem_scopes_md = None;
        let domain_key = llvm_name_override.unwrap_or(f.name.as_str());
        self.populate_list_param_alias_md(f, domain_key);
        self.cur_ret_ty = f.ret_ty.clone();
        self.cur_ret_is_result = matches!(&f.ret_ty, Ty::Enum(eid) if self.hir.enums[*eid].name.starts_with("Result__"));
        self.in_relaxed = f.relaxed;
        let has_sret = types::fn_uses_sret(f, self.hir)
            || (indirect_vec_abi && !f.is_c_abi && multiversion::is_simd_or_mask(&f.ret_ty));
        let has_reg_agg_ret =
            !has_sret && !f.is_c_abi && f.export_name.is_none() && f.ret_ty.is_aggregate();
        if has_sret {
            self.cur_sret_ptr = Some(fn_val.get_nth_param(0).unwrap().into_pointer_value());
            self.cur_ret_bb = None;
        } else if has_reg_agg_ret {
            let ret_slot = self
                .builder
                .build_alloca(self.lower_ty(&f.ret_ty), "ret.slot")
                .map_err(b_err)?;
            self.cur_sret_ptr = Some(ret_slot);
            self.cur_ret_bb = Some(self.ctx.append_basic_block(fn_val, "ret.bb"));
        } else {
            self.cur_sret_ptr = None;
            self.cur_ret_bb = None;
        }
        let p_off = usize::from(has_sret);

        let mut param_map: HashMap<usize, (usize, ParamConv)> = HashMap::new();
        for (i, p) in f.params.iter().enumerate() {
            param_map.insert(p.local_id, (i + p_off, p.conv));
        }

        let mut root_cleanups: Vec<CleanupItem<'a, 'ctx>> = Vec::new();
        for (local_id, local) in f.locals.iter().enumerate() {
            self.local_tys.push(local.ty.clone());
            self.local_names.push(local.name.clone());
            if let Some(&(p_idx, conv)) = param_map.get(&local_id) {
                self.borrow_ptr_locals.push(false);
                let param_val = fn_val.get_nth_param(p_idx as u32).unwrap();
                if !f.is_c_abi && local.is_param_ptr {
                    self.locals.push(param_val.into_pointer_value());
                } else {
                    let ty = self.lower_ty(&local.ty);
                    let ptr = self.builder.build_alloca(ty, &local.name).map_err(b_err)?;
                    let align = self.ty_align(&local.ty);
                    if align > 1 {
                        if let Some(iv) = ptr.as_instruction() {
                            let _ = iv.set_alignment(align as u32);
                        }
                    }
                    let init_val = if indirect_vec_abi
                        && !f.is_c_abi
                        && multiversion::is_simd_or_mask(&local.ty)
                    {
                        let loaded = self
                            .builder
                            .build_load(
                                ty,
                                param_val.into_pointer_value(),
                                &format!("{}.in", local.name),
                            )
                            .map_err(b_err)?;
                        if align > 1 {
                            if let Some(iv) = loaded.as_instruction_value() {
                                let _ = iv.set_alignment(align as u32);
                            }
                        }
                        loaded
                    } else {
                        param_val
                    };
                    let st = self.builder.build_store(ptr, init_val).map_err(b_err)?;
                    if align > 1 {
                        let _ = st.set_alignment(align as u32);
                    }
                    self.locals.push(ptr);
                }
                if local.needs_drop && conv == ParamConv::Sink {
                    let flag = self
                        .builder
                        .build_alloca(self.ctx.bool_type(), &format!("{}.live", local.name))
                        .map_err(b_err)?;
                    self.builder
                        .build_store(flag, self.ctx.bool_type().const_int(1, false))
                        .map_err(b_err)?;
                    self.drop_flags.push(Some(flag));
                    root_cleanups.push(CleanupItem::DropLocal(local_id));
                } else {
                    self.drop_flags.push(None);
                }
            } else if local.is_param_ptr {
                self.borrow_ptr_locals.push(true);
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let ptr = self.builder.build_alloca(ptr_t, &local.name).map_err(b_err)?;
                self.locals.push(ptr);
                self.drop_flags.push(None);
            } else {
                self.borrow_ptr_locals.push(false);
                let ty = self.lower_ty(&local.ty);
                let ptr = self.builder.build_alloca(ty, &local.name).map_err(b_err)?;
                let align = self.ty_align(&local.ty);
                if align > 1 {
                    if let Some(iv) = ptr.as_instruction() {
                        let _ = iv.set_alignment(align as u32);
                    }
                }
                self.locals.push(ptr);
                if local.needs_drop {
                    let flag = self
                        .builder
                        .build_alloca(self.ctx.bool_type(), &format!("{}.live", local.name))
                        .map_err(b_err)?;
                    self.builder
                        .build_store(flag, self.ctx.bool_type().const_zero())
                        .map_err(b_err)?;
                    self.drop_flags.push(Some(flag));
                } else {
                    self.drop_flags.push(None);
                }
            }
        }

        if let Some(ref mut dbg) = self.debug {
            for (i, p) in f.params.iter().enumerate() {
                dbg.declare_param(
                    self.ctx,
                    self.hir,
                    fn_val,
                    &p.name,
                    (i + 1) as u32,
                    &p.ty,
                    f.span,
                    self.locals[p.local_id],
                    entry,
                );
            }
        }

        self.scope_stack.push(ScopeFrame {
            is_loop_body: false,
            cleanups: root_cleanups,
        });
        let val = self.lower_block_inner(&f.body, false, true)?;
        if !self.current_block_terminated() {
            let err_cond = self.result_err_cond(val)?;
            self.emit_cleanups_from(0, err_cond, &f.body.partial_drops)?;
        }
        self.scope_stack.pop();
        if !self.current_block_terminated() {
            if let Some(sp) = self.cur_sret_ptr {
                if let Some(v) = val {
                    if self.cur_ret_bb.is_some() {
                        self.store_scalarized(v, sp)?;
                    } else {
                        self.builder.build_store(sp, v).map_err(b_err)?;
                    }
                }
                if let Some(ret_bb) = self.cur_ret_bb {
                    self.builder
                        .build_unconditional_branch(ret_bb)
                        .map_err(b_err)?;
                } else {
                    self.builder.build_return(None).map_err(b_err)?;
                }
            } else if f.ret_ty == Ty::Unit {
                self.builder.build_return(None).map_err(b_err)?;
            } else if let Some(v) = val {
                self.builder.build_return(Some(&v)).map_err(b_err)?;
            }
        }
        if let Some(ret_bb) = self.cur_ret_bb {
            let ret_slot = self.cur_sret_ptr.unwrap();
            self.builder.position_at_end(ret_bb);
            let rv = self.load_scalarized(self.lower_ty(&f.ret_ty), ret_slot)?;
            self.builder.build_return(Some(&rv)).map_err(b_err)?;
        }
        if let Some(ref mut dbg) = self.debug {
            self.builder.unset_current_debug_location();
            dbg.end_function();
        }
        Ok(())
    }

    pub(super) fn lower_block(
        &mut self,
        block: &'a HirBlock,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        self.lower_block_inner(block, false, false)
    }

    pub(super) fn lower_loop_block(
        &mut self,
        block: &'a HirBlock,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        self.lower_block_inner(block, true, false)
    }

    fn lower_block_inner(
        &mut self,
        block: &'a HirBlock,
        is_loop_body: bool,
        is_fn_body: bool,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let depth = self.scope_stack.len();
        self.scope_stack.push(ScopeFrame {
            is_loop_body,
            cleanups: Vec::new(),
        });
        for stmt in &block.stmts {
            if self.current_block_terminated() {
                break;
            }
            self.lower_stmt(stmt)?;
        }
        let val = if self.current_block_terminated() {
            None
        } else if let Some(tail) = &block.tail {
            if is_fn_body
                && let Some(sp) = self.cur_sret_ptr
            {
                self.lower_expr_into(tail, sp)?;
                None
            } else {
                self.lower_expr(tail)?
            }
        } else {
            None
        };
        if !self.current_block_terminated() {
            let err_cond = if is_fn_body {
                if let Some(sp) = self.cur_sret_ptr {
                    if self.cur_ret_is_result {
                        let tag_p = self
                            .builder
                            .build_struct_gep(
                                self.lower_ty(&self.cur_ret_ty).into_struct_type(),
                                sp,
                                0,
                                "tail.tagp",
                            )
                            .map_err(b_err)?;
                        let tag = self
                            .builder
                            .build_load(self.ctx.i32_type(), tag_p, "tail.tag")
                            .map_err(b_err)?
                            .into_int_value();
                        Some(
                            self.builder
                                .build_int_compare(
                                    IntPredicate::EQ,
                                    tag,
                                    self.ctx.i32_type().const_int(1, false),
                                    "tail.is_err",
                                )
                                .map_err(b_err)?,
                        )
                    } else {
                        None
                    }
                } else {
                    self.result_err_cond(val)?
                }
            } else {
                None
            };
            self.emit_cleanups_from(depth, err_cond, &block.partial_drops)?;
        }
        self.scope_stack.pop();
        Ok(val)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum AliasRoot {
    Param(usize),
    ParamField(usize, usize),
    ParamSoaField(usize, usize),
}

fn place_to_alias_root(place: &ks_sema::HirPlace) -> Option<AliasRoot> {
    match &place.kind {
        ks_sema::HirPlaceKind::Local(id) => Some(AliasRoot::Param(*id)),
        ks_sema::HirPlaceKind::Field { base, field_idx } => {
            if let ks_sema::HirPlaceKind::Local(id) = base.kind {
                Some(AliasRoot::ParamField(id, *field_idx))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn collect_reassigned_roots(
    block: &ks_sema::HirBlock,
    out: &mut std::collections::HashSet<AliasRoot>,
) {
    for stmt in &block.stmts {
        match stmt {
            ks_sema::HirStmt::Assign { target, value, .. } => {
                if let Some(r) = place_to_alias_root(target) {
                    out.insert(r);
                }
                collect_reassigned_in_expr(value, out);
            }
            ks_sema::HirStmt::Let { value, .. } | ks_sema::HirStmt::Expr(value) => {
                collect_reassigned_in_expr(value, out);
            }
            ks_sema::HirStmt::BindBorrow { .. } => {}
            ks_sema::HirStmt::For {
                start, end, body, ..
            } => {
                collect_reassigned_in_expr(start, out);
                collect_reassigned_in_expr(end, out);
                collect_reassigned_roots(body, out);
            }
            ks_sema::HirStmt::While { cond, body } => {
                collect_reassigned_in_expr(cond, out);
                collect_reassigned_roots(body, out);
            }
            ks_sema::HirStmt::Loop { body }
            | ks_sema::HirStmt::Defer(body)
            | ks_sema::HirStmt::ErrDefer(body) => collect_reassigned_roots(body, out),
        }
    }
    if let Some(tail) = &block.tail {
        collect_reassigned_in_expr(tail, out);
    }
}

fn collect_reassigned_in_expr(
    expr: &ks_sema::HirExpr,
    out: &mut std::collections::HashSet<AliasRoot>,
) {
    match &expr.kind {
        ks_sema::HirExprKind::VectorFor {
            start, end, body, ..
        } => {
            collect_reassigned_in_expr(start, out);
            collect_reassigned_in_expr(end, out);
            collect_reassigned_roots(body, out);
        }
        ks_sema::HirExprKind::Block(b) | ks_sema::HirExprKind::Relaxed(b) => {
            collect_reassigned_roots(b, out);
        }
        ks_sema::HirExprKind::Return { value: Some(inner), .. } => {
            collect_reassigned_in_expr(inner, out)
        }
        ks_sema::HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            collect_reassigned_in_expr(cond, out);
            collect_reassigned_roots(then_block, out);
            if let Some(eb) = else_branch {
                collect_reassigned_in_expr(eb, out);
            }
        }
        ks_sema::HirExprKind::Match { scrutinee, arms } => {
            collect_reassigned_in_expr(scrutinee, out);
            for arm in arms {
                collect_reassigned_in_expr(&arm.body, out);
            }
        }
        ks_sema::HirExprKind::Call { args, .. } => {
            // Conservatively mark `inout` roots passed alongside other `inout` args (could swap buffers).
            let mut inout_roots = Vec::new();
            for a in args {
                match a {
                    ks_sema::HirArg::Inout(p) => {
                        if let Some(r) = place_to_alias_root(p) {
                            inout_roots.push(r);
                        }
                    }
                    ks_sema::HirArg::Value(e) => collect_reassigned_in_expr(e, out),
                }
            }
            if inout_roots.len() >= 2 {
                for r in inout_roots {
                    out.insert(r);
                }
            }
        }
        ks_sema::HirExprKind::Binary { lhs, rhs, .. } => {
            collect_reassigned_in_expr(lhs, out);
            collect_reassigned_in_expr(rhs, out);
        }
        ks_sema::HirExprKind::Unary { expr: inner, .. }
        | ks_sema::HirExprKind::Cast { expr: inner, .. }
        | ks_sema::HirExprKind::Try { expr: inner, .. } => collect_reassigned_in_expr(inner, out),
        _ => {}
    }
}

/// Returns `Some(AliasRoot)` if `place` accesses an element inside a `List[T]` parameter
/// (`list[i]`, `list[i].f`), an `@soa` field array (`ps[i].f`), or a `List[T]` field of a struct parameter.
fn list_index_alias_root(place: &ks_sema::HirPlace, hir: &HirModule) -> Option<AliasRoot> {
    match &place.kind {
        ks_sema::HirPlaceKind::Field { base, field_idx } => {
            if let ks_sema::HirPlaceKind::Index {
                base: list_base, ..
            } = &base.kind
                && let Ty::Struct(list_sid) = &list_base.ty
                && hir.structs[*list_sid].soa_elem.is_some()
                && let ks_sema::HirPlaceKind::Local(id) = list_base.kind
            {
                return Some(AliasRoot::ParamSoaField(id, *field_idx));
            }
            list_index_alias_root(base, hir)
        }
        ks_sema::HirPlaceKind::Index { base, .. } => {
            if let Ty::Struct(sid) = &base.ty
                && hir.structs[*sid].name.starts_with("List__")
                && hir.structs[*sid].soa_elem.is_none()
                && let Some(r) = place_to_alias_root(base)
            {
                return Some(r);
            }
            list_index_alias_root(base, hir)
        }
        ks_sema::HirPlaceKind::TupleIndex { base, .. } => list_index_alias_root(base, hir),
        _ => None,
    }
}
