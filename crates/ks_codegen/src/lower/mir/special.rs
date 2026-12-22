use inkwell::basic_block::BasicBlock;
use inkwell::module::Linkage;
use inkwell::values::{BasicMetadataValueEnum, FunctionValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::{MirBody, MirCallee, MirRcTarget, Place};
use ks_sema::{HirFn, LangItem, RcAccessKind, Ty};
use ks_syntax::ParamConv;

use crate::CodegenError;

use super::{b_err, find_vector_for_nth, mir_operand_ty, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_mir_special_call(
        &mut self,
        hir_fn: &'a HirFn,
        callee: &MirCallee,
        destination: Option<&Place>,
        target: Option<ks_mir::BasicBlockId>,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        mir_bbs: &[BasicBlock<'ctx>],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        match callee {
            MirCallee::GuardWithMut {
                guard,
                closure_id,
                env,
            } => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let guard_ty = mir_operand_ty(guard).clone();
                let g_val = self
                    .lower_mir_operand(guard, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_struct_value();
                let is_mut_elem = matches!(
                    guard_ty,
                    Ty::Struct(sid) if self.hir.structs[sid].lang == Some(LangItem::MutElem)
                );
                let data_ptr = if is_mut_elem {
                    self.builder
                        .build_extract_value(g_val, 0, "me.p")
                        .map_err(b_err)?
                        .into_pointer_value()
                } else {
                    let data_addr = self
                        .builder
                        .build_extract_value(g_val, 1, "gm.addr")
                        .map_err(b_err)?
                        .into_int_value();
                    self.builder
                        .build_int_to_ptr(data_addr, ptr_t, "gm.p")
                        .map_err(b_err)?
                };

                let cls = &self.hir.closures[*closure_id];
                let env_alloca =
                    self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "gm.env")?;
                let env_val =
                    self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                self.builder.build_store(env_alloca, env_val).map_err(b_err)?;

                let call_hir_fn = &self.hir.functions[cls.call_fn_id];
                let elem_param = &call_hir_fn.params[1];
                let elem_arg: BasicMetadataValueEnum<'ctx> =
                    if matches!(elem_param.conv, ParamConv::Inout) || elem_param.ty.is_aggregate() {
                        data_ptr.into()
                    } else {
                        let elem_llvm_ty = self.lower_ty(&elem_param.ty);
                        self.builder
                            .build_load(elem_llvm_ty, data_ptr, "me.v")
                            .map_err(b_err)?
                            .into()
                    };

                let call_fn = self.resolve_mv_helper(cls.call_fn_id);
                let ret_ty = destination.map(|d| d.ty.clone()).unwrap_or(Ty::Unit);
                if super::types::ty_uses_sret(&ret_ty, self.hir) {
                    let sret_ptr = if let Some(dst) = destination {
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                    } else {
                        self.build_entry_alloca_for_ty(&ret_ty, "gm.sret.discard")?
                    };
                    self.builder
                        .build_call(call_fn, &[sret_ptr.into(), env_alloca.into(), elem_arg], "")
                        .map_err(b_err)?;
                } else {
                    let call = self
                        .builder
                        .build_call(call_fn, &[env_alloca.into(), elem_arg], "")
                        .map_err(b_err)?;
                    if let Some(dst) = destination
                        && let Some(val) = call.try_as_basic_value().basic()
                    {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        if dst.ty.is_aggregate() {
                            self.store_scalarized(val, ptr)?;
                        } else {
                            self.builder.build_store(ptr, val).map_err(b_err)?;
                        }
                    }
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::RcAccess {
                rc,
                kind,
                closure_id,
                env,
                inner_ty,
            } => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let i64_t = self.ctx.i64_type();
                let cls = &self.hir.closures[*closure_id];
                let call_fn = self.resolve_mv_helper(cls.call_fn_id);
                let c_ret_ty = &cls.ret_ty;
                let val_offset = self.ty_align(inner_ty).max(16);

                match kind {
                    RcAccessKind::WithRef => {
                        let MirRcTarget::Operand(rc_op) = rc else {
                            unreachable!("RcAccess WithRef requires Operand");
                        };
                        let rc_val = self
                            .lower_mir_operand(rc_op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                            .into_struct_value();
                        let base_addr = self
                            .builder
                            .build_extract_value(rc_val, 0, "rc.addr")
                            .map_err(b_err)?
                            .into_int_value();
                        let data_addr = self
                            .builder
                            .build_int_add(base_addr, i64_t.const_int(val_offset, false), "rc.daddr")
                            .map_err(b_err)?;
                        let data_ptr = self
                            .builder
                            .build_int_to_ptr(data_addr, ptr_t, "rc.dp")
                            .map_err(b_err)?;

                        let env_alloca =
                            self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "rc.env")?;
                        let env_val =
                            self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(env_alloca, env_val).map_err(b_err)?;

                        let arg1: BasicMetadataValueEnum<'ctx> = if inner_ty.is_aggregate() {
                            data_ptr.into()
                        } else {
                            self.builder
                                .build_load(self.lower_ty(inner_ty), data_ptr, "rc.v")
                                .map_err(b_err)?
                                .into()
                        };
                        if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                            let sret_ptr = if let Some(dst) = destination {
                                self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                            } else {
                                self.build_entry_alloca_for_ty(c_ret_ty, "rc.sret.discard")?
                            };
                            self.builder
                                .build_call(call_fn, &[sret_ptr.into(), env_alloca.into(), arg1], "")
                                .map_err(b_err)?;
                        } else {
                            let call = self
                                .builder
                                .build_call(call_fn, &[env_alloca.into(), arg1], "")
                                .map_err(b_err)?;
                            if let Some(dst) = destination
                                && let Some(val) = call.try_as_basic_value().basic()
                            {
                                let (ptr, _) = self.mir_place_ptr(
                                    dst,
                                    mir,
                                    mir_locals,
                                    borrow_ptr_slots,
                                    fn_val,
                                )?;
                                if dst.ty.is_aggregate() {
                                    self.store_scalarized(val, ptr)?;
                                } else {
                                    self.builder.build_store(ptr, val).map_err(b_err)?;
                                }
                            }
                        }
                    }
                    RcAccessKind::GetMut {
                        is_unique_fn,
                        option_enum_id,
                    } => {
                        let MirRcTarget::Place(rc_place) = rc else {
                            unreachable!("RcAccess GetMut requires Place");
                        };
                        let (rc_ptr, _) = self.mir_place_ptr(
                            rc_place,
                            mir,
                            mir_locals,
                            borrow_ptr_slots,
                            fn_val,
                        )?;
                        let uniq_fn = self.fn_values[*is_unique_fn];
                        let is_uniq = self
                            .builder
                            .build_call(uniq_fn, &[rc_ptr.into()], "rc.uniq")
                            .map_err(b_err)?
                            .try_as_basic_value()
                            .basic()
                            .unwrap()
                            .into_int_value();

                        let ety = self.enum_types[*option_enum_id];
                        let opt_slot = if let Some(dst) = destination {
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                        } else {
                            self.build_entry_alloca(ety.into(), "rc.opt")?
                        };
                        let uniq_bb = self.ctx.append_basic_block(fn_val, "rc.uniq.then");
                        let shared_bb = self.ctx.append_basic_block(fn_val, "rc.uniq.else");
                        let merge_bb = self.ctx.append_basic_block(fn_val, "rc.uniq.merge");

                        self.builder
                            .build_conditional_branch(is_uniq, uniq_bb, shared_bb)
                            .map_err(b_err)?;

                        self.builder.position_at_end(uniq_bb);
                        let rc_struct_ty = self.lower_ty(&rc_place.ty).into_struct_type();
                        let ptr_field = self
                            .builder
                            .build_struct_gep(rc_struct_ty, rc_ptr, 0, "rc.pf")
                            .map_err(b_err)?;
                        let base_addr = self
                            .builder
                            .build_load(i64_t, ptr_field, "rc.addr")
                            .map_err(b_err)?
                            .into_int_value();
                        let data_addr = self
                            .builder
                            .build_int_add(base_addr, i64_t.const_int(val_offset, false), "rc.daddr")
                            .map_err(b_err)?;
                        let data_ptr = self
                            .builder
                            .build_int_to_ptr(data_addr, ptr_t, "rc.dp")
                            .map_err(b_err)?;

                        let env_alloca =
                            self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "rc.env")?;
                        let env_val =
                            self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(env_alloca, env_val).map_err(b_err)?;

                        let tag_ptr = self
                            .builder
                            .build_struct_gep(ety, opt_slot, 0, "opt.tag")
                            .map_err(b_err)?;
                        self.builder
                            .build_store(tag_ptr, self.ctx.i32_type().const_int(0, false))
                            .map_err(b_err)?;
                        let payload_ptr = self
                            .builder
                            .build_struct_gep(ety, opt_slot, 1, "opt.pay")
                            .map_err(b_err)?;
                        let vty = self.variant_types[*option_enum_id][0];
                        let fptr = self
                            .builder
                            .build_struct_gep(vty, payload_ptr, 0, "opt.f0")
                            .map_err(b_err)?;
                        if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                            self.builder
                                .build_call(
                                    call_fn,
                                    &[fptr.into(), env_alloca.into(), data_ptr.into()],
                                    "",
                                )
                                .map_err(b_err)?;
                        } else {
                            let call = self
                                .builder
                                .build_call(call_fn, &[env_alloca.into(), data_ptr.into()], "")
                                .map_err(b_err)?;
                            if let Some(rv) = call.try_as_basic_value().basic() {
                                if c_ret_ty.is_aggregate() {
                                    self.store_scalarized(rv, fptr)?;
                                } else {
                                    let st = self.builder.build_store(fptr, rv).map_err(b_err)?;
                                    if self.ty_align(c_ret_ty) > 8 {
                                        let _ = st.set_alignment(8);
                                    }
                                }
                            } else {
                                self.builder
                                    .build_store(fptr, self.ctx.i8_type().const_zero())
                                    .map_err(b_err)?;
                            }
                        }
                        self.builder
                            .build_unconditional_branch(merge_bb)
                            .map_err(b_err)?;

                        self.builder.position_at_end(shared_bb);
                        let tag_ptr2 = self
                            .builder
                            .build_struct_gep(ety, opt_slot, 0, "opt.ntag")
                            .map_err(b_err)?;
                        self.builder
                            .build_store(tag_ptr2, self.ctx.i32_type().const_int(1, false))
                            .map_err(b_err)?;
                        self.builder
                            .build_unconditional_branch(merge_bb)
                            .map_err(b_err)?;

                        self.builder.position_at_end(merge_bb);
                    }
                    RcAccessKind::MakeMut { make_unique_fn } => {
                        let MirRcTarget::Place(rc_place) = rc else {
                            unreachable!("RcAccess MakeMut requires Place");
                        };
                        let (rc_ptr, _) = self.mir_place_ptr(
                            rc_place,
                            mir,
                            mir_locals,
                            borrow_ptr_slots,
                            fn_val,
                        )?;
                        let mu_fn = self.fn_values[*make_unique_fn];
                        self.builder
                            .build_call(mu_fn, &[rc_ptr.into()], "")
                            .map_err(b_err)?;

                        let rc_struct_ty = self.lower_ty(&rc_place.ty).into_struct_type();
                        let ptr_field = self
                            .builder
                            .build_struct_gep(rc_struct_ty, rc_ptr, 0, "rc.pf")
                            .map_err(b_err)?;
                        let base_addr = self
                            .builder
                            .build_load(i64_t, ptr_field, "rc.addr")
                            .map_err(b_err)?
                            .into_int_value();
                        let data_addr = self
                            .builder
                            .build_int_add(base_addr, i64_t.const_int(val_offset, false), "rc.daddr")
                            .map_err(b_err)?;
                        let data_ptr = self
                            .builder
                            .build_int_to_ptr(data_addr, ptr_t, "rc.dp")
                            .map_err(b_err)?;

                        let env_alloca =
                            self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "rc.env")?;
                        let env_val =
                            self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(env_alloca, env_val).map_err(b_err)?;

                        if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                            let sret_ptr = if let Some(dst) = destination {
                                self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                            } else {
                                self.build_entry_alloca_for_ty(c_ret_ty, "rc.sret.discard")?
                            };
                            self.builder
                                .build_call(
                                    call_fn,
                                    &[sret_ptr.into(), env_alloca.into(), data_ptr.into()],
                                    "",
                                )
                                .map_err(b_err)?;
                        } else {
                            let call = self
                                .builder
                                .build_call(call_fn, &[env_alloca.into(), data_ptr.into()], "")
                                .map_err(b_err)?;
                            if let Some(dst) = destination
                                && let Some(val) = call.try_as_basic_value().basic()
                            {
                                let (ptr, _) = self.mir_place_ptr(
                                    dst,
                                    mir,
                                    mir_locals,
                                    borrow_ptr_slots,
                                    fn_val,
                                )?;
                                if dst.ty.is_aggregate() {
                                    self.store_scalarized(val, ptr)?;
                                } else {
                                    self.builder.build_store(ptr, val).map_err(b_err)?;
                                }
                            }
                        }
                    }
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::AddrAccess {
                addr,
                closure_id,
                env,
                inner_ty,
                option_enum_id,
            } => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let i64_t = self.ctx.i64_type();
                let cls = &self.hir.closures[*closure_id];
                let call_fn = self.resolve_mv_helper(cls.call_fn_id);
                let c_ret_ty = &cls.ret_ty;
                let is_inout = self.hir.functions[cls.call_fn_id].params[1].conv == ParamConv::Inout;
                let addr_val = self
                    .lower_mir_operand(addr, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_int_value();

                if let Some(opt_eid) = option_enum_id {
                    let ety = self.enum_types[*opt_eid];
                    let opt_slot = if let Some(dst) = destination {
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                    } else {
                        self.build_entry_alloca(ety.into(), "addr.opt")?
                    };
                    let is_nonnull = self
                        .builder
                        .build_int_compare(IntPredicate::NE, addr_val, i64_t.const_zero(), "addr.nn")
                        .map_err(b_err)?;
                    let some_bb = self.ctx.append_basic_block(fn_val, "addr.some");
                    let none_bb = self.ctx.append_basic_block(fn_val, "addr.none");
                    let merge_bb = self.ctx.append_basic_block(fn_val, "addr.merge");
                    self.builder
                        .build_conditional_branch(is_nonnull, some_bb, none_bb)
                        .map_err(b_err)?;

                    self.builder.position_at_end(some_bb);
                    let data_ptr = self
                        .builder
                        .build_int_to_ptr(addr_val, ptr_t, "addr.dp")
                        .map_err(b_err)?;
                    let env_alloca =
                        self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "addr.env")?;
                    let env_val =
                        self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(env_alloca, env_val).map_err(b_err)?;
                    let arg1: BasicMetadataValueEnum<'ctx> =
                        if is_inout || inner_ty.is_aggregate() {
                            data_ptr.into()
                        } else {
                            self.builder
                                .build_load(self.lower_ty(inner_ty), data_ptr, "addr.v")
                                .map_err(b_err)?
                                .into()
                        };
                    let tag_ptr = self
                        .builder
                        .build_struct_gep(ety, opt_slot, 0, "opt.tag")
                        .map_err(b_err)?;
                    self.builder
                        .build_store(tag_ptr, self.ctx.i32_type().const_int(0, false))
                        .map_err(b_err)?;
                    let payload_ptr = self
                        .builder
                        .build_struct_gep(ety, opt_slot, 1, "opt.pay")
                        .map_err(b_err)?;
                    let vty = self.variant_types[*opt_eid][0];
                    let fptr = self
                        .builder
                        .build_struct_gep(vty, payload_ptr, 0, "opt.f0")
                        .map_err(b_err)?;
                    if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                        self.builder
                            .build_call(call_fn, &[fptr.into(), env_alloca.into(), arg1], "")
                            .map_err(b_err)?;
                    } else {
                        let call = self
                            .builder
                            .build_call(call_fn, &[env_alloca.into(), arg1], "")
                            .map_err(b_err)?;
                        if let Some(rv) = call.try_as_basic_value().basic() {
                            if c_ret_ty.is_aggregate() {
                                self.store_scalarized(rv, fptr)?;
                            } else {
                                let st = self.builder.build_store(fptr, rv).map_err(b_err)?;
                                if self.ty_align(c_ret_ty) > 8 {
                                    let _ = st.set_alignment(8);
                                }
                            }
                        } else {
                            self.builder
                                .build_store(fptr, self.ctx.i8_type().const_zero())
                                .map_err(b_err)?;
                        }
                    }
                    self.builder
                        .build_unconditional_branch(merge_bb)
                        .map_err(b_err)?;

                    self.builder.position_at_end(none_bb);
                    let none_tag_ptr = self
                        .builder
                        .build_struct_gep(ety, opt_slot, 0, "opt.ntag")
                        .map_err(b_err)?;
                    self.builder
                        .build_store(none_tag_ptr, self.ctx.i32_type().const_int(1, false))
                        .map_err(b_err)?;
                    self.builder
                        .build_unconditional_branch(merge_bb)
                        .map_err(b_err)?;

                    self.builder.position_at_end(merge_bb);
                } else {
                    let data_ptr = self
                        .builder
                        .build_int_to_ptr(addr_val, ptr_t, "addr.dp")
                        .map_err(b_err)?;
                    let env_alloca =
                        self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "addr.env")?;
                    let env_val =
                        self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(env_alloca, env_val).map_err(b_err)?;
                    let arg1: BasicMetadataValueEnum<'ctx> =
                        if is_inout || inner_ty.is_aggregate() {
                            data_ptr.into()
                        } else {
                            self.builder
                                .build_load(self.lower_ty(inner_ty), data_ptr, "addr.v")
                                .map_err(b_err)?
                                .into()
                        };
                    if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                        let sret_ptr = if let Some(dst) = destination {
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                        } else {
                            self.build_entry_alloca_for_ty(c_ret_ty, "addr.sret.discard")?
                        };
                        self.builder
                            .build_call(call_fn, &[sret_ptr.into(), env_alloca.into(), arg1], "")
                            .map_err(b_err)?;
                    } else {
                        let call = self
                            .builder
                            .build_call(call_fn, &[env_alloca.into(), arg1], "")
                            .map_err(b_err)?;
                        if let Some(dst) = destination
                            && let Some(val) = call.try_as_basic_value().basic()
                        {
                            let (ptr, _) = self.mir_place_ptr(
                                dst,
                                mir,
                                mir_locals,
                                borrow_ptr_slots,
                                fn_val,
                            )?;
                            if dst.ty.is_aggregate() {
                                self.store_scalarized(val, ptr)?;
                            } else {
                                self.builder.build_store(ptr, val).map_err(b_err)?;
                            }
                        }
                    }
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::ThreadSpawn {
                closure_id,
                env,
                handle_struct_id,
                ret_ty,
            } => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let i64_t = self.ctx.i64_type();
                let cls = &self.hir.closures[*closure_id];
                let env_ty = Ty::Struct(cls.env_struct_id);
                let env_size = self.ty_size_i64(&env_ty);
                let env_align = i64_t.const_int(self.ty_align(&env_ty).max(16), false);
                let env_ptr = self
                    .builder
                    .build_call(
                        self.alloc_fns.alloc,
                        &[env_size.into(), env_align.into()],
                        "env.p",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let env_val =
                    self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                self.builder.build_store(env_ptr, env_val).map_err(b_err)?;

                let res_size = self.ty_size_i64(ret_ty);
                let res_align = i64_t.const_int(self.ty_align(ret_ty).max(16), false);
                let res_ptr = self
                    .builder
                    .build_call(
                        self.alloc_fns.alloc,
                        &[res_size.into(), res_align.into()],
                        "res.p",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();

                let pkt_ty = self.ctx.struct_type(&[ptr_t.into(), ptr_t.into()], false);
                let pkt_size = pkt_ty
                    .size_of()
                    .unwrap_or_else(|| i64_t.const_int(16, false));
                let pkt_ptr = self
                    .builder
                    .build_call(
                        self.alloc_fns.alloc,
                        &[pkt_size.into(), i64_t.const_int(8, false).into()],
                        "pkt.p",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let ep_gep = self
                    .builder
                    .build_struct_gep(pkt_ty, pkt_ptr, 0, "pkt.e")
                    .map_err(b_err)?;
                let rp_gep = self
                    .builder
                    .build_struct_gep(pkt_ty, pkt_ptr, 1, "pkt.r")
                    .map_err(b_err)?;
                self.builder.build_store(ep_gep, env_ptr).map_err(b_err)?;
                self.builder.build_store(rp_gep, res_ptr).map_err(b_err)?;

                let tramp = self.emit_thread_trampoline(*closure_id, Some(ret_ty))?;
                let tramp_ptr = tramp.as_global_value().as_pointer_value();
                let os_handle = self
                    .builder
                    .build_call(
                        self.sync_fns.thread_spawn,
                        &[tramp_ptr.into(), pkt_ptr.into()],
                        "th.h",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();

                let res_addr = self
                    .builder
                    .build_ptr_to_int(res_ptr, i64_t, "res.a")
                    .map_err(b_err)?;
                let h_ty = self.struct_types[*handle_struct_id];
                let mut val = h_ty.get_undef();
                val = self
                    .builder
                    .build_insert_value(val, os_handle, 0, "jh.h")
                    .map_err(b_err)?
                    .into_struct_value();
                val = self
                    .builder
                    .build_insert_value(val, res_addr, 1, "jh.r")
                    .map_err(b_err)?
                    .into_struct_value();
                if let Some(dst) = destination {
                    let (ptr, _) =
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(ptr, val).map_err(b_err)?;
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::ScopeSpawn {
                scope,
                push_fn_id,
                closure_id,
                env,
            } => {
                let i64_t = self.ctx.i64_type();
                let cls = &self.hir.closures[*closure_id];
                let env_ty = Ty::Struct(cls.env_struct_id);
                let env_size = self.ty_size_i64(&env_ty);
                let env_align = i64_t.const_int(self.ty_align(&env_ty).max(16), false);
                let env_ptr = self
                    .builder
                    .build_call(
                        self.alloc_fns.alloc,
                        &[env_size.into(), env_align.into()],
                        "senv.p",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let env_val =
                    self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                self.builder.build_store(env_ptr, env_val).map_err(b_err)?;

                let tramp = self.emit_thread_trampoline(*closure_id, None)?;
                let tramp_ptr = tramp.as_global_value().as_pointer_value();
                let os_handle = self
                    .builder
                    .build_call(
                        self.sync_fns.thread_spawn,
                        &[tramp_ptr.into(), env_ptr.into()],
                        "sth.h",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();

                let (scope_ptr, _) =
                    self.mir_place_ptr(scope, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let push_fn = self.fn_values[*push_fn_id];
                self.builder
                    .build_call(push_fn, &[scope_ptr.into(), os_handle.into()], "")
                    .map_err(b_err)?;
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::TaskGroupSpawn {
                group,
                closure_id,
                env,
            } => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let i64_t = self.ctx.i64_type();
                let void_t = self.ctx.void_type();
                let cls = &self.hir.closures[*closure_id];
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
                let env_val =
                    self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                self.builder.build_store(env_ptr, env_val).map_err(b_err)?;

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

                let tg_val = self
                    .lower_mir_operand(group, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_struct_value();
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
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::ParFor {
                start,
                end,
                grain,
                env_struct_id,
                env_fields,
                kernel_fn_id,
                reduce_init,
                combine_fn_id,
                acc_ty,
            } => {
                let i64_t = self.ctx.i64_type();
                let lo_val =
                    self.lower_mir_operand(start, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let hi_val =
                    self.lower_mir_operand(end, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let grain_val = match grain {
                    Some(g) => self
                        .lower_mir_operand(g, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_int_value(),
                    None => i64_t.const_zero(),
                };
                let env_st = self.struct_types[*env_struct_id];
                let env_alloca =
                    self.build_entry_alloca_for_ty(&Ty::Struct(*env_struct_id), "par.env")?;
                for (i, fop) in env_fields.iter().enumerate() {
                    let llvm_fi = self.struct_field_indices[*env_struct_id][i];
                    let fptr = self
                        .builder
                        .build_struct_gep(env_st, env_alloca, llvm_fi, "pe.f")
                        .map_err(b_err)?;
                    let fv =
                        self.lower_mir_operand(fop, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(fptr, fv).map_err(b_err)?;
                }
                let out_acc = if let (Some(ri), Some(_), Some(aty)) =
                    (reduce_init, combine_fn_id, acc_ty)
                {
                    let acc_llvm_ty = self.lower_ty(aty);
                    let slot = self.build_entry_alloca(acc_llvm_ty, "par.acc")?;
                    let iv =
                        self.lower_mir_operand(ri, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(slot, iv).map_err(b_err)?;
                    Some(slot)
                } else {
                    None
                };
                let res = self.emit_par_for_values(
                    lo_val,
                    hi_val,
                    grain_val,
                    *env_struct_id,
                    env_alloca,
                    *kernel_fn_id,
                    out_acc,
                    *combine_fn_id,
                    acc_ty.as_ref(),
                )?;
                if let (Some(dst), Some(val)) = (destination, res) {
                    let (ptr, _) =
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    if dst.ty.is_aggregate() {
                        self.store_scalarized(val, ptr)?;
                    } else {
                        self.builder.build_store(ptr, val).map_err(b_err)?;
                    }
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::VectorFor {
                vf_index,
                start,
                end,
                width,
                ..
            } => {
                let start_ty = mir_operand_ty(start).clone();
                let start_v = self
                    .lower_mir_operand(start, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_int_value();
                let end_v = self
                    .lower_mir_operand(end, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_int_value();
                let (hir_var_local, vf_body) = find_vector_for_nth(&hir_fn.body, *vf_index)
                    .ok_or_else(|| {
                        CodegenError(format!("MIR VectorFor #{vf_index} not found in HIR"))
                    })?;
                // Map HIR locals -> MIR local pointers for `lower_vector_for_values`.
                let mut hir_locals = vec![mir_locals[0]; hir_fn.locals.len()];
                let mut hir_borrows = vec![false; hir_fn.locals.len()];
                let mut is_param = vec![false; hir_fn.locals.len()];
                for (i, p) in hir_fn.params.iter().enumerate() {
                    is_param[p.local_id] = true;
                    let mid = mir.params[i].0 as usize;
                    hir_locals[p.local_id] = mir_locals[mid];
                    hir_borrows[p.local_id] = borrow_ptr_slots[mid];
                }
                let mut next_mid = 1 + mir.params.len();
                for hid in 0..hir_fn.locals.len() {
                    if is_param[hid] {
                        continue;
                    }
                    hir_locals[hid] = mir_locals[next_mid];
                    hir_borrows[hid] = borrow_ptr_slots[next_mid];
                    next_mid += 1;
                }
                let hir_local_tys: Vec<Ty> =
                    hir_fn.locals.iter().map(|l| l.ty.clone()).collect();
                let vec_end = self.lower_vector_for_values(
                    hir_var_local,
                    start_v,
                    end_v,
                    &start_ty,
                    *width,
                    vf_body,
                    hir_locals,
                    hir_local_tys,
                    hir_borrows,
                )?;
                if let Some(dst) = destination {
                    let (dst_ptr, _) =
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(dst_ptr, vec_end).map_err(b_err)?;
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            _ => unreachable!("non-special MirCallee routed to lower_mir_special_call"),
        }
    }
}