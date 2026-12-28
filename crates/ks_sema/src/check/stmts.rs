use std::collections::HashMap;

use ks_syntax::{AssignOp, BinOp, Block, Expr, ExprKind, Stmt, StmtKind};

use crate::effects::may_write;
use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::moves::{join_moved, place_root_local, LoopFrame};
use super::recover::reported;
use super::traits::binop_operator_trait;
use super::{err, FnChecker, SemaError};

#[derive(Clone, Copy)]
enum LoopKind<'e> {
    /// The locals from `bound` on get new values in every iteration.
    For { bound: usize },
    While(&'e Expr),
    Loop,
}

struct CheckedLoop {
    cond: Option<HirExpr>,
    body: HirBlock,
    /// A `break` leaves it.
    breaks: bool,
    /// See `LoopFrame`.
    left: Vec<bool>,
    next: Vec<bool>,
}

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_block(
        &mut self,
        block: &Block,
        expected: Option<&Ty>,
    ) -> Result<HirBlock, SemaError> {
        let deferred = self.moved_in_defer.len();
        let checked = self.check_block_parts(block, expected);
        // The `defer`s run now.
        for id in self.moved_in_defer.drain(deferred..) {
            self.moved[id] = true;
        }
        checked
    }

    fn check_block_parts(&mut self, block: &Block, expected: Option<&Ty>) -> Result<HirBlock, SemaError> {
        self.scopes.push(HashMap::new());
        let mut stmts = Vec::with_capacity(block.stmts.len());
        let recovers = self.recovers();
        let mut failed = false;
        let mut declared = Vec::new();
        let mut never_runs = None;
        for (i, s) in block.stmts.iter().enumerate() {
            let hides = self.hidden_by(s);
            let before = stmts.len();
            let skips_branch = std::mem::replace(&mut self.skips_branch, false);
            if recovers {
                failed |= self.check_stmt_or_recover(s, &mut stmts).is_err();
            } else {
                self.check_stmt(s, &mut stmts)?;
            }
            // Where a branch was left out, another instance may go on.
            if never_runs.is_none() && !self.skips_branch && stmts[before..].iter().any(hir_stmt_diverges) {
                let next = block.stmts.get(i + 1).map(|s| s.span).or(block.tail.as_ref().map(|t| t.span));
                never_runs = next.map(|span| self.never_runs(span));
            }
            self.skips_branch |= skips_branch;
            self.note_declared(s, &hides, &stmts[before..], &mut declared);
        }
        if let Some(e) = never_runs {
            if !recovers {
                return Err(e);
            }
            self.mono.record(self.mod_id, e);
            failed = true;
        }
        if failed {
            if let Some(t) = &block.tail {
                self.check_for_errors(t, expected, true);
            }
            self.scopes.pop();
            return Err(reported());
        }
        let (tail, ty) = if let Some(t) = &block.tail {
            let point = recovers.then(|| self.point());
            let e = self.check_expr(t, expected).and_then(|e| self.consume_for(e, expected, t, "type mismatch"));
            let e = match point {
                Some(point) => self.settle(point, e, || format!("{t:?}")).map_err(|()| {
                    self.scopes.pop();
                    reported()
                })?,
                None => e?,
            };
            let ty = e.ty.clone();
            (Some(Box::new(e)), ty)
        } else {
            // A block that never reaches its end has whatever type is asked for.
            let ty = match expected {
                Some(t) if stmts.iter().any(hir_stmt_diverges) => t.clone(),
                _ => Ty::Unit,
            };
            (None, ty)
        };
        self.scopes.pop();
        self.check_read(&declared)?;
        let partial_drops = self.snapshot_partial_drops();
        Ok(HirBlock {
            stmts,
            tail,
            ty,
            partial_drops,
        })
    }

    /// The body of a `for`. The locals from `bound` on get new values in every iteration.
    pub(super) fn check_for_body(&mut self, body: &Block, bound: usize) -> Result<HirBlock, SemaError> {
        Ok(self.check_loop(LoopKind::For { bound }, body)?.body)
    }

    /// Checks a loop as often as its iterations differ in what is moved at their start: once, or a
    /// second time with what the first one may have moved.
    fn check_loop(&mut self, kind: LoopKind, body: &Block) -> Result<CheckedLoop, SemaError> {
        let bound = match kind {
            LoopKind::For { bound } => bound,
            _ => self.locals.len(),
        };
        let start = self.locals_state();
        let moved_by_loop = self.moved_by_loop.clone();
        let mut entry = self.moved.clone();
        let mut checked = self.check_iteration(kind, body, bound);
        if let Ok(c) = &checked {
            let news: Vec<usize> = (0..bound).filter(|&i| !entry[i] && c.next[i]).collect();
            if !news.is_empty() {
                self.go_back(start);
                for &i in &news {
                    entry[i] = true;
                    self.moved[i] = true;
                    self.partial_moved[i].clear();
                }
                self.moved_by_loop.extend(news);
                checked = self.check_iteration(kind, body, bound);
            }
        }
        self.moved_by_loop = moved_by_loop;
        let checked = checked?;
        for i in 0..entry.len() {
            self.moved[i] = match kind {
                LoopKind::For { .. } => entry[i] || checked.next[i] || checked.left[i],
                LoopKind::While(_) | LoopKind::Loop => checked.left[i],
            };
        }
        Ok(checked)
    }

    /// The locals from `bound` on belong to one iteration, so it may leave them moved in part.
    fn check_iteration(&mut self, kind: LoopKind, body: &Block, bound: usize) -> Result<CheckedLoop, SemaError> {
        let known = self.moved.len();
        let mut left = vec![false; known];
        let cond = match kind {
            LoopKind::While(cond) => {
                let entry = self.partial_moved.clone();
                let c = self.check_expr(cond, Some(&Ty::Bool))?;
                if c.ty != Ty::Bool {
                    return Err(err("`while` condition must be `bool`", cond.span));
                }
                self.check_loop_partial_moves(&entry, cond.span)?;
                left.copy_from_slice(&self.moved[..known]);
                Some(c)
            }
            _ => None,
        };
        self.loops.push(LoopFrame {
            entry_partial: self.partial_moved[..bound].to_vec(),
            // A `for` and a `while` can also end before an iteration.
            left_partial: (!matches!(kind, LoopKind::Loop)).then(|| self.partial_moved[..bound].to_vec()),
            breaks: false,
            left,
            next: vec![false; known],
            deferred: self.moved_in_defer.len(),
        });
        let res = self.check_block(body, Some(&Ty::Unit));
        let mut frame = self.loops.pop().unwrap();
        let hb = res?;
        self.check_tail_used(body, &hb)?;
        let diverges = hir_block_diverges(&hb);
        if !diverges {
            self.check_loop_partial_moves(&frame.entry_partial, body.span)?;
        }
        let after = frame.left_partial.take().unwrap_or(frame.entry_partial);
        self.partial_moved[..bound].clone_from_slice(&after);
        if !diverges {
            join_moved(&mut frame.next, &self.moved);
        }
        Ok(CheckedLoop { cond, body: hb, breaks: frame.breaks, left: frame.left, next: frame.next })
    }

    pub(super) fn check_stmt(
        &mut self,
        stmt: &Stmt,
        out: &mut Vec<HirStmt>,
    ) -> Result<(), SemaError> {
        if let StmtKind::Assign { target, value, .. } = &stmt.kind
            && let Some(id) = self.only_written(target, value)
        {
            self.check_stmt_kind(stmt, out)?;
            self.read[id].set(false);
            self.assigned.insert(id);
            return Ok(());
        }
        self.check_stmt_kind(stmt, out)
    }

    fn check_stmt_kind(&mut self, stmt: &Stmt, out: &mut Vec<HirStmt>) -> Result<(), SemaError> {
        match &stmt.kind {
            StmtKind::Binding {
                mutable,
                name,
                ty,
                value,
            } => {
                super::items::check_variable_name(name, stmt.span)?;
                let expected = match ty {
                    Some(t) => Some(self.mono.resolve_type(self.mod_id, t, self.subst)?),
                    None => None,
                };
                let val = self.check_expr(value, expected.as_ref())?;
                let val = self.consume_for(val, expected.as_ref(), value, "type mismatch")?;
                if let Some(exp) = &expected
                    && &val.ty != exp
                {
                    return Err(self.mismatch("type mismatch", exp, &val.ty, value, value.span));
                }
                let local_id = self.add_local(name.clone(), val.ty.clone(), *mutable, false);
                self.note_address(local_id, &val);
                let ty = val.ty.clone();
                let bind = HirStmt::Let {
                    local_id,
                    value: val,
                };
                if name != "_" {
                    out.push(bind);
                    return Ok(());
                }
                // A guard that has a name already may be dropped early.
                if !is_place(value) && self.holds_guard(&ty) {
                    return Err(self.guard_dropped(&ty, stmt.span));
                }
                self.discard(bind, &ty, stmt.span, out);
            }
            StmtKind::TupleBinding {
                mutable,
                names,
                ty,
                value,
            } => {
                super::items::check_names("name", names.iter().map(|n| (n.as_str(), stmt.span)))?;
                let expected = match ty {
                    Some(t) => Some(self.mono.resolve_type(self.mod_id, t, self.subst)?),
                    None => None,
                };
                let val = self.check_expr(value, expected.as_ref())?;
                let val = self.consume_for(val, expected.as_ref(), value, "type mismatch")?;
                if let Some(exp) = &expected
                    && &val.ty != exp
                {
                    return Err(self.mismatch("type mismatch", exp, &val.ty, value, value.span));
                }
                let Ty::Tuple(elem_tys) = val.ty.clone() else {
                    return Err(err(
                        format!(
                            "cannot destructure non-tuple type `{}`",
                            val.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        value.span,
                    ));
                };
                if names.len() != elem_tys.len() {
                    return Err(err(
                        format!(
                            "tuple destructuring has {} bindings, expected {}",
                            names.len(),
                            elem_tys.len()
                        ),
                        stmt.span,
                    ));
                }
                // Ownership of each element is moved out into `elem_local` below; `tmp_id` itself
                // must NOT drop the tuple again (otherwise non-Copy elements are double-freed).
                let tmp_id =
                    self.add_local_with_drop("_".into(), val.ty.clone(), false, false, false);
                self.note_address(tmp_id, &val);
                out.push(HirStmt::Let {
                    local_id: tmp_id,
                    value: val,
                });
                for (i, (bname, ety)) in names.iter().zip(elem_tys.into_iter()).enumerate() {
                    let is_wild = bname == "_";
                    if is_wild && !self.mono.ty_needs_drop(&ety) {
                        continue;
                    }
                    let elem_local = self.add_local(bname.clone(), ety.clone(), *mutable, false);
                    if self.address_locals.contains(&tmp_id) {
                        self.address_locals.insert(elem_local);
                    }
                    let place = HirPlace {
                        kind: HirPlaceKind::TupleIndex {
                            base: Box::new(HirPlace {
                                kind: HirPlaceKind::Local(tmp_id),
                                ty: self.locals[tmp_id].ty.clone(),
                                span: stmt.span,
                            }),
                            index: i,
                        },
                        ty: ety.clone(),
                        span: stmt.span,
                    };
                    let bind = HirStmt::Let {
                        local_id: elem_local,
                        value: HirExpr {
                            kind: HirExprKind::Place(place),
                            ty: ety.clone(),
                            span: stmt.span,
                        },
                    };
                    if is_wild {
                        self.discard(bind, &ety, stmt.span, out);
                    } else {
                        out.push(bind);
                    }
                }
            }
            StmtKind::Assign { target, op, value } => {
                // Check if target is rooted at a virtual SoA element binding (`for p in ps` / `m.with_mut`).
                let soa_root_mut = {
                    let mut cur = target;
                    loop {
                        match &cur.kind {
                            ExprKind::Field { base, .. }
                            | ExprKind::TupleIndex { base, .. }
                            | ExprKind::Index { base, .. } => cur = base,
                            ExprKind::Ident(name) => {
                                break self.lookup_local(name).and_then(|id| {
                                    self.soa_elem_bindings
                                        .get(&id)
                                        .map(|(_, _, is_mut)| (id, *is_mut))
                                });
                            }
                            _ => break None,
                        }
                    }
                };
                if let Some((soa_lid, false)) = soa_root_mut {
                    return Err(err(
                        format!(
                            "cannot mutate through read-only iterator binding `{}`",
                            self.locals[soa_lid].name
                        ),
                        target.span,
                    ));
                }
                let is_soa_mut_write = matches!(soa_root_mut, Some((_, true)));
                let is_plain_assign = !is_soa_mut_write && *op == AssignOp::Assign;
                let is_direct_reinit = is_plain_assign && matches!(target.kind, ExprKind::Ident(_));
                let is_field_reinit =
                    is_plain_assign && matches!(target.kind, ExprKind::Field { .. } | ExprKind::TupleIndex { .. });
                let place = self.check_place_inner(target, !(is_direct_reinit || is_field_reinit))?;
                self.check_place_writable(&place, target, target.span)?;
                let root = place_root_local(&place);
                if is_field_reinit {
                    self.check_field_target(&place, target.span)?;
                }
                let is_slice_mut_write = matches!(
                    &place.kind,
                    HirPlaceKind::Index { base, .. } if matches!(base.ty, Ty::SliceMut(_))
                );
                if !is_slice_mut_write && !is_soa_mut_write && !self.place_is_mutable(&place) {
                    self.check_captured_mutable(&place, target.span)?;
                    return Err(err(
                        format!(
                            "cannot mutate immutable binding `{}` (declare it with `var`)",
                            self.locals[root].name
                        ),
                        target.span,
                    ));
                }
                let is_shift_assign = matches!(op, AssignOp::ShlAssign | AssignOp::ShrAssign);
                let is_user_compound = *op != AssignOp::Assign
                    && matches!(place.ty, Ty::Struct(_) | Ty::Enum(_) | Ty::Str);
                let val = if is_shift_assign && place.ty.is_int() {
                    self.check_expr(value, None)?
                } else {
                    self.check_expr(value, Some(&place.ty))?
                };
                if *op == AssignOp::Assign {
                    self.check_not_same(&place, &val, stmt.span)?;
                } else if is_shift_assign {
                    self.check_shift(&place.ty, value, &val)?;
                }
                let val = self.consume_if_non_copy(val)?;
                // The value may have moved what it is written to.
                if is_field_reinit {
                    self.check_field_target(&place, target.span)?;
                } else if !is_direct_reinit {
                    self.check_place_not_moved(&place, target.span)?;
                }
                if let ExprKind::Checked(_) = value.kind
                    && matches!(op, AssignOp::DivAssign | AssignOp::RemAssign)
                    && !place.ty.is_int()
                {
                    return Err(super::exprs::unused_checked(value.span));
                }
                if is_user_compound {
                    if val.ty != place.ty {
                        return Err(err(
                            format!(
                                "assignment type mismatch: expected `{}`, found `{}`",
                                place.ty.display(&self.mono.structs, &self.mono.enums),
                                val.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            value.span,
                        ));
                    }
                    let bin_op = match op {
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
                    let (op_trait, method_name, _, _) =
                        binop_operator_trait(bin_op).expect("compound op maps to operator trait");
                    let trait_key = self.mono.lang_key(op_trait);
                    let trait_name = op_trait.text();
                    let Some((fid, _)) = self.mono.instantiate_trait_method(
                        &trait_key,
                        &place.ty,
                        method_name,
                        Vec::new(),
                        stmt.span,
                    )?
                    else {
                        return Err(err(
                            format!(
                                "compound assignment `{op:?}` is not implemented for `{}` (implement trait `{trait_name}`)",
                                place.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            stmt.span,
                        ));
                    };
                    self.note_place_address(&place, &val);
                    let ret_ty = self.mono.fn_sigs[fid].ret_ty.clone();
                    // The operand is evaluated first.
                    let mut place = place;
                    let target_place = self.evaluate_once(&mut place, may_write(&val));
                    let call_expr = HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Fn(fid),
                            args: vec![
                                HirArg::Value(HirExpr {
                                    kind: HirExprKind::Place(place),
                                    ty: target_place.ty.clone(),
                                    span: target.span,
                                }),
                                HirArg::Value(val),
                            ],
                        },
                        ty: ret_ty,
                        span: stmt.span,
                    };
                    out.push(HirStmt::Assign {
                        target: target_place,
                        op: AssignOp::Assign,
                        value: call_expr,
                        drop_old: AssignDrop::Full,
                    });
                } else {
                    match op {
                        AssignOp::Assign => {
                            if val.ty != place.ty {
                                return Err(err(
                                    format!(
                                        "assignment type mismatch: expected `{}`, found `{}`",
                                        place.ty.display(&self.mono.structs, &self.mono.enums),
                                        val.ty.display(&self.mono.structs, &self.mono.enums)
                                    ),
                                    value.span,
                                ));
                            }
                        }
                        AssignOp::AddAssign
                        | AssignOp::SubAssign
                        | AssignOp::MulAssign
                        | AssignOp::DivAssign
                        | AssignOp::RemAssign => {
                            if !place.ty.is_numeric() {
                                return Err(err(
                                    "compound assignment requires a numeric type",
                                    stmt.span,
                                ));
                            }
                            if val.ty != place.ty {
                                return Err(err(
                                    format!(
                                        "assignment type mismatch: expected `{}`, found `{}`",
                                        place.ty.display(&self.mono.structs, &self.mono.enums),
                                        val.ty.display(&self.mono.structs, &self.mono.enums)
                                    ),
                                    value.span,
                                ));
                            }
                        }
                        AssignOp::BitAndAssign | AssignOp::BitOrAssign | AssignOp::BitXorAssign => {
                            if !place.ty.is_int() && place.ty != Ty::Bool {
                                return Err(err(
                                    "bitwise compound assignment requires an integer or `bool` type",
                                    stmt.span,
                                ));
                            }
                            if val.ty != place.ty {
                                return Err(err(
                                    format!(
                                        "assignment type mismatch: expected `{}`, found `{}`",
                                        place.ty.display(&self.mono.structs, &self.mono.enums),
                                        val.ty.display(&self.mono.structs, &self.mono.enums)
                                    ),
                                    value.span,
                                ));
                            }
                        }
                        AssignOp::ShlAssign | AssignOp::ShrAssign => {
                            if !place.ty.is_int() {
                                return Err(err(
                                    "shift compound assignment requires an integer target",
                                    stmt.span,
                                ));
                            }
                            if !val.ty.is_int() {
                                return Err(err(
                                    format!(
                                        "shift amount must be an integer, found `{}`",
                                        val.ty.display(&self.mono.structs, &self.mono.enums)
                                    ),
                                    value.span,
                                ));
                            }
                        }
                    }
                    self.note_place_address(&place, &val);
                    let drop_old = if is_plain_assign {
                        self.compute_assign_drop(&place)
                    } else {
                        AssignDrop::Full
                    };
                    if is_direct_reinit {
                        self.moved[root] = false;
                        self.partial_moved[root].clear();
                    } else if is_field_reinit
                        && let Some((froot, fpath)) = super::moves::extract_field_path(&place)
                    {
                        self.clear_field_moved(froot, &fpath);
                    }
                    out.push(HirStmt::Assign {
                        target: place,
                        op: *op,
                        value: val,
                        drop_old,
                    });
                }
            }
            StmtKind::For {
                var,
                start,
                end,
                body,
            } => {
                super::items::check_variable_name(var, stmt.span)?;
                let end_hint = self
                    .infer_int_hint(end)
                    .or_else(|| self.infer_int_hint(start))
                    .or_else(|| {
                        if block_uses_var_as_index(body, var) {
                            Some(Ty::Usize)
                        } else {
                            None
                        }
                    });
                let (s, e) = self.check_range_bounds(start, end, end_hint)?;
                let loop_ty = s.ty.clone();
                if !loop_ty.is_int() || e.ty != loop_ty {
                    return Err(err(
                        format!(
                            "`for` range bounds must both have type `{}`",
                            loop_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        stmt.span,
                    ));
                }
                self.scopes.push(HashMap::new());
                let var_local = self.add_local(var.clone(), loop_ty, false, false);
                let hir_body = self.check_for_body(body, var_local)?;
                self.scopes.pop();
                out.push(HirStmt::For {
                    var_local,
                    start: s,
                    end: e,
                    body: hir_body,
                });
            }
            StmtKind::ForIter {
                bindings,
                is_tuple,
                iter,
                body,
            } => {
                self.check_for_iter(bindings, *is_tuple, iter, body, stmt.span, out)?;
            }
            StmtKind::While { cond, body } => {
                let checked = self.check_loop(LoopKind::While(cond), body)?;
                let cond = checked.cond.expect("a `while` has a condition");
                out.push(HirStmt::While { cond, body: checked.body });
            }
            StmtKind::Loop { body } => {
                let checked = self.check_loop(LoopKind::Loop, body)?;
                out.push(HirStmt::Loop { body: checked.body, breaks: checked.breaks });
            }
            // The function was checked with it (`check_requires`).
            StmtKind::Requires(_) => {}
            StmtKind::Defer(body) => out.push(HirStmt::Defer(self.check_deferred(body, "defer", stmt.span)?)),
            StmtKind::ErrDefer(body) => {
                let is_result_ret = matches!(
                    self.ret_ty,
                    Ty::Enum(eid)
                        if self.mono.enums[eid].lang == Some(LangItem::Result)
                );
                if !is_result_ret {
                    return Err(err(
                        "`errdefer` may only be used in a function returning `Result[T, E]`",
                        stmt.span,
                    ));
                }
                out.push(HirStmt::ErrDefer(self.check_deferred(body, "errdefer", stmt.span)?));
            }
            StmtKind::Expr(e) => {
                let value = self.check_expr(e, None)?;
                self.check_used(e, &value)?;
                out.push(HirStmt::Expr(value));
            }
        }
        Ok(())
    }

    /// The block of a `defer`. That what it uses is still there when it runs is a part of
    /// `check_loans`.
    fn check_deferred(&mut self, body: &Block, what: &str, span: ks_syntax::Span) -> Result<HirBlock, SemaError> {
        let saved_partial = self.partial_moved.clone();
        let saved_moved = self.moved.clone();
        let prev = std::mem::replace(&mut self.in_defer, true);
        // `?` is not allowed in there, so a wait must be able to end.
        let res = if self.uses_io(body) {
            self.check_shielded(body, Some(&Ty::Unit), span)
        } else {
            self.check_block(body, Some(&Ty::Unit))
        };
        self.in_defer = prev;
        let hb = res?;
        self.check_tail_used(body, &hb)?;
        // It moves them when the block around it ends.
        for (id, was_moved) in saved_moved.into_iter().enumerate() {
            if self.moved[id] && !was_moved {
                self.moved[id] = false;
                // Nothing in the function runs after an `errdefer`.
                if what == "defer" {
                    self.moved_in_defer.push(id);
                }
            }
        }
        for (i, saved_set) in saved_partial.iter().enumerate() {
            if self.partial_moved[i] != *saved_set {
                return Err(err(
                    format!("cannot partially move field of `{}` inside `{what}`", self.locals[i].name),
                    span,
                ));
            }
        }
        Ok(hb)
    }

    /// The two ends of a range. A plain number at the start takes the type of the end.
    pub(super) fn check_range_bounds(
        &mut self,
        start: &Expr,
        end: &Expr,
        hint: Option<Ty>,
    ) -> Result<(HirExpr, HirExpr), SemaError> {
        let mut s = self.check_expr(start, Some(&hint.unwrap_or(Ty::I64)))?;
        let e = self.check_expr(end, Some(&s.ty))?;
        if s.ty != e.ty && e.ty.is_int() && matches!(start.kind, ExprKind::IntLit(_, None)) {
            s = self.check_expr(start, Some(&e.ty))?;
        }
        self.check_range((start, &s), (end, &e))?;
        Ok((s, e))
    }

    pub(super) fn infer_int_hint(&self, expr: &Expr) -> Option<Ty> {
        match &expr.kind {
            ExprKind::IntLit(_, Some(suf)) => {
                Ty::from_primitive_name(suf).filter(|t| t.is_int())
            }
            ExprKind::Ident(name) => self
                .lookup_local(name)
                .map(|id| self.locals[id].ty.clone())
                .filter(|t| t.is_int()),
            ExprKind::Binary { op, lhs, rhs } => {
                if matches!(op, BinOp::Shl | BinOp::Shr) {
                    self.infer_int_hint(lhs)
                } else {
                    self.infer_int_hint(lhs).or_else(|| self.infer_int_hint(rhs))
                }
            }
            ExprKind::Unary { expr, .. } | ExprKind::Checked(expr) => self.infer_int_hint(expr),
            _ => None,
        }
    }

    pub(super) fn check_place(&mut self, expr: &Expr) -> Result<HirPlace, SemaError> {
        self.check_place_inner(expr, true)
    }

    pub(super) fn check_place_inner(
        &mut self,
        expr: &Expr,
        require_live: bool,
    ) -> Result<HirPlace, SemaError> {
        let place = self.check_place_build(expr)?;
        if require_live {
            self.check_place_not_moved(&place, expr.span)?;
        }
        Ok(place)
    }

    fn check_place_base(&mut self, expr: &Expr) -> Result<HirPlace, SemaError> {
        if self.is_storage(expr)? {
            self.check_place_build(expr)
        } else {
            self.temp_place(expr)
        }
    }

    /// A name for an element that an iterator lends out is the element, not the pointer to it.
    fn check_place_build(&mut self, expr: &Expr) -> Result<HirPlace, SemaError> {
        let place = self.check_place_parts(expr)?;
        Ok(match &place.ty {
            Ty::CapturePtr { ty, .. } => {
                let (ty, span) = ((**ty).clone(), place.span);
                HirPlace { kind: HirPlaceKind::DerefCapture(Box::new(place)), ty, span }
            }
            _ => place,
        })
    }

    fn check_place_parts(&mut self, expr: &Expr) -> Result<HirPlace, SemaError> {
        match &expr.kind {
            ExprKind::Ident(name) => {
                if let Some(id) = self.lookup_local(name) {
                    if self.broken.contains(&id) {
                        return Err(reported());
                    }
                    if let Some((list_place, idx_local, _)) = self.soa_elem_bindings.get(&id).cloned()
                    {
                        return Ok(HirPlace {
                            kind: HirPlaceKind::Index {
                                base: Box::new(list_place),
                                index: Box::new(HirExpr {
                                    kind: HirExprKind::Place(HirPlace {
                                        kind: HirPlaceKind::Local(idx_local),
                                        ty: Ty::Usize,
                                        span: expr.span,
                                    }),
                                    ty: Ty::Usize,
                                    span: expr.span,
                                }),
                            },
                            ty: self.locals[id].ty.clone(),
                            span: expr.span,
                        });
                    }
                    Ok(HirPlace {
                        kind: HirPlaceKind::Local(id),
                        ty: self.locals[id].ty.clone(),
                        span: expr.span,
                    })
                } else if let Some(cap_place) = self.lookup_capture_place(name, expr.span) {
                    Ok(cap_place)
                } else {
                    Err(err(format!("undefined variable `{name}`"), expr.span))
                }
            }
            ExprKind::Field { base, field } => {
                let b = self.check_place_base(base)?;
                let Ty::Struct(sid) = b.ty else {
                    return Err(err(
                        format!(
                            "field access `.{field}` on non-struct type `{}`",
                            b.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        expr.span,
                    ));
                };
                if self.mod_id != PRELUDE_MOD
                    && self.mono.structs[sid].lang == Some(LangItem::UnsafeCell)
                {
                    let mut e = err(
                        format!("unsafe operation: field `{field}` of `UnsafeCell` is not checked for races"),
                        expr.span,
                    );
                    e.hint = Some("use the pointer that `.get()` returns, inside an `unsafe` block".into());
                    return Err(e);
                }
                self.check_field_visible(sid, field, expr.span)?;
                let (idx, fty) = self.mono.structs[sid]
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (n, _))| n == field)
                    .map(|(i, (_, t))| (i, t.clone()))
                    .ok_or_else(|| {
                        err(
                            format!(
                                "no field `{field}` on type `{}`",
                                b.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            expr.span,
                        )
                    })?;
                Ok(HirPlace {
                    kind: HirPlaceKind::Field {
                        base: Box::new(b),
                        field_idx: idx,
                    },
                    ty: fty,
                    span: expr.span,
                })
            }
            ExprKind::TupleIndex { base, index } => {
                let b = self.check_place_build(base)?;
                let Ty::Tuple(elems) = &b.ty else {
                    return Err(err(
                        format!(
                            "tuple index `.{index}` on non-tuple type `{}`",
                            b.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        expr.span,
                    ));
                };
                let ety = elems.get(*index).cloned().ok_or_else(|| {
                    err(
                        format!(
                            "tuple index `.{index}` out of bounds for tuple of length {}",
                            elems.len()
                        ),
                        expr.span,
                    )
                })?;
                Ok(HirPlace {
                    kind: HirPlaceKind::TupleIndex {
                        base: Box::new(b),
                        index: *index,
                    },
                    ty: ety,
                    span: expr.span,
                })
            }
            ExprKind::Index { base, index } => {
                let b = self.check_place_base(base)?;
                if self.mono.is_deque(&b.ty) {
                    return self.deque_element(base, index, expr.span);
                }
                let elem_ty = match &b.ty {
                    Ty::Array { elem, .. } | Ty::Slice(elem) | Ty::SliceMut(elem) => {
                        (**elem).clone()
                    }
                    other => {
                        if let Some(et) = self.mono.list_elem_ty(other) {
                            et
                        } else {
                            return Err(err(
                                format!(
                                    "cannot index type `{}`",
                                    b.ty.display(&self.mono.structs, &self.mono.enums)
                                ),
                                expr.span,
                            ));
                        }
                    }
                };
                let idx = self.check_expr(index, Some(&Ty::Usize))?;
                if idx.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "array index must be `usize`, found `{}`",
                            idx.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        index.span,
                    ));
                }
                Ok(HirPlace {
                    kind: HirPlaceKind::Index {
                        base: Box::new(b),
                        index: Box::new(idx),
                    },
                    ty: elem_ty,
                    span: expr.span,
                })
            }
            ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::Try(_) if self.is_call_place(expr)? => {
                match self.check_expr(expr, None)?.kind {
                    HirExprKind::Place(p) => Ok(p),
                    _ => unreachable!("checked above"),
                }
            }
            _ => Err(err("expression is not a mutable place", expr.span)),
        }
    }

    pub(super) fn check_for_iter(
        &mut self,
        bindings: &[String],
        is_tuple: bool,
        iter_expr: &Expr,
        body: &Block,
        span: ks_syntax::Span,
        out: &mut Vec<HirStmt>,
    ) -> Result<(), SemaError> {
        bindings.iter().try_for_each(|name| super::items::check_variable_name(name, span))?;
        // Direct `for p in ps` over a `List[T]` place (both `@soa` and normal AoS):
        // borrows each element read-only without copying, and for `@soa` projects `p.f`
        // directly to field `f`'s array without touching untouched fields.
        if !is_tuple
            && matches!(
                iter_expr.kind,
                ExprKind::Ident(_)
                    | ExprKind::Field { .. }
                    | ExprKind::Index { .. }
                    | ExprKind::TupleIndex { .. }
            )
            && let Ok(base_place) = self.check_place_inner(iter_expr, true)
            // The loop would run the call again in every iteration.
            && base_place.root_call().is_none()
            && let Ty::Struct(list_sid) = base_place.ty
            && self.mono.structs[list_sid].lang == Some(LangItem::List)
        {
            let elem_ty = self.mono.struct_origin[list_sid].2[0].clone();
            let is_soa_list = self.mono.structs[list_sid].soa_elem.is_some();
            let len_expr = self.check_method_call(
                iter_expr,
                "std.len",
                &[],
                &[],
                Some(&Ty::Usize),
                iter_expr.span,
            )?;
            let idx_local = self.add_local("__for_idx".into(), Ty::Usize, false, false);
            self.scopes.push(HashMap::new());
            let elem_local = self.add_local_with_drop(
                bindings[0].clone(),
                elem_ty.clone(),
                false,
                !is_soa_list,
                false,
            );
            self.borrowed[elem_local] = is_soa_list || !self.mono.ty_is_copy(&elem_ty);
            if is_soa_list {
                self.soa_elem_bindings
                    .insert(elem_local, (base_place.clone(), idx_local, false));
            }
            let hb_res = self.check_for_body(body, idx_local);
            if is_soa_list {
                self.soa_elem_bindings.remove(&elem_local);
            }
            let hb = hb_res?;
            self.scopes.pop();
            let mut loop_stmts = Vec::with_capacity(hb.stmts.len() + 2);
            let part = if is_soa_list { HoldPart::Elements } else { HoldPart::Len };
            loop_stmts.push(HirStmt::Hold { place: base_place.clone(), part });
            if !is_soa_list {
                let elem_place = HirPlace {
                    kind: HirPlaceKind::Index {
                        base: Box::new(base_place),
                        index: Box::new(HirExpr {
                            kind: HirExprKind::Place(HirPlace {
                                kind: HirPlaceKind::Local(idx_local),
                                ty: Ty::Usize,
                                span: iter_expr.span,
                            }),
                            ty: Ty::Usize,
                            span: iter_expr.span,
                        }),
                    },
                    ty: elem_ty,
                    span: iter_expr.span,
                };
                loop_stmts.push(HirStmt::BindBorrow {
                    local_id: elem_local,
                    place: elem_place,
                });
            }
            loop_stmts.extend(hb.stmts);
            out.push(HirStmt::For {
                var_local: idx_local,
                start: HirExpr {
                    kind: HirExprKind::UsizeLit(0),
                    ty: Ty::Usize,
                    span: iter_expr.span,
                },
                end: len_expr,
                body: HirBlock {
                    stmts: loop_stmts,
                    tail: hb.tail,
                    ty: Ty::Unit,
                    partial_drops: hb.partial_drops,
                },
            });
            return Ok(());
        }

        // Virtual SoA iteration for `for p in ps.iter()` and `for m in ps.iter_mut()`
        // on `@soa` `List[T]`: projects field accesses directly to per-field arrays.
        if !is_tuple
            && let ExprKind::MethodCall {
                base,
                method,
                type_args,
                args,
            } = &iter_expr.kind
            && matches!(method.as_str(), "iter" | "iter_mut")
            && type_args.is_empty()
            && args.is_empty()
            && matches!(
                base.kind,
                ExprKind::Ident(_)
                    | ExprKind::Field { .. }
                    | ExprKind::Index { .. }
                    | ExprKind::TupleIndex { .. }
            )
            && let Ok(base_place) = self.check_place_inner(base, true)
            && base_place.root_call().is_none()
            && let Ty::Struct(list_sid) = base_place.ty
            && let Some(elem_sid) = self.mono.structs[list_sid].soa_elem
            && self.mono.program_method(self.mod_id, &base_place.ty, method).is_none()
        {
            let elem_ty = Ty::Struct(elem_sid);
                if method == "iter_mut" {
                    if !self.place_is_mutable(&base_place) {
                        return Err(err(
                            format!(
                                "cannot call `iter_mut` on immutable `{}` (declare it with `var`)",
                                self.locals[place_root_local(&base_place)].name
                            ),
                            base.span,
                        ));
                    }
                }
                let len_expr = self.check_method_call(
                    base,
                    "std.len",
                    &[],
                    &[],
                    Some(&Ty::Usize),
                    iter_expr.span,
                )?;
                let idx_local = self.add_local("__soa_idx".into(), Ty::Usize, false, false);
                self.scopes.push(HashMap::new());
                let bind_ty = if method == "iter_mut" {
                    let me_sid = self.mono.lang_struct(
                        LangItem::MutElem,
                        vec![elem_ty.clone()],
                        iter_expr.span,
                    )?;
                    Ty::Struct(me_sid)
                } else {
                    elem_ty.clone()
                };
                let elem_local = self.add_local_with_drop(
                    bindings[0].clone(),
                    bind_ty,
                    false,
                    false,
                    false,
                );
                self.borrowed[elem_local] = true;
                let part = match method.as_str() {
                    "iter_mut" => HoldPart::OtherElements(idx_local),
                    _ => HoldPart::Elements,
                };
                let hold = HirStmt::Hold { place: base_place.clone(), part };
                if method == "iter_mut" {
                    self.soa_mut_iter_bindings
                        .insert(elem_local, (base_place, idx_local));
                } else {
                    self.soa_elem_bindings
                        .insert(elem_local, (base_place, idx_local, false));
                }
                let hb_res = self.check_for_body(body, idx_local);
                if method == "iter_mut" {
                    self.soa_mut_iter_bindings.remove(&elem_local);
                } else {
                    self.soa_elem_bindings.remove(&elem_local);
                }
                let mut hb = hb_res?;
                hb.stmts.insert(0, hold);
                self.scopes.pop();
                out.push(HirStmt::For {
                    var_local: idx_local,
                    start: HirExpr {
                        kind: HirExprKind::UsizeLit(0),
                        ty: Ty::Usize,
                        span: iter_expr.span,
                    },
                    end: len_expr,
                    body: hb,
                });
                return Ok(());
        }

        // Zero-copy borrowed projection loop for `for x in xs.iter()` over non-`Copy`
        // `List[T]`, `Slice[T]`, or `SliceMut[T]` places: a counted loop instead of
        // `SliceIter.next()`.
        if !is_tuple
            && let ExprKind::MethodCall {
                base,
                method,
                type_args,
                args,
            } = &iter_expr.kind
            && method == "iter"
            && type_args.is_empty()
            && args.is_empty()
        {
            let recv = self.check_expr(base, None)?;
            let elem_ty_opt = match &recv.ty {
                Ty::Slice(e) | Ty::SliceMut(e) => Some(e.as_ref().clone()),
                Ty::Struct(sid)
                    if self.mono.structs[*sid].lang == Some(LangItem::List) =>
                {
                    Some(self.mono.struct_origin[*sid].2[0].clone())
                }
                _ => None,
            };
            if let Some(elem_ty) = elem_ty_opt
                && !self.mono.ty_is_copy(&elem_ty)
                && self.mono.program_method(self.mod_id, &recv.ty, method).is_none()
                && let HirExprKind::Place(base_place) = recv.kind
                // The loop would run the call again in every iteration.
                && base_place.root_call().is_none()
            {
                let len_expr = self.check_method_call(
                    base,
                    "std.len",
                    &[],
                    &[],
                    Some(&Ty::Usize),
                    iter_expr.span,
                )?;
                let idx_local = self.add_local("__for_idx".into(), Ty::Usize, false, false);
                self.scopes.push(HashMap::new());
                let elem_local = self.add_local_with_drop(
                    bindings[0].clone(),
                    elem_ty.clone(),
                    false,
                    !self.mono.owns_nothing(&elem_ty),
                    false,
                );
                self.borrowed[elem_local] = !self.mono.ty_is_copy(&elem_ty);
                let hold = HirStmt::Hold { place: base_place.clone(), part: HoldPart::Len };
                let elem_place = HirPlace {
                    kind: HirPlaceKind::Index {
                        base: Box::new(base_place),
                        index: Box::new(HirExpr {
                            kind: HirExprKind::Place(HirPlace {
                                kind: HirPlaceKind::Local(idx_local),
                                ty: Ty::Usize,
                                span: iter_expr.span,
                            }),
                            ty: Ty::Usize,
                            span: iter_expr.span,
                        }),
                    },
                    ty: elem_ty,
                    span: iter_expr.span,
                };
                let hb = self.check_for_body(body, idx_local)?;
                self.scopes.pop();
                let mut loop_stmts = Vec::with_capacity(hb.stmts.len() + 2);
                loop_stmts.push(hold);
                loop_stmts.push(if self.locals[elem_local].is_param_ptr {
                    HirStmt::BindBorrow { local_id: elem_local, place: elem_place }
                } else {
                    // Read once: what is known about it stays true.
                    let (ty, span) = (elem_place.ty.clone(), elem_place.span);
                    let value = HirExpr { kind: HirExprKind::Place(elem_place), ty, span };
                    HirStmt::Let { local_id: elem_local, value }
                });
                loop_stmts.extend(hb.stmts);
                out.push(HirStmt::For {
                    var_local: idx_local,
                    start: HirExpr {
                        kind: HirExprKind::UsizeLit(0),
                        ty: Ty::Usize,
                        span: iter_expr.span,
                    },
                    end: len_expr,
                    body: HirBlock {
                        stmts: loop_stmts,
                        tail: hb.tail,
                        ty: Ty::Unit,
                        partial_drops: hb.partial_drops,
                    },
                });
                return Ok(());
            }
        }

        let iter_hir = self.check_expr(iter_expr, None)?;
        // A list that a call lent, as in `for x in w.get()`. The loops above evaluate the place in
        // every iteration, a view only once.
        if let HirExprKind::Place(place) = &iter_hir.kind
            && place.root_call().is_some()
            && let Some(elem) = self.mono.list_elem_ty(&place.ty)
            && (self.mono.ty_is_copy(&elem) || !matches!(elem, Ty::Struct(id) if self.mono.structs[id].is_soa))
        {
            let kind = ExprKind::MethodCall {
                base: Box::new(iter_expr.clone()),
                method: "std.iter".into(),
                type_args: Vec::new(),
                args: Vec::new(),
            };
            let view = Expr { kind, span: iter_expr.span };
            return self.check_for_iter(bindings, is_tuple, &view, body, span, out);
        }
        let iter_hir = self.consume_if_non_copy(iter_hir)?;
        let iter_ty = iter_hir.ty.clone();

        // Direct `for x in slice` over `Slice[T]` or `SliceMut[T]` (including `list[a..b]`
        // and `slice[a..b]`): evaluates the slice once, extracts raw `(ptr, len)`, and iterates
        // `0..len` via raw pointer load (`Copy` `T`) or raw pointer borrow (non-`Copy` `T`)
        // with zero per-element bounds checks.
        if let Ty::Slice(elem_box) | Ty::SliceMut(elem_box) = &iter_ty {
            let elem_ty = elem_box.as_ref().clone();
            let is_mut = matches!(&iter_ty, Ty::SliceMut(_));
            let slice_local = self.add_local("__for_slice".into(), iter_ty.clone(), false, false);
            let mut stmts = Vec::with_capacity(3);
            let slice_ref = |sp: ks_syntax::Span| HirExpr {
                kind: HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(slice_local),
                    ty: iter_ty.clone(),
                    span: sp,
                }),
                ty: iter_ty.clone(),
                span: sp,
            };
            let raw_ptr_builtin = if is_mut {
                Builtin::SliceMutRawPtr(elem_ty.clone())
            } else {
                Builtin::SliceRawPtr(elem_ty.clone())
            };
            let len_builtin = if is_mut {
                Builtin::SliceMutLen(elem_ty.clone())
            } else {
                Builtin::SliceLen(elem_ty.clone())
            };
            let ptr_ty = Ty::Ptr(Box::new(elem_ty.clone()));
            let ptr_local = self.add_local("__for_ptr".into(), ptr_ty.clone(), false, false);
            stmts.push(HirStmt::Let {
                local_id: ptr_local,
                value: HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(raw_ptr_builtin),
                        args: vec![HirArg::Value(slice_ref(iter_expr.span))],
                    },
                    ty: ptr_ty.clone(),
                    span: iter_expr.span,
                },
            });
            let len_local = self.add_local("__for_len".into(), Ty::Usize, false, false);
            stmts.push(HirStmt::Let {
                local_id: len_local,
                value: HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(len_builtin),
                        args: vec![HirArg::Value(slice_ref(iter_expr.span))],
                    },
                    ty: Ty::Usize,
                    span: iter_expr.span,
                },
            });

            let idx_local = self.add_local("__for_idx".into(), Ty::Usize, false, false);
            // Lent or not, a value that owns nothing is read once.
            let is_copy = self.mono.owns_nothing(&elem_ty);
            self.scopes.push(HashMap::new());
            let mut loop_stmts = Vec::new();
            let elem_local = self.add_local_with_drop(
                if is_tuple {
                    "__for_item".into()
                } else {
                    bindings[0].clone()
                },
                elem_ty.clone(),
                false,
                !is_copy,
                false,
            );
            self.borrowed[elem_local] = !self.mono.ty_is_copy(&elem_ty);

            let ptr_place = HirExpr {
                kind: HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(ptr_local),
                    ty: ptr_ty.clone(),
                    span: iter_expr.span,
                }),
                ty: ptr_ty.clone(),
                span: iter_expr.span,
            };
            let idx_place = HirExpr {
                kind: HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(idx_local),
                    ty: Ty::Usize,
                    span: iter_expr.span,
                }),
                ty: Ty::Usize,
                span: iter_expr.span,
            };
            if is_copy {
                loop_stmts.push(HirStmt::Let {
                    local_id: elem_local,
                    value: HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrReadAt(elem_ty.clone())),
                            args: vec![HirArg::Value(ptr_place), HirArg::Value(idx_place)],
                        },
                        ty: elem_ty.clone(),
                        span: iter_expr.span,
                    },
                });
            } else {
                loop_stmts.push(HirStmt::Let {
                    local_id: elem_local,
                    value: HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrOffsetUsize(elem_ty.clone())),
                            args: vec![HirArg::Value(ptr_place), HirArg::Value(idx_place)],
                        },
                        ty: ptr_ty,
                        span: iter_expr.span,
                    },
                });
            }

            if is_tuple {
                let Ty::Tuple(elem_tys) = &elem_ty else {
                    self.scopes.pop();
                    return Err(err(
                        format!(
                            "cannot destructure non-tuple `for` item type `{}`",
                            elem_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                };
                if bindings.len() != elem_tys.len() {
                    self.scopes.pop();
                    return Err(err(
                        format!(
                            "`for` tuple pattern has {} bindings, expected {}",
                            bindings.len(),
                            elem_tys.len()
                        ),
                        span,
                    ));
                }
                for (idx, (bname, ety)) in bindings.iter().zip(elem_tys.iter()).enumerate() {
                    if bname == "_" {
                        continue;
                    }
                    let ety_copy = self.mono.owns_nothing(ety);
                    let blid = self.add_local_with_drop(
                        bname.clone(),
                        ety.clone(),
                        false,
                        !ety_copy,
                        false,
                    );
                    self.borrowed[blid] = !self.mono.ty_is_copy(ety);
                    let place = HirPlace {
                        kind: HirPlaceKind::TupleIndex {
                            base: Box::new(HirPlace {
                                kind: HirPlaceKind::Local(elem_local),
                                ty: elem_ty.clone(),
                                span,
                            }),
                            index: idx,
                        },
                        ty: ety.clone(),
                        span,
                    };
                    if ety_copy {
                        loop_stmts.push(HirStmt::Let {
                            local_id: blid,
                            value: HirExpr {
                                kind: HirExprKind::Place(place),
                                ty: ety.clone(),
                                span,
                            },
                        });
                    } else {
                        loop_stmts.push(HirStmt::BindBorrow {
                            local_id: blid,
                            place,
                        });
                    }
                }
            }

            let hb = self.check_for_body(body, idx_local)?;
            self.scopes.pop();
            loop_stmts.extend(hb.stmts);
            stmts.push(HirStmt::For {
                var_local: idx_local,
                start: HirExpr {
                    kind: HirExprKind::UsizeLit(0),
                    ty: Ty::Usize,
                    span: iter_expr.span,
                },
                end: HirExpr {
                    kind: HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::Local(len_local),
                        ty: Ty::Usize,
                        span: iter_expr.span,
                    }),
                    ty: Ty::Usize,
                    span: iter_expr.span,
                },
                body: HirBlock {
                    stmts: loop_stmts,
                    tail: hb.tail,
                    ty: Ty::Unit,
                    partial_drops: hb.partial_drops,
                },
            });
            out.push(loop_over(slice_local, iter_hir, stmts, span));
            return Ok(());
        }

        let iter_trait = self.mono.lang_key(LangItem::Iter);
        let Some((next_fid, true)) =
            self.mono
                .instantiate_trait_method(&iter_trait, &iter_ty, "next", Vec::new(), iter_expr.span)?
        else {
            return Err(self.not_a_loop(iter_expr, &iter_ty));
        };
        let opt_ty = self.mono.fn_sigs[next_fid].ret_ty.clone();
        let Ty::Enum(opt_eid) = opt_ty else {
            return Err(err("`Iter.next` must return `Option[Item]`", iter_expr.span));
        };
        let item_ty = self.mono.enums[opt_eid].variants[0].fields[0].1.clone();

        let it_local = self.add_local("__for_iter".into(), iter_ty.clone(), true, false);

        let next_call = HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Fn(next_fid),
                args: vec![HirArg::Inout(HirPlace {
                    kind: HirPlaceKind::Local(it_local),
                    ty: iter_ty.clone(),
                    span: iter_expr.span,
                })],
            },
            ty: opt_ty,
            span: iter_expr.span,
        };

        self.scopes.push(HashMap::new());
        let mut arm_stmts = Vec::new();
        let item_local = if is_tuple {
            self.add_local_with_drop(
                "__for_item".into(),
                item_ty.clone(),
                false,
                false,
                false,
            )
        } else {
            self.add_local(bindings[0].clone(), item_ty.clone(), false, false)
        };
        if is_tuple {
            let Ty::Tuple(elem_tys) = &item_ty else {
                return Err(err(
                    format!(
                        "cannot destructure non-tuple `for` item type `{}`",
                        item_ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    span,
                ));
            };
            if bindings.len() != elem_tys.len() {
                return Err(err(
                    format!(
                        "`for` tuple pattern has {} bindings, expected {}",
                        bindings.len(),
                        elem_tys.len()
                    ),
                    span,
                ));
            }
            for (idx, (bname, ety)) in bindings.iter().zip(elem_tys.iter()).enumerate() {
                let ety_copy = self.mono.owns_nothing(ety);
                if bname == "_" && ety_copy {
                    continue;
                }
                let local_name = if bname == "_" {
                    "__for_discard".to_string()
                } else {
                    bname.clone()
                };
                let blid = self.add_local(local_name, ety.clone(), false, false);
                let place = HirPlace {
                    kind: HirPlaceKind::TupleIndex {
                        base: Box::new(HirPlace {
                            kind: HirPlaceKind::Local(item_local),
                            ty: item_ty.clone(),
                            span,
                        }),
                        index: idx,
                    },
                    ty: ety.clone(),
                    span,
                };
                let kind = if ety_copy {
                    HirExprKind::Place(place)
                } else {
                    self.partial_moved[item_local].insert(vec![idx]);
                    HirExprKind::MoveField(place)
                };
                arm_stmts.push(HirStmt::Let {
                    local_id: blid,
                    value: HirExpr {
                        kind,
                        ty: ety.clone(),
                        span,
                    },
                });
            }
        }
        let mut hir_body = self.check_for_body(body, item_local)?;
        self.scopes.pop();
        if !arm_stmts.is_empty() {
            arm_stmts.append(&mut hir_body.stmts);
            hir_body.stmts = arm_stmts;
        }

        // The item ends with the arm.
        let partial_drops = hir_body.partial_drops.clone();
        let match_expr = HirExpr {
            kind: HirExprKind::Match {
                scrutinee: Box::new(next_call),
                arms: vec![
                    HirMatchArm {
                        pattern: HirPattern::Variant {
                            enum_id: opt_eid,
                            variant_idx: 0,
                            fields: vec![HirPattern::Bind(item_local)],
                        },
                        body: HirExpr {
                            kind: HirExprKind::Block(hir_body),
                            ty: Ty::Unit,
                            span: body.span,
                        },
                        partial_drops,
                    },
                    HirMatchArm {
                        pattern: HirPattern::Variant {
                            enum_id: opt_eid,
                            variant_idx: 1,
                            fields: Vec::new(),
                        },
                        body: HirExpr {
                            kind: HirExprKind::Break {
                                partial_drops: Vec::new(),
                            },
                            ty: Ty::Unit,
                            span,
                        },
                        partial_drops: Vec::new(),
                    },
                ],
            },
            ty: Ty::Unit,
            span,
        };

        let the_loop = HirStmt::Loop {
            body: HirBlock {
                stmts: vec![HirStmt::Expr(match_expr)],
                tail: None,
                ty: Ty::Unit,
                partial_drops: Vec::new(),
            },
            breaks: true,
        };
        out.push(loop_over(it_local, iter_hir, vec![the_loop], span));
        Ok(())
    }
}

/// `match iter { local => stmts }`: what `iter` borrows from may be a temporary, as in
/// `for x in make()[..]`, and the temporaries of a `match` live until it ends.
fn loop_over(local: usize, iter: HirExpr, stmts: Vec<HirStmt>, span: ks_syntax::Span) -> HirStmt {
    let body = HirBlock { stmts, tail: None, ty: Ty::Unit, partial_drops: Vec::new() };
    let arm = HirMatchArm {
        pattern: HirPattern::Bind(local),
        body: HirExpr { kind: HirExprKind::Block(body), ty: Ty::Unit, span },
        partial_drops: Vec::new(),
    };
    HirStmt::Expr(HirExpr {
        kind: HirExprKind::Match { scrutinee: Box::new(iter), arms: vec![arm] },
        ty: Ty::Unit,
        span,
    })
}

pub(super) fn block_uses_var_as_index(block: &Block, var: &str) -> bool {
    block.stmts.iter().any(|s| stmt_uses_var_as_index(s, var))
        || block
            .tail
            .as_ref()
            .is_some_and(|e| expr_uses_var_as_index(e, var))
}

fn stmt_uses_var_as_index(stmt: &Stmt, var: &str) -> bool {
    match &stmt.kind {
        StmtKind::Binding { value, .. } | StmtKind::TupleBinding { value, .. } => {
            expr_uses_var_as_index(value, var)
        }
        StmtKind::Assign { target, value, .. } => {
            expr_uses_var_as_index(target, var) || expr_uses_var_as_index(value, var)
        }
        StmtKind::For {
            start, end, body, ..
        } => {
            expr_uses_var_as_index(start, var)
                || expr_uses_var_as_index(end, var)
                || block_uses_var_as_index(body, var)
        }
        StmtKind::ForIter { iter, body, .. } => {
            expr_uses_var_as_index(iter, var) || block_uses_var_as_index(body, var)
        }
        StmtKind::While { cond, body } => {
            expr_uses_var_as_index(cond, var) || block_uses_var_as_index(body, var)
        }
        StmtKind::Loop { body } | StmtKind::Defer(body) | StmtKind::ErrDefer(body) => {
            block_uses_var_as_index(body, var)
        }
        StmtKind::Expr(e) | StmtKind::Requires(e) => expr_uses_var_as_index(e, var),
    }
}

fn expr_contains_ident(expr: &Expr, var: &str) -> bool {
    match &expr.kind {
        ExprKind::Ident(n) => n == var,
        ExprKind::Binary { lhs, rhs, .. } => {
            expr_contains_ident(lhs, var) || expr_contains_ident(rhs, var)
        }
        ExprKind::Unary { expr, .. } | ExprKind::Checked(expr) => expr_contains_ident(expr, var),
        _ => false,
    }
}

fn expr_uses_var_as_index(expr: &Expr, var: &str) -> bool {
    match &expr.kind {
        ExprKind::Index { base, index } => {
            expr_contains_ident(index, var)
                || expr_uses_var_as_index(base, var)
                || expr_uses_var_as_index(index, var)
        }
        ExprKind::Slice { base, start, end } => {
            expr_uses_var_as_index(base, var)
                || start.as_ref().is_some_and(|e| expr_uses_var_as_index(e, var))
                || end.as_ref().is_some_and(|e| expr_uses_var_as_index(e, var))
        }
        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => {
            expr_uses_var_as_index(base, var)
        }
        ExprKind::MethodCall { base, args, .. } => {
            expr_uses_var_as_index(base, var)
                || args.iter().any(|a| expr_uses_var_as_index(&a.expr, var))
        }
        ExprKind::Call { args, .. } => args.iter().any(|a| expr_uses_var_as_index(&a.expr, var)),
        ExprKind::CallValue { callee, args } => {
            expr_uses_var_as_index(callee, var) || args.iter().any(|a| expr_uses_var_as_index(&a.expr, var))
        }
        ExprKind::ArrayLit(elems) | ExprKind::TupleLit(elems) => {
            elems.iter().any(|e| expr_uses_var_as_index(e, var))
        }
        ExprKind::StructLit { fields, .. } => {
            fields.iter().any(|f| expr_uses_var_as_index(&f.value, var))
        }
        ExprKind::Unary { expr, .. } | ExprKind::Move(expr) | ExprKind::Try(expr) | ExprKind::Checked(expr) => {
            expr_uses_var_as_index(expr, var)
        }
        ExprKind::Binary { lhs, rhs, .. } => {
            expr_uses_var_as_index(lhs, var) || expr_uses_var_as_index(rhs, var)
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            expr_uses_var_as_index(cond, var)
                || block_uses_var_as_index(then_block, var)
                || else_branch
                    .as_ref()
                    .is_some_and(|e| expr_uses_var_as_index(e, var))
        }
        ExprKind::Match { scrutinee, arms } => {
            expr_uses_var_as_index(scrutinee, var)
                || arms.iter().any(|a| expr_uses_var_as_index(&a.body, var))
        }
        ExprKind::Block(b)
        | ExprKind::Comptime(b)
        | ExprKind::Unsafe(b)
        | ExprKind::Relaxed(b)
        | ExprKind::CancelShield(b) => block_uses_var_as_index(b, var),
        ExprKind::TaskGroup { body, .. }
        | ExprKind::Region { body, .. }
        | ExprKind::ParFor { body, .. }
        | ExprKind::VectorFor { body, .. } => block_uses_var_as_index(body, var),
        ExprKind::Return(Some(e)) => expr_uses_var_as_index(e, var),
        ExprKind::FStr(parts) => parts.iter().any(|p| match p {
            ks_syntax::FStrPart::Placeholder { expr, .. } => expr_uses_var_as_index(expr, var),
            ks_syntax::FStrPart::Literal(_) => false,
        }),
        _ => false,
    }
}

pub(super) fn hir_block_diverges(b: &HirBlock) -> bool {
    if let Some(t) = &b.tail
        && hir_expr_diverges(t)
    {
        return true;
    }
    b.stmts.iter().any(hir_stmt_diverges)
}

pub(super) fn hir_stmt_diverges(s: &HirStmt) -> bool {
    match s {
        HirStmt::Expr(e) => hir_expr_diverges(e),
        HirStmt::Loop { breaks, .. } => !breaks,
        _ => false,
    }
}

pub(super) fn hir_expr_diverges(e: &HirExpr) -> bool {
    match &e.kind {
        HirExprKind::Return { .. }
        | HirExprKind::Break { .. }
        | HirExprKind::Continue { .. }
        | HirExprKind::Call { callee: HirCallee::Builtin(Builtin::Abort), .. } => true,
        HirExprKind::Match { scrutinee, arms } => {
            hir_expr_diverges(scrutinee) || arms.iter().all(|a| hir_expr_diverges(&a.body))
        }
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => hir_block_diverges(b),
        HirExprKind::If {
            then_block,
            else_branch: Some(eb),
            ..
        } => hir_block_diverges(then_block) && hir_expr_diverges(eb),
        _ => false,
    }
}

fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(_) => true,
        ExprKind::Move(e) => is_place(e),
        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => is_place(base),
        _ => false,
    }
}
