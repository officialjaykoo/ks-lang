use ks_sema::{HirExpr, HirExprKind, HirMatchArm, HirPattern, Ty};
use ks_syntax::Span;

use crate::ir::*;

use super::{expr_has_cold_path, MirBuilder, MirCleanup, MirLowerError, MirScopeFrame};

impl<'a> MirBuilder<'a> {
    pub(super) fn lower_match(
        &mut self,
        scrutinee: &'a HirExpr,
        arms: &'a [HirMatchArm],
        res_ty: &Ty,
        to_return: bool,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let Some(mut scr_place) = self.try_materialize_place(scrutinee)? else {
            return Ok(None);
        };
        // The fields of an `@soa` element lie apart, so patterns look at a copy of its bits.
        if let HirExprKind::Place(p) = &scrutinee.kind
            && self.is_soa_element(p)
            && arms.iter().any(|a| matches!(a.pattern, HirPattern::Struct(_)))
        {
            let copy = Place::from_local(self.new_raw_temp(scrutinee.ty.clone(), span), scrutinee.ty.clone());
            self.push_stmt(StatementKind::Assign(copy.clone(), Rvalue::Use(Operand::Copy(scr_place))), span);
            scr_place = copy;
        }
        let merge_bb = self.new_block(false);
        let res_place = if *res_ty != Ty::Unit && !to_return {
            let tmp = self.new_temp(res_ty.clone(), span);
            Some(Place::from_local(tmp, res_ty.clone()))
        } else {
            None
        };
        let mut merge_reachable = false;
        // Then the variable is empty behind the `match`, whatever the arm takes.
        let is_moved = matches!(scrutinee.kind, HirExprKind::MoveLocal(_));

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

            self.lower_pattern_test(&arm.pattern, &scr_place, is_moved, arm_bb, next_bb, cold_hint, span)?;

            self.cur_bb = arm_bb;
            let val = if to_return {
                self.lower_to_return(&arm.body)?;
                None
            } else {
                self.lower_expr(&arm.body)?
            };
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

    /// Goes to `match_bb` with everything bound if the value matches, else to `fail_bb`. All tests
    /// come before the first binding, so a value that fails halfway is still whole for the next arm.
    #[allow(clippy::too_many_arguments)]
    fn lower_pattern_test(
        &mut self,
        pat: &HirPattern,
        place: &Place,
        is_moved: bool,
        match_bb: BasicBlockId,
        fail_bb: BasicBlockId,
        cold_hint: Option<BasicBlockId>,
        span: Span,
    ) -> Result<(), MirLowerError> {
        let mut tests = Vec::new();
        self.pattern_tests(pat, place, &mut tests)?;
        let splits = is_moved && self.hir.ty_needs_drop(&place.ty) || self.pattern_moves_drop(pat, &place.ty);
        let bind_bb = if tests.is_empty() || !(splits || pattern_binds(pat)) { None } else { Some(self.new_block(false)) };
        let count = tests.len();
        for (i, (tested, value)) in tests.into_iter().enumerate() {
            let is_last = i + 1 == count;
            let pass_bb = if is_last { bind_bb.unwrap_or(match_bb) } else { self.new_block(false) };
            let cold_targets = if cold_hint == Some(fail_bb) {
                vec![fail_bb]
            } else if is_last && cold_hint == Some(match_bb) {
                vec![pass_bb]
            } else {
                Vec::new()
            };
            let discr = if let Ty::Enum(_) = tested.ty {
                let tag = Place::from_local(self.new_raw_temp(Ty::I32, span), Ty::I32);
                self.push_stmt(StatementKind::Assign(tag.clone(), Rvalue::Discriminant(tested)), span);
                tag
            } else {
                tested
            };
            self.terminate(
                TerminatorKind::SwitchInt {
                    discr: Operand::Copy(discr),
                    targets: vec![(value, pass_bb)],
                    otherwise: fail_bb,
                    cold_targets,
                },
                span,
            );
            self.cur_bb = pass_bb;
        }
        if count == 0 || bind_bb.is_some() {
            if splits && place.projection.is_empty() {
                // The bindings own the parts now.
                self.set_drop_flag(place.local, false, span);
            }
            self.bind_pattern(pat, place, splits, span);
            self.terminate(TerminatorKind::Goto { target: match_bb }, span);
        }
        Ok(())
    }

    /// The places to compare and the value (for an enum: the variant) each must have, outer before
    /// inner.
    fn pattern_tests(
        &self,
        pat: &HirPattern,
        place: &Place,
        out: &mut Vec<(Place, u128)>,
    ) -> Result<(), MirLowerError> {
        match pat {
            HirPattern::Wildcard | HirPattern::Bind(_) => {}
            HirPattern::BoolLit(b) => out.push((place.clone(), u128::from(*b))),
            HirPattern::IntLit(n) => {
                let value = match place.ty.int_bits() {
                    Some(8) => (*n as u8) as u128,
                    Some(16) => (*n as u16) as u128,
                    Some(32) => (*n as u32) as u128,
                    Some(128) if place.ty.is_signed_int() => (*n as i128) as u128,
                    _ => (*n as u64) as u128,
                };
                out.push((place.clone(), value));
            }
            HirPattern::CharLit(ch) => out.push((place.clone(), *ch as u128)),
            HirPattern::Variant { variant_idx, .. } => out.push((place.clone(), *variant_idx as u128)),
            HirPattern::Tuple(_) if !matches!(place.ty, Ty::Tuple(_)) => {
                return Err(self.unsupported("Tuple pattern on non-Tuple scrutinee"));
            }
            HirPattern::Tuple(_) | HirPattern::Struct(_) => {}
        }
        for (sub, sub_place) in self.sub_patterns(pat, place) {
            self.pattern_tests(sub, &sub_place, out)?;
        }
        Ok(())
    }

    fn sub_patterns<'p>(&self, pat: &'p HirPattern, place: &Place) -> Vec<(&'p HirPattern, Place)> {
        let part = |elems: &[PlaceElem], ty: &Ty| {
            let mut p = place.clone();
            p.projection.extend(elems.iter().cloned());
            p.ty = ty.clone();
            p
        };
        match (pat, &place.ty) {
            (HirPattern::Variant { enum_id, variant_idx, fields }, _) => {
                let tys = &self.hir.enums[*enum_id].variants[*variant_idx].fields;
                (fields.iter().zip(tys).enumerate())
                    .map(|(i, (f, (_, ty)))| (f, part(&[PlaceElem::Downcast(*variant_idx), PlaceElem::Field(i)], ty)))
                    .collect()
            }
            (HirPattern::Struct(fields), Ty::Struct(sid)) => (fields.iter().zip(&self.hir.structs[*sid].fields).enumerate())
                .map(|(i, (f, (_, ty)))| (f, part(&[PlaceElem::Field(i)], ty)))
                .collect(),
            (HirPattern::Tuple(subs), Ty::Tuple(tys)) => (subs.iter().zip(tys).enumerate())
                .map(|(i, (s, ty))| (s, part(&[PlaceElem::TupleIndex(i)], ty)))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Binds the names of a pattern that matched. If the value is split up (`splits`), what the
    /// pattern does not take is dropped.
    fn bind_pattern(&mut self, pat: &HirPattern, place: &Place, splits: bool, span: Span) {
        if let HirPattern::Bind(local_id) = pat {
            let mid = self.mir_local(*local_id);
            let dst_owns = self.locals[mid.0 as usize].needs_drop;
            let dst = Place::from_local(mid, self.locals[mid.0 as usize].ty.clone());
            let op = if dst_owns { Operand::Move(place.clone()) } else { Operand::Copy(place.clone()) };
            self.push_stmt(StatementKind::Assign(dst, Rvalue::Use(op)), span);
            if dst_owns {
                self.set_drop_flag(mid, true, span);
                if let Some(frame) = self.scope_stack.last_mut() {
                    frame.cleanups.push(MirCleanup::DropLocal(*local_id, mid));
                }
            }
            return;
        }
        // Sema binds nothing inside a value whose type implements `Drop`.
        if splits && (matches!(pat, HirPattern::Wildcard) || self.has_own_drop(&place.ty)) {
            self.emit_drop_place_uncond(place.clone(), span);
            return;
        }
        for (sub, sub_place) in self.sub_patterns(pat, place) {
            self.bind_pattern(sub, &sub_place, splits, span);
        }
    }

    fn has_own_drop(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Struct(id) => self.hir.struct_drops.get(*id).is_some_and(|d| d.is_some()),
            Ty::Enum(id) => self.hir.enum_drops.get(*id).is_some_and(|d| d.is_some()),
            _ => false,
        }
    }

    /// Whether the pattern takes a part that needs dropping out of a value of type `ty`.
    fn pattern_moves_drop(&self, pat: &HirPattern, ty: &Ty) -> bool {
        if let HirPattern::Bind(hid) = pat {
            let decl = &self.locals[self.mir_local(*hid).0 as usize];
            return decl.needs_drop || (decl.name.as_deref() == Some("__for_item") && self.hir.ty_needs_drop(ty));
        }
        let place = Place::from_local(RETURN_PLACE, ty.clone());
        self.sub_patterns(pat, &place).iter().any(|(sub, part)| self.pattern_moves_drop(sub, &part.ty))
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
        let Some(src_place) = self.try_materialize_place(inner)? else {
            return Ok(None);
        };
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
        let src = &self.locals[src_place.local.0 as usize];
        let is_temp = src_place.projection.is_empty() && src.name.is_none() && !src.is_param_ptr;
        let err_operands = if is_result
            && !self.hir.enums[src_enum_id].variants[err_variant]
                .fields
                .is_empty()
        {
            let err_fty = self.hir.enums[src_enum_id].variants[err_variant].fields[0]
                .1
                .clone();
            // An error without a destructor leaves nothing to drop either.
            if self.hir.ty_needs_drop(&inner.ty) && (is_temp || self.hir.ty_needs_drop(&err_fty)) && src_place.projection.is_empty() {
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
        let result = StatementKind::Assign(
            ret_place,
            Rvalue::Aggregate {
                kind: AggregateKind::Enum { enum_id: ret_enum_id, variant_idx: err_variant },
                operands: err_operands,
            },
        );
        // Nothing changes a temporary while the scopes end, so the error can wait there. Then a local that
        // the function returns later may lie in the return place.
        let mut result = Some(result);
        if !is_temp && let Some(r) = result.take() {
            self.push_stmt(r, span);
        }
        let err_cond = if self.cur_ret_is_result {
            Some(Operand::Const(MirConst::Bool(true)))
        } else {
            None
        };
        self.emit_cleanups_from(0, err_cond, partial_drops, span)?;
        if !self.is_terminated() {
            if let Some(r) = result {
                self.push_stmt(r, span);
            }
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

fn pattern_binds(pat: &HirPattern) -> bool {
    match pat {
        HirPattern::Bind(_) => true,
        HirPattern::Variant { fields: subs, .. } | HirPattern::Tuple(subs) | HirPattern::Struct(subs) => {
            subs.iter().any(pattern_binds)
        }
        _ => false,
    }
}
