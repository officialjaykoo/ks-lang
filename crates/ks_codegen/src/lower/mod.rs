mod debug;
mod drop;
mod harness;
mod mir;
pub(crate) mod reference;
mod runtime;
mod simd;
mod types;

use std::cell::Cell;
use std::collections::HashMap;

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum, StructType};
use inkwell::values::{BasicValue, BasicValueEnum, FunctionValue, GlobalValue, IntValue, PointerValue};
use inkwell::AddressSpace;

use ks_mir::vector_body::{HirPlace, HirPlaceKind};
use ks_mir::{ListPart, ListRoot, MirFn, MirModule, Ty};
use ks_syntax::ParamConv;

use crate::CodegenError;

use self::runtime::{AllocFns, PoolFns, SyncFns};

pub(super) fn b_err(e: impl std::fmt::Display) -> CodegenError {
    CodegenError(format!("LLVM IR builder error: {e}"))
}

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
    let alloc_fns = runtime::emit_allocator_fns(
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
        runtime::emit_sync_fns(ctx, &module, &builder, malloc, free, flush_before_trap, llvm_trap)?;
    let pool_fns = runtime::declare_pool_fns(ctx, &module);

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
    let llvm_types = types::build_llvm_types(ctx, mir);

    // Declare all functions
    let nounwind_id = Attribute::get_named_enum_kind_id("nounwind");
    let cold_id = Attribute::get_named_enum_kind_id("cold");
    let noinline_id = Attribute::get_named_enum_kind_id("noinline");
    let mut fn_values: Vec<FunctionValue<'ctx>> = Vec::with_capacity(mir.functions.len());
    let mut main_fn_val: Option<FunctionValue<'ctx>> = None;

    for f in &mir.functions {
        let has_sret = types::fn_uses_sret(f, mir);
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
                    types::lower_basic_ty(ctx, &p.ty, mir, &llvm_types.structs, &llvm_types.enums)
                        .into(),
                );
            }
        }

        let fn_type = if has_sret || f.ret_ty == Ty::Unit {
            ctx.void_type().fn_type(&param_tys, false)
        } else {
            types::lower_basic_ty(ctx, &f.ret_ty, mir, &llvm_types.structs, &llvm_types.enums)
                .fn_type(&param_tys, false)
        };

        let renamed;
        let (llvm_name, linkage) = if let Some(ref exp) = f.export_name {
            (exp.as_str(), Linkage::External)
        } else if f.name == "main" {
            ("__ks_main", Linkage::Private)
        } else if mir.extern_fns.iter().any(|e| e.name == f.name) {
            // Calls of the C function must not end up here.
            renamed = format!("{}.ks", f.name);
            (renamed.as_str(), Linkage::Private)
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
        } else if f.noinline {
            fn_val.add_attribute(
                AttributeLoc::Function,
                ctx.create_enum_attribute(noinline_id, 0),
            );
        }

        add_param_attrs(ctx, f, fn_val, has_sret);

        if f.name == "main" {
            main_fn_val = Some(fn_val);
        }
        fn_values.push(fn_val);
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
            module.add_function(&ef.name, fn_type, None)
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
        in_relaxed: false,
        list_param_alias_md: HashMap::new(),
        all_list_elem_scopes_md: None,
        list_scopes: Vec::new(),
        vector_locals: &[],
        alias_scope_md_kind: ctx.get_kind_id("alias.scope"),
        noalias_md_kind: ctx.get_kind_id("noalias"),
        prof_md_kind: ctx.get_kind_id("prof"),
        has_avx2,
        sort_dispatch,
        cur_mv_clone: None,
        mv_helper_clones: HashMap::new(),
        pending_mv_helpers: Vec::new(),
        debug: (debug_level != crate::DebugInfoLevel::None)
            .then(|| debug::DebugContext::new(ctx, &module, printf, debug_level, source_files)),
        test_failure: if test_mode {
            Some(harness::TestFailure::new(ctx, &module, &builder, printf, source_files)?)
        } else {
            None
        },
        code_fn: None,
        code_at: Cell::new(ks_syntax::Span::new(0, 0)),
    };

    let is_x86_64 = cfg!(target_arch = "x86_64");
    let mv_map: HashMap<usize, &[ks_mir::MvTarget]> = mir
        .multiversion_fns
        .iter()
        .map(|m| (m.fn_id, m.targets.as_slice()))
        .collect();
    let mut cpu_level_fn: Option<FunctionValue<'ctx>> = None;

    for (idx, f) in mir.functions.iter().enumerate() {
        if let Some(req) = mv_map.get(&idx) {
            let active = simd::active_mv_targets(req, target_cpu, is_x86_64);
            if !active.is_empty() {
                let lvl_fn = match cpu_level_fn {
                    Some(existing) => existing,
                    None => {
                        let f_lvl = simd::emit_x86_cpu_level_fn(&lowerer)?;
                        cpu_level_fn = Some(f_lvl);
                        f_lvl
                    }
                };
                simd::lower_multiversion_fn(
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
        match &mir.functions[idx].body {
            ks_mir::MirFnBody::Mir(mir_body) => {
                lowerer.lower_mir_fn(f, mir_body, fn_values[idx])?;
            }
            ks_mir::MirFnBody::Unlowered { reason } => {
                return Err(CodegenError(format!(
                    "MIR lowering unsupported for `{}`: {reason}",
                    f.name
                )));
            }
        }
    }

    if let Some(ref dbg) = lowerer.debug {
        dbg.finalize();
    }

    let ref_runners = if test_mode && !mir.reference_checks.is_empty() {
        reference::emit_reference_runners(&mut lowerer)?
    } else {
        Vec::new()
    };

    harness::emit_entry_point(
        ctx,
        &module,
        &builder,
        mir,
        &fn_values,
        main_fn_val,
        printf,
        g_argc,
        g_argv,
        g_hash_seed,
        lowerer.test_failure.as_ref(),
        &ref_runners,
    )?;

    Ok(module)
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
    /// The MIR local of each local in the `vector for` body that code is made for.
    pub(super) vector_locals: &'a [(ks_mir::LocalId, Ty)],
    pub(super) alias_scope_md_kind: u32,
    pub(super) noalias_md_kind: u32,
    pub(super) prof_md_kind: u32,
    pub(super) has_avx2: bool,
    pub(super) sort_dispatch: bool,
    pub(super) cur_mv_clone: Option<simd::MvCloneCtx>,
    pub(super) mv_helper_clones: HashMap<(usize, String), FunctionValue<'ctx>>,
    pub(super) pending_mv_helpers: Vec<(usize, FunctionValue<'ctx>, simd::MvCloneCtx)>,
    pub(super) debug: Option<debug::DebugContext<'ctx>>,
    pub(super) test_failure: Option<harness::TestFailure<'ctx>>,
    /// The function and the statement that code is made for.
    pub(super) code_fn: Option<&'a MirFn>,
    pub(super) code_at: Cell<ks_syntax::Span>,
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


/// `noalias` and `readonly` as MIR says, and `noalias` on the hidden result pointer.
pub(super) fn add_param_attrs<'ctx>(
    ctx: &'ctx Context,
    f: &MirFn,
    fn_val: FunctionValue<'ctx>,
    has_sret: bool,
) {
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
    /// Flushes all open C stdio streams via `@__ks_flush_before_trap()` before `llvm.trap`
    /// + `unreachable` in cold failure blocks (bounds checks, asserts, OOM, aborts).
    pub(super) fn emit_flush_and_trap(&self) -> Result<(), CodegenError> {
        self.report_test_failure()?;
        emit_flush_and_trap_with(self.builder, self.flush_before_trap, self.llvm_trap)
    }

    /// Flushes all open C stdio streams via `@__ks_flush_before_trap()` before `llvm.trap`
    /// without terminating the current block (for inline trap sites that return a dummy value).
    pub(super) fn emit_flush_and_trap_no_unreachable(&self) -> Result<(), CodegenError> {
        self.report_test_failure()?;
        self.builder
            .build_call(self.flush_before_trap, &[], "")
            .map_err(b_err)?;
        self.builder
            .build_call(self.llvm_trap, &[], "")
            .map_err(b_err)?;
        Ok(())
    }

    /// Under `ksc test`, prints which test fails and where, before a trap.
    fn report_test_failure(&self) -> Result<(), CodegenError> {
        match (&self.test_failure, self.code_fn) {
            (Some(t), Some(f)) => t.report(self.builder, f, self.code_at.get()),
            _ => Ok(()),
        }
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
        if lists.is_empty() {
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

    pub(super) fn attach_place_alias_md(
        &self,
        inst: inkwell::values::InstructionValue<'ctx>,
        place: &HirPlace,
    ) {
        if self.list_param_alias_md.is_empty() {
            return;
        }
        if let Some(root) = self.vector_place_list(place) {
            self.attach_list_elem_md(inst, root);
        }
    }

    /// The parameter list whose own buffer `place` lies in.
    fn vector_place_list(&self, place: &HirPlace) -> Option<ListRoot> {
        let root = |id: usize, part| ListRoot { local: self.vector_locals[id].0, part };
        match &place.kind {
            HirPlaceKind::Field { base, field_idx } => {
                if let HirPlaceKind::Index { base: list, .. } = &base.kind
                    && let Ty::Struct(sid) = &list.ty
                    && self.mir.structs[*sid].soa_elem.is_some()
                {
                    return match list.kind {
                        HirPlaceKind::Local(id) => Some(root(id, ListPart::SoaField(*field_idx))),
                        _ => None,
                    };
                }
                self.vector_place_list(base)
            }
            HirPlaceKind::TupleIndex { base, .. } => self.vector_place_list(base),
            HirPlaceKind::Index { base, .. } => match &base.ty {
                Ty::Array { .. } => self.vector_place_list(base),
                Ty::Struct(sid) if self.mir.is_list(*sid) => match &base.kind {
                    HirPlaceKind::Local(id) => Some(root(*id, ListPart::Whole)),
                    HirPlaceKind::Field { base, field_idx } => match base.kind {
                        HirPlaceKind::Local(id) => Some(root(id, ListPart::Field(*field_idx))),
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            },
            _ => None,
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
