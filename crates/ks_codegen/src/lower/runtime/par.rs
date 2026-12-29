use inkwell::module::Linkage;
use inkwell::types::BasicType;
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::{ParReduce, Ty};
use ks_syntax::ParamConv;

use super::{b_err, Lowerer};
use crate::lower::alias_facts;
use crate::CodegenError;

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// A pointer as the number that the functions of `std/core/jobs.ks` take.
    fn word_of(&self, p: PointerValue<'ctx>) -> Result<BasicMetadataValueEnum<'ctx>, CodegenError> {
        Ok(self.builder.build_ptr_to_int(p, self.ctx.i64_type(), "word").map_err(b_err)?.into())
    }

    /// Loads the captures of a kernel from `p_env` in the entry block of its chunk function.
    ///
    /// The kernel gets a list of atomics or locks as a copy of the pointer, length and capacity on the
    /// stack of the chunk, which then stay in registers. Behind the pointer in `p_env` they would not:
    /// LLVM knows that such memory can be read only where it is read, so a load behind a bounds check
    /// stays in the loop. Nothing can change the list itself while the loop runs (`noalias` and
    /// `readonly`), and nothing that starts in a chunk outlives it: task groups and thread scopes are
    /// not `Sync`. Other lists stay where they are: with their pointers in registers, LLVM turns short
    /// sums over `a[i[k]]` into gathers, which made a sparse matrix product 1.3x slower.
    /// `copy_lists` is false if the kernel has a result that could hold more than a number.
    fn push_captures(
        &self,
        kargs: &mut Vec<BasicMetadataValueEnum<'ctx>>,
        p_env: PointerValue<'ctx>,
        env_struct_id: usize,
        kernel_fn_id: usize,
        num_caps: usize,
        copy_lists: bool,
    ) -> Result<(), CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let env_st = self.struct_types[env_struct_id];
        let params = self.mir.functions[kernel_fn_id].params[2..2 + num_caps].iter();
        for (ci, ((_, fty), param)) in self.mir.structs[env_struct_id].fields.iter().zip(params).enumerate() {
            let llvm_fi = self.struct_field_indices[env_struct_id][ci];
            let fptr = self.builder.build_struct_gep(env_st, p_env, llvm_fi, "cf").map_err(b_err)?;
            if !matches!(param.conv, ParamConv::Inout) && !param.ty.is_aggregate() {
                if super::types::goes_by_pointer(&param.ty, self.layouts) {
                    kargs.push(fptr.into());
                    continue;
                }
                kargs.push(self.builder.build_load(self.lower_ty(fty), fptr, "cv").map_err(b_err)?.into());
                continue;
            }
            let from = self.builder.build_load(ptr_t, fptr, "cp").map_err(b_err)?;
            let of_cells = matches!(&param.ty, Ty::Struct(sid) if self.mir.is_list(*sid)
                && matches!(&self.mir.structs[*sid].fields[0].1, Ty::Ptr(elem) if ks_mir::ty_has_interior_mutability(elem, self.mir.tables())));
            if !(copy_lists && of_cells && param.noalias && param.readonly && alias_facts()) {
                kargs.push(from.into());
                continue;
            }
            let copy = self.build_entry_alloca_for_ty(&param.ty, "cap.list")?;
            let list = self.builder.build_load(self.lower_ty(&param.ty), from.into_pointer_value(), "cap.v").map_err(b_err)?;
            self.builder.build_store(copy, list).map_err(b_err)?;
            kargs.push(copy.into());
        }
        Ok(())
    }

    /// Returns where the result of the reduction is.
    pub(in crate::lower) fn emit_par_for_values(
        &mut self,
        [lo_val, hi_val, grain_val]: [BasicValueEnum<'ctx>; 3],
        env_struct_id: usize,
        env_alloca: PointerValue<'ctx>,
        num_caps: usize,
        kernel_fn_id: usize,
        reduce: Option<(PointerValue<'ctx>, &ParReduce)>,
    ) -> Result<Option<PointerValue<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let void_t = self.ctx.void_type();

        let kernel_fn = self.resolve_mv_helper(kernel_fn_id);

        if let Some((out_acc, ParReduce { combine_fn_id: comb_fid, ty: aty, .. })) = reduce {
            let comb_fn = self.resolve_mv_helper(*comb_fid);
            let acc_llvm_ty = self.lower_ty(aty);

            // Pack `{ env_ptr: ptr, init_ptr: ptr }` on the stack for the chunk trampoline.
            let init_slot = self.build_entry_alloca_for_ty(aty, "par.init")?;
            self.copy_in_memory(init_slot, out_acc, aty)?;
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
                self.push_captures(&mut kargs, p_env, env_struct_id, kernel_fn_id, num_caps, !aty.is_aggregate())?;
                if super::types::goes_by_pointer(aty, self.layouts) {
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
                let src_arg: BasicMetadataValueEnum<'ctx> = if super::types::goes_by_pointer(aty, self.layouts) {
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
            let args = [
                lo_val.into(),
                hi_val.into(),
                grain_val.into(),
                self.word_of(chunk_fn.as_global_value().as_pointer_value())?,
                self.word_of(comb_wrap.as_global_value().as_pointer_value())?,
                self.word_of(rctx)?,
                self.word_of(out_acc)?,
                acc_size.into(),
                i64_t.const_int(self.ty_align(aty) as u64, false).into(),
            ];
            self.call_std_fn(self.mir.job_fns.expect("a `par for`").par_reduce, &args)?;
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
            Ok(Some(init_slot))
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
                self.push_captures(&mut kargs, p_env, env_struct_id, kernel_fn_id, num_caps, true)?;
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

            let args = [
                lo_val.into(),
                hi_val.into(),
                grain_val.into(),
                self.word_of(chunk_fn.as_global_value().as_pointer_value())?,
                self.word_of(env_alloca)?,
            ];
            self.call_std_fn(self.mir.job_fns.expect("a `par for`").par_for, &args)?;
            Ok(None)
        }
    }
}
