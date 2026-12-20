use inkwell::values::{BasicValue, BasicValueEnum, PointerValue};
use inkwell::IntPredicate;

use ks_sema::{HirExpr, HirMatchArm, HirPattern, Ty};

use crate::CodegenError;

use super::drop::{CleanupItem, ScopeFrame};
use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn lower_enum_lit_into(
        &mut self,
        enum_id: usize,
        variant_idx: usize,
        fields: &'a [HirExpr],
        dst: PointerValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let ety = self.enum_types[enum_id];
        let tag_ptr = self
            .builder
            .build_struct_gep(ety, dst, 0, "tag")
            .map_err(b_err)?;
        self.builder
            .build_store(
                tag_ptr,
                self.ctx.i32_type().const_int(variant_idx as u64, false),
            )
            .map_err(b_err)?;
        if !fields.is_empty() {
            let payload_ptr = self
                .builder
                .build_struct_gep(ety, dst, 1, "payload")
                .map_err(b_err)?;
            let vty = self.variant_types[enum_id][variant_idx];
            for (i, f) in fields.iter().enumerate() {
                let fptr = self
                    .builder
                    .build_struct_gep(vty, payload_ptr, i as u32, "vf")
                    .map_err(b_err)?;
                if self.ty_align(&f.ty) > 8 {
                    let fv = self.lower_expr(f)?.unwrap();
                    let st = self.builder.build_store(fptr, fv).map_err(b_err)?;
                    let _ = st.set_alignment(8);
                } else {
                    self.lower_expr_into(f, fptr)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn lower_match(
        &mut self,
        expr_ty: &Ty,
        scrutinee: &'a HirExpr,
        arms: &'a [HirMatchArm],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let scr_ty = self.lower_ty(&scrutinee.ty);
        let scr_slot = if let ks_sema::HirExprKind::Place(p) = &scrutinee.kind {
            self.lower_place_ptr(p)?
        } else {
            let slot = self.build_entry_alloca_for_ty(&scrutinee.ty, "match.scr")?;
            self.lower_expr_into(scrutinee, slot)?;
            slot
        };

        let fn_val = self.current_fn();
        let merge_bb = self.ctx.append_basic_block(fn_val, "match.merge");
        let result_slot = if *expr_ty != Ty::Unit {
            Some(self.build_entry_alloca_for_ty(expr_ty, "match.res")?)
        } else {
            None
        };
        let pre_match_env = self.bounds_env.clone();
        let mut all_arm_inv = super::bounds::Invalidations::default();
        for arm in arms {
            super::bounds::collect_expr_invalidations(&arm.body, &mut all_arm_inv);
        }

        for (arm_i, arm) in arms.iter().enumerate() {
            self.bounds_env = pre_match_env.clone();
            let arm_cold = super::expr_has_cold_path(&arm.body);
            let rest_all_cold = !arms[arm_i + 1..].is_empty()
                && arms[arm_i + 1..]
                    .iter()
                    .all(|a| super::expr_has_cold_path(&a.body));
            let arm_weights = if arm_cold && !rest_all_cold {
                Some((1u32, 2000u32))
            } else if !arm_cold && rest_all_cold {
                Some((2000u32, 1u32))
            } else {
                None
            };
            let arm_bb = self
                .ctx
                .append_basic_block(fn_val, &format!("match.arm.{arm_i}"));
            let next_bb = self
                .ctx
                .append_basic_block(fn_val, &format!("match.next.{arm_i}"));

            match &arm.pattern {
                HirPattern::Wildcard => {
                    self.builder
                        .build_unconditional_branch(arm_bb)
                        .map_err(b_err)?;
                }
                HirPattern::Bind(local_id) => {
                    let v = self
                        .builder
                        .build_load(scr_ty, scr_slot, "bind")
                        .map_err(b_err)?;
                    self.builder
                        .build_store(self.locals[*local_id], v)
                        .map_err(b_err)?;
                    self.builder
                        .build_unconditional_branch(arm_bb)
                        .map_err(b_err)?;
                }
                HirPattern::BoolLit(b) => {
                    let v = self
                        .builder
                        .build_load(scr_ty, scr_slot, "sv")
                        .map_err(b_err)?
                        .into_int_value();
                    let cmp = self
                        .builder
                        .build_int_compare(
                            IntPredicate::EQ,
                            v,
                            self.ctx.bool_type().const_int(*b as u64, false),
                            "bcmp",
                        )
                        .map_err(b_err)?;
                    let br = self
                        .builder
                        .build_conditional_branch(cmp, arm_bb, next_bb)
                        .map_err(b_err)?;
                    if let Some((tw, fw)) = arm_weights {
                        self.attach_branch_weights(br, tw, fw);
                    }
                }
                HirPattern::IntLit(n) => {
                    let v = self
                        .builder
                        .build_load(scr_ty, scr_slot, "sv")
                        .map_err(b_err)?
                        .into_int_value();
                    let c = scr_ty
                        .into_int_type()
                        .const_int(*n as u64, scrutinee.ty.is_signed_int());
                    let cmp = self
                        .builder
                        .build_int_compare(IntPredicate::EQ, v, c, "icmp")
                        .map_err(b_err)?;
                    let br = self
                        .builder
                        .build_conditional_branch(cmp, arm_bb, next_bb)
                        .map_err(b_err)?;
                    if let Some((tw, fw)) = arm_weights {
                        self.attach_branch_weights(br, tw, fw);
                    }
                }
                HirPattern::CharLit(ch) => {
                    let v = self
                        .builder
                        .build_load(scr_ty, scr_slot, "sv")
                        .map_err(b_err)?
                        .into_int_value();
                    let c = self.ctx.i32_type().const_int(*ch as u64, false);
                    let cmp = self
                        .builder
                        .build_int_compare(IntPredicate::EQ, v, c, "ccmp")
                        .map_err(b_err)?;
                    let br = self
                        .builder
                        .build_conditional_branch(cmp, arm_bb, next_bb)
                        .map_err(b_err)?;
                    if let Some((tw, fw)) = arm_weights {
                        self.attach_branch_weights(br, tw, fw);
                    }
                }
                HirPattern::Variant {
                    enum_id,
                    variant_idx,
                    bindings,
                } => {
                    let ety = self.enum_types[*enum_id];
                    let tag_ptr = self
                        .builder
                        .build_struct_gep(ety, scr_slot, 0, "tagp")
                        .map_err(b_err)?;
                    let tag = self
                        .builder
                        .build_load(self.ctx.i32_type(), tag_ptr, "tag")
                        .map_err(b_err)?
                        .into_int_value();
                    let cmp = self
                        .builder
                        .build_int_compare(
                            IntPredicate::EQ,
                            tag,
                            self.ctx.i32_type().const_int(*variant_idx as u64, false),
                            "tcmp",
                        )
                        .map_err(b_err)?;
                    let br = self
                        .builder
                        .build_conditional_branch(cmp, arm_bb, next_bb)
                        .map_err(b_err)?;
                    if let Some((tw, fw)) = arm_weights {
                        self.attach_branch_weights(br, tw, fw);
                    }

                    self.builder.position_at_end(arm_bb);
                    if !bindings.is_empty() {
                        let payload_ptr = self
                            .builder
                            .build_struct_gep(ety, scr_slot, 1, "payp")
                            .map_err(b_err)?;
                        let vty = self.variant_types[*enum_id][*variant_idx];
                        for (fi, maybe_local) in bindings.iter().enumerate() {
                            if let Some(lid) = maybe_local {
                                let fptr = self
                                    .builder
                                    .build_struct_gep(vty, payload_ptr, fi as u32, "bf")
                                    .map_err(b_err)?;
                                let field_ty = &self.hir.enums[*enum_id].variants[*variant_idx].fields[fi].1;
                                let fty = self.lower_ty(field_ty);
                                let fval = self
                                    .builder
                                    .build_load(fty, fptr, "bv")
                                    .map_err(b_err)?;
                                if self.ty_align(field_ty) > 8
                                    && let Some(iv) = fval.as_instruction_value()
                                {
                                    let _ = iv.set_alignment(8);
                                }
                                self.builder
                                    .build_store(self.locals[*lid], fval)
                                    .map_err(b_err)?;
                            }
                        }
                    }
                }
                HirPattern::Tuple(sub_pats) => {
                    let Ty::Tuple(elem_tys) = &scrutinee.ty else {
                        unreachable!();
                    };
                    let tup_ty = scr_ty.into_struct_type();
                    self.lower_tuple_pattern_check(scr_slot, tup_ty, elem_tys, sub_pats, arm_bb, next_bb)?;
                }
            }

            if !matches!(arm.pattern, HirPattern::Variant { .. }) {
                self.builder.position_at_end(arm_bb);
            }
            let arm_depth = self.scope_stack.len();
            let mut arm_cleanups = Vec::new();
            collect_pattern_bindings(&arm.pattern, &self.drop_flags, &mut arm_cleanups);
            for item in &arm_cleanups {
                if let CleanupItem::DropLocal(lid) = item {
                    self.set_drop_flag(*lid, true)?;
                }
            }
            self.scope_stack.push(ScopeFrame {
                is_loop_body: false,
                cleanups: arm_cleanups,
            });
            let arm_val = self.lower_expr(&arm.body)?;
            if !self.current_block_terminated() {
                self.emit_cleanups_from(arm_depth, None, &arm.partial_drops)?;
            }
            self.scope_stack.pop();
            if !self.current_block_terminated() {
                if let (Some(slot), Some(v)) = (result_slot, arm_val) {
                    self.builder.build_store(slot, v).map_err(b_err)?;
                }
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(b_err)?;
            }
            self.builder.position_at_end(next_bb);
        }

        self.builder.build_unreachable().map_err(b_err)?;
        self.bounds_env = pre_match_env;
        self.bounds_env.apply_invalidations(&all_arm_inv);
        self.builder.position_at_end(merge_bb);
        if let Some(slot) = result_slot {
            let ty = self.lower_ty(expr_ty);
            Ok(Some(
                self.builder
                    .build_load(ty, slot, "match.val")
                    .map_err(b_err)?,
            ))
        } else {
            Ok(None)
        }
    }

    fn lower_tuple_pattern_check(
        &mut self,
        tup_ptr: PointerValue<'ctx>,
        tup_ty: inkwell::types::StructType<'ctx>,
        elem_tys: &[Ty],
        sub_pats: &[HirPattern],
        arm_bb: inkwell::basic_block::BasicBlock<'ctx>,
        next_bb: inkwell::basic_block::BasicBlock<'ctx>,
    ) -> Result<(), CodegenError> {
        let fn_val = self.current_fn();
        for (i, (pat, ety)) in sub_pats.iter().zip(elem_tys.iter()).enumerate() {
            let eptr = self
                .builder
                .build_struct_gep(tup_ty, tup_ptr, i as u32, "tp")
                .map_err(b_err)?;
            let el_llvm_ty = self.lower_ty(ety);
            match pat {
                HirPattern::Wildcard => {}
                HirPattern::Bind(lid) => {
                    let v = self
                        .builder
                        .build_load(el_llvm_ty, eptr, "tb")
                        .map_err(b_err)?;
                    self.builder
                        .build_store(self.locals[*lid], v)
                        .map_err(b_err)?;
                }
                HirPattern::BoolLit(b) => {
                    let v = self
                        .builder
                        .build_load(el_llvm_ty, eptr, "tv")
                        .map_err(b_err)?
                        .into_int_value();
                    let cmp = self
                        .builder
                        .build_int_compare(
                            IntPredicate::EQ,
                            v,
                            self.ctx.bool_type().const_int(*b as u64, false),
                            "tbcmp",
                        )
                        .map_err(b_err)?;
                    let cont = self.ctx.append_basic_block(fn_val, "tup.ok");
                    self.builder
                        .build_conditional_branch(cmp, cont, next_bb)
                        .map_err(b_err)?;
                    self.builder.position_at_end(cont);
                }
                HirPattern::IntLit(n) => {
                    let v = self
                        .builder
                        .build_load(el_llvm_ty, eptr, "tv")
                        .map_err(b_err)?
                        .into_int_value();
                    let c = el_llvm_ty
                        .into_int_type()
                        .const_int(*n as u64, ety.is_signed_int());
                    let cmp = self
                        .builder
                        .build_int_compare(IntPredicate::EQ, v, c, "ticmp")
                        .map_err(b_err)?;
                    let cont = self.ctx.append_basic_block(fn_val, "tup.ok");
                    self.builder
                        .build_conditional_branch(cmp, cont, next_bb)
                        .map_err(b_err)?;
                    self.builder.position_at_end(cont);
                }
                HirPattern::CharLit(ch) => {
                    let v = self
                        .builder
                        .build_load(el_llvm_ty, eptr, "tv")
                        .map_err(b_err)?
                        .into_int_value();
                    let c = self.ctx.i32_type().const_int(*ch as u64, false);
                    let cmp = self
                        .builder
                        .build_int_compare(IntPredicate::EQ, v, c, "tccmp")
                        .map_err(b_err)?;
                    let cont = self.ctx.append_basic_block(fn_val, "tup.ok");
                    self.builder
                        .build_conditional_branch(cmp, cont, next_bb)
                        .map_err(b_err)?;
                    self.builder.position_at_end(cont);
                }
                HirPattern::Tuple(nested) => {
                    let Ty::Tuple(nested_tys) = ety else {
                        unreachable!();
                    };
                    let cont = self.ctx.append_basic_block(fn_val, "tup.nested");
                    self.lower_tuple_pattern_check(
                        eptr,
                        el_llvm_ty.into_struct_type(),
                        nested_tys,
                        nested,
                        cont,
                        next_bb,
                    )?;
                    self.builder.position_at_end(cont);
                }
                HirPattern::Variant {
                    enum_id,
                    variant_idx,
                    bindings,
                } => {
                    let ety_struct = self.enum_types[*enum_id];
                    let tag_ptr = self
                        .builder
                        .build_struct_gep(ety_struct, eptr, 0, "ttagp")
                        .map_err(b_err)?;
                    let tag = self
                        .builder
                        .build_load(self.ctx.i32_type(), tag_ptr, "ttag")
                        .map_err(b_err)?
                        .into_int_value();
                    let cmp = self
                        .builder
                        .build_int_compare(
                            IntPredicate::EQ,
                            tag,
                            self.ctx.i32_type().const_int(*variant_idx as u64, false),
                            "ttcmp",
                        )
                        .map_err(b_err)?;
                    let cont = self.ctx.append_basic_block(fn_val, "tup.vok");
                    self.builder
                        .build_conditional_branch(cmp, cont, next_bb)
                        .map_err(b_err)?;
                    self.builder.position_at_end(cont);
                    if !bindings.is_empty() {
                        let payload_ptr = self
                            .builder
                            .build_struct_gep(ety_struct, eptr, 1, "tpayp")
                            .map_err(b_err)?;
                        let vty = self.variant_types[*enum_id][*variant_idx];
                        for (fi, maybe_local) in bindings.iter().enumerate() {
                            if let Some(lid) = maybe_local {
                                let fptr = self
                                    .builder
                                    .build_struct_gep(vty, payload_ptr, fi as u32, "tbf")
                                    .map_err(b_err)?;
                                let field_ty =
                                    &self.hir.enums[*enum_id].variants[*variant_idx].fields[fi].1;
                                let fty = self.lower_ty(field_ty);
                                let fval = self
                                    .builder
                                    .build_load(fty, fptr, "tbv")
                                    .map_err(b_err)?;
                                if self.ty_align(field_ty) > 8
                                    && let Some(iv) = fval.as_instruction_value()
                                {
                                    let _ = iv.set_alignment(8);
                                }
                                self.builder
                                    .build_store(self.locals[*lid], fval)
                                    .map_err(b_err)?;
                            }
                        }
                    }
                }
            }
        }
        self.builder
            .build_unconditional_branch(arm_bb)
            .map_err(b_err)?;
        Ok(())
    }

    pub(super) fn lower_try(
        &mut self,
        ok_ty: &Ty,
        inner: &'a HirExpr,
        ok_variant: usize,
        err_variant: usize,
        ret_enum_id: usize,
        is_result: bool,
        partial_drops: &[(usize, Vec<Vec<usize>>)],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let Ty::Enum(in_eid) = inner.ty else {
            unreachable!();
        };
        let in_ety = self.enum_types[in_eid];
        let in_slot = self.build_entry_alloca(in_ety.into(), "try.in")?;
        self.lower_expr_into(inner, in_slot)?;

        let tag_ptr = self
            .builder
            .build_struct_gep(in_ety, in_slot, 0, "try.tagp")
            .map_err(b_err)?;
        let tag = self
            .builder
            .build_load(self.ctx.i32_type(), tag_ptr, "try.tag")
            .map_err(b_err)?
            .into_int_value();
        let is_ok = self
            .builder
            .build_int_compare(
                IntPredicate::EQ,
                tag,
                self.ctx.i32_type().const_int(ok_variant as u64, false),
                "try.is_ok",
            )
            .map_err(b_err)?;

        let fn_val = self.current_fn();
        let ok_bb = self.ctx.append_basic_block(fn_val, "try.ok");
        let err_bb = self.ctx.append_basic_block(fn_val, "try.err");
        self.builder
            .build_conditional_branch(is_ok, ok_bb, err_bb)
            .map_err(b_err)?;

        // Early return path: construct `None` or `Err(e)` of `ret_enum_id` and return it.
        self.builder.position_at_end(err_bb);
        let ret_ety = self.enum_types[ret_enum_id];
        let ret_slot = self.build_entry_alloca(ret_ety.into(), "try.ret")?;
        let ret_tag_ptr = self
            .builder
            .build_struct_gep(ret_ety, ret_slot, 0, "try.rtag")
            .map_err(b_err)?;
        self.builder
            .build_store(
                ret_tag_ptr,
                self.ctx.i32_type().const_int(err_variant as u64, false),
            )
            .map_err(b_err)?;
        if is_result {
            let in_pay = self
                .builder
                .build_struct_gep(in_ety, in_slot, 1, "try.epay")
                .map_err(b_err)?;
            let in_evty = self.variant_types[in_eid][err_variant];
            let in_efptr = self
                .builder
                .build_struct_gep(in_evty, in_pay, 0, "try.ef")
                .map_err(b_err)?;
            let err_hir_ty = &self.hir.enums[in_eid].variants[err_variant].fields[0].1;
            let err_field_ty = self.lower_ty(err_hir_ty);
            let err_val = self
                .builder
                .build_load(err_field_ty, in_efptr, "try.ev")
                .map_err(b_err)?;
            if self.ty_align(err_hir_ty) > 8
                && let Some(iv) = err_val.as_instruction_value()
            {
                let _ = iv.set_alignment(8);
            }

            let ret_pay = self
                .builder
                .build_struct_gep(ret_ety, ret_slot, 1, "try.rpay")
                .map_err(b_err)?;
            let ret_evty = self.variant_types[ret_enum_id][err_variant];
            let ret_efptr = self
                .builder
                .build_struct_gep(ret_evty, ret_pay, 0, "try.ref")
                .map_err(b_err)?;
            let st = self.builder.build_store(ret_efptr, err_val).map_err(b_err)?;
            if self.ty_align(err_hir_ty) > 8 {
                let _ = st.set_alignment(8);
            }
        }
        let ret_val = self
            .builder
            .build_load(ret_ety, ret_slot, "try.rval")
            .map_err(b_err)?;
        let err_cond = if is_result {
            Some(self.ctx.bool_type().const_int(1, false))
        } else {
            None
        };
        self.emit_cleanups_from(0, err_cond, partial_drops)?;
        if !self.current_block_terminated() {
            if let Some(sp) = self.cur_sret_ptr {
                if let Some(ret_bb) = self.cur_ret_bb {
                    self.store_scalarized(ret_val, sp)?;
                    self.builder
                        .build_unconditional_branch(ret_bb)
                        .map_err(b_err)?;
                } else {
                    self.builder.build_store(sp, ret_val).map_err(b_err)?;
                    self.builder.build_return(None).map_err(b_err)?;
                }
            } else {
                self.builder.build_return(Some(&ret_val)).map_err(b_err)?;
            }
        }

        // Ok path: extract payload value.
        self.builder.position_at_end(ok_bb);
        if *ok_ty == Ty::Unit {
            return Ok(None);
        }
        let in_pay = self
            .builder
            .build_struct_gep(in_ety, in_slot, 1, "try.opay")
            .map_err(b_err)?;
        let in_ovty = self.variant_types[in_eid][ok_variant];
        let in_ofptr = self
            .builder
            .build_struct_gep(in_ovty, in_pay, 0, "try.of")
            .map_err(b_err)?;
        let ok_llvm_ty = self.lower_ty(ok_ty);
        let ok_val = self
            .builder
            .build_load(ok_llvm_ty, in_ofptr, "try.ov")
            .map_err(b_err)?;
        if self.ty_align(ok_ty) > 8
            && let Some(iv) = ok_val.as_instruction_value()
        {
            let _ = iv.set_alignment(8);
        }
        Ok(Some(ok_val))
    }
}

fn collect_pattern_bindings<'a, 'ctx>(
    pat: &HirPattern,
    drop_flags: &[Option<PointerValue<'ctx>>],
    out: &mut Vec<CleanupItem<'a, 'ctx>>,
) {
    match pat {
        HirPattern::Bind(id) => {
            if drop_flags.get(*id).copied().flatten().is_some() {
                out.push(CleanupItem::DropLocal(*id));
            }
        }
        HirPattern::Variant { bindings, .. } => {
            for lid in bindings.iter().flatten() {
                if drop_flags.get(*lid).copied().flatten().is_some() {
                    out.push(CleanupItem::DropLocal(*lid));
                }
            }
        }
        HirPattern::Tuple(sub) => {
            for p in sub {
                collect_pattern_bindings(p, drop_flags, out);
            }
        }
        _ => {}
    }
}
