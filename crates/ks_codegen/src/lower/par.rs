use inkwell::module::Linkage;
use inkwell::types::BasicType;
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, FunctionValue};
use inkwell::AddressSpace;

use ks_sema::{Builtin, HirArg, HirExpr, Ty};
use ks_syntax::ParamConv;

use super::{b_err, Lowerer};
use crate::CodegenError;

#[derive(Clone, Copy)]
pub(super) struct PoolFns<'ctx> {
    pub(super) set_threads: FunctionValue<'ctx>,
    pub(super) num_threads: FunctionValue<'ctx>,
    pub(super) par_for: FunctionValue<'ctx>,
    pub(super) par_reduce: FunctionValue<'ctx>,
    pub(super) tg_create: FunctionValue<'ctx>,
    pub(super) tg_spawn: FunctionValue<'ctx>,
    pub(super) tg_wait: FunctionValue<'ctx>,
}

pub(super) fn declare_pool_fns<'ctx>(
    ctx: &'ctx inkwell::context::Context,
    module: &inkwell::module::Module<'ctx>,
) -> PoolFns<'ctx> {
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    let i64_t = ctx.i64_type();
    let void_t = ctx.void_type();

    let set_threads = module.add_function(
        "__ks_pool_set_threads",
        void_t.fn_type(&[i64_t.into()], false),
        None,
    );
    let num_threads =
        module.add_function("__ks_pool_num_threads", i64_t.fn_type(&[], false), None);
    let par_for = module.add_function(
        "__ks_par_for",
        void_t.fn_type(
            &[
                i64_t.into(),
                i64_t.into(),
                i64_t.into(),
                ptr_t.into(),
                ptr_t.into(),
            ],
            false,
        ),
        None,
    );
    let par_reduce = module.add_function(
        "__ks_par_reduce",
        void_t.fn_type(
            &[
                i64_t.into(),
                i64_t.into(),
                i64_t.into(),
                ptr_t.into(),
                ptr_t.into(),
                ptr_t.into(),
                ptr_t.into(),
                i64_t.into(),
            ],
            false,
        ),
        None,
    );
    let tg_create = module.add_function("__ks_tg_create", i64_t.fn_type(&[], false), None);
    let tg_spawn = module.add_function(
        "__ks_tg_spawn",
        void_t.fn_type(&[i64_t.into(), ptr_t.into(), ptr_t.into()], false),
        None,
    );
    let tg_wait =
        module.add_function("__ks_tg_wait", void_t.fn_type(&[i64_t.into()], false), None);

    PoolFns {
        set_threads,
        num_threads,
        par_for,
        par_reduce,
        tg_create,
        tg_spawn,
        tg_wait,
    }
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn lower_pool_builtin(
        &mut self,
        builtin: &Builtin,
        args: &'a [HirArg],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        match builtin {
            Builtin::ParSetThreads => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let n = self.lower_expr(e)?.unwrap();
                self.builder
                    .build_call(self.pool_fns.set_threads, &[n.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::ParNumThreads => {
                let c = self
                    .builder
                    .build_call(self.pool_fns.num_threads, &[], "nt")
                    .map_err(b_err)?;
                Ok(c.try_as_basic_value().basic())
            }
            Builtin::TaskGroupNew => {
                let c = self
                    .builder
                    .build_call(self.pool_fns.tg_create, &[], "tg")
                    .map_err(b_err)?;
                Ok(c.try_as_basic_value().basic())
            }
            Builtin::TaskGroupWait => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let v = self.lower_expr(e)?.unwrap();
                self.builder
                    .build_call(self.pool_fns.tg_wait, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            _ => unreachable!("unexpected builtin in lower_pool_builtin"),
        }
    }

    pub(super) fn lower_task_group_spawn(
        &mut self,
        group_expr: &'a HirExpr,
        closure_id: usize,
        closure_expr: &'a HirExpr,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let void_t = self.ctx.void_type();

        let cls = &self.hir.closures[closure_id];
        let env_ty = Ty::Struct(cls.env_struct_id);
        let env_size = self.ty_size_i64(&env_ty);
        let env_align = i64_t.const_int(self.ty_align(&env_ty).max(16), false);
        let env_ptr = self
            .builder
            .build_call(
                self.alloc_fns.alloc,
                &[env_size.into(), env_align.into()],
                "tgenv.p",
            )
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        self.lower_expr_into(closure_expr, env_ptr)?;

        let tramp_name = self.mv_trampoline_name(format!("__ks_tg_tramp_{closure_id}"));
        let tramp = if let Some(existing) = self.module.get_function(&tramp_name) {
            existing
        } else {
            let f = self.module.add_function(
                &tramp_name,
                void_t.fn_type(&[ptr_t.into()], false),
                Some(Linkage::Private),
            );
            self.stamp_mv_attrs_if_active(f);
            let saved_bb = self.builder.get_insert_block();
            let saved_dbg = self.builder.get_current_debug_location();
            self.builder.unset_current_debug_location();
            let entry = self.ctx.append_basic_block(f, "entry");
            self.builder.position_at_end(entry);
            let arg = f.get_nth_param(0).unwrap().into_pointer_value();
            let call_fn = self.resolve_mv_helper(cls.call_fn_id);
            self.builder
                .build_call(call_fn, &[arg.into()], "")
                .map_err(b_err)?;
            if self.hir.ty_needs_drop(&env_ty) {
                self.emit_drop_in_place(arg, &env_ty)?;
            }
            self.builder
                .build_call(
                    self.alloc_fns.dealloc,
                    &[arg.into(), env_size.into(), env_align.into()],
                    "",
                )
                .map_err(b_err)?;
            self.builder.build_return(None).map_err(b_err)?;
            if let Some(bb) = saved_bb {
                self.builder.position_at_end(bb);
            }
            if let Some(loc) = saved_dbg {
                self.builder.set_current_debug_location(loc);
            }
            f
        };

        // Extract `TaskGroup.ptr` (field 0)
        let tg_val = self.lower_expr(group_expr)?.unwrap().into_struct_value();
        let tg_addr = self
            .builder
            .build_extract_value(tg_val, 0, "tg.a")
            .map_err(b_err)?;

        let tramp_ptr = tramp.as_global_value().as_pointer_value();
        self.builder
            .build_call(
                self.pool_fns.tg_spawn,
                &[tg_addr.into(), tramp_ptr.into(), env_ptr.into()],
                "",
            )
            .map_err(b_err)?;
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_par_for(
        &mut self,
        start: &'a HirExpr,
        end: &'a HirExpr,
        grain: Option<&'a HirExpr>,
        env_struct_id: usize,
        env_fields: &'a [HirExpr],
        kernel_fn_id: usize,
        reduce_init: Option<&'a HirExpr>,
        combine_fn_id: Option<usize>,
        acc_ty: Option<&Ty>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let lo_val = self.lower_expr(start)?.unwrap();
        let hi_val = self.lower_expr(end)?.unwrap();
        let grain_val = match grain {
            Some(g) => self.lower_expr(g)?.unwrap().into_int_value(),
            None => i64_t.const_zero(),
        };

        // Build stack-allocated env struct holding captured pointers/values (plus optional init).
        let env_st = self.struct_types[env_struct_id];
        let env_alloca = self.build_entry_alloca_for_ty(&Ty::Struct(env_struct_id), "par.env")?;
        for (i, fexpr) in env_fields.iter().enumerate() {
            let llvm_fi = self.struct_field_indices[env_struct_id][i];
            let fptr = self
                .builder
                .build_struct_gep(env_st, env_alloca, llvm_fi, "pe.f")
                .map_err(b_err)?;
            self.lower_expr_into(fexpr, fptr)?;
        }

        let out_acc = if let (Some(init_e), Some(_), Some(aty)) = (reduce_init, combine_fn_id, acc_ty) {
            let acc_llvm_ty = self.lower_ty(aty);
            let slot = self.build_entry_alloca(acc_llvm_ty, "par.acc")?;
            self.lower_expr_into(init_e, slot)?;
            Some(slot)
        } else {
            None
        };

        self.emit_par_for_values(
            lo_val,
            hi_val,
            grain_val,
            env_struct_id,
            env_alloca,
            kernel_fn_id,
            out_acc,
            combine_fn_id,
            acc_ty,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_par_for_values(
        &mut self,
        lo_val: BasicValueEnum<'ctx>,
        hi_val: BasicValueEnum<'ctx>,
        grain_val: inkwell::values::IntValue<'ctx>,
        env_struct_id: usize,
        env_alloca: inkwell::values::PointerValue<'ctx>,
        kernel_fn_id: usize,
        out_acc: Option<inkwell::values::PointerValue<'ctx>>,
        combine_fn_id: Option<usize>,
        acc_ty: Option<&Ty>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let void_t = self.ctx.void_type();
        let env_st = self.struct_types[env_struct_id];

        let kernel_fn = self.resolve_mv_helper(kernel_fn_id);
        let comb_fn_opt = combine_fn_id.map(|cid| self.resolve_mv_helper(cid));
        let kernel_hir = &self.hir.functions[kernel_fn_id];
        let env_hir_fields = &self.hir.structs[env_struct_id].fields;
        let has_dummy = env_hir_fields.len() == 1 && env_hir_fields[0].0 == "_dummy";
        let num_caps = if has_dummy { 0 } else { env_hir_fields.len() };

        if let (Some(out_acc), Some(comb_fid), Some(aty)) = (out_acc, combine_fn_id, acc_ty) {
            let acc_llvm_ty = self.lower_ty(aty);

            // Pack `{ env_ptr: ptr, init_ptr: ptr }` on the stack for the chunk trampoline.
            let init_slot = self.build_entry_alloca(acc_llvm_ty, "par.init")?;
            let init_v = self.builder.build_load(acc_llvm_ty, out_acc, "init.v").map_err(b_err)?;
            self.builder.build_store(init_slot, init_v).map_err(b_err)?;
            let rctx_ty = self.ctx.struct_type(&[ptr_t.into(), ptr_t.into()], false);
            let rctx = self.build_entry_alloca(rctx_ty.into(), "par.rctx")?;
            let r0 = self.builder.build_struct_gep(rctx_ty, rctx, 0, "rc.0").map_err(b_err)?;
            let r1 = self.builder.build_struct_gep(rctx_ty, rctx, 1, "rc.1").map_err(b_err)?;
            self.builder.build_store(r0, env_alloca).map_err(b_err)?;
            self.builder.build_store(r1, init_slot).map_err(b_err)?;

            // Emit chunk trampoline: void(lo: i64, hi: i64, rctx: ptr, out_slot: ptr)
            let chunk_name = self.mv_trampoline_name(format!("__ks_par_rchunk_{kernel_fn_id}"));
            let chunk_fn = if let Some(ex) = self.module.get_function(&chunk_name) {
                ex
            } else {
                let f = self.module.add_function(
                    &chunk_name,
                    void_t.fn_type(
                        &[i64_t.into(), i64_t.into(), ptr_t.into(), ptr_t.into()],
                        false,
                    ),
                    Some(Linkage::Private),
                );
                self.stamp_mv_attrs_if_active(f);
                let saved_bb = self.builder.get_insert_block();
            let saved_dbg = self.builder.get_current_debug_location();
            self.builder.unset_current_debug_location();
                let entry = self.ctx.append_basic_block(f, "entry");
                self.builder.position_at_end(entry);
                let p_lo = f.get_nth_param(0).unwrap();
                let p_hi = f.get_nth_param(1).unwrap();
                let p_rctx = f.get_nth_param(2).unwrap().into_pointer_value();
                let p_out = f.get_nth_param(3).unwrap().into_pointer_value();

                let ep_gep = self.builder.build_struct_gep(rctx_ty, p_rctx, 0, "ep").map_err(b_err)?;
                let ip_gep = self.builder.build_struct_gep(rctx_ty, p_rctx, 1, "ip").map_err(b_err)?;
                let p_env = self.builder.build_load(ptr_t, ep_gep, "env").map_err(b_err)?.into_pointer_value();
                let p_init = self.builder.build_load(ptr_t, ip_gep, "initp").map_err(b_err)?.into_pointer_value();

                let mut kargs: Vec<BasicMetadataValueEnum<'ctx>> = Vec::with_capacity(num_caps + 4);
                kargs.push(p_lo.into());
                kargs.push(p_hi.into());
                for ci in 0..num_caps {
                    let llvm_fi = self.struct_field_indices[env_struct_id][ci];
                    let fptr = self
                        .builder
                        .build_struct_gep(env_st, p_env, llvm_fi, "cf")
                        .map_err(b_err)?;
                    let fty = &env_hir_fields[ci].1;
                    let param = &kernel_hir.params[ci + 2];
                    let val = if matches!(param.conv, ParamConv::Inout) || param.ty.is_aggregate() {
                        self.builder.build_load(ptr_t, fptr, "cp").map_err(b_err)?
                    } else {
                        self.builder.build_load(self.lower_ty(fty), fptr, "cv").map_err(b_err)?
                    };
                    kargs.push(val.into());
                }
                if aty.is_aggregate() {
                    kargs.push(p_init.into());
                } else {
                    let iv = self.builder.build_load(acc_llvm_ty, p_init, "iv").map_err(b_err)?;
                    kargs.push(iv.into());
                }
                kargs.push(p_out.into());
                self.builder.build_call(kernel_fn, &kargs, "").map_err(b_err)?;
                self.builder.build_return(None).map_err(b_err)?;
                if let Some(bb) = saved_bb {
                    self.builder.position_at_end(bb);
                }
                if let Some(loc) = saved_dbg {
                    self.builder.set_current_debug_location(loc);
                }
                f
            };

            // Emit combine wrapper: void(dst_ptr: ptr, src_ptr: ptr)
            let comb_name = self.mv_trampoline_name(format!("__ks_par_combwrap_{comb_fid}"));
            let comb_wrap = if let Some(ex) = self.module.get_function(&comb_name) {
                ex
            } else {
                let f = self.module.add_function(
                    &comb_name,
                    void_t.fn_type(&[ptr_t.into(), ptr_t.into()], false),
                    Some(Linkage::Private),
                );
                self.stamp_mv_attrs_if_active(f);
                let saved_bb = self.builder.get_insert_block();
            let saved_dbg = self.builder.get_current_debug_location();
            self.builder.unset_current_debug_location();
                let entry = self.ctx.append_basic_block(f, "entry");
                self.builder.position_at_end(entry);
                let p_dst = f.get_nth_param(0).unwrap().into_pointer_value();
                let p_src = f.get_nth_param(1).unwrap().into_pointer_value();
                let comb_fn = comb_fn_opt.unwrap();
                let src_arg: BasicMetadataValueEnum<'ctx> = if aty.is_aggregate() {
                    p_src.into()
                } else {
                    self.builder.build_load(acc_llvm_ty, p_src, "sv").map_err(b_err)?.into()
                };
                self.builder
                    .build_call(comb_fn, &[p_dst.into(), src_arg], "")
                    .map_err(b_err)?;
                self.builder.build_return(None).map_err(b_err)?;
                if let Some(bb) = saved_bb {
                    self.builder.position_at_end(bb);
                }
                if let Some(loc) = saved_dbg {
                    self.builder.set_current_debug_location(loc);
                }
                f
            };

            let acc_size = acc_llvm_ty.size_of().unwrap_or_else(|| i64_t.const_int(8, false));
            self.builder
                .build_call(
                    self.pool_fns.par_reduce,
                    &[
                        lo_val.into(),
                        hi_val.into(),
                        grain_val.into(),
                        chunk_fn.as_global_value().as_pointer_value().into(),
                        comb_wrap.as_global_value().as_pointer_value().into(),
                        rctx.into(),
                        out_acc.into(),
                        acc_size.into(),
                    ],
                    "",
                )
                .map_err(b_err)?;
            let res = self
                .builder
                .build_load(acc_llvm_ty, out_acc, "par.res")
                .map_err(b_err)?;
            Ok(Some(res))
        } else {
            // Non-reducing `par for`: void(lo: i64, hi: i64, env_ptr: ptr)
            let chunk_name = self.mv_trampoline_name(format!("__ks_par_chunk_{kernel_fn_id}"));
            let chunk_fn = if let Some(ex) = self.module.get_function(&chunk_name) {
                ex
            } else {
                let f = self.module.add_function(
                    &chunk_name,
                    void_t.fn_type(&[i64_t.into(), i64_t.into(), ptr_t.into()], false),
                    Some(Linkage::Private),
                );
                self.stamp_mv_attrs_if_active(f);
                let saved_bb = self.builder.get_insert_block();
            let saved_dbg = self.builder.get_current_debug_location();
            self.builder.unset_current_debug_location();
                let entry = self.ctx.append_basic_block(f, "entry");
                self.builder.position_at_end(entry);
                let p_lo = f.get_nth_param(0).unwrap();
                let p_hi = f.get_nth_param(1).unwrap();
                let p_env = f.get_nth_param(2).unwrap().into_pointer_value();

                let mut kargs: Vec<BasicMetadataValueEnum<'ctx>> = Vec::with_capacity(num_caps + 2);
                kargs.push(p_lo.into());
                kargs.push(p_hi.into());
                for ci in 0..num_caps {
                    let llvm_fi = self.struct_field_indices[env_struct_id][ci];
                    let fptr = self
                        .builder
                        .build_struct_gep(env_st, p_env, llvm_fi, "cf")
                        .map_err(b_err)?;
                    let fty = &env_hir_fields[ci].1;
                    let param = &kernel_hir.params[ci + 2];
                    let val = if matches!(param.conv, ParamConv::Inout) || param.ty.is_aggregate() {
                        self.builder.build_load(ptr_t, fptr, "cp").map_err(b_err)?
                    } else {
                        self.builder.build_load(self.lower_ty(fty), fptr, "cv").map_err(b_err)?
                    };
                    kargs.push(val.into());
                }
                self.builder.build_call(kernel_fn, &kargs, "").map_err(b_err)?;
                self.builder.build_return(None).map_err(b_err)?;
                if let Some(bb) = saved_bb {
                    self.builder.position_at_end(bb);
                }
                if let Some(loc) = saved_dbg {
                    self.builder.set_current_debug_location(loc);
                }
                f
            };

            self.builder
                .build_call(
                    self.pool_fns.par_for,
                    &[
                        lo_val.into(),
                        hi_val.into(),
                        grain_val.into(),
                        chunk_fn.as_global_value().as_pointer_value().into(),
                        env_alloca.into(),
                    ],
                    "",
                )
                .map_err(b_err)?;
            Ok(None)
        }
    }
}
