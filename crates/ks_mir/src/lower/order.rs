//! Left-to-right evaluation.
//!
//! Lowering an expression returns an `Operand` that may name a variable, which is only read when
//! the statement that uses it runs. If an operand to its right can write memory, that is too
//! late: `hold` reads the value, or takes the address, at the point where it is evaluated.

use ks_sema::{in_order, may_exit, may_write, HirExpr, HirExprKind, HirPlace, HirPlaceKind, Ty};
use ks_syntax::{ParamConv, Span};

use crate::ir::*;

use super::{MirBuilder, MirCleanup, MirLowerError};

impl<'a> MirBuilder<'a> {
    /// Makes sure `op`, the result of `e`, does not change while the operands after it are
    /// evaluated. `later`: one of those can write memory.
    ///
    /// `by_ptr`: the user of `op` receives a pointer to it. The loan check rejects writes to what
    /// it points at, so only the address is computed now.
    pub(super) fn hold(&mut self, op: Operand, e: &HirExpr, later: bool, by_ptr: bool) -> Operand {
        if !later || self.is_terminated() {
            return op;
        }
        let (Operand::Copy(p) | Operand::Move(p)) = &op else {
            return op;
        };
        if self.is_settled(p) {
            return op;
        }
        if by_ptr {
            return match (op, &e.kind) {
                (Operand::Copy(p), HirExprKind::Place(hp)) => {
                    // A whole element of an `@soa` list has no address.
                    if self.is_soa_element(hp) && !self.hir.ty_needs_drop(&e.ty) {
                        return self.read_now(Operand::Copy(p), e.span);
                    }
                    Operand::Copy(self.hold_place(p, hp, true, false))
                }
                (op, _) => op,
            };
        }
        self.read_now(op, e.span)
    }

    /// Like `hold`, for a place that is used as a place: element addresses are computed (and
    /// bounds-checked) now.
    pub(super) fn hold_place(&mut self, mut p: Place, hp: &HirPlace, later: bool, mutable: bool) -> Place {
        let is_index = |e: &PlaceElem| matches!(e, PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_));
        if !later || self.is_terminated() || !p.projection.iter().any(is_index) {
            return p;
        }
        if self.is_soa_element(hp) {
            self.hold_indices(&mut p, hp.span);
            return p;
        }
        let ty = p.ty.clone();
        let ptr_ty = Ty::CapturePtr { ty: Box::new(ty.clone()), mutable };
        let tmp = self.new_raw_temp(ptr_ty.clone(), hp.span);
        let addr = Rvalue::Ref { place: p, mutable };
        self.push_stmt(StatementKind::Assign(Place::from_local(tmp, ptr_ty.clone()), addr), hp.span);
        let mut held = Place::from_local(tmp, ptr_ty);
        held.projection.push(PlaceElem::DerefCapture);
        held.ty = ty;
        held
    }

    /// `hold_place` for the result of `materialize_place(e)`.
    pub(super) fn hold_operand_place(&mut self, p: Place, e: &HirExpr, later: bool, mutable: bool) -> Place {
        match &e.kind {
            HirExprKind::Place(hp) => self.hold_place(p, hp, later, mutable),
            _ => p,
        }
    }

    /// Copies index variables of `p` that may still change.
    pub(super) fn hold_indices(&mut self, p: &mut Place, span: Span) {
        for i in 0..p.projection.len() {
            let (PlaceElem::Index(id) | PlaceElem::IndexUnchecked(id)) = p.projection[i] else {
                continue;
            };
            let var = Place::from_local(id, self.locals[id.0 as usize].ty.clone());
            if self.is_settled(&var) {
                continue;
            }
            let (Operand::Copy(tmp) | Operand::Move(tmp)) = self.read_now(Operand::Copy(var), span) else {
                unreachable!("read_now returns a place");
            };
            p.projection[i] = match p.projection[i] {
                PlaceElem::Index(_) => PlaceElem::Index(tmp.local),
                _ => PlaceElem::IndexUnchecked(tmp.local),
            };
        }
    }

    /// Reads the value of a block before the block's locals are dropped and its `defer`s run.
    pub(super) fn hold_block_value(&mut self, val: Option<Operand>, depth: usize, span: Span) -> Option<Operand> {
        let cleanups = &self.scope_stack[depth].cleanups;
        let runs_code = cleanups.iter().any(|c| matches!(c, MirCleanup::Defer(..) | MirCleanup::ErrDefer(..)));
        match val {
            Some(Operand::Copy(p))
                if !cleanups.is_empty() && !self.is_settled(&p) && !self.hir.ty_needs_drop(&p.ty) =>
            {
                Some(self.read_now(Operand::Copy(p), span))
            }
            Some(Operand::Move(p)) if runs_code && !self.is_settled(&p) => {
                let tmp = self.new_temp(p.ty.clone(), span);
                let dst = Place::from_local(tmp, p.ty.clone());
                self.push_stmt(StatementKind::Assign(dst.clone(), Rvalue::Use(Operand::Move(p))), span);
                self.mark_temp_live(tmp, span);
                Some(Operand::Move(dst))
            }
            val => val,
        }
    }

    pub(super) fn read_now(&mut self, op: Operand, span: Span) -> Operand {
        let (Operand::Copy(p) | Operand::Move(p)) = &op else {
            return op;
        };
        let ty = p.ty.clone();
        let moved = matches!(op, Operand::Move(_));
        let dst = Place::from_local(self.new_raw_temp(ty.clone(), span), ty);
        self.push_stmt(StatementKind::Assign(dst.clone(), Rvalue::Use(op)), span);
        if moved { Operand::Move(dst) } else { Operand::Copy(dst) }
    }

    /// `consume_operand` for an operand with others after it. If one of those can leave the
    /// expression (`exits`), the value stays in a temporary that is dropped on the way out, until
    /// `release` hands it over.
    pub(super) fn take_operand(
        &mut self,
        op: Operand,
        exits: bool,
        pending: &mut Vec<(LocalId, Span)>,
        span: Span,
    ) -> Operand {
        let op = match op {
            Operand::Move(p) if exits && !self.is_terminated() && self.hir.ty_needs_drop(&p.ty) => p,
            op => return self.consume_operand(op, span),
        };
        let is_owned_temp = op.projection.is_empty()
            && self.locals[op.local.0 as usize].name.is_none()
            && self.drop_flags.contains_key(&op.local);
        let held = if is_owned_temp {
            op
        } else {
            let op = self.consume_operand(Operand::Move(op.clone()), span);
            let (Operand::Move(p) | Operand::Copy(p)) = &op else { unreachable!("a moved place") };
            let ty = p.ty.clone();
            let tmp = self.new_temp(ty.clone(), span);
            let dst = Place::from_local(tmp, ty);
            self.push_stmt(StatementKind::Assign(dst.clone(), Rvalue::Use(op)), span);
            self.mark_temp_live(tmp, span);
            dst
        };
        pending.push((held.local, span));
        Operand::Move(held)
    }

    /// The values in `pending` now belong to the call or literal that was being built.
    pub(super) fn release(&mut self, pending: Vec<(LocalId, Span)>) {
        if self.is_terminated() {
            return;
        }
        for (tmp, span) in pending {
            self.set_drop_flag(tmp, false, span);
        }
    }

    /// Operands of a literal, which takes ownership of them. `order`: see `FieldOrder`.
    pub(super) fn lower_owned_operands(
        &mut self,
        es: &'a [HirExpr],
        order: &[usize],
    ) -> Result<Option<Vec<Operand>>, MirLowerError> {
        let es = in_order(es, order);
        let last_write = es.iter().rposition(|(_, e)| may_write(e));
        let last_exit = es.iter().rposition(|(_, e)| may_exit(e));
        let mut pending = Vec::new();
        let mut ops = vec![Operand::Const(MirConst::Unit); es.len()];
        for (n, (i, e)) in es.into_iter().enumerate() {
            let Some(op) = self.lower_expr(e)? else {
                return Ok(None);
            };
            let op = self.take_operand(op, last_exit.is_some_and(|x| n < x), &mut pending, e.span);
            ops[i] = self.hold(op, e, last_write.is_some_and(|w| n < w), false);
        }
        self.release(pending);
        Ok(Some(ops))
    }

    /// True if nothing can change the value in `p`: it is in a temporary or an immutable variable.
    fn is_settled(&self, p: &Place) -> bool {
        let inside = |e: &PlaceElem| {
            matches!(e, PlaceElem::Field(_) | PlaceElem::TupleIndex(_) | PlaceElem::Downcast(_))
        };
        if !p.projection.iter().all(inside) {
            return false;
        }
        let local = &self.locals[p.local.0 as usize];
        local.name.is_none()
            || (!local.mutable
                && match local.conv {
                    None => !local.is_param_ptr,
                    Some(conv) => conv == ParamConv::Let,
                })
    }

    pub(super) fn is_soa_element(&self, place: &HirPlace) -> bool {
        matches!(&place.kind, HirPlaceKind::Index { base, .. }
            if matches!(base.ty, Ty::Struct(sid) if self.hir.structs[sid].soa_elem.is_some()))
    }
}
