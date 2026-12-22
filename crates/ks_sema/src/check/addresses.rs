//! Integers that hold an address.
//!
//! `p.addr()` turns a `*T`, which may not go to another thread, into a `usize`, which may. So that
//! the detour does not lift the rule, a local that got its value from `.addr()` counts as a `*T`
//! when a thread, task or `par for` captures it. This follows locals inside one function, not
//! results of other functions or values stored in containers. A type with an `unsafe impl` of the
//! marker trait has vouched for its fields.

use ks_syntax::{BinOp, Span};

use crate::hir::*;

use super::{err, FnChecker, SemaError};

impl FnChecker<'_, '_> {
    /// `local` is given the value of `e`.
    pub(super) fn note_address(&mut self, local: usize, e: &HirExpr) {
        if self.holds_address(e, LangItem::Sendable) {
            self.address_locals.insert(local);
        }
    }

    /// Fails if `init`, the value of captured variable `name`, holds an address.
    pub(super) fn check_no_address(&self, name: &str, init: &HirExpr, marker: LangItem, span: Span) -> Result<(), SemaError> {
        if name.starts_with("__") || !self.holds_address(init, marker) {
            return Ok(());
        }
        let trait_name = if marker == LangItem::Sync { "Sync" } else { "Sendable" };
        let mut e = err(
            format!("data-race error: captured variable `{name}` holds the address of a `*T`, so like `*T` it is not `{trait_name}`"),
            span,
        );
        e.hint = Some(format!("share the value through `Arc`, `Mutex` or a slice, or wrap the address in a type with `unsafe impl {trait_name}`"));
        Err(e)
    }

    fn holds_address(&self, e: &HirExpr, marker: LangItem) -> bool {
        let any = |es: &[HirExpr]| es.iter().any(|e| self.holds_address(e, marker));
        let tail = |b: &HirBlock| b.tail.as_ref().is_some_and(|t| self.holds_address(t, marker));
        match &e.ty {
            Ty::I64 | Ty::U64 | Ty::I128 | Ty::U128 | Ty::Isize | Ty::Usize => {}
            Ty::Tuple(_) | Ty::Array { .. } | Ty::Closure(_) => {}
            Ty::CapturePtr { ty, .. } => {
                if self.mono.vouches(marker, ty) {
                    return false;
                }
            }
            Ty::Struct(_) | Ty::Enum(_) => {
                if self.mono.vouches(marker, &e.ty) {
                    return false;
                }
            }
            _ => return false,
        }
        match &e.kind {
            HirExprKind::Place(p) | HirExprKind::MoveField(p) => self.place_holds_address(p),
            HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => self.address_locals.contains(id),
            HirExprKind::Call { callee: HirCallee::Builtin(Builtin::PtrAddr(_)), .. } => true,
            HirExprKind::Binary { op, lhs, rhs } => {
                let (l, r) = (self.holds_address(lhs, marker), self.holds_address(rhs, marker));
                match op {
                    // A distance is not an address.
                    BinOp::Sub => l != r,
                    BinOp::Add | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => l || r,
                    _ => false,
                }
            }
            HirExprKind::Cast { expr, .. } | HirExprKind::Unary { expr, .. } | HirExprKind::TupleIndex { base: expr, .. } => {
                self.holds_address(expr, marker)
            }
            HirExprKind::StructLit { fields, .. }
            | HirExprKind::EnumLit { fields, .. }
            | HirExprKind::ClosureLit { fields, .. }
            | HirExprKind::TupleLit(fields)
            | HirExprKind::ArrayLit(fields) => any(fields),
            HirExprKind::ArrayFilled { value, .. } => self.holds_address(value, marker),
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => tail(b),
            HirExprKind::If { then_block, else_branch, .. } => {
                tail(then_block) || else_branch.as_ref().is_some_and(|b| self.holds_address(b, marker))
            }
            HirExprKind::Match { arms, .. } => arms.iter().any(|a| self.holds_address(&a.body, marker)),
            _ => false,
        }
    }

    fn place_holds_address(&self, p: &HirPlace) -> bool {
        match &p.kind {
            HirPlaceKind::Local(id) => self.address_locals.contains(id),
            HirPlaceKind::Field { base, field_idx }
                if matches!(base.kind, HirPlaceKind::Local(0)) && !self.capture_map.is_empty() =>
            {
                self.capture_map.values().any(|c| c.field_idx == *field_idx && c.holds_address)
            }
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::Index { base, .. }
            | HirPlaceKind::DerefCapture(base) => self.place_holds_address(base),
            HirPlaceKind::Call { .. } => false,
        }
    }
}
