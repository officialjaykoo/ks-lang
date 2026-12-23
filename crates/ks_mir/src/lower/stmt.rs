use std::collections::HashMap;

use ks_sema::{may_write, place_may_exit, place_may_write, AssignDrop, HirBlock, HirStmt, Ty};
use ks_syntax::{AssignOp, BinOp, Span, UnaryOp};

use crate::ir::*;
use crate::passes::bounds::{
    collect_nest_version_plan, count_block_nodes, IndexExpr, NestVersionPlan,
    MAX_VERSION_BODY_NODES,
};

use super::{LoopTarget, MirBuilder, MirCleanup, MirLowerError, MirScopeFrame};

impl<'a> MirBuilder<'a> {
    pub(super) fn lower_block(&mut self, block: &'a HirBlock) -> Result<Option<Operand>, MirLowerError> {
        self.lower_block_inner(block, false, false)
    }

    pub(super) fn lower_block_inner(
        &mut self,
        block: &'a HirBlock,
        is_loop_body: bool,
        is_fn_body: bool,
    ) -> Result<Option<Operand>, MirLowerError> {
        let depth = self.scope_stack.len();
        self.scope_stack.push(MirScopeFrame {
            is_loop_body,
            cleanups: Vec::new(),
        });

        for stmt in &block.stmts {
            if self.is_terminated() {
                break;
            }
            self.lower_stmt(stmt)?;
        }

        let mut val = if self.is_terminated() {
            None
        } else if let Some(ref tail) = block.tail {
            let v = self.lower_expr(tail)?;
            if is_fn_body
                && !self.is_terminated()
                && let Some(op) = v
            {
                let consumed = self.consume_operand(op, tail.span);
                let ret_ty = self.locals[RETURN_PLACE.0 as usize].ty.clone();
                let ret_place = Place::from_local(RETURN_PLACE, ret_ty);
                self.push_stmt(
                    StatementKind::Assign(ret_place, Rvalue::Use(consumed)),
                    tail.span,
                );
                None
            } else {
                v
            }
        } else {
            None
        };

        if !is_fn_body && !self.is_terminated() {
            val = self.hold_block_value(val, depth, block.tail.as_ref().map_or(self.fn_span, |t| t.span));
        }

        // If a non-fn block returns a moved temporary or local (e.g. `move __fstr_buf` from an
        // f-string block) that needs drop, hoist its drop ownership to the parent scope so this
        // block neither prematurely drops nor leaks it when the caller only borrows it.
        if !is_fn_body
            && !self.is_terminated()
            && let Some(Operand::Move(ref p)) = val
            && p.projection.is_empty()
            && self.locals[p.local.0 as usize].needs_drop
        {
            let tmp_id = p.local;
            let frame = &mut self.scope_stack[depth];
            if let Some(pos) = frame
                .cleanups
                .iter()
                .rposition(|c| matches!(c, MirCleanup::DropTemp(id) if *id == tmp_id))
            {
                frame.cleanups.remove(pos);
                if depth > 0 {
                    self.scope_stack[depth - 1]
                        .cleanups
                        .push(MirCleanup::DropTemp(tmp_id));
                }
            } else if let Some(pos) = frame
                .cleanups
                .iter()
                .rposition(|c| matches!(c, MirCleanup::DropLocal(_, id) if *id == tmp_id))
            {
                frame.cleanups.remove(pos);
                // `MoveLocal` cleared the drop flag; re-arm it under the parent scope so an
                // unconsumed borrower (like `f"...".as_str()`) drops it at statement end.
                self.set_drop_flag(tmp_id, true, self.fn_span);
                if depth > 0 {
                    self.scope_stack[depth - 1]
                        .cleanups
                        .push(MirCleanup::DropTemp(tmp_id));
                }
            }
        } else if !is_fn_body
            && !self.is_terminated()
            && let Some(Operand::Copy(ref p)) = val
            && self.hir.ty_needs_drop(&p.ty)
        {
            // Defensive: materialize into outer-owned temp before dropping block locals.
            let ty = p.ty.clone();
            let tmp = self.new_temp(ty.clone(), self.fn_span);
            let dst = Place::from_local(tmp, ty);
            self.push_stmt(
                StatementKind::Assign(dst.clone(), Rvalue::Use(val.take().unwrap())),
                self.fn_span,
            );
            self.set_drop_flag(tmp, true, self.fn_span);
            if depth > 0 {
                self.scope_stack[depth - 1]
                    .cleanups
                    .push(MirCleanup::DropTemp(tmp));
            }
            val = Some(Operand::Move(dst));
        }

        if !self.is_terminated() {
            let err_cond = if is_fn_body && self.cur_ret_is_result {
                Some(self.emit_return_place_is_err(self.fn_span))
            } else {
                None
            };
            self.emit_cleanups_from(depth, err_cond, &block.partial_drops, self.fn_span)?;
        }
        self.scope_stack.pop();
        Ok(val)
    }

    pub(super) fn lower_stmt(&mut self, stmt: &'a HirStmt) -> Result<(), MirLowerError> {
        match stmt {
            HirStmt::Let { local_id, value } => {
                let dst_id = self.mir_local(*local_id);
                let dst_ty = if self.locals[dst_id.0 as usize].is_param_ptr {
                    value.ty.clone()
                } else {
                    self.locals[dst_id.0 as usize].ty.clone()
                };
                let dst = Place::from_local(dst_id, dst_ty);
                let stmt_depth = self.scope_stack.len();
                self.scope_stack.push(MirScopeFrame {
                    is_loop_body: false,
                    cleanups: Vec::new(),
                });
                let val_opt = self.lower_expr(value)?;
                let mut initialized = false;
                if let Some(op) = val_opt
                    && !self.is_terminated()
                {
                    let consumed = self.consume_operand(op, value.span);
                    self.push_stmt(
                        StatementKind::Assign(dst, Rvalue::Use(consumed)),
                        value.span,
                    );
                    initialized = true;
                }
                if !self.is_terminated() {
                    self.emit_cleanups_from(stmt_depth, None, &[], value.span)?;
                }
                self.scope_stack.pop();
                if initialized && !self.is_terminated() && self.locals[dst_id.0 as usize].needs_drop
                {
                    self.set_drop_flag(dst_id, true, value.span);
                    if let Some(frame) = self.scope_stack.last_mut() {
                        frame.cleanups.push(MirCleanup::DropLocal(*local_id, dst_id));
                    }
                }
                self.bounds_env.record_let_binding(*local_id, value, self.body_cx());
                Ok(())
            }
            HirStmt::Assign {
                target,
                op,
                value,
                drop_old,
            } => {
                let stmt_depth = self.scope_stack.len();
                self.scope_stack.push(MirScopeFrame {
                    is_loop_body: false,
                    cleanups: Vec::new(),
                });
                let rhs = self
                    .lower_expr(value)?
                    .unwrap_or(Operand::Const(MirConst::Unit));
                let mut pending = Vec::new();
                let rhs = if place_may_exit(target) {
                    self.take_operand(rhs, true, &mut pending, value.span)
                } else {
                    rhs
                };
                let rhs = self.hold(rhs, value, place_may_write(target), false);
                if !self.is_terminated() {
                    let dst = self.lower_place(target)?;
                    self.release(pending);
                    if *op == AssignOp::Assign {
                        match drop_old {
                            AssignDrop::Skip => {}
                            AssignDrop::Full => {
                                if dst.projection.is_empty()
                                    && self.drop_flags.contains_key(&dst.local)
                                {
                                    self.emit_drop_local_if_live(dst.local, &[], target.span);
                                } else if self.hir.ty_needs_drop(&dst.ty) {
                                    self.emit_drop_place_uncond(dst.clone(), target.span);
                                }
                            }
                            AssignDrop::Partial(moved_paths) => {
                                if dst.projection.is_empty()
                                    && self.drop_flags.contains_key(&dst.local)
                                {
                                    self.emit_drop_local_if_live(
                                        dst.local,
                                        moved_paths,
                                        target.span,
                                    );
                                } else if self.hir.ty_needs_drop(&dst.ty) {
                                    let refs: Vec<&[usize]> =
                                        moved_paths.iter().map(|p| p.as_slice()).collect();
                                    self.emit_drop_place_excluding(&dst, &refs, target.span);
                                }
                            }
                        }
                        let consumed = self.consume_operand(rhs, value.span);
                        self.push_stmt(
                            StatementKind::Assign(dst.clone(), Rvalue::Use(consumed)),
                            target.span,
                        );
                        if dst.projection.is_empty() && self.drop_flags.contains_key(&dst.local) {
                            self.set_drop_flag(dst.local, true, target.span);
                        }
                    } else {
                        let bin = match op {
                            AssignOp::AddAssign => BinOp::Add,
                            AssignOp::SubAssign => BinOp::Sub,
                            AssignOp::MulAssign => BinOp::Mul,
                            AssignOp::DivAssign => BinOp::Div,
                            AssignOp::RemAssign => BinOp::Rem,
                            AssignOp::BitAndAssign => BinOp::BitAnd,
                            AssignOp::BitOrAssign => BinOp::BitOr,
                            AssignOp::BitXorAssign => BinOp::BitXor,
                            AssignOp::ShlAssign => BinOp::Shl,
                            AssignOp::ShrAssign => BinOp::Shr,
                            AssignOp::Assign => unreachable!(),
                        };
                        let lhs = Operand::Copy(dst.clone());
                        let rv = Rvalue::BinaryOp {
                            op: bin,
                            lhs,
                            rhs,
                            relaxed: self.in_relaxed,
                        };
                        self.push_stmt(StatementKind::Assign(dst, rv), target.span);
                    }
                }
                self.bounds_env.invalidate_place_mutation(target);
                if !self.is_terminated() {
                    self.emit_cleanups_from(stmt_depth, None, &[], value.span)?;
                }
                self.scope_stack.pop();
                Ok(())
            }
            HirStmt::Expr(e) => {
                let stmt_depth = self.scope_stack.len();
                self.scope_stack.push(MirScopeFrame {
                    is_loop_body: false,
                    cleanups: Vec::new(),
                });
                let val_opt = self.lower_expr(e)?;
                if let Some(Operand::Move(p)) = val_opt
                    && !self.is_terminated()
                    && self.hir.ty_needs_drop(&p.ty)
                {
                    let already_queued = p.projection.is_empty()
                        && self.scope_stack[stmt_depth]
                            .cleanups
                            .iter()
                            .any(|c| matches!(c, MirCleanup::DropTemp(id) if *id == p.local));
                    if !already_queued {
                        self.emit_drop_place_uncond(p, e.span);
                    }
                }
                if !self.is_terminated() {
                    self.emit_cleanups_from(stmt_depth, None, &[], e.span)?;
                }
                self.scope_stack.pop();
                Ok(())
            }
            HirStmt::While { cond, body } => {
                let mut changes = self.body_cx().block_changes(body);
                changes.merge(self.body_cx().expr_changes(cond));
                let pre_env = self.bounds_env.clone();
                self.bounds_env.apply_changes(&changes);

                let cond_bb = self.new_block(false);
                let body_bb = self.new_block(false);
                let exit_bb = self.new_block(false);

                self.terminate(TerminatorKind::Goto { target: cond_bb }, cond.span);
                self.cur_bb = cond_bb;
                let cond_depth = self.scope_stack.len();
                self.scope_stack.push(MirScopeFrame {
                    is_loop_body: false,
                    cleanups: Vec::new(),
                });
                let mut cond_op = self
                    .lower_expr(cond)?
                    .unwrap_or(Operand::Const(MirConst::Bool(false)));
                if !self.is_terminated() {
                    let has_cleanups = !self.scope_stack[cond_depth].cleanups.is_empty();
                    cond_op = self.hold(cond_op, cond, has_cleanups, false);
                    self.emit_cleanups_from(cond_depth, None, &[], cond.span)?;
                }
                self.scope_stack.pop();
                if !self.is_terminated() {
                    self.terminate(
                        TerminatorKind::SwitchInt {
                            discr: cond_op,
                            targets: vec![(1, body_bb)],
                            otherwise: exit_bb,
                            cold_targets: Vec::new(),
                        },
                        cond.span,
                    );
                }

                self.cur_bb = body_bb;
                self.bounds_env.apply_cond_facts(cond, true, self.body_cx());
                self.loop_stack.push(LoopTarget {
                    break_bb: exit_bb,
                    continue_bb: cond_bb,
                });
                let _ = self.lower_block_inner(body, true, false)?;
                self.loop_stack.pop();
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target: cond_bb }, cond.span);
                }
                self.cur_bb = exit_bb;
                self.bounds_env = pre_env;
                self.bounds_env.apply_changes(&changes);
                Ok(())
            }
            HirStmt::Loop { body, breaks } => {
                let changes = self.body_cx().block_changes(body);
                let pre_env = self.bounds_env.clone();
                self.bounds_env.apply_changes(&changes);

                let body_bb = self.new_block(false);
                let exit_bb = self.new_block(false);
                self.terminate(TerminatorKind::Goto { target: body_bb }, self.fn_span);

                self.cur_bb = body_bb;
                self.loop_stack.push(LoopTarget {
                    break_bb: exit_bb,
                    continue_bb: body_bb,
                });
                let _ = self.lower_block_inner(body, true, false)?;
                self.loop_stack.pop();
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target: body_bb }, self.fn_span);
                }
                self.cur_bb = exit_bb;
                self.bounds_env = pre_env;
                self.bounds_env.apply_changes(&changes);
                if !breaks {
                    self.terminate(TerminatorKind::Unreachable, self.fn_span);
                }
                Ok(())
            }
            HirStmt::For {
                var_local,
                start,
                end,
                body,
            } => {
                let var_id = self.mir_local(*var_local);
                let var_ty = self.locals[var_id.0 as usize].ty.clone();

                let start_op = self
                    .lower_expr(start)?
                    .ok_or_else(|| self.unsupported("diverging `for` start expression"))?;
                let start_op = self.hold(start_op, start, may_write(end), false);
                let end_op = self
                    .lower_expr(end)?
                    .ok_or_else(|| self.unsupported("diverging `for` end expression"))?;
                let start_tmp = self.new_raw_temp(var_ty.clone(), start.span);
                let start_place = Place::from_local(start_tmp, var_ty.clone());
                let end_tmp = self.new_raw_temp(var_ty.clone(), end.span);
                let end_place = Place::from_local(end_tmp, var_ty.clone());
                self.push_stmt(
                    StatementKind::Assign(start_place.clone(), Rvalue::Use(start_op)),
                    start.span,
                );
                self.push_stmt(
                    StatementKind::Assign(end_place.clone(), Rvalue::Use(end_op)),
                    end.span,
                );

                let changes = self.body_cx().block_changes(body);
                let pre_env = self.bounds_env.clone();
                self.bounds_env.apply_changes(&changes);
                self.bounds_env
                    .record_for_bound(*var_local, start, end, &changes, self.body_cx());

                let nest_plan = if start.ty == Ty::Usize
                    && self.usize_for_depth == 0
                    && count_block_nodes(body) <= MAX_VERSION_BODY_NODES
                {
                    collect_nest_version_plan(
                        body,
                        *var_local,
                        &self.bounds_env,
                        &changes,
                        self.body_cx(),
                    )
                } else {
                    None
                };

                if start.ty == Ty::Usize {
                    self.usize_for_depth += 1;
                }
                let res = match nest_plan {
                    None => self.emit_for_loop(
                        var_id,
                        &var_ty,
                        Operand::Copy(start_place),
                        Operand::Copy(end_place),
                        body,
                        start.span,
                    ),
                    Some(plan) => (|| -> Result<(), MirLowerError> {
                        let guard_ok = self.emit_nest_versioned_guard(
                            &plan,
                            Operand::Copy(end_place.clone()),
                            start.span,
                        )?;
                        let fast_bb = self.new_labeled_block("for.fast");
                        let slow_bb = self.new_labeled_block("for.slow");
                        let merge_bb = self.new_labeled_block("for.ver.exit");
                        self.terminate(
                            TerminatorKind::SwitchInt {
                                discr: guard_ok,
                                targets: vec![(1, fast_bb)],
                                otherwise: slow_bb,
                                cold_targets: Vec::new(),
                            },
                            start.span,
                        );

                        let loop_base_env = self.bounds_env.clone();

                        // Fast path: all guarded accesses across the entire nest drop bounds checks.
                        self.cur_bb = fast_bb;
                        self.bounds_env = loop_base_env.clone();
                        for vg in &plan.guards {
                            for (ckey, expr_ptr) in &vg.covered_exprs {
                                self.bounds_env.add_versioned_expr(ckey.clone(), *expr_ptr);
                            }
                        }
                        self.emit_for_loop(
                            var_id,
                            &var_ty,
                            Operand::Copy(start_place.clone()),
                            Operand::Copy(end_place.clone()),
                            body,
                            start.span,
                        )?;
                        if !self.is_terminated() {
                            self.terminate(TerminatorKind::Goto { target: merge_bb }, start.span);
                        }

                        // Slow path: original checked nest preserves exact trap point on guard failure.
                        self.cur_bb = slow_bb;
                        self.bounds_env = loop_base_env;
                        self.emit_for_loop(
                            var_id,
                            &var_ty,
                            Operand::Copy(start_place),
                            Operand::Copy(end_place),
                            body,
                            start.span,
                        )?;
                        if !self.is_terminated() {
                            self.terminate(TerminatorKind::Goto { target: merge_bb }, start.span);
                        }

                        self.cur_bb = merge_bb;
                        Ok(())
                    })(),
                };
                if start.ty == Ty::Usize {
                    self.usize_for_depth -= 1;
                }
                self.bounds_env = pre_env;
                self.bounds_env.apply_changes(&changes);
                self.bounds_env.invalidate_local(*var_local);
                res
            }
            HirStmt::Hold { .. } => Ok(()),
            HirStmt::BindBorrow { local_id, place } => {
                let local = self.mir_local(*local_id);
                let mp = self.lower_place(place)?;
                self.push_stmt(StatementKind::BindBorrow { local, place: mp }, place.span);
                self.bounds_env.invalidate_local(*local_id);
                Ok(())
            }
            HirStmt::Defer(block) => {
                let relaxed = self.in_relaxed;
                if let Some(frame) = self.scope_stack.last_mut() {
                    frame.cleanups.push(MirCleanup::Defer(block, relaxed));
                }
                Ok(())
            }
            HirStmt::ErrDefer(block) => {
                let relaxed = self.in_relaxed;
                if let Some(frame) = self.scope_stack.last_mut() {
                    frame.cleanups.push(MirCleanup::ErrDefer(block, relaxed));
                }
                Ok(())
            }
        }
    }

    pub(super) fn emit_for_loop(
        &mut self,
        var_id: LocalId,
        var_ty: &Ty,
        start_op: Operand,
        end_op: Operand,
        body: &'a HirBlock,
        span: Span,
    ) -> Result<(), MirLowerError> {
        self.emit_counted_loop(var_id, var_ty, start_op, end_op, 1, span, |b| {
            b.lower_block_inner(body, true, false).map(|_| ())
        })
    }

    /// `for var in start..end`, in steps of `step`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_counted_loop(
        &mut self,
        var_id: LocalId,
        var_ty: &Ty,
        start_op: Operand,
        end_op: Operand,
        step: usize,
        span: Span,
        body: impl FnOnce(&mut Self) -> Result<(), MirLowerError>,
    ) -> Result<(), MirLowerError> {
        let var_place = Place::from_local(var_id, var_ty.clone());
        self.push_stmt(
            StatementKind::Assign(var_place.clone(), Rvalue::Use(start_op)),
            span,
        );

        let cond_bb = self.new_block(false);
        let body_bb = self.new_block(false);
        let step_bb = self.new_block(false);
        let exit_bb = self.new_block(false);

        self.terminate(TerminatorKind::Goto { target: cond_bb }, span);

        self.cur_bb = cond_bb;
        let cmp_tmp = self.new_raw_temp(Ty::Bool, span);
        let cmp_place = Place::from_local(cmp_tmp, Ty::Bool);
        self.push_stmt(
            StatementKind::Assign(
                cmp_place.clone(),
                Rvalue::BinaryOp {
                    op: BinOp::Lt,
                    lhs: Operand::Copy(var_place.clone()),
                    rhs: end_op,
                    relaxed: false,
                },
            ),
            span,
        );
        self.terminate(
            TerminatorKind::SwitchInt {
                discr: Operand::Copy(cmp_place),
                targets: vec![(1, body_bb)],
                otherwise: exit_bb,
                cold_targets: Vec::new(),
            },
            span,
        );

        self.cur_bb = body_bb;
        self.loop_stack.push(LoopTarget {
            break_bb: exit_bb,
            continue_bb: step_bb,
        });
        body(self)?;
        self.loop_stack.pop();
        if !self.is_terminated() {
            self.terminate(TerminatorKind::Goto { target: step_bb }, span);
        }

        self.cur_bb = step_bb;
        let step = if var_ty.is_unsigned_int() {
            MirConst::UInt {
                val: step as u128,
                ty: var_ty.clone(),
            }
        } else {
            MirConst::Int {
                val: step as i128,
                ty: var_ty.clone(),
            }
        };
        self.push_stmt(
            StatementKind::Assign(
                var_place.clone(),
                Rvalue::BinaryOp {
                    op: BinOp::Add,
                    lhs: Operand::Copy(var_place),
                    rhs: Operand::Const(step),
                    relaxed: false,
                },
            ),
            span,
        );
        self.terminate(TerminatorKind::Goto { target: cond_bb }, span);

        self.cur_bb = exit_bb;
        Ok(())
    }

    fn emit_u64_checked_op(
        &mut self,
        op: CheckedU64Op,
        lhs: Operand,
        rhs: Operand,
        span: Span,
    ) -> (Operand, Operand) {
        let tup_ty = Ty::Tuple(vec![Ty::Usize, Ty::Bool]);
        let tup_local = self.new_raw_temp(tup_ty.clone(), span);
        let tup_place = Place::from_local(tup_local, tup_ty);
        self.push_stmt(
            StatementKind::Assign(tup_place.clone(), Rvalue::CheckedU64Op { op, lhs, rhs }),
            span,
        );
        let mut val_p = tup_place.clone();
        val_p.projection.push(PlaceElem::TupleIndex(0));
        val_p.ty = Ty::Usize;
        let mut ovf_p = tup_place;
        ovf_p.projection.push(PlaceElem::TupleIndex(1));
        ovf_p.ty = Ty::Bool;
        (Operand::Copy(val_p), Operand::Copy(ovf_p))
    }

    fn combine_opt_bool_or(
        &mut self,
        a: Option<Operand>,
        b: Option<Operand>,
        span: Span,
    ) -> Option<Operand> {
        match (a, b) {
            (None, x) | (x, None) => x,
            (Some(x), Some(y)) => {
                let tmp = self.new_raw_temp(Ty::Bool, span);
                let dst = Place::from_local(tmp, Ty::Bool);
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::BinaryOp {
                            op: BinOp::BitOr,
                            lhs: x,
                            rhs: y,
                            relaxed: false,
                        },
                    ),
                    span,
                );
                Some(Operand::Copy(dst))
            }
        }
    }

    fn emit_index_expr_max(
        &mut self,
        expr: &IndexExpr,
        loop_max_vals: &HashMap<usize, Operand>,
        span: Span,
    ) -> (Operand, Option<Operand>) {
        match expr {
            IndexExpr::Const(c) => (
                Operand::Const(MirConst::UInt {
                    val: *c as u128,
                    ty: Ty::Usize,
                }),
                None,
            ),
            IndexExpr::InvariantLocal(id) => {
                let mid = self.mir_local(*id);
                (Operand::Copy(Place::from_local(mid, Ty::Usize)), None)
            }
            IndexExpr::LoopVar(v) => (loop_max_vals[v].clone(), None),
            IndexExpr::Add(l, r) => {
                let (lv, lovf) = self.emit_index_expr_max(l, loop_max_vals, span);
                let (rv, rovf) = self.emit_index_expr_max(r, loop_max_vals, span);
                let (val, op_ovf) = self.emit_u64_checked_op(CheckedU64Op::Add, lv, rv, span);
                let ovf = self.combine_opt_bool_or(lovf, rovf, span);
                let ovf = self.combine_opt_bool_or(ovf, Some(op_ovf), span);
                (val, ovf)
            }
            IndexExpr::Mul(l, r) => {
                let (lv, lovf) = self.emit_index_expr_max(l, loop_max_vals, span);
                let (rv, rovf) = self.emit_index_expr_max(r, loop_max_vals, span);
                let (val, op_ovf) = self.emit_u64_checked_op(CheckedU64Op::Mul, lv, rv, span);
                let ovf = self.combine_opt_bool_or(lovf, rovf, span);
                let ovf = self.combine_opt_bool_or(ovf, Some(op_ovf), span);
                (val, ovf)
            }
        }
    }

    fn emit_nest_versioned_guard(
        &mut self,
        plan: &NestVersionPlan<'a>,
        root_end: Operand,
        span: Span,
    ) -> Result<Operand, MirLowerError> {
        let one = Operand::Const(MirConst::UInt {
            val: 1,
            ty: Ty::Usize,
        });
        let (root_max, root_sub_ovf) = self.emit_u64_checked_op(CheckedU64Op::Sub, root_end, one.clone(), span);
        let mut any_ovf = Some(root_sub_ovf);
        let mut loop_max_vals = HashMap::new();
        loop_max_vals.insert(plan.root_var, root_max);

        for lb in &plan.inner_loops {
            let (end_val, end_ovf) = self.emit_index_expr_max(&lb.end_expr, &loop_max_vals, span);
            let (max_val, sub_ovf) = self.emit_u64_checked_op(CheckedU64Op::Sub, end_val, one.clone(), span);
            any_ovf = self.combine_opt_bool_or(any_ovf, end_ovf, span);
            any_ovf = self.combine_opt_bool_or(any_ovf, Some(sub_ovf), span);
            loop_max_vals.insert(lb.var_local, max_val);
        }

        let guard_tmp = self.new_raw_temp(Ty::Bool, span);
        let guard_place = Place::from_local(guard_tmp, Ty::Bool);
        self.push_stmt(
            StatementKind::Assign(
                guard_place.clone(),
                Rvalue::UnaryOp {
                    op: UnaryOp::Not,
                    operand: any_ovf.unwrap(),
                    relaxed: false,
                },
            ),
            span,
        );
        let mut guard = Operand::Copy(guard_place);

        for vg in &plan.guards {
            let (max_idx, idx_ovf) = self.emit_index_expr_max(&vg.max_index, &loop_max_vals, span);
            let base_mir_place = self.lower_place(vg.base_place)?;
            let len_tmp = self.new_raw_temp(Ty::Usize, span);
            let len_place = Place::from_local(len_tmp, Ty::Usize);
            self.push_stmt(
                StatementKind::Assign(len_place.clone(), Rvalue::ContainerLen(base_mir_place)),
                span,
            );
            let ult_tmp = self.new_raw_temp(Ty::Bool, span);
            let ult_place = Place::from_local(ult_tmp, Ty::Bool);
            self.push_stmt(
                StatementKind::Assign(
                    ult_place.clone(),
                    Rvalue::BinaryOp {
                        op: BinOp::Lt,
                        lhs: max_idx,
                        rhs: Operand::Copy(len_place),
                        relaxed: false,
                    },
                ),
                span,
            );
            let access_ok = if let Some(ovf) = idx_ovf {
                let novf_tmp = self.new_raw_temp(Ty::Bool, span);
                let novf_place = Place::from_local(novf_tmp, Ty::Bool);
                self.push_stmt(
                    StatementKind::Assign(
                        novf_place.clone(),
                        Rvalue::UnaryOp {
                            op: UnaryOp::Not,
                            operand: ovf,
                            relaxed: false,
                        },
                    ),
                    span,
                );
                let aok_tmp = self.new_raw_temp(Ty::Bool, span);
                let aok_place = Place::from_local(aok_tmp, Ty::Bool);
                self.push_stmt(
                    StatementKind::Assign(
                        aok_place.clone(),
                        Rvalue::BinaryOp {
                            op: BinOp::BitAnd,
                            lhs: Operand::Copy(ult_place),
                            rhs: Operand::Copy(novf_place),
                            relaxed: false,
                        },
                    ),
                    span,
                );
                Operand::Copy(aok_place)
            } else {
                Operand::Copy(ult_place)
            };
            let next_guard_tmp = self.new_raw_temp(Ty::Bool, span);
            self.locals[next_guard_tmp.0 as usize].name = Some("lv.guard".into());
            let next_guard_place = Place::from_local(next_guard_tmp, Ty::Bool);
            self.push_stmt(
                StatementKind::Assign(
                    next_guard_place.clone(),
                    Rvalue::BinaryOp {
                        op: BinOp::BitAnd,
                        lhs: guard,
                        rhs: access_ok,
                        relaxed: false,
                    },
                ),
                span,
            );
            guard = Operand::Copy(next_guard_place);
        }
        Ok(guard)
    }
}