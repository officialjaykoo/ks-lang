//! `vector for`: a main loop over `width` lanes at a time, then a scalar loop for the rest.
//!
//! In the main loop every variable of the body holds one value per lane (`Simd[T, W]`; a `bool`
//! is `Simd[bool, W]`). Values that are equal in all lanes stay scalar: outer variables, inner
//! `for` variables and loop counters. The scalar loop variable is the index of lane 0, so a
//! unit-stride index is computed by the scalar code.
//!
//! Control flow becomes masks: `if` runs both sides and selects, `while` runs until no lane is
//! active. A lane that is masked out must not trap, touch memory, or change a variable.

use std::collections::{HashMap, HashSet};

use ks_sema::{
    may_write, Builtin, CastKind, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirPlace, HirPlaceKind, HirStmt, SimdOp, Ty,
};
use ks_syntax::{AssignOp, BinOp, Span, UnaryOp};

use crate::ir::*;

use super::{MirBuilder, MirLowerError, MirScopeFrame};

/// Code that runs after the statement being lowered.
#[derive(Clone, Copy)]
enum Later<'a> {
    Rest(&'a [HirStmt], Option<&'a HirExpr>),
    Expr(&'a HirExpr),
    Local(usize),
}

struct Lanes<'a> {
    iv: usize,
    width: usize,
    /// The variables with a value per lane. All others are scalar.
    vars: HashMap<usize, LocalId>,
    /// `while` counters: equal in all lanes that are still active, and not read afterwards.
    counters: HashSet<usize>,
    /// The active lanes; `None` if all are.
    mask: Option<Operand>,
    later: Vec<Later<'a>>,
}

impl Lanes<'_> {
    fn ty(&self, elem: &Ty) -> Ty {
        Ty::Simd { elem: Box::new(elem.clone()), len: self.width }
    }

    /// True if `e` has the same value in all lanes and can be computed whether or not one is
    /// active.
    fn is_uniform(&self, e: &HirExpr) -> bool {
        match &e.kind {
            HirExprKind::Place(p) => matches!(p.kind, HirPlaceKind::Local(id) if !self.vars.contains_key(&id)),
            HirExprKind::Unary { expr, .. } | HirExprKind::Cast { expr, .. } => self.is_uniform(expr),
            HirExprKind::Binary { op, lhs, rhs } => {
                !matches!(op, BinOp::And | BinOp::Or)
                    && !int_div(*op, &lhs.ty)
                    && self.is_uniform(lhs)
                    && self.is_uniform(rhs)
            }
            _ => is_literal(e),
        }
    }

    /// `iv`, `iv + offset`, `offset + iv` or `iv - offset`. The checker accepts no other index that differs
    /// between lanes.
    fn is_unit_stride(&self, index: &HirExpr) -> bool {
        let is_iv = |e: &HirExpr| local_of(e) == Some(self.iv);
        is_iv(index)
            || matches!(&index.kind, HirExprKind::Binary { op: BinOp::Add, lhs, rhs } if is_iv(lhs) || is_iv(rhs))
            || matches!(&index.kind, HirExprKind::Binary { op: BinOp::Sub, lhs, .. } if is_iv(lhs))
    }

    fn is_read_later(&self, id: usize) -> bool {
        self.later.iter().any(|l| match l {
            Later::Rest(stmts, tail) => stmts_read(stmts, *tail, id),
            Later::Expr(e) => expr_reads(e, id),
            Later::Local(l) => *l == id,
        })
    }
}

impl<'a> MirBuilder<'a> {
    pub(super) fn lower_vector_for(
        &mut self,
        var: usize,
        start: &'a HirExpr,
        end: &'a HirExpr,
        width: usize,
        body: &'a HirBlock,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let Some(start_op) = self.lower_expr(start)? else {
            return Ok(None);
        };
        // Both loops read the bounds.
        let start_op = self.hold(start_op, start, true, false);
        let Some(end_op) = self.lower_expr(end)? else {
            return Ok(None);
        };
        let end_op = self.hold(end_op, end, true, false);

        // `split = start + (max(end - start, 0) & !(width - 1))`
        let ty = &start.ty;
        let runs = self.binary(BinOp::Lt, start_op.clone(), end_op.clone(), Ty::Bool, span);
        let len = self.binary(BinOp::Sub, end_op.clone(), start_op.clone(), ty.clone(), span);
        if let Operand::Copy(len) = &len {
            self.wraps.insert(len.local);
        }
        let len = self.select(runs, len, Operand::Const(int_const(0, ty)), span);
        let whole = Operand::Const(int_const(-(width as i128), ty));
        let len = self.binary(BinOp::BitAnd, len, whole, ty.clone(), span);
        let split = self.binary(BinOp::Add, start_op.clone(), len, ty.clone(), span);

        let mut v = Lanes {
            iv: var,
            width,
            vars: HashMap::new(),
            counters: HashSet::new(),
            mask: None,
            later: Vec::new(),
        };
        let var_mid = self.mir_local(var);
        self.emit_counted_loop(var_mid, ty, start_op, split.clone(), width, span, |b| {
            let first = b.splat(Operand::Copy(Place::from_local(var_mid, ty.clone())), ty, &v, span);
            let ramp = (0..width).map(|k| Operand::Const(int_const(k as i128, ty))).collect();
            let ramp = b.simd_op(SimdOp::From, ramp, v.ty(ty), span);
            let lanes = b.binary(BinOp::Add, first, ramp, v.ty(ty), span);
            let slot = b.new_raw_temp(v.ty(ty), span);
            b.set(slot, lanes, span);
            v.vars.insert(var, slot);
            b.lower_lane_block(body, &mut v).map(|_| ())
        })?;

        self.emit_for_loop(var_mid, ty, split, end_op, body, span)?;
        Ok(None)
    }

    fn lower_lane_block(&mut self, block: &'a HirBlock, v: &mut Lanes<'a>) -> Result<Option<Operand>, MirLowerError> {
        let depth = self.scope_stack.len();
        self.scope_stack.push(MirScopeFrame { is_loop_body: false, cleanups: Vec::new() });
        let tail = block.tail.as_deref();
        for (i, stmt) in block.stmts.iter().enumerate() {
            if let Some(id) = while_counter(&block.stmts[i..], tail) {
                v.counters.insert(id);
            }
            v.later.push(Later::Rest(&block.stmts[i + 1..], tail));
            self.lower_lane_stmt(stmt, v)?;
            v.later.pop();
        }
        let val = match tail {
            Some(t) => self.lower_lanes(t, v)?,
            None => None,
        };
        self.emit_cleanups_from(depth, None, &block.partial_drops, self.fn_span)?;
        self.scope_stack.pop();
        Ok(val)
    }

    fn lower_lane_stmt(&mut self, stmt: &'a HirStmt, v: &mut Lanes<'a>) -> Result<(), MirLowerError> {
        match stmt {
            HirStmt::Let { local_id, .. } if v.counters.contains(local_id) => self.lower_stmt(stmt),
            HirStmt::Let { local_id, value } => {
                let val = self.lane_value(value, v)?;
                let slot = self.new_raw_temp(v.ty(&value.ty), value.span);
                self.set(slot, val, value.span);
                v.vars.insert(*local_id, slot);
                Ok(())
            }
            HirStmt::Assign { target, op, value, .. } => match &target.kind {
                HirPlaceKind::Local(id) if v.counters.contains(id) => self.lower_stmt(stmt),
                HirPlaceKind::Local(id) => {
                    let var = v.vars[id];
                    let old = Operand::Copy(Place::from_local(var, v.ty(&target.ty)));
                    let new = match assign_op(*op) {
                        None => self.lane_value(value, v)?,
                        Some(op) => {
                            v.later.push(Later::Local(*id));
                            let rhs = self.lane_value(value, v)?;
                            v.later.pop();
                            self.lane_binary(op, old.clone(), rhs, &target.ty, &target.ty, v, target.span)
                        }
                    };
                    let new = match v.mask.clone() {
                        Some(m) => self.select(m, new, old, target.span),
                        None => new,
                    };
                    self.set(var, new, target.span);
                    Ok(())
                }
                HirPlaceKind::Index { base, index } => {
                    // The checker allows a store only where all lanes are active.
                    self.mark_range(target.span, &[index]);
                    let rhs = self.lane_value(value, v)?;
                    let (dst, idx) = self.lower_stride(base, index, true)?;
                    let (elem, len) = (target.ty.clone(), v.width);
                    let (vec, unchecked) = match assign_op(*op) {
                        None => (rhs, None),
                        Some(op) => {
                            let load = Rvalue::SimdLoad {
                                src: MirSliceBase::Place(dst.clone()),
                                idx: idx.clone(),
                                unchecked: None,
                                elem: elem.clone(),
                                len,
                                align: simd_elem_align(&elem),
                            };
                            let old = self.temp(v.ty(&elem), load, target.span);
                            (self.lane_binary(op, old, rhs, &elem, &elem, v, target.span), Some(Why::SameIndex))
                        }
                    };
                    let align = simd_elem_align(&elem);
                    self.push_stmt(StatementKind::SimdStore { vec, dst, idx, unchecked, elem, len, align }, target.span);
                    Ok(())
                }
                _ => Err(self.unsupported("assignment target in `vector for`")),
            },
            HirStmt::For { var_local, start, end, body } => {
                let start_op = self.scalar_value(start)?;
                let start_op = self.hold(start_op, start, may_write(end), false);
                let end_op = self.scalar_value(end)?;
                let end_op = self.hold(end_op, end, true, false);
                let var = self.mir_local(*var_local);
                // The next round reads what this one leaves.
                v.later.push(Later::Rest(&body.stmts, body.tail.as_deref()));
                self.emit_counted_loop(var, &start.ty, start_op, end_op, 1, start.span, |b| {
                    b.lower_lane_block(body, v).map(|_| ())
                })?;
                v.later.pop();
                Ok(())
            }
            HirStmt::While { cond, body } => self.lower_lane_while(cond, body, v),
            HirStmt::Expr(e) => self.lower_lanes(e, v).map(|_| ()),
            HirStmt::Hold { .. } => Ok(()),
            _ => Err(self.unsupported("statement in `vector for`")),
        }
    }

    fn lower_lane_while(
        &mut self,
        cond: &'a HirExpr,
        body: &'a HirBlock,
        v: &mut Lanes<'a>,
    ) -> Result<(), MirLowerError> {
        let span = cond.span;
        let flags = v.ty(&Ty::Bool);
        let active = self.new_raw_temp(flags.clone(), span);
        let init = match v.mask.clone() {
            Some(m) => m,
            None => self.splat(Operand::Const(MirConst::Bool(true)), &Ty::Bool, v, span),
        };
        self.set(active, init, span);

        let head = self.new_block(false);
        let body_bb = self.new_block(false);
        let exit = self.new_block(false);
        self.terminate(TerminatorKind::Goto { target: head }, span);
        self.cur_bb = head;

        // `counter < n && lanes`: a scalar branch first, which gives LLVM the trip count.
        let lane_cond = match &cond.kind {
            HirExprKind::Binary { op: BinOp::And, lhs, rhs } if v.is_uniform(lhs) => {
                let more = self.scalar_value(lhs)?;
                let check = self.new_block(false);
                self.branch(more, check, exit, span);
                self.cur_bb = check;
                rhs
            }
            _ => cond,
        };
        let outer = v.mask.clone();
        let running = self.read_now(Operand::Copy(Place::from_local(active, flags.clone())), span);
        if needs_mask(lane_cond) {
            v.mask = Some(running.clone());
        }
        let c = self.lane_value(lane_cond, v)?;
        v.mask = outer.clone();
        let next = self.binary(BinOp::BitAnd, running, c, flags, span);
        self.set(active, next.clone(), span);
        let any = self.simd_op(SimdOp::MaskAny, vec![next.clone()], Ty::Bool, span);
        self.branch(any, body_bb, exit, span);

        self.cur_bb = body_bb;
        if block_is_safe(body) {
            // Nothing in the body can go wrong in a finished lane, so it runs unmasked, and the
            // variables that are still needed get their old value back at the end.
            let mut kept = Vec::new();
            for id in assigned(body) {
                if let Some(&var) = v.vars.get(&id)
                    && (outer.is_some() || v.is_read_later(id))
                {
                    let place = Place::from_local(var, self.locals[var.0 as usize].ty.clone());
                    let old = self.read_now(Operand::Copy(place.clone()), span);
                    kept.push((var, place, old));
                }
            }
            v.mask = None;
            self.lower_lane_block(body, v)?;
            for (var, place, old) in kept {
                let val = self.select(next.clone(), Operand::Copy(place), old, span);
                self.set(var, val, span);
            }
        } else {
            v.mask = Some(next);
            self.lower_lane_block(body, v)?;
        }
        v.mask = outer;
        self.terminate(TerminatorKind::Goto { target: head }, span);
        self.cur_bb = exit;
        Ok(())
    }

    fn lane_value(&mut self, e: &'a HirExpr, v: &mut Lanes<'a>) -> Result<Operand, MirLowerError> {
        self.lower_lanes(e, v)?.ok_or_else(|| self.unsupported("`vector for` expression without a value"))
    }

    fn scalar_value(&mut self, e: &'a HirExpr) -> Result<Operand, MirLowerError> {
        self.lower_expr(e)?.ok_or_else(|| self.unsupported("diverging expression in `vector for`"))
    }

    /// The value of `e` in each lane; `None` for a unit value. The result may name a variable.
    fn lower_lanes(&mut self, e: &'a HirExpr, v: &mut Lanes<'a>) -> Result<Option<Operand>, MirLowerError> {
        let span = e.span;
        if matches!(e.kind, HirExprKind::UnitLit) {
            return Ok(None);
        }
        if v.is_uniform(e) {
            let val = self.scalar_value(e)?;
            return Ok(Some(self.splat(val, &e.ty, v, span)));
        }
        Ok(Some(match &e.kind {
            HirExprKind::Place(p) => match &p.kind {
                HirPlaceKind::Local(id) => Operand::Copy(Place::from_local(v.vars[id], v.ty(&e.ty))),
                HirPlaceKind::Index { base, index } if v.is_unit_stride(index) => {
                    self.lower_stride_load(base, index, &e.ty, v, span)?
                }
                HirPlaceKind::Index { .. } => {
                    let Some(mask) = v.mask.clone() else {
                        let place = self.lower_place(p)?;
                        return Ok(Some(self.splat(Operand::Copy(place), &e.ty, v, span)));
                    };
                    let out = self.zero_lanes(&e.ty, v, span);
                    let done = self.enter_if_any(mask, span);
                    let place = self.lower_place(p)?;
                    let val = self.splat(Operand::Copy(place), &e.ty, v, span);
                    self.set(out, val, span);
                    self.terminate(TerminatorKind::Goto { target: done }, span);
                    self.cur_bb = done;
                    Operand::Copy(Place::from_local(out, v.ty(&e.ty)))
                }
                _ => return Err(self.unsupported("place in `vector for`")),
            },
            HirExprKind::Unary { op, expr } => {
                let operand = self.lane_value(expr, v)?;
                let relaxed = self.in_relaxed;
                self.temp(v.ty(&e.ty), Rvalue::UnaryOp { op: *op, operand, relaxed }, span)
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                v.later.push(Later::Expr(rhs));
                let mut l = self.lane_value(lhs, v)?;
                v.later.pop();
                if may_write(rhs) {
                    l = self.read_now(l, span);
                }
                let outer = v.mask.clone();
                if matches!(op, BinOp::And | BinOp::Or) && needs_mask(rhs) {
                    // `rhs` counts only in the lanes that `lhs` does not decide.
                    let open = if *op == BinOp::And { l.clone() } else { self.not(l.clone(), v, span) };
                    v.mask = Some(self.narrow(outer.clone(), open, v, span));
                }
                let r = self.lane_value(rhs, v)?;
                v.mask = outer;
                self.lane_binary(*op, l, r, &lhs.ty, &e.ty, v, span)
            }
            HirExprKind::Cast { expr, to, kind } => {
                let operand = self.lane_value(expr, v)?;
                if expr.ty == *to {
                    return Ok(Some(operand));
                }
                let to = v.ty(to);
                self.temp(to.clone(), Rvalue::Cast { kind: *kind, operand, to }, span)
            }
            HirExprKind::Call { callee: HirCallee::Builtin(Builtin::Sqrt), args } => {
                let [HirArg::Value(arg)] = args.as_slice() else {
                    return Err(self.unsupported("argument of `sqrt`"));
                };
                let x = self.lane_value(arg, v)?;
                self.simd_op(SimdOp::Sqrt, vec![x], v.ty(&e.ty), span)
            }
            HirExprKind::If { cond, then_block, else_branch } => {
                let depth = v.later.len();
                v.later.push(Later::Rest(&then_block.stmts, then_block.tail.as_deref()));
                v.later.extend(else_branch.as_deref().map(Later::Expr));
                let c = self.lane_value(cond, v)?;
                v.later.truncate(depth);
                // Both sides may change the variable that `c` names.
                let c = self.read_now(c, span);
                let outer = v.mask.clone();
                v.mask = Some(self.narrow(outer.clone(), c.clone(), v, span));
                let t = self.lower_lane_block(then_block, v)?;
                let t = t.map(|t| self.read_now(t, span));
                let mut f = None;
                if let Some(eb) = else_branch {
                    let not_c = self.not(c.clone(), v, span);
                    v.mask = Some(self.narrow(outer.clone(), not_c, v, span));
                    f = self.lower_lanes(eb, v)?;
                }
                v.mask = outer;
                match (t, f) {
                    (Some(t), Some(f)) => self.select(c, t, f, span),
                    _ => return Ok(None),
                }
            }
            HirExprKind::Block(b) => return self.lower_lane_block(b, v),
            HirExprKind::Relaxed(b) => {
                let prev = std::mem::replace(&mut self.in_relaxed, true);
                let val = self.lower_lane_block(b, v);
                self.in_relaxed = prev;
                return val;
            }
            _ => return Err(self.unsupported("expression in `vector for`")),
        }))
    }

    /// The container and the index of lane 0 of a unit-stride access.
    fn lower_stride(
        &mut self,
        base: &'a HirPlace,
        index: &'a HirExpr,
        mutable: bool,
    ) -> Result<(Place, Operand), MirLowerError> {
        let place = self.lower_place(base)?;
        let place = self.hold_place(place, base, may_write(index), mutable);
        Ok((place, self.scalar_value(index)?))
    }

    fn lower_stride_load(
        &mut self,
        base: &'a HirPlace,
        index: &'a HirExpr,
        elem: &Ty,
        v: &Lanes<'a>,
        span: Span,
    ) -> Result<Operand, MirLowerError> {
        let Some(mask) = v.mask.clone() else {
            self.mark_range(span, &[index]);
            let (src, idx) = self.lower_stride(base, index, false)?;
            let (src, len) = (MirSliceBase::Place(src), v.width);
            let align = simd_elem_align(elem);
            let load = Rvalue::SimdLoad { src, idx, unchecked: None, elem: elem.clone(), len, align };
            return Ok(self.temp(v.ty(elem), load, span));
        };
        let out = self.zero_lanes(elem, v, span);
        let out_op = Operand::Copy(Place::from_local(out, v.ty(elem)));
        let safe = is_safe_index(index) && !has_index(base);
        let done = (!safe).then(|| self.enter_if_any(mask.clone(), span));
        let (place, first) = self.lower_stride(base, index, false)?;
        // The index of a lane that is not active may be below zero, as that of `xs[i - 1]`.
        let below_zero = matches!(index.kind, HirExprKind::Binary { op: BinOp::Sub, .. });
        if below_zero && let Operand::Copy(first) = &first {
            self.wraps.insert(first.local);
        }
        let to = Ty::Usize;
        let first = self.temp(to.clone(), Rvalue::Cast { kind: CastKind::Truncated, operand: first, to }, span);
        // If the elements of all lanes are in the container, one load reads them, and what is in the
        // lanes that are not active does not matter.
        let len = self.temp(Ty::Usize, Rvalue::ContainerLen(place.clone()), span);
        let width = Operand::Const(int_const(v.width as i128, &Ty::Usize));
        let one_by_one = self.new_block(false);
        let end = self.new_block(false);
        let is_long = self.binary(BinOp::Ge, len.clone(), width.clone(), Ty::Bool, span);
        let long = self.new_block(false);
        self.branch(is_long, long, one_by_one, span);
        self.cur_bb = long;
        let last = self.binary(BinOp::Sub, len, width, Ty::Usize, span);
        let fits = self.binary(BinOp::Le, first.clone(), last, Ty::Bool, span);
        let whole = self.new_block(false);
        self.branch(fits, whole, one_by_one, span);
        self.cur_bb = whole;
        // The condition is its check, even where the prover does not follow it.
        self.checked_ranges.insert(span);
        let src = MirSliceBase::Place(place.clone());
        let align = simd_elem_align(elem);
        let load = Rvalue::SimdLoad { src, idx: first.clone(), unchecked: None, elem: elem.clone(), len: v.width, align };
        let load = self.temp(v.ty(elem), load, span);
        self.set(out, load, span);
        self.terminate(TerminatorKind::Goto { target: end }, span);
        // Else one lane at a time: the memory of the others may not exist.
        self.cur_bb = one_by_one;
        let marked = self.is_checked(index);
        for lane in 0..v.width {
            let on = self.simd_op(SimdOp::Get(lane), vec![mask.clone()], Ty::Bool, span);
            let load = self.new_block(false);
            let next = self.new_block(false);
            self.branch(on, load, next, span);
            self.cur_bb = load;
            let idx = self.new_raw_temp(Ty::Usize, span);
            if marked {
                self.checked_indices.insert(idx);
            }
            if lane == 0 {
                self.set(idx, first.clone(), span);
            } else {
                // An index that wraps around is out of bounds, as in an unmasked load, unless it was
                // below zero in the first lane.
                let usize_op = |n: i128| Operand::Const(int_const(n, &Ty::Usize));
                let at = self.binary(BinOp::Add, first.clone(), usize_op(lane as i128), Ty::Usize, span);
                if below_zero {
                    if let Operand::Copy(at) = &at {
                        self.wraps.insert(at.local);
                    }
                    self.set(idx, at, span);
                } else {
                    let wraps = self.binary(BinOp::Lt, at.clone(), first.clone(), Ty::Bool, span);
                    let at = self.select(wraps, usize_op(-1), at, span);
                    self.set(idx, at, span);
                }
            }
            let mut slot = place.clone();
            slot.projection.push(PlaceElem::Index(idx));
            slot.ty = elem.clone();
            let val = self.read_now(Operand::Copy(slot), span);
            let val = self.simd_op(SimdOp::Set(lane), vec![out_op.clone(), val], v.ty(elem), span);
            self.set(out, val, span);
            self.terminate(TerminatorKind::Goto { target: next }, span);
            self.cur_bb = next;
        }
        self.terminate(TerminatorKind::Goto { target: end }, span);
        self.cur_bb = end;
        if let Some(done) = done {
            self.terminate(TerminatorKind::Goto { target: done }, span);
            self.cur_bb = done;
        }
        Ok(out_op)
    }

    /// Continues in a block that runs if a lane is active. Returns the block after it.
    fn enter_if_any(&mut self, mask: Operand, span: Span) -> BasicBlockId {
        let any = self.simd_op(SimdOp::MaskAny, vec![mask], Ty::Bool, span);
        let some = self.new_block(false);
        let done = self.new_block(false);
        self.branch(any, some, done, span);
        self.cur_bb = some;
        done
    }

    #[allow(clippy::too_many_arguments)]
    fn lane_binary(
        &mut self,
        op: BinOp,
        l: Operand,
        mut r: Operand,
        lhs_ty: &Ty,
        ty: &Ty,
        v: &Lanes<'a>,
        span: Span,
    ) -> Operand {
        if int_div(op, lhs_ty)
            && let Some(m) = v.mask.clone()
        {
            let one = self.splat(Operand::Const(int_const(1, lhs_ty)), lhs_ty, v, span);
            r = self.select(m, r, one, span);
        }
        let op = match op {
            BinOp::And => BinOp::BitAnd,
            BinOp::Or => BinOp::BitOr,
            op => op,
        };
        self.binary(op, l, r, v.ty(ty), span)
    }

    fn narrow(&mut self, mask: Option<Operand>, cond: Operand, v: &Lanes<'a>, span: Span) -> Operand {
        match mask {
            Some(m) => self.binary(BinOp::BitAnd, m, cond, v.ty(&Ty::Bool), span),
            None => cond,
        }
    }

    fn not(&mut self, operand: Operand, v: &Lanes<'a>, span: Span) -> Operand {
        self.temp(v.ty(&Ty::Bool), Rvalue::UnaryOp { op: UnaryOp::Not, operand, relaxed: false }, span)
    }

    fn splat(&mut self, val: Operand, elem: &Ty, v: &Lanes<'a>, span: Span) -> Operand {
        self.simd_op(SimdOp::Splat, vec![val], v.ty(elem), span)
    }

    fn zero_lanes(&mut self, elem: &Ty, v: &Lanes<'a>, span: Span) -> LocalId {
        let zero = match elem {
            Ty::Bool => MirConst::Bool(false),
            Ty::F32 | Ty::F64 => MirConst::Float { bits: 0, ty: elem.clone() },
            _ => int_const(0, elem),
        };
        let zero = self.splat(Operand::Const(zero), elem, v, span);
        let out = self.new_raw_temp(v.ty(elem), span);
        self.set(out, zero, span);
        out
    }

    fn simd_op(&mut self, op: SimdOp, args: Vec<Operand>, ty: Ty, span: Span) -> Operand {
        let relaxed = self.in_relaxed;
        self.temp(ty, Rvalue::SimdOp { op, args, relaxed }, span)
    }

    fn binary(&mut self, op: BinOp, lhs: Operand, rhs: Operand, ty: Ty, span: Span) -> Operand {
        let relaxed = self.in_relaxed;
        self.temp(ty, Rvalue::BinaryOp { op, lhs, rhs, relaxed, nonzero: None }, span)
    }

    fn select(&mut self, cond: Operand, on_true: Operand, on_false: Operand, span: Span) -> Operand {
        let ty = on_true.ty().clone();
        self.temp(ty, Rvalue::Select { cond, on_true, on_false }, span)
    }

    fn temp(&mut self, ty: Ty, rv: Rvalue, span: Span) -> Operand {
        let dst = Place::from_local(self.new_raw_temp(ty.clone(), span), ty);
        self.push_stmt(StatementKind::Assign(dst.clone(), rv), span);
        Operand::Copy(dst)
    }

    fn set(&mut self, var: LocalId, val: Operand, span: Span) {
        let dst = Place::from_local(var, self.locals[var.0 as usize].ty.clone());
        self.push_stmt(StatementKind::Assign(dst, Rvalue::Use(val)), span);
    }

    fn branch(&mut self, discr: Operand, yes: BasicBlockId, no: BasicBlockId, span: Span) {
        let targets = vec![(1, yes)];
        self.terminate(TerminatorKind::SwitchInt { discr, targets, otherwise: no, cold_targets: Vec::new() }, span);
    }
}

pub(super) fn int_const(val: i128, ty: &Ty) -> MirConst {
    if ty.is_unsigned_int() {
        MirConst::UInt { val: val as u64 as u128, ty: ty.clone() }
    } else {
        MirConst::Int { val, ty: ty.clone() }
    }
}

fn int_div(op: BinOp, ty: &Ty) -> bool {
    matches!(op, BinOp::Div | BinOp::Rem) && !ty.is_float()
}

fn assign_op(op: AssignOp) -> Option<BinOp> {
    Some(match op {
        AssignOp::Assign => return None,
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
    })
}

fn local_of(e: &HirExpr) -> Option<usize> {
    match &e.kind {
        HirExprKind::Place(HirPlace { kind: HirPlaceKind::Local(id), .. }) => Some(*id),
        _ => None,
    }
}

fn is_literal(e: &HirExpr) -> bool {
    matches!(
        e.kind,
        HirExprKind::IntLit(_)
            | HirExprKind::U8Lit(_)
            | HirExprKind::UsizeLit(_)
            | HirExprKind::IntVal(_)
            | HirExprKind::FloatLit(_)
            | HirExprKind::BoolLit(_)
    )
}

fn has_index(p: &HirPlace) -> bool {
    match &p.kind {
        HirPlaceKind::Local(_) => false,
        HirPlaceKind::Index { .. } | HirPlaceKind::Call { .. } => true,
        HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } | HirPlaceKind::DerefCapture(base) => {
            has_index(base)
        }
    }
}

/// If `stmts` starts with `var c = <literal>` and a `while` that only ever adds literals to `c`,
/// in every round, and `c` is not read after the loop: `c`. The active lanes of the loop started
/// it together, so they agree on `c`.
fn while_counter(stmts: &[HirStmt], tail: Option<&HirExpr>) -> Option<usize> {
    let [HirStmt::Let { local_id: id, value }, HirStmt::While { cond, body }, rest @ ..] = stmts else {
        return None;
    };
    let steps = |s: &HirStmt| match s {
        HirStmt::Assign { target, op: AssignOp::AddAssign, value, .. } => {
            matches!(target.kind, HirPlaceKind::Local(t) if t == *id) && is_literal(value)
        }
        _ => false,
    };
    let mut set = Vec::new();
    expr_assigns(cond, &mut set);
    for s in body.stmts.iter().filter(|s| !steps(s)) {
        stmt_assigns(s, &mut set);
    }
    if let Some(t) = &body.tail {
        expr_assigns(t, &mut set);
    }
    let ok = matches!(value.ty, Ty::I64 | Ty::Usize)
        && is_literal(value)
        && !set.contains(id)
        && !stmts_read(rest, tail, *id);
    ok.then_some(*id)
}

/// True if `e` must not run in a lane that is not active.
fn needs_mask(e: &HirExpr) -> bool {
    !is_safe(e) || may_write(e)
}

/// `is_safe` for a scalar index.
fn is_safe_index(e: &HirExpr) -> bool {
    is_safe(e) && !may_write(e)
}

/// True if `e` cannot trap, loop forever, or access memory, whatever values its variables have.
fn is_safe(e: &HirExpr) -> bool {
    match &e.kind {
        HirExprKind::UnitLit => true,
        HirExprKind::Place(p) => matches!(p.kind, HirPlaceKind::Local(_)),
        HirExprKind::Unary { expr, .. } | HirExprKind::Cast { expr, .. } => is_safe(expr),
        HirExprKind::Binary { op, lhs, rhs } => !int_div(*op, &lhs.ty) && is_safe(lhs) && is_safe(rhs),
        HirExprKind::If { cond, then_block, else_branch } => {
            is_safe(cond) && block_is_safe(then_block) && else_branch.as_deref().is_none_or(is_safe)
        }
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_is_safe(b),
        _ => is_literal(e),
    }
}

fn block_is_safe(b: &HirBlock) -> bool {
    let stmt = |s: &HirStmt| match s {
        HirStmt::Let { value, .. } | HirStmt::Expr(value) => is_safe(value),
        HirStmt::Assign { target, op, value, .. } => {
            matches!(target.kind, HirPlaceKind::Local(_))
                && !assign_op(*op).is_some_and(|op| int_div(op, &target.ty))
                && is_safe(value)
        }
        HirStmt::For { start, end, body, .. } => is_safe(start) && is_safe(end) && block_is_safe(body),
        HirStmt::Hold { .. } => true,
        // This includes `while`: a finished lane might never leave the inner loop.
        _ => false,
    };
    b.stmts.iter().all(stmt) && b.tail.as_deref().is_none_or(is_safe)
}

/// The variables that `b` assigns, each once.
fn assigned(b: &HirBlock) -> Vec<usize> {
    let mut all = Vec::new();
    block_assigns(b, &mut all);
    let mut seen = HashSet::new();
    all.retain(|id| seen.insert(*id));
    all
}

fn block_assigns(b: &HirBlock, out: &mut Vec<usize>) {
    for s in &b.stmts {
        stmt_assigns(s, out);
    }
    if let Some(t) = &b.tail {
        expr_assigns(t, out);
    }
}

fn stmt_assigns(s: &HirStmt, out: &mut Vec<usize>) {
    match s {
        HirStmt::Assign { target, value, .. } => {
            if let HirPlaceKind::Local(id) = target.kind {
                out.push(id);
            }
            expr_assigns(value, out);
        }
        HirStmt::Let { value, .. } | HirStmt::Expr(value) => expr_assigns(value, out),
        HirStmt::For { start, end, body, .. } => {
            expr_assigns(start, out);
            expr_assigns(end, out);
            block_assigns(body, out);
        }
        HirStmt::While { cond, body } => {
            expr_assigns(cond, out);
            block_assigns(body, out);
        }
        _ => {}
    }
}

fn expr_assigns(e: &HirExpr, out: &mut Vec<usize>) {
    match &e.kind {
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_assigns(b, out),
        HirExprKind::If { cond, then_block, else_branch } => {
            expr_assigns(cond, out);
            block_assigns(then_block, out);
            if let Some(eb) = else_branch {
                expr_assigns(eb, out);
            }
        }
        HirExprKind::Unary { expr, .. } | HirExprKind::Cast { expr, .. } => expr_assigns(expr, out),
        HirExprKind::Binary { lhs, rhs, .. } => {
            expr_assigns(lhs, out);
            expr_assigns(rhs, out);
        }
        HirExprKind::Call { args, .. } => {
            for a in args {
                if let HirArg::Value(e) = a {
                    expr_assigns(e, out);
                }
            }
        }
        _ => {}
    }
}

fn stmts_read(stmts: &[HirStmt], tail: Option<&HirExpr>, id: usize) -> bool {
    let block = |b: &HirBlock| stmts_read(&b.stmts, b.tail.as_deref(), id);
    let stmt = |s: &HirStmt| match s {
        HirStmt::Let { value, .. } | HirStmt::Expr(value) => expr_reads(value, id),
        HirStmt::Assign { target, op, value, .. } => {
            let target = match target.kind {
                HirPlaceKind::Local(t) => *op != AssignOp::Assign && t == id,
                _ => place_reads(target, id),
            };
            target || expr_reads(value, id)
        }
        HirStmt::For { start, end, body, .. } => expr_reads(start, id) || expr_reads(end, id) || block(body),
        HirStmt::While { cond, body } => expr_reads(cond, id) || block(body),
        _ => false,
    };
    stmts.iter().any(stmt) || tail.is_some_and(|t| expr_reads(t, id))
}

fn expr_reads(e: &HirExpr, id: usize) -> bool {
    let block = |b: &HirBlock| stmts_read(&b.stmts, b.tail.as_deref(), id);
    match &e.kind {
        HirExprKind::Place(p) => place_reads(p, id),
        HirExprKind::Unary { expr, .. } | HirExprKind::Cast { expr, .. } => expr_reads(expr, id),
        HirExprKind::Binary { lhs, rhs, .. } => expr_reads(lhs, id) || expr_reads(rhs, id),
        HirExprKind::If { cond, then_block, else_branch } => {
            expr_reads(cond, id) || block(then_block) || else_branch.as_deref().is_some_and(|e| expr_reads(e, id))
        }
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block(b),
        HirExprKind::Call { args, .. } => args.iter().any(|a| match a {
            HirArg::Value(e) => expr_reads(e, id),
            HirArg::Inout(p) => place_reads(p, id),
        }),
        _ => false,
    }
}

fn place_reads(p: &HirPlace, id: usize) -> bool {
    match &p.kind {
        HirPlaceKind::Local(l) => *l == id,
        HirPlaceKind::Call { call, .. } => expr_reads(call, id),
        HirPlaceKind::Index { base, index } => place_reads(base, id) || expr_reads(index, id),
        HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } | HirPlaceKind::DerefCapture(base) => {
            place_reads(base, id)
        }
    }
}
