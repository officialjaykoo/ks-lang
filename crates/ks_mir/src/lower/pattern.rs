use ks_sema::{HirExpr, HirMatchArm, HirPattern, Ty};
use ks_syntax::Span;

use crate::ir::*;
use crate::passes::bounds::{collect_expr_invalidations, Invalidations};

use super::{expr_has_cold_path, MirBuilder, MirCleanup, MirLowerError, MirScopeFrame};

impl<'a> MirBuilder<'a> {
    pub(super) fn lower_match(
        &mut self,
        scrutinee: &'a HirExpr,
        arms: &'a [HirMatchArm],
        res_ty: &Ty,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let scr_place = self.materialize_place(scrutinee)?;
        let merge_bb = self.new_block(false);
        let res_place = if *res_ty != Ty::Unit {
            let tmp = self.new_temp(res_ty.clone(), span);
            Some(Place::from_local(tmp, res_ty.clone()))
        } else {
            None
        };
        let pre_match_env = self.bounds_env.clone();
        let mut merge_reachable = false;

        for (arm_i, arm) in arms.iter().enumerate() {
            let arm_bb = self.new_block(false);
            let next_bb = self.new_block(false);
            let arm_cold = expr_has_cold_path(&arm.body);
            let rest_all_cold = !arms[arm_i + 1..].is_empty()
                && arms[arm_i + 1..].iter().all(|a| expr_has_cold_path(&a.body));
            let cold_hint = if arm_cold && !rest_all_cold {
                Some(arm_bb)
            } else if !arm_cold && rest_all_cold {
                Some(next_bb)
            } else {
                None
            };

            let arm_depth = self.scope_stack.len();
            self.scope_stack.push(MirScopeFrame {
                is_loop_body: false,
                cleanups: Vec::new(),
            });

            self.lower_pattern_test(&arm.pattern, &scr_place, arm_bb, next_bb, cold_hint, span)?;

            self.cur_bb = arm_bb;
            self.bounds_env = pre_match_env.clone();
            let val = self.lower_expr(&arm.body)?;
            if !self.is_terminated() {
                if let (Some(dst), Some(v)) = (&res_place, val) {
                    let consumed = self.consume_operand(v, arm.body.span);
                    self.push_stmt(
                        StatementKind::Assign(dst.clone(), Rvalue::Use(consumed)),
                        arm.body.span,
                    );
                    self.set_drop_flag(dst.local, true, arm.body.span);
                }
                self.emit_cleanups_from(arm_depth, None, &arm.partial_drops, arm.body.span)?;
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target: merge_bb }, arm.body.span);
                    merge_reachable = true;
                }
            }
            self.scope_stack.pop();
            self.cur_bb = next_bb;
        }

        // Exhaustive match fallback
        self.terminate(TerminatorKind::Unreachable, span);

        self.cur_bb = merge_bb;
        let mut all_arm_inv = Invalidations::default();
        for arm in arms {
            collect_expr_invalidations(&arm.body, &mut all_arm_inv);
        }
        self.bounds_env = pre_match_env;
        self.bounds_env.apply_invalidations(&all_arm_inv);
        if !merge_reachable {
            self.terminate(TerminatorKind::Unreachable, span);
            return Ok(None);
        }
        Ok(match res_place {
            Some(p) => {
                if self.locals[p.local.0 as usize].needs_drop {
                    if let Some(frame) = self.scope_stack.last_mut() {
                        frame.cleanups.push(MirCleanup::DropTemp(p.local));
                    }
                }
                Some(self.operand_for_temp(p))
            }
            None => Some(Operand::Const(MirConst::Unit)),
        })
    }

    fn lower_pattern_test(
        &mut self,
        pat: &HirPattern,
        place: &Place,
        match_bb: BasicBlockId,
        fail_bb: BasicBlockId,
        cold_hint: Option<BasicBlockId>,
        span: Span,
    ) -> Result<(), MirLowerError> {
        let mut cold_targets = Vec::new();
        if let Some(cb) = cold_hint {
            cold_targets.push(cb);
        }
        match pat {
            HirPattern::Wildcard => {
                self.terminate(TerminatorKind::Goto { target: match_bb }, span);
                Ok(())
            }
            HirPattern::Bind(local_id) => {
                let mid = self.mir_local(*local_id);
                let dst_ty = self.locals[mid.0 as usize].ty.clone();
                let dst_owns = self.locals[mid.0 as usize].needs_drop;
                let dst = Place::from_local(mid, dst_ty);
                let op = if dst_owns {
                    if place.projection.is_empty() {
                        self.set_drop_flag(place.local, false, span);
                    }
                    Operand::Move(place.clone())
                } else {
                    Operand::Copy(place.clone())
                };
                self.push_stmt(StatementKind::Assign(dst, Rvalue::Use(op)), span);
                if dst_owns {
                    self.set_drop_flag(mid, true, span);
                    if let Some(frame) = self.scope_stack.last_mut() {
                        frame.cleanups.push(MirCleanup::DropLocal(*local_id, mid));
                    }
                }
                self.terminate(TerminatorKind::Goto { target: match_bb }, span);
                Ok(())
            }
            HirPattern::BoolLit(b) => {
                let target_val = u128::from(*b);
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(place.clone()),
                        targets: vec![(target_val, match_bb)],
                        otherwise: fail_bb,
                        cold_targets,
                    },
                    span,
                );
                Ok(())
            }
            HirPattern::IntLit(n) => {
                let val_u128 = match place.ty.int_bits() {
                    Some(8) => (*n as u8) as u128,
                    Some(16) => (*n as u16) as u128,
                    Some(32) => (*n as u32) as u128,
                    Some(128) if place.ty.is_signed_int() => (*n as i128) as u128,
                    _ => (*n as u64) as u128,
                };
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(place.clone()),
                        targets: vec![(val_u128, match_bb)],
                        otherwise: fail_bb,
                        cold_targets,
                    },
                    span,
                );
                Ok(())
            }
            HirPattern::CharLit(ch) => {
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(place.clone()),
                        targets: vec![(*ch as u128, match_bb)],
                        otherwise: fail_bb,
                        cold_targets,
                    },
                    span,
                );
                Ok(())
            }
            HirPattern::Variant {
                enum_id,
                variant_idx,
                bindings,
            } => {
                let tag_tmp = self.new_raw_temp(Ty::I32, span);
                let tag_place = Place::from_local(tag_tmp, Ty::I32);
                self.push_stmt(
                    StatementKind::Assign(tag_place.clone(), Rvalue::Discriminant(place.clone())),
                    span,
                );
                let bind_bb = self.new_block(false);
                let mut v_cold = Vec::new();
                if cold_hint == Some(match_bb) {
                    v_cold.push(bind_bb);
                } else if cold_hint == Some(fail_bb) {
                    v_cold.push(fail_bb);
                }
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(tag_place),
                        targets: vec![(*variant_idx as u128, bind_bb)],
                        otherwise: fail_bb,
                        cold_targets: v_cold,
                    },
                    span,
                );
                self.cur_bb = bind_bb;
                let vfields = &self.hir.enums[*enum_id].variants[*variant_idx].fields;
                let any_drop_moved = bindings.iter().enumerate().any(|(fi, b)| {
                    b.is_some_and(|hid| {
                        let decl = &self.locals[self.mir_local(hid).0 as usize];
                        decl.needs_drop
                            || (decl.name.as_deref() == Some("__for_item")
                                && self.hir.ty_needs_drop(&vfields[fi].1))
                    })
                });
                if any_drop_moved && place.projection.is_empty() {
                    // Scrutinee payload moved into owned bindings: clear scrutinee drop flag so
                    // bound fields are dropped by the arm bindings (and any unbound drop fields below).
                    self.set_drop_flag(place.local, false, span);
                }
                for (fi, bind_opt) in bindings.iter().enumerate() {
                    let fty = vfields[fi].1.clone();
                    let mut src = place.clone();
                    src.projection.push(PlaceElem::Downcast(*variant_idx));
                    src.projection.push(PlaceElem::Field(fi));
                    src.ty = fty.clone();
                    if let Some(hid) = bind_opt {
                        let mid = self.mir_local(*hid);
                        let dst_owns = self.locals[mid.0 as usize].needs_drop;
                        let dst = Place::from_local(mid, fty.clone());
                        let op = if dst_owns {
                            Operand::Move(src)
                        } else {
                            Operand::Copy(src)
                        };
                        self.push_stmt(StatementKind::Assign(dst, Rvalue::Use(op)), span);
                        if dst_owns {
                            self.set_drop_flag(mid, true, span);
                            if let Some(frame) = self.scope_stack.last_mut() {
                                frame.cleanups.push(MirCleanup::DropLocal(*hid, mid));
                            }
                        }
                    } else if any_drop_moved && self.hir.ty_needs_drop(&fty) {
                        // Drop unbound drop-requiring sibling field when scrutinee flag was cleared.
                        self.emit_drop_place_uncond(src, span);
                    }
                }
                self.terminate(TerminatorKind::Goto { target: match_bb }, span);
                Ok(())
            }
            HirPattern::Tuple(sub_pats) => {
                let Ty::Tuple(elem_tys) = &place.ty else {
                    return Err(self.unsupported("Tuple pattern on non-Tuple scrutinee"));
                };
                if sub_pats.is_empty() {
                    self.terminate(TerminatorKind::Goto { target: match_bb }, span);
                    return Ok(());
                }
                let any_drop_moved = sub_pats.iter().any(|sp| self.pattern_moves_drop(sp));
                if any_drop_moved && place.projection.is_empty() {
                    self.set_drop_flag(place.local, false, span);
                }
                for (i, sub) in sub_pats.iter().enumerate() {
                    let is_last = i + 1 == sub_pats.len();
                    let next_step_bb = if is_last { match_bb } else { self.new_block(false) };
                    let mut elem_place = place.clone();
                    elem_place.projection.push(PlaceElem::TupleIndex(i));
                    elem_place.ty = elem_tys[i].clone();
                    if any_drop_moved
                        && matches!(sub, HirPattern::Wildcard)
                        && self.hir.ty_needs_drop(&elem_tys[i])
                    {
                        self.emit_drop_place_uncond(elem_place, span);
                        self.terminate(TerminatorKind::Goto { target: next_step_bb }, span);
                    } else {
                        self.lower_pattern_test(sub, &elem_place, next_step_bb, fail_bb, None, span)?;
                    }
                    if !is_last {
                        self.cur_bb = next_step_bb;
                    }
                }
                Ok(())
            }
        }
    }

    fn pattern_moves_drop(&self, pat: &HirPattern) -> bool {
        match pat {
            HirPattern::Bind(hid) => self.locals[self.mir_local(*hid).0 as usize].needs_drop,
            HirPattern::Variant { bindings, .. } => bindings
                .iter()
                .any(|b| b.is_some_and(|hid| self.locals[self.mir_local(hid).0 as usize].needs_drop)),
            HirPattern::Tuple(sub_pats) => sub_pats.iter().any(|sp| self.pattern_moves_drop(sp)),
            HirPattern::Wildcard
            | HirPattern::BoolLit(_)
            | HirPattern::IntLit(_)
            | HirPattern::CharLit(_) => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_try(
        &mut self,
        inner: &'a HirExpr,
        ok_variant: usize,
        err_variant: usize,
        ret_enum_id: usize,
        is_result: bool,
        partial_drops: &[(usize, Vec<Vec<usize>>)],
        ok_ty: &Ty,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let Ty::Enum(src_enum_id) = inner.ty else {
            return Err(self.unsupported("`?` on non-enum expression"));
        };
        let src_place = self.materialize_place(inner)?;
        let tag_tmp = self.new_raw_temp(Ty::I32, span);
        let tag_place = Place::from_local(tag_tmp, Ty::I32);
        self.push_stmt(
            StatementKind::Assign(tag_place.clone(), Rvalue::Discriminant(src_place.clone())),
            span,
        );

        let ok_bb = self.new_block(false);
        let err_bb = self.new_block(false);
        let cont_bb = self.new_block(false);

        self.terminate(
            TerminatorKind::SwitchInt {
                discr: Operand::Copy(tag_place),
                targets: vec![(ok_variant as u128, ok_bb)],
                otherwise: err_bb,
                cold_targets: vec![err_bb],
            },
            span,
        );

        // Err / None early return
        self.cur_bb = err_bb;
        let ret_ty = self.locals[RETURN_PLACE.0 as usize].ty.clone();
        let ret_place = Place::from_local(RETURN_PLACE, ret_ty);
        let err_operands = if is_result
            && !self.hir.enums[src_enum_id].variants[err_variant]
                .fields
                .is_empty()
        {
            let err_fty = self.hir.enums[src_enum_id].variants[err_variant].fields[0]
                .1
                .clone();
            if self.hir.ty_needs_drop(&err_fty) && src_place.projection.is_empty() {
                self.set_drop_flag(src_place.local, false, span);
            }
            let mut err_src = src_place.clone();
            err_src.projection.push(PlaceElem::Downcast(err_variant));
            err_src.projection.push(PlaceElem::Field(0));
            err_src.ty = err_fty.clone();
            vec![if self.hir.ty_needs_drop(&err_fty) {
                Operand::Move(err_src)
            } else {
                Operand::Copy(err_src)
            }]
        } else {
            Vec::new()
        };
        self.push_stmt(
            StatementKind::Assign(
                ret_place,
                Rvalue::Aggregate {
                    kind: AggregateKind::Enum {
                        enum_id: ret_enum_id,
                        variant_idx: err_variant,
                    },
                    operands: err_operands,
                },
            ),
            span,
        );
        let err_cond = if self.cur_ret_is_result {
            Some(Operand::Const(MirConst::Bool(true)))
        } else {
            None
        };
        self.emit_cleanups_from(0, err_cond, partial_drops, span)?;
        if !self.is_terminated() {
            self.terminate(TerminatorKind::Return, span);
        }

        // Ok / Some unwrap
        self.cur_bb = ok_bb;
        let out_op = if *ok_ty == Ty::Unit
            || self.hir.enums[src_enum_id].variants[ok_variant]
                .fields
                .is_empty()
        {
            Operand::Const(MirConst::Unit)
        } else {
            if self.hir.ty_needs_drop(ok_ty) && src_place.projection.is_empty() {
                self.set_drop_flag(src_place.local, false, span);
            }
            let mut ok_src = src_place;
            ok_src.projection.push(PlaceElem::Downcast(ok_variant));
            ok_src.projection.push(PlaceElem::Field(0));
            ok_src.ty = ok_ty.clone();
            let out_tmp = self.new_temp(ok_ty.clone(), span);
            let out_place = Place::from_local(out_tmp, ok_ty.clone());
            let op = if self.hir.ty_needs_drop(ok_ty) {
                Operand::Move(ok_src)
            } else {
                Operand::Copy(ok_src)
            };
            self.push_stmt(StatementKind::Assign(out_place.clone(), Rvalue::Use(op)), span);
            self.mark_temp_live(out_tmp, span);
            self.operand_for_temp(out_place)
        };
        self.terminate(TerminatorKind::Goto { target: cont_bb }, span);

        self.cur_bb = cont_bb;
        Ok(Some(out_op))
    }
}