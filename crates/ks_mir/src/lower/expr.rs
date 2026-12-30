use ks_sema::{HirEnum, 
    arg_may_exit, arg_may_write, may_write, place_may_write, Builtin, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirPlace, HirPlaceKind, HirTerm,
    RcAccessKind, Ty,
};
use ks_syntax::{BinOp, ParamConv, Span};

use crate::ir::*;

use super::{
    block_has_cold_path, expr_has_cold_path, MirBuilder, MirCleanup, MirLowerError, MirScopeFrame,
};

impl<'a> MirBuilder<'a> {
    pub(super) fn lower_place(&mut self, place: &'a HirPlace) -> Result<Place, MirLowerError> {
        match &place.kind {
            HirPlaceKind::Local(id) => {
                let mid = self.mir_local(*id);
                Ok(Place::from_local(mid, place.ty.clone()))
            }
            HirPlaceKind::Field { base, field_idx } => {
                // Direct `@soa` `List[T]` field projection (`ps[i].f`).
                if let HirPlaceKind::Index {
                    base: list_place,
                    index,
                } = &base.kind
                    && let Ty::Struct(list_sid) = list_place.ty
                    && self.hir.structs[list_sid].soa_elem.is_some()
                {
                    let mut p = self.lower_place(list_place)?;
                    if may_write(index) {
                        self.hold_indices(&mut p, place.span);
                    }
                    p.projection.push(PlaceElem::Index(self.lower_index_local(index)?));
                    p.projection.push(PlaceElem::SoaField(*field_idx));
                    p.ty = place.ty.clone();
                    return Ok(p);
                }
                let mut p = self.lower_place(base)?;
                p.projection.push(PlaceElem::Field(*field_idx));
                p.ty = place.ty.clone();
                Ok(p)
            }
            HirPlaceKind::TupleIndex { base, index } => {
                let mut p = self.lower_place(base)?;
                p.projection.push(PlaceElem::TupleIndex(*index));
                p.ty = place.ty.clone();
                Ok(p)
            }
            HirPlaceKind::Index { base, index } => {
                let is_list_struct = matches!(
                    base.ty,
                    Ty::Struct(sid)
                        if self.hir.structs[sid].soa_elem.is_some()
                            || self.hir.is_list(sid)
                );
                if !is_list_struct
                    && !matches!(base.ty, Ty::Array { .. } | Ty::Slice(_) | Ty::SliceMut(_))
                {
                    return Err(self.unsupported("unsupported indexing base"));
                }
                let mut p = self.lower_place(base)?;
                if may_write(index) {
                    self.hold_indices(&mut p, place.span);
                }
                p.projection.push(PlaceElem::Index(self.lower_index_local(index)?));
                p.ty = place.ty.clone();
                Ok(p)
            }
            HirPlaceKind::Call { local, call } => {
                // A copy of the place would run the call twice.
                let at: *const HirExpr = &**call;
                if *self.place_calls.entry(*local).or_insert(at) != at {
                    return Err(self.unsupported("a place result that is evaluated twice"));
                }
                // The value stays where it is, and is dropped when the statement ends.
                if self.hir.ty_needs_drop(&place.ty) && place.ty == call.ty {
                    let held = self.materialize_place(call)?;
                    self.hir_to_mir_local[*local] = held.local;
                    return Ok(held);
                }
                let ptr = self.lower_expr(call)?.expect("a place call returns a pointer");
                let dst = Place::from_local(self.mir_local(*local), place.ty.clone());
                self.push_stmt(StatementKind::Assign(dst.clone(), Rvalue::Use(ptr)), call.span);
                Ok(dst)
            }
            HirPlaceKind::DerefCapture(base) => {
                let mut p = self.lower_place(base)?;
                p.projection.push(PlaceElem::DerefCapture);
                p.ty = place.ty.clone();
                Ok(p)
            }
        }
    }

    /// Lowers `expr` and writes its value to the return place. A large value is made there: a `match`,
    /// an `if` or a call would else have a temporary of its own, and LLVM keeps the copies out of it.
    pub(super) fn lower_to_return(&mut self, expr: &'a HirExpr) -> Result<(), MirLowerError> {
        let ret_ty = self.locals[RETURN_PLACE.0 as usize].ty.clone();
        if ret_ty.is_aggregate() && expr.ty == ret_ty {
            match &expr.kind {
                HirExprKind::Match { scrutinee, arms } => {
                    self.lower_match(scrutinee, arms, &expr.ty, true, expr.span)?;
                    return Ok(());
                }
                HirExprKind::If { cond, then_block, else_branch: Some(e) } => {
                    self.lower_if(cond, then_block, Some(e), &expr.ty, true, expr.span)?;
                    return Ok(());
                }
                HirExprKind::Block(b) => {
                    self.lower_block_inner(b, false, false, true)?;
                    return Ok(());
                }
                HirExprKind::Call { callee: HirCallee::Fn(_), .. } => {
                    self.call_to_return = true;
                    self.lower_expr(expr)?;
                    return Ok(());
                }
                _ => {}
            }
        }
        if let Some(op) = self.lower_expr(expr)?
            && !self.is_terminated()
        {
            let consumed = self.consume_operand(op, expr.span);
            let ret_place = Place::from_local(RETURN_PLACE, ret_ty);
            self.push_stmt(StatementKind::Assign(ret_place, Rvalue::Use(consumed)), expr.span);
        }
        Ok(())
    }

    pub(super) fn lower_expr(&mut self, expr: &'a HirExpr) -> Result<Option<Operand>, MirLowerError> {
        match &expr.kind {
            HirExprKind::IntLit(_)
            | HirExprKind::U8Lit(_)
            | HirExprKind::UsizeLit(_)
            | HirExprKind::IntVal(_)
            | HirExprKind::FloatLit(_)
            | HirExprKind::BoolLit(_)
            | HirExprKind::CharLit(_)
            | HirExprKind::StrLit(_)
            | HirExprKind::UnitLit => Ok(constant(expr, &self.hir.enums).map(Operand::Const)),
            HirExprKind::FnItemLit(id) => Ok(Some(Operand::Const(MirConst::FnItem(*id)))),
            HirExprKind::CFnPtr(id) => Ok(Some(Operand::Const(MirConst::CFnPtr(*id)))),
            HirExprKind::Place(p) => {
                let mp = self.lower_place(p)?;
                // Loaded now: a later operand may free what the pointer points at. The loan check
                // only protects values that are passed by pointer.
                if p.root_call().is_some()
                    && !expr.ty.is_aggregate()
                    && !self.hir.ty_needs_drop(&expr.ty)
                {
                    let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                    let dst = Place::from_local(tmp, expr.ty.clone());
                    let load = Rvalue::Use(Operand::Copy(mp));
                    self.push_stmt(StatementKind::Assign(dst.clone(), load), expr.span);
                    return Ok(Some(Operand::Copy(dst)));
                }
                Ok(Some(Operand::Copy(mp)))
            }
            HirExprKind::MoveLocal(id) => {
                let mid = self.mir_local(*id);
                self.set_drop_flag(mid, false, expr.span);
                Ok(Some(Operand::Move(Place::from_local(mid, expr.ty.clone()))))
            }
            HirExprKind::MoveField(p) => {
                let mp = self.lower_place(p)?;
                Ok(Some(Operand::Move(mp)))
            }
            HirExprKind::Unary { op, expr: inner } => {
                let Some(val) = self.lower_expr(inner)? else {
                    return Ok(None);
                };
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::UnaryOp {
                            op: *op,
                            operand: val,
                            relaxed: self.in_relaxed,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                if matches!(op, BinOp::And | BinOp::Or) {
                    return self.lower_short_circuit(*op, lhs, rhs, expr.span);
                }
                let Some(l) = self.lower_expr(lhs)? else {
                    return Ok(None);
                };
                let l = self.hold(l, lhs, may_write(rhs), false);
                let Some(r) = self.lower_expr(rhs)? else {
                    return Ok(None);
                };
                self.mark_range(expr.span, &[rhs]);
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::BinaryOp {
                            op: *op,
                            lhs: l,
                            rhs: r,
                            relaxed: self.in_relaxed,
                            nonzero: None,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::Cast {
                expr: inner,
                to,
                kind,
            } => {
                let Some(val) = self.lower_expr(inner)? else {
                    return Ok(None);
                };
                let tmp = self.new_raw_temp(to.clone(), expr.span);
                let dst = Place::from_local(tmp, to.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Cast {
                            kind: *kind,
                            operand: val,
                            to: to.clone(),
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::Block(b) => self.lower_block(b),
            HirExprKind::Relaxed(b) => {
                let prev = self.in_relaxed;
                self.in_relaxed = true;
                let res = self.lower_block(b);
                self.in_relaxed = prev;
                res
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self.lower_if(cond, then_block, else_branch.as_deref(), &expr.ty, false, expr.span),
            HirExprKind::Return {
                value,
                partial_drops,
            } => {
                if let Some(v) = value {
                    self.lower_to_return(v)?;
                } else {
                    let ret_place = Place::from_local(RETURN_PLACE, Ty::Unit);
                    self.push_stmt(
                        StatementKind::Assign(
                            ret_place,
                            Rvalue::Use(Operand::Const(MirConst::Unit)),
                        ),
                        expr.span,
                    );
                }
                if !self.is_terminated() {
                    let err_cond = if self.cur_ret_is_result {
                        Some(self.emit_return_place_is_err(expr.span))
                    } else {
                        None
                    };
                    self.emit_cleanups_from(0, err_cond, partial_drops, expr.span)?;
                }
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Return, expr.span);
                }
                Ok(None)
            }
            HirExprKind::Break { partial_drops } => {
                let target = self
                    .loop_stack
                    .last()
                    .ok_or_else(|| self.unsupported("break outside loop"))?
                    .break_bb;
                let loop_depth = self.nearest_loop_scope_depth();
                self.emit_cleanups_from(loop_depth, None, partial_drops, expr.span)?;
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target }, expr.span);
                }
                Ok(None)
            }
            HirExprKind::Continue { partial_drops } => {
                let target = self
                    .loop_stack
                    .last()
                    .ok_or_else(|| self.unsupported("continue outside loop"))?
                    .continue_bb;
                let loop_depth = self.nearest_loop_scope_depth();
                self.emit_cleanups_from(loop_depth, None, partial_drops, expr.span)?;
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target }, expr.span);
                }
                Ok(None)
            }
            HirExprKind::Call { callee, args } => {
                let to_return = std::mem::take(&mut self.call_to_return);
                if matches!(callee, HirCallee::Builtin(Builtin::Abort)) {
                    let reason = match args.first() {
                        Some(HirArg::Value(HirExpr { kind: HirExprKind::StrLit(s), .. })) => s.clone(),
                        _ => "a call that never returns has returned".into(),
                    };
                    self.terminate(TerminatorKind::Abort(reason), expr.span);
                    return Ok(None);
                }
                if matches!(callee, HirCallee::Builtin(Builtin::Cancels)) {
                    return Ok(Some(Operand::Const(MirConst::Bool(self.hir.cancels))));
                }
                if let (HirCallee::Builtin(Builtin::VariantOf(_)), [HirArg::Value(of)]) = (callee, args.as_slice()) {
                    let of = self.materialize_place(of)?;
                    let tag = Place::from_local(self.new_raw_temp(Ty::I32, expr.span), Ty::I32);
                    self.push_stmt(StatementKind::Assign(tag.clone(), Rvalue::Discriminant(of)), expr.span);
                    return Ok(Some(Operand::Copy(tag)));
                }
                let mir_callee = match callee {
                    HirCallee::Fn(id) => MirCallee::Fn(*id),
                    HirCallee::ExternFn(id) => MirCallee::ExternFn(*id),
                    HirCallee::Builtin(b) => MirCallee::Builtin(b.clone()),
                };
                let last_write = args.iter().rposition(arg_may_write);
                let last_exit = args.iter().rposition(arg_may_exit);
                let mut pending = Vec::new();
                let mut mir_args = Vec::with_capacity(args.len());
                for (i, a) in args.iter().enumerate() {
                    let later = last_write.is_some_and(|w| i < w);
                    match a {
                        HirArg::Value(e) => {
                            let Some(op) = self.lower_expr(e)? else {
                                return Ok(None);
                            };
                            let is_sink = matches!(callee, HirCallee::Fn(fid) if self.hir.functions[*fid].params[i].conv == ParamConv::Sink)
                                || matches!(
                                    (callee, i),
                                    (HirCallee::Builtin(Builtin::MemForget(_)), 0)
                                        | (HirCallee::Builtin(Builtin::PtrWrite(_)), 1)
                                        | (HirCallee::Builtin(Builtin::MemWrite(_)), 2)
                                        | (HirCallee::Builtin(Builtin::PtrWriteAt(_)), 2)
                                );
                            let final_op = if is_sink {
                                let exits = last_exit.is_some_and(|x| i < x);
                                self.take_operand(op, exits, &mut pending, e.span)
                            } else {
                                self.own_block_value(op, e)
                            };
                            let by_ptr = !is_sink && e.ty.is_aggregate();
                            mir_args.push(MirArg::Operand(self.hold(final_op, e, later, by_ptr)));
                        }
                        HirArg::Inout(p) => {
                            let place = self.lower_place(p)?;
                            mir_args.push(MirArg::Inout(self.hold_place(place, p, later, true)));
                        }
                    }
                }
                self.release(pending);
                if let HirCallee::Fn(f) = callee {
                    self.check_required(*f, args, &mir_args, expr.span)?;
                }
                let next_bb = self.new_block(false);
                let (dest, ret_tmp_opt) = if expr.ty == Ty::Unit {
                    (None, None)
                } else if to_return {
                    (Some(Place::from_local(RETURN_PLACE, expr.ty.clone())), None)
                } else {
                    let tmp = self.new_temp(expr.ty.clone(), expr.span);
                    let dst = Place::from_local(tmp, expr.ty.clone());
                    (Some(dst), Some(tmp))
                };
                self.terminate(
                    TerminatorKind::Call {
                        callee: mir_callee,
                        args: mir_args,
                        destination: dest.clone(),
                        target: Some(next_bb),
                        relaxed: self.in_relaxed,
                    },
                    expr.span,
                );
                self.cur_bb = next_bb;
                if let (Some(dst), Some(tmp)) = (dest, ret_tmp_opt) {
                    self.mark_temp_live(tmp, expr.span);
                    Ok(Some(self.operand_for_temp(dst)))
                } else {
                    Ok(Some(Operand::Const(MirConst::Unit)))
                }
            }
            HirExprKind::StructLit { struct_id, fields, order } => {
                let Some(ops) = self.lower_owned_operands(fields, order)? else {
                    return Ok(None);
                };
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Aggregate {
                            kind: AggregateKind::Struct(*struct_id),
                            operands: ops,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::TupleLit(elems) => {
                let Some(ops) = self.lower_owned_operands(elems, &[])? else {
                    return Ok(None);
                };
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Aggregate {
                            kind: AggregateKind::Tuple,
                            operands: ops,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::TupleIndex { base, index } => {
                let tuple = self.materialize_place(base)?;
                let mut part = tuple.clone();
                part.projection.push(PlaceElem::TupleIndex(*index));
                part.ty = expr.ty.clone();
                if !self.hir.ty_needs_drop(&expr.ty) {
                    return Ok(Some(Operand::Copy(part)));
                }
                // The part moves out of the tuple, which nothing else can use: the rest of it is dropped here.
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(StatementKind::Assign(dst.clone(), Rvalue::Use(Operand::Move(part))), expr.span);
                self.set_drop_flag(tuple.local, false, expr.span);
                self.emit_drop_place_excluding(&tuple, &[&[*index]], expr.span);
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::ArrayLit(elems) => {
                let Ty::Array { elem, .. } = &expr.ty else {
                    return Err(self.unsupported("non-Array ArrayLit"));
                };
                let ops = if let Some(MirConst::Aggregate { parts, .. }) = table_constant(expr, &self.hir.enums) {
                    parts.into_iter().map(Operand::Const).collect()
                } else if let Some(ops) = self.lower_owned_operands(elems, &[])? {
                    ops
                } else {
                    return Ok(None);
                };
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Aggregate {
                            kind: AggregateKind::Array((**elem).clone()),
                            operands: ops,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::ArrayFilled { value, len } => {
                let Some(op) = self.lower_expr(value)? else {
                    return Ok(None);
                };
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(dst.clone(), Rvalue::Repeat { operand: op, len: *len }),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::EnumLit {
                enum_id,
                variant_idx,
                fields,
                order,
            } => {
                let Some(ops) = self.lower_owned_operands(fields, order)? else {
                    return Ok(None);
                };
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Aggregate {
                            kind: AggregateKind::Enum {
                                enum_id: *enum_id,
                                variant_idx: *variant_idx,
                            },
                            operands: ops,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::TryCast {
                expr: inner,
                to,
                option_enum_id,
            } => {
                let Some(val) = self.lower_expr(inner)? else {
                    return Ok(None);
                };
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::TryCast {
                            operand: val,
                            to: to.clone(),
                            option_enum_id: *option_enum_id,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::Slice { base, start, end } => {
                let bounds: Vec<&HirExpr> = start.as_deref().into_iter().chain(end.as_deref()).collect();
                self.mark_range(expr.span, &bounds);
                let end_writes = end.as_deref().is_some_and(may_write);
                let later = end_writes || start.as_deref().is_some_and(may_write);
                let mir_base = if matches!(base.ty, Ty::Array { .. }) {
                    let place = self.materialize_place(base)?;
                    MirSliceBase::Place(self.hold_operand_place(place, base, later, false))
                } else if matches!(base.ty, Ty::Slice(_) | Ty::SliceMut(_) | Ty::Str) {
                    let Some(op) = self.lower_expr(base)? else {
                        return Ok(None);
                    };
                    MirSliceBase::Operand(self.hold(op, base, later, false))
                } else {
                    return Err(self.unsupported("container slice base (scheduled for MIR Chunk 4+)"));
                };
                let s_op = match start {
                    Some(se) => match self.lower_expr(se)? {
                        Some(op) => Some(self.hold(op, se, end_writes, false)),
                        None => return Ok(None),
                    },
                    None => None,
                };
                let e_op = match end {
                    Some(ee) => match self.lower_expr(ee)? {
                        Some(op) => Some(op),
                        None => return Ok(None),
                    },
                    None => None,
                };
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Slice {
                            base: mir_base,
                            start: s_op,
                            end: e_op,
                            unchecked: None,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::Match { scrutinee, arms } => {
                self.lower_match(scrutinee, arms, &expr.ty, false, expr.span)
            }
            HirExprKind::Try {
                expr: inner,
                ok_variant,
                err_variant,
                ret_enum_id,
                is_result,
                partial_drops,
            } => self.lower_try(
                inner,
                *ok_variant,
                *err_variant,
                *ret_enum_id,
                *is_result,
                partial_drops,
                &expr.ty,
                expr.span,
            ),
            HirExprKind::AddrOfLocal(lid) => {
                let mid = self.mir_local(*lid);
                let lty = self.locals[mid.0 as usize].ty.clone();
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                let mutable = matches!(expr.ty, Ty::CapturePtr { mutable: true, .. });
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Ref {
                            place: Place::from_local(mid, lty),
                            mutable,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::AddrOf(p) => {
                let place = self.lower_place(p)?;
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                let mutable = matches!(expr.ty, Ty::CapturePtr { mutable: true, .. });
                self.push_stmt(
                    StatementKind::Assign(dst.clone(), Rvalue::Ref { place, mutable }),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::ClosureLit { closure_id, fields } => {
                let Some(ops) = self.lower_owned_operands(fields, &[])? else {
                    return Ok(None);
                };
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Aggregate {
                            kind: AggregateKind::Closure(*closure_id),
                            operands: ops,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::BoxClosure {
                closure_id,
                closure_expr,
            } => {
                let Some(env_op) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                let env = self.consume_operand(env_op, closure_expr.span);
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::BoxClosure {
                            closure_id: *closure_id,
                            env,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::CallBoxedFn { callee, args } => {
                let Some(callee_op) = self.lower_expr(callee)? else {
                    return Ok(None);
                };
                let last_write = args.iter().rposition(may_write);
                let callee_op = self.hold(callee_op, callee, last_write.is_some(), callee.ty.is_aggregate());
                let mut mir_args = Vec::with_capacity(args.len());
                for (i, a) in args.iter().enumerate() {
                    let Some(op) = self.lower_expr(a)? else {
                        return Ok(None);
                    };
                    let later = last_write.is_some_and(|w| i < w);
                    mir_args.push(MirArg::Operand(self.hold(op, a, later, a.ty.is_aggregate())));
                }
                self.emit_special_call(MirCallee::BoxedFn(callee_op), mir_args, &expr.ty, expr.span)
            }
            HirExprKind::MutElemAccess {
                elem_expr,
                closure_id,
                closure_expr,
            } => {
                let Some(guard) = self.lower_expr(elem_expr)? else {
                    return Ok(None);
                };
                let guard = self.hold(guard, elem_expr, may_write(closure_expr), elem_expr.ty.is_aggregate());
                let Some(env) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                self.emit_special_call(
                    MirCallee::MutElemAccess {
                        guard,
                        closure_id: *closure_id,
                        env,
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::RcAccess {
                rc_expr,
                kind,
                closure_id,
                closure_expr,
                inner_ty,
            } => {
                let rc = match kind {
                    RcAccessKind::WithRef => {
                        let Some(op) = self.lower_expr(rc_expr)? else {
                            return Ok(None);
                        };
                        let by_ptr = rc_expr.ty.is_aggregate();
                        MirRcTarget::Operand(self.hold(op, rc_expr, may_write(closure_expr), by_ptr))
                    }
                    RcAccessKind::GetMut { .. } | RcAccessKind::MakeMut { .. } => {
                        let place = self.materialize_place(rc_expr)?;
                        MirRcTarget::Place(self.hold_operand_place(place, rc_expr, may_write(closure_expr), true))
                    }
                };
                let Some(env) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                self.emit_special_call(
                    MirCallee::RcAccess {
                        rc,
                        kind: kind.clone(),
                        closure_id: *closure_id,
                        env,
                        inner_ty: inner_ty.clone(),
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::AddrAccess {
                addr_expr,
                closure_id,
                closure_expr,
                inner_ty,
                option_enum_id,
            } => {
                let Some(addr) = self.lower_expr(addr_expr)? else {
                    return Ok(None);
                };
                let addr = self.hold(addr, addr_expr, may_write(closure_expr), false);
                let Some(env) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                self.emit_special_call(
                    MirCallee::AddrAccess {
                        addr,
                        closure_id: *closure_id,
                        env,
                        inner_ty: inner_ty.clone(),
                        option_enum_id: *option_enum_id,
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::ThreadSpawn {
                closure_id,
                closure_expr,
                handle_struct_id,
                ret_ty,
            } => {
                let Some(env_op) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                let env = self.consume_operand(env_op, closure_expr.span);
                self.emit_special_call(
                    MirCallee::ThreadSpawn {
                        closure_id: *closure_id,
                        env,
                        handle_struct_id: *handle_struct_id,
                        ret_ty: ret_ty.clone(),
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::ScopeSpawn {
                scope_expr,
                push_fn_id,
                closure_id,
                closure_expr,
            } => {
                let scope = self.materialize_place(scope_expr)?;
                let scope = self.hold_operand_place(scope, scope_expr, may_write(closure_expr), true);
                let Some(env_op) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                let env = self.consume_operand(env_op, closure_expr.span);
                self.emit_special_call(
                    MirCallee::ScopeSpawn {
                        scope,
                        push_fn_id: *push_fn_id,
                        closure_id: *closure_id,
                        env,
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::TaskGroupSpawn {
                group_expr,
                closure_id,
                closure_expr,
            } => {
                let Some(group) = self.lower_expr(group_expr)? else {
                    return Ok(None);
                };
                let group = self.hold(group, group_expr, may_write(closure_expr), group_expr.ty.is_aggregate());
                let Some(env_op) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                let env = self.consume_operand(env_op, closure_expr.span);
                self.emit_special_call(
                    MirCallee::TaskGroupSpawn {
                        group,
                        closure_id: *closure_id,
                        env,
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::SimdOp { op, args } => {
                let last_write = args.iter().rposition(may_write);
                let mut mir_args = Vec::with_capacity(args.len());
                for (i, a) in args.iter().enumerate() {
                    let Some(v) = self.lower_expr(a)? else {
                        return Ok(None);
                    };
                    mir_args.push(self.hold(v, a, last_write.is_some_and(|w| i < w), false));
                }
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::SimdOp {
                            op: op.clone(),
                            args: mir_args,
                            relaxed: self.in_relaxed,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::SimdLoad {
                src,
                idx,
                unchecked,
                elem,
                len,
            } => {
                self.mark_range(expr.span, &[idx]);
                let mir_src = if matches!(src.ty, Ty::Slice(_) | Ty::SliceMut(_)) {
                    let Some(op) = self.lower_expr(src)? else {
                        return Ok(None);
                    };
                    MirSliceBase::Operand(self.hold(op, src, may_write(idx), false))
                } else {
                    let place = self.materialize_place(src)?;
                    MirSliceBase::Place(self.hold_operand_place(place, src, may_write(idx), false))
                };
                let Some(idx_op) = self.lower_expr(idx)? else {
                    return Ok(None);
                };
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::SimdLoad {
                            src: mir_src,
                            idx: idx_op,
                            unchecked: unchecked.then_some(Why::Unsafe),
                            elem: elem.clone(),
                            len: *len,
                            align: simd_elem_align(elem),
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::SimdStore {
                vec,
                dst_place,
                idx,
                unchecked,
                elem,
                len,
            } => {
                self.mark_range(expr.span, &[idx]);
                let Some(vec_op) = self.lower_expr(vec)? else {
                    return Ok(None);
                };
                let vec_op = self.hold(vec_op, vec, place_may_write(dst_place) || may_write(idx), false);
                let dst = self.lower_place(dst_place)?;
                let dst = self.hold_place(dst, dst_place, may_write(idx), true);
                let Some(idx_op) = self.lower_expr(idx)? else {
                    return Ok(None);
                };
                self.push_stmt(
                    StatementKind::SimdStore {
                        vec: vec_op,
                        dst,
                        idx: idx_op,
                        unchecked: unchecked.then_some(Why::Unsafe),
                        elem: elem.clone(),
                        len: *len,
                        align: simd_elem_align(elem),
                    },
                    expr.span,
                );
                Ok(Some(Operand::Const(MirConst::Unit)))
            }
            HirExprKind::ParFor {
                start,
                end,
                grain,
                env_struct_id,
                env_fields,
                kernel_fn_id,
                reduce_init,
                combine_fn_id,
                acc_ty,
                ..
            } => {
                let init_writes = reduce_init.as_deref().is_some_and(may_write);
                let fields_write = init_writes || env_fields.iter().any(may_write);
                let grain_writes = fields_write || grain.as_deref().is_some_and(may_write);
                let Some(start_op) = self.lower_expr(start)? else {
                    return Ok(None);
                };
                let start_op = self.hold(start_op, start, grain_writes || may_write(end), false);
                let Some(end_op) = self.lower_expr(end)? else {
                    return Ok(None);
                };
                let end_op = self.hold(end_op, end, grain_writes, false);
                let grain_op = match grain {
                    Some(g) => match self.lower_expr(g)? {
                        Some(op) => self.hold(op, g, fields_write, false),
                        None => return Ok(None),
                    },
                    None => Operand::Const(MirConst::Int { val: DEFAULT_GRAIN, ty: Ty::I64 }),
                };
                let Some(mut mir_fields) = self.lower_owned_operands(env_fields, &[])? else {
                    return Ok(None);
                };
                for (op, f) in mir_fields.iter_mut().zip(env_fields) {
                    *op = self.hold(op.clone(), f, init_writes, false);
                }
                // An environment without captures has one field that nothing reads.
                if self.hir.structs[*env_struct_id].fields.iter().all(|(n, _)| n == "_dummy") {
                    mir_fields.clear();
                }
                let reduce = match (reduce_init, combine_fn_id, acc_ty) {
                    (Some(ri), Some(combine_fn_id), Some(ty)) => match self.lower_expr(ri)? {
                        Some(op) => Some(ParReduce {
                            init: self.consume_operand(op, ri.span),
                            combine_fn_id: *combine_fn_id,
                            ty: ty.clone(),
                        }),
                        None => return Ok(None),
                    },
                    _ => None,
                };
                self.emit_special_call(
                    MirCallee::ParFor {
                        start: start_op,
                        end: end_op,
                        grain: grain_op,
                        env_struct_id: *env_struct_id,
                        env_fields: mir_fields,
                        kernel_fn_id: *kernel_fn_id,
                        reduce,
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::VectorFor {
                var_local,
                start,
                end,
                width,
                body,
            } => self.lower_vector_for(*var_local, start, end, *width, body, expr.span),
        }
    }

    /// The value of a condition that depends on `Builtin::Cancels`. What only canceling needs is left out here,
    /// before a wait keeps it in its frame.
    fn known(&self, cond: &HirExpr) -> Option<bool> {
        match &cond.kind {
            HirExprKind::Call { callee: HirCallee::Builtin(Builtin::Cancels), .. } => Some(self.hir.cancels),
            HirExprKind::Binary { op: BinOp::And, lhs, rhs } => match self.known(lhs)? {
                true => self.known(rhs),
                false => Some(false),
            },
            _ => None,
        }
    }

    fn lower_short_circuit(
        &mut self,
        op: BinOp,
        lhs: &'a HirExpr,
        rhs: &'a HirExpr,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        match (op, self.known(lhs)) {
            (BinOp::And, Some(true)) => return self.lower_expr(rhs),
            (BinOp::And, Some(false)) => return Ok(Some(Operand::Const(MirConst::Bool(false)))),
            _ => {}
        }
        let Some(l) = self.lower_expr(lhs)? else {
            return Ok(None);
        };
        let res_tmp = self.new_raw_temp(Ty::Bool, span);
        let res_place = Place::from_local(res_tmp, Ty::Bool);

        // `x == A || x == B`: evaluate the pure right side eagerly and emit a plain `and`/`or`.
        // As control flow, LLVM turns such chains into a raw switch that merges with nearby
        // compares of `x` and ends up as an indirect jump instead of a mask/lookup table.
        if is_const_compare(rhs) {
            let Some(r) = self.lower_expr(rhs)? else {
                return Ok(None);
            };
            let bit_op = if op == BinOp::And { BinOp::BitAnd } else { BinOp::BitOr };
            self.push_stmt(
                StatementKind::Assign(
                    res_place.clone(),
                    Rvalue::BinaryOp {
                        op: bit_op,
                        lhs: l,
                        rhs: r,
                        relaxed: false,
                        nonzero: None,
                    },
                ),
                span,
            );
            return Ok(Some(Operand::Copy(res_place)));
        }

        let eval_rhs_bb = self.new_block(false);
        let short_bb = self.new_block(false);
        let merge_bb = self.new_block(false);

        let (short_val, targets, otherwise) = if op == BinOp::And {
            (false, vec![(1u128, eval_rhs_bb)], short_bb)
        } else {
            (true, vec![(1u128, short_bb)], eval_rhs_bb)
        };

        self.terminate(
            TerminatorKind::SwitchInt {
                discr: l,
                targets,
                otherwise,
                cold_targets: Vec::new(),
            },
            span,
        );

        self.cur_bb = short_bb;
        self.push_stmt(
            StatementKind::Assign(
                res_place.clone(),
                Rvalue::Use(Operand::Const(MirConst::Bool(short_val))),
            ),
            span,
        );
        self.terminate(TerminatorKind::Goto { target: merge_bb }, span);

        self.cur_bb = eval_rhs_bb;
        let rhs_depth = self.scope_stack.len();
        self.scope_stack.push(MirScopeFrame {
            is_loop_body: false,
            cleanups: Vec::new(),
        });
        let r_opt = self.lower_expr(rhs)?;
        if !self.is_terminated() {
            if let Some(r) = r_opt {
                self.push_stmt(
                    StatementKind::Assign(res_place.clone(), Rvalue::Use(r)),
                    rhs.span,
                );
            }
            self.emit_cleanups_from(rhs_depth, None, &[], rhs.span)?;
        }
        self.scope_stack.pop();
        if !self.is_terminated() {
            self.terminate(TerminatorKind::Goto { target: merge_bb }, rhs.span);
        }

        self.cur_bb = merge_bb;
        Ok(Some(Operand::Copy(res_place)))
    }

    fn lower_if(
        &mut self,
        cond: &'a HirExpr,
        then_block: &'a HirBlock,
        else_branch: Option<&'a HirExpr>,
        res_ty: &Ty,
        to_return: bool,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        match (self.known(cond), else_branch) {
            (Some(true), _) => return self.lower_block_inner(then_block, false, false, to_return),
            (Some(false), None) => return Ok(None),
            (Some(false), Some(e)) if to_return => return self.lower_to_return(e).map(|()| None),
            (Some(false), Some(e)) => return self.lower_expr(e),
            (None, _) => {}
        }
        let Some(c) = self.lower_expr(cond)? else {
            return Ok(None);
        };
        let then_bb = self.new_block(false);
        let else_bb = self.new_block(false);
        let merge_bb = self.new_block(false);

        let mut cold_targets = Vec::new();
        let then_cold = block_has_cold_path(then_block);
        let else_cold = else_branch.is_some_and(expr_has_cold_path);
        if then_cold && !else_cold {
            cold_targets.push(then_bb);
        } else if else_cold && !then_cold {
            cold_targets.push(else_bb);
        }

        let res_place = if *res_ty != Ty::Unit && !to_return {
            let tmp = self.new_temp(res_ty.clone(), span);
            Some(Place::from_local(tmp, res_ty.clone()))
        } else {
            None
        };

        self.terminate(
            TerminatorKind::SwitchInt {
                discr: c,
                targets: vec![(1, then_bb)],
                otherwise: else_bb,
                cold_targets,
            },
            span,
        );

        let mut merge_reachable = false;

        self.cur_bb = then_bb;
        let tv = self.lower_block_inner(then_block, false, false, to_return)?;
        if !self.is_terminated() {
            if let (Some(dst), Some(v)) = (&res_place, tv) {
                let consumed = self.consume_operand(v, span);
                self.push_stmt(
                    StatementKind::Assign(dst.clone(), Rvalue::Use(consumed)),
                    span,
                );
                self.set_drop_flag(dst.local, true, span);
            }
            self.terminate(TerminatorKind::Goto { target: merge_bb }, span);
            merge_reachable = true;
        }

        self.cur_bb = else_bb;
        if let Some(eb) = else_branch {
            let ev = if to_return {
                self.lower_to_return(eb)?;
                None
            } else {
                self.lower_expr(eb)?
            };
            if !self.is_terminated() {
                if let (Some(dst), Some(v)) = (&res_place, ev) {
                    let consumed = self.consume_operand(v, eb.span);
                    self.push_stmt(
                        StatementKind::Assign(dst.clone(), Rvalue::Use(consumed)),
                        eb.span,
                    );
                    self.set_drop_flag(dst.local, true, eb.span);
                }
                self.terminate(TerminatorKind::Goto { target: merge_bb }, eb.span);
                merge_reachable = true;
            }
        } else {
            self.terminate(TerminatorKind::Goto { target: merge_bb }, span);
            merge_reachable = true;
        }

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

    fn emit_special_call(
        &mut self,
        callee: MirCallee,
        args: Vec<MirArg>,
        ret_ty: &Ty,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let next_bb = self.new_block(false);
        let (dest, ret_tmp_opt) = if *ret_ty == Ty::Unit {
            (None, None)
        } else {
            let tmp = self.new_temp(ret_ty.clone(), span);
            let dst = Place::from_local(tmp, ret_ty.clone());
            (Some(dst), Some(tmp))
        };
        self.terminate(
            TerminatorKind::Call {
                callee,
                args,
                destination: dest.clone(),
                target: Some(next_bb),
                relaxed: self.in_relaxed,
            },
            span,
        );
        self.cur_bb = next_bb;
        if let (Some(dst), Some(tmp)) = (dest, ret_tmp_opt) {
            self.mark_temp_live(tmp, span);
            Ok(Some(self.operand_for_temp(dst)))
        } else {
            Ok(Some(Operand::Const(MirConst::Unit)))
        }
    }

    /// Checks before a call what the program marks with `checked`, and what the callee requires if
    /// it is in std. The rest has to be proven. `bounds` drops the checks that can be, too.
    fn check_required(
        &mut self,
        callee: usize,
        args: &[HirArg],
        values: &[MirArg],
        span: Span,
    ) -> Result<(), MirLowerError> {
        let hir = self.hir;
        let in_std = hir.functions[callee].mod_idx.is_none();
        for (requires, r) in hir.requires.get(&callee).into_iter().flatten().enumerate() {
            let is_marked = |(i, a): (usize, &HirArg)| matches!(a, HirArg::Value(e) if r.is_about(i) && self.is_checked(e));
            let is_meant = args.iter().enumerate().any(is_marked);
            if !in_std && !is_meant {
                continue;
            }
            for (fact, f) in r.facts.iter().enumerate() {
                let number = |n: i128| Operand::Const(MirConst::UInt { val: n as u128, ty: Ty::Usize });
                let compare = |op, lhs, rhs| Rvalue::BinaryOp { op, lhs, rhs, relaxed: false, nonzero: None };
                let condition = match f.comparison() {
                    // `n != 0`
                    Some((Some(a), None)) if a.is_zero => {
                        let n = self.required_number(a, values, span)?;
                        let zero = Operand::Const(super::vec_for::int_const(0, n.ty()));
                        compare(BinOp::Ne, n, zero)
                    }
                    Some((Some(a), Some(b))) => {
                        let op = if f.max < 0 { BinOp::Lt } else { BinOp::Le };
                        compare(op, self.required_number(a, values, span)?, self.required_number(b, values, span)?)
                    }
                    Some((Some(a), None)) => compare(BinOp::Le, self.required_number(a, values, span)?, number(f.max)),
                    Some((None, Some(b))) => compare(BinOp::Ge, self.required_number(b, values, span)?, number(-f.max)),
                    Some((None, None)) => unreachable!("a comparison of something"),
                    None => {
                        let term = |(t, factor): &(HirTerm, i64)| Ok((self.required_number(t, values, span)?, *factor));
                        Rvalue::AtMost { terms: f.terms.iter().map(term).collect::<Result<_, MirLowerError>>()?, max: f.max }
                    }
                };
                let holds = self.new_raw_temp(Ty::Bool, span);
                let place = Place::from_local(holds, Ty::Bool);
                self.push_stmt(StatementKind::Assign(place.clone(), condition), span);
                self.call_checks.insert(holds, CallCheck { callee, requires, fact, is_meant });
                let (next, stop) = (self.new_block(false), self.new_block(false));
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(place),
                        targets: vec![(1, next)],
                        otherwise: stop,
                        cold_targets: vec![stop],
                    },
                    span,
                );
                self.cur_bb = stop;
                self.terminate(TerminatorKind::Abort(format!("this call requires `{}`", r.text)), span);
                self.cur_bb = next;
            }
        }
        Ok(())
    }

    /// The value of `term`, for a call with `args`.
    fn required_number(&mut self, term: &HirTerm, args: &[MirArg], span: Span) -> Result<Operand, MirLowerError> {
        let mut place = match &args[term.param] {
            MirArg::Operand(op @ Operand::Const(_)) if term.fields.is_empty() && !term.is_len => return Ok(op.clone()),
            MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) | MirArg::Inout(p) => p.clone(),
            // Something in a constant, as the length of a literal text.
            MirArg::Operand(op @ Operand::Const(_)) => {
                let whole = Place::from_local(self.new_raw_temp(op.ty().clone(), span), op.ty().clone());
                self.push_stmt(StatementKind::Assign(whole.clone(), Rvalue::Use(op.clone())), span);
                whole
            }
        };
        for f in &term.fields {
            let Ty::Struct(id) = place.ty else {
                return Err(self.unsupported("a check of a field of something that has none"));
            };
            place.projection.push(PlaceElem::Field(*f));
            place.ty = self.hir.structs[id].fields[*f].1.clone();
        }
        if !term.is_len {
            return Ok(Operand::Copy(place));
        }
        let len = Place::from_local(self.new_raw_temp(Ty::Usize, span), Ty::Usize);
        self.push_stmt(StatementKind::Assign(len.clone(), Rvalue::ContainerLen(place)), span);
        Ok(Operand::Copy(len))
    }

    fn lower_index_local(&mut self, index: &'a HirExpr) -> Result<LocalId, MirLowerError> {
        let idx_op = self
            .lower_expr(index)?
            .ok_or_else(|| self.unsupported("diverging index expression"))?;
        // A marked index gets its own local: another access may have the same one without a mark.
        let marked = self.is_checked(index);
        let idx_local = match idx_op {
            Operand::Copy(ip) | Operand::Move(ip) if ip.projection.is_empty() && !marked => ip.local,
            other => {
                let tmp = self.new_raw_temp(index.ty.clone(), index.span);
                self.push_stmt(
                    StatementKind::Assign(
                        Place::from_local(tmp, index.ty.clone()),
                        Rvalue::Use(other),
                    ),
                    index.span,
                );
                tmp
            }
        };
        if marked {
            self.checked_indices.insert(idx_local);
        }
        Ok(idx_local)
    }

    pub(super) fn materialize_place(&mut self, expr: &'a HirExpr) -> Result<Place, MirLowerError> {
        self.try_materialize_place(expr)?
            .ok_or_else(|| self.unsupported("diverging expression in place context"))
    }

    /// What a block gives away, for something that only looks at it. If it moved out of a variable outside of the block, or out of
    /// a part of one, nothing else would drop it.
    fn own_block_value(&mut self, op: Operand, e: &HirExpr) -> Operand {
        let Operand::Move(p) = &op else { return op };
        let is_block = matches!(e.kind, HirExprKind::Block(_) | HirExprKind::Relaxed(_));
        let has_owner = p.projection.is_empty()
            && self.scope_stack.iter().flat_map(|f| &f.cleanups).any(|c| matches!(c, MirCleanup::DropTemp(id) if *id == p.local));
        if !is_block || has_owner || self.is_terminated() || !self.hir.ty_needs_drop(&p.ty) {
            return op;
        }
        let tmp = self.new_temp(p.ty.clone(), e.span);
        let dst = Place::from_local(tmp, p.ty.clone());
        self.push_stmt(StatementKind::Assign(dst.clone(), Rvalue::Use(op)), e.span);
        self.mark_temp_live(tmp, e.span);
        Operand::Move(dst)
    }

    /// `None` if the control flow ends in `expr`.
    pub(super) fn try_materialize_place(&mut self, expr: &'a HirExpr) -> Result<Option<Place>, MirLowerError> {
        if let HirExprKind::Place(p) = &expr.kind {
            return self.lower_place(p).map(Some);
        }
        let Some(op) = self.lower_expr(expr)? else {
            return Ok(None);
        };
        let op = self.own_block_value(op, expr);
        if let Operand::Move(ref p) | Operand::Copy(ref p) = op
            && p.projection.is_empty()
        {
            return Ok(Some(p.clone()));
        }
        let tmp = self.new_temp(expr.ty.clone(), expr.span);
        let dst = Place::from_local(tmp, expr.ty.clone());
        let consumed = self.consume_operand(op, expr.span);
        self.push_stmt(
            StatementKind::Assign(dst.clone(), Rvalue::Use(consumed)),
            expr.span,
        );
        self.mark_temp_live(tmp, expr.span);
        Ok(Some(dst))
    }
}

/// `true` for an integer/bool/char comparison of a plain local with a literal: it cannot trap,
/// has no side effects, and costs one instruction, so it may run even when `&&`/`||` skips it.
fn is_const_compare(e: &HirExpr) -> bool {
    let HirExprKind::Binary { op, lhs, rhs } = &e.kind else {
        return false;
    };
    let is_cmp = matches!(
        op,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
    );
    let scalar = lhs.ty.is_int() || matches!(lhs.ty, Ty::Bool | Ty::Char);
    is_cmp
        && scalar
        && ((is_plain_local(lhs) && is_scalar_lit(rhs))
            || (is_scalar_lit(lhs) && is_plain_local(rhs)))
}

fn is_plain_local(e: &HirExpr) -> bool {
    matches!(&e.kind, HirExprKind::Place(p) if matches!(p.kind, HirPlaceKind::Local(_)))
}

fn is_scalar_lit(e: &HirExpr) -> bool {
    matches!(
        e.kind,
        HirExprKind::IntLit(_)
            | HirExprKind::U8Lit(_)
            | HirExprKind::UsizeLit(_)
            | HirExprKind::IntVal(_)
            | HirExprKind::BoolLit(_)
            | HirExprKind::CharLit(_)
    )
}

/// The value of a literal, of a variant of an enum whose variants have no fields, or of a struct, tuple
/// or array made only of those.
fn constant(e: &HirExpr, enums: &[HirEnum]) -> Option<MirConst> {
    let ty = e.ty.clone();
    let parts = |of: &[HirExpr]| of.iter().map(|e| constant(e, enums)).collect::<Option<Vec<_>>>();
    Some(match &e.kind {
        HirExprKind::IntLit(v) => MirConst::Int { val: *v as i128, ty },
        HirExprKind::U8Lit(v) => MirConst::UInt { val: *v as u128, ty: Ty::U8 },
        HirExprKind::UsizeLit(v) => MirConst::UInt { val: *v as u128, ty: Ty::Usize },
        HirExprKind::IntVal(v) if ty.is_signed_int() => MirConst::Int { val: *v as i128, ty },
        HirExprKind::IntVal(v) => MirConst::UInt { val: *v, ty },
        HirExprKind::FloatLit(f) => {
            let bits = if ty == Ty::F32 { (*f as f32).to_bits() as u64 } else { f.to_bits() };
            MirConst::Float { bits, ty }
        }
        HirExprKind::BoolLit(b) => MirConst::Bool(*b),
        HirExprKind::CharLit(c) => MirConst::Char(*c),
        HirExprKind::StrLit(s) => MirConst::Str(s.clone()),
        HirExprKind::UnitLit => MirConst::Unit,
        HirExprKind::StructLit { struct_id, fields, .. } => {
            MirConst::Aggregate { kind: AggregateKind::Struct(*struct_id), parts: parts(fields)?, ty }
        }
        HirExprKind::EnumLit { enum_id, variant_idx, .. } if enums[*enum_id].variants.iter().all(|v| v.fields.is_empty()) => {
            let kind = AggregateKind::Enum { enum_id: *enum_id, variant_idx: *variant_idx };
            MirConst::Aggregate { kind, parts: Vec::new(), ty }
        }
        HirExprKind::TupleLit(elems) => MirConst::Aggregate { kind: AggregateKind::Tuple, parts: parts(elems)?, ty },
        HirExprKind::ArrayLit(elems) => {
            let Ty::Array { elem, .. } = &e.ty else {
                return None;
            };
            MirConst::Aggregate { kind: AggregateKind::Array((**elem).clone()), parts: parts(elems)?, ty }
        }
        _ => return None,
    })
}

/// `constant`, for arrays that are large enough to live in static memory.
fn table_constant(e: &HirExpr, enums: &[HirEnum]) -> Option<MirConst> {
    constant(e, enums).filter(|c| c.leaves() >= MirConst::STATIC_LEAVES)
}
