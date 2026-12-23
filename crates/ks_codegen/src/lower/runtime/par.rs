use inkwell::module::Linkage;
use inkwell::types::BasicType;
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, FunctionValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::{Builtin, ParReduce};
use ks_syntax::ParamConv;

use super::{b_err, Lowerer};
use crate::CodegenError;

#[derive(Clone, Copy)]
pub(in crate::lower) struct PoolFns<'ctx> {
    pub(in crate::lower) set_threads: FunctionValue<'ctx>,
    pub(in crate::lower) num_threads: FunctionValue<'ctx>,
    pub(in crate::lower) par_for: FunctionValue<'ctx>,
    pub(in crate::lower) par_reduce: FunctionValue<'ctx>,
    pub(in crate::lower) tg_create: FunctionValue<'ctx>,
    pub(in crate::lower) tg_spawn: FunctionValue<'ctx>,
    pub(in crate::lower) tg_wait: FunctionValue<'ctx>,
}

pub(in crate::lower) fn declare_pool_fns<'ctx>(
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
    pub(in crate::lower) fn lower_pool_builtin(
        &mut self,
        builtin: &Builtin,
        args: super::BuiltinArgs<'_, 'ctx>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        match builtin {
            Builtin::ParSetThreads => {
                let n = self.eval_builtin_val(args, 0)?;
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
                let v = self.eval_builtin_val(args, 0)?;
                self.builder
                    .build_call(self.pool_fns.tg_wait, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            _ => unreachable!("unexpected builtin in lower_pool_builtin"),
        }
    }

    pub(in crate::lower) fn emit_par_for_values(
        &mut self,
        [lo_val, hi_val, grain_val]: [BasicValueEnum<'ctx>; 3],
        env_struct_id: usize,
        env_alloca: inkwell::values::PointerValue<'ctx>,
        num_caps: usize,
        kernel_fn_id: usize,
        reduce: Option<(inkwell::values::PointerValue<'ctx>, &ParReduce)>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let void_t = self.ctx.void_type();
        let env_st = self.struct_types[env_struct_id];

        let kernel_fn = self.resolve_mv_helper(kernel_fn_id);
        let kernel_hir = &self.mir.functions[kernel_fn_id];
        let env_hir_fields = &self.mir.structs[env_struct_id].fields;

        if let Some((out_acc, ParReduce { combine_fn_id: comb_fid, ty: aty, .. })) = reduce {
            let comb_fn = self.resolve_mv_helper(*comb_fid);
            let acc_llvm_ty = self.lower_ty(aty);

            // Pack `{ env_ptr: ptr, init_ptr: ptr }` on the stack for the chunk trampoline.
            let init_slot = self.build_entry_alloca_for_ty(aty, "par.init")?;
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
                        i64_t.const_int(self.ty_align(aty) as u64, false).into(),
                    ],
                    "",
                )
                .map_err(b_err)?;
            // `init` counts once, whatever parts the pool made.
            let (lo, hi) = (lo_val.into_int_value(), hi_val.into_int_value());
            let runs = self.builder.build_int_compare(IntPredicate::NE, lo, hi, "par.ran").map_err(b_err)?;
            let fn_val = self.builder.get_insert_block().and_then(|b| b.get_parent()).expect("in a function");
            let join = self.ctx.append_basic_block(fn_val, "par.join");
            let done = self.ctx.append_basic_block(fn_val, "par.done");
            self.builder.build_conditional_branch(runs, join, done).map_err(b_err)?;
            self.builder.position_at_end(join);
            self.builder.build_call(comb_wrap, &[init_slot.into(), out_acc.into()], "").map_err(b_err)?;
            self.builder.build_unconditional_branch(done).map_err(b_err)?;
            self.builder.position_at_end(done);
            let res = self
                .builder
                .build_load(acc_llvm_ty, init_slot, "par.res")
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
