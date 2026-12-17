use inkwell::values::{BasicValueEnum, PointerValue};
use inkwell::IntPredicate;

use ks_sema::{HirExpr, HirMatchArm, HirPattern, Ty};

use crate::CodegenError;

use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn lower_enum_lit_into(
        &mut self,
        enum_id: usize,
        variant_idx: usize,
        fields: &[HirExpr],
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
                self.lower_expr_into(f, fptr)?;
            }
        }
        Ok(())
    }

    pub(super) fn lower_match(
        &mut self,
        expr_ty: &Ty,
        scrutinee: &HirExpr,
        arms: &[HirMatchArm],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let scr_ty = self.lower_ty(&scrutinee.ty);
        let scr_slot = self.build_entry_alloca(scr_ty, "match.scr")?;
        self.lower_expr_into(scrutinee, scr_slot)?;

        let fn_val = self.current_fn();
        let merge_bb = self.ctx.append_basic_block(fn_val, "match.merge");
        let result_slot = if *expr_ty != Ty::Unit {
            Some(self.build_entry_alloca(self.lower_ty(expr_ty), "match.res")?)
        } else {
            None
        };

        for (arm_i, arm) in arms.iter().enumerate() {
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
                    self.builder
                        .build_conditional_branch(cmp, arm_bb, next_bb)
                        .map_err(b_err)?;
                }
                HirPattern::IntLit(n) => {
                    let v = self
                        .builder
                        .build_load(scr_ty, scr_slot, "sv")
                        .map_err(b_err)?
                        .into_int_value();
                    let c = if scrutinee.ty == Ty::U8 {
                        self.ctx.i8_type().const_int(*n as u64, false)
                    } else {
                        self.ctx.i64_type().const_int(*n as u64, true)
                    };
                    let cmp = self
                        .builder
                        .build_int_compare(IntPredicate::EQ, v, c, "icmp")
                        .map_err(b_err)?;
                    self.builder
                        .build_conditional_branch(cmp, arm_bb, next_bb)
                        .map_err(b_err)?;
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
                    self.builder
                        .build_conditional_branch(cmp, arm_bb, next_bb)
                        .map_err(b_err)?;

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
                                let fty = self.lower_ty(
                                    &self.hir.enums[*enum_id].variants[*variant_idx].fields[fi].1,
                                );
                                let fval = self
                                    .builder
                                    .build_load(fty, fptr, "bv")
                                    .map_err(b_err)?;
                                self.builder
                                    .build_store(self.locals[*lid], fval)
                                    .map_err(b_err)?;
                            }
                        }
                    }
                }
            }

            if !matches!(arm.pattern, HirPattern::Variant { .. }) {
                self.builder.position_at_end(arm_bb);
            }
            let arm_val = self.lower_expr(&arm.body)?;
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
}
