//! Integers that hold an address.
//!
//! `p.addr()` turns a `*T`, which may not go to another thread, into a `usize`, which may. So that
//! the detour does not lift the rule, a local that got its value from `.addr()` counts as a `*T`
//! when a thread, task or `par for` captures it. This follows locals inside one function. For a call
//! only the signature counts: the result, and every `inout` argument, may hold any address that the
//! call gets. A user function that gets a `*T` may return its address as an integer. A user type
//! with an `unsafe impl` of the marker trait has vouched for its fields; a std container has not
//! vouched for the integers in it.
//!
//! Not followed: integers that come out of a value with a `*T` in it (`buf.base()`), out of memory
//! behind a pointer, or out of an atomic, and what an `extern` function returns.

use ks_syntax::{BinOp, Span};

use crate::hir::*;

use super::{err, FnChecker, SemaError, PRELUDE_MOD};

impl FnChecker<'_, '_> {
    /// `local` is given the value of `e`.
    pub(super) fn note_address(&mut self, local: usize, e: &HirExpr) {
        if self.holds_address(e, LangItem::Sendable) {
            self.address_locals.insert(local);
        }
    }

    /// `place` is given the value of `e`.
    pub(super) fn note_place_address(&mut self, place: &HirPlace, e: &HirExpr) {
        if self.holds_address(e, LangItem::Sendable) {
            self.mark_place(place);
        }
    }

    /// A call may store an address it gets in its `inout` arguments.
    pub(super) fn note_stored_address(&mut self, e: &HirExpr) {
        match &e.kind {
            HirExprKind::Block(b) => {
                if let Some(t) = &b.tail {
                    self.note_stored_address(t);
                }
            }
            HirExprKind::Call { callee, args } => {
                let may_store = |a: &HirArg| matches!(a, HirArg::Inout(p) if self.may_hold_address(&p.ty, LangItem::Sendable));
                if args.iter().any(may_store) && self.call_gets_address(callee, args, LangItem::Sendable) {
                    for a in args {
                        if let HirArg::Inout(p) = a
                            && self.may_hold_address(&p.ty, LangItem::Sendable)
                        {
                            self.mark_place(p);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The place whose address `init` is now holds an address.
    pub(super) fn mark_captured(&mut self, init: &HirExpr) {
        match &init.kind {
            HirExprKind::AddrOfLocal(id) => {
                self.address_locals.insert(*id);
            }
            HirExprKind::AddrOf(p) | HirExprKind::Place(p) => self.mark_place(p),
            _ => {}
        }
    }

    fn mark_place(&mut self, p: &HirPlace) {
        match &p.kind {
            HirPlaceKind::Field { base, field_idx }
                if matches!(base.kind, HirPlaceKind::Local(0)) && !self.capture_map.is_empty() =>
            {
                for c in self.capture_map.values_mut().filter(|c| c.field_idx == *field_idx) {
                    c.holds_address = true;
                }
            }
            HirPlaceKind::Local(id) => {
                self.address_locals.insert(*id);
            }
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::Index { base, .. }
            | HirPlaceKind::DerefCapture(base) => self.mark_place(base),
            HirPlaceKind::Call { .. } => {}
        }
    }

    /// True if the call gets an address: as an integer, or as a `*T` that a user function can turn
    /// into one.
    fn call_gets_address(&self, callee: &HirCallee, args: &[HirArg], marker: LangItem) -> bool {
        let user = match callee {
            HirCallee::Fn(f) if self.mono.std_len_fns.contains(f) => return false,
            HirCallee::Fn(f) => !self.mono.fn_in_prelude(*f),
            HirCallee::ExternFn(_) | HirCallee::Builtin(_) => false,
        };
        args.iter().any(|a| match a {
            HirArg::Value(e) => self.holds_address(e, marker) || user && self.is_pointer(&e.ty),
            HirArg::Inout(p) => {
                self.may_hold_address(&p.ty, marker) && self.place_holds_address(p) || user && self.is_pointer(&p.ty)
            }
        })
    }

    /// A `*T`, or a tuple, array or closure with one in it.
    fn is_pointer(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Ptr(_) => true,
            Ty::Tuple(ts) => ts.iter().any(|t| self.is_pointer(t)),
            Ty::Array { elem, .. } => self.is_pointer(elem),
            Ty::CapturePtr { ty, .. } => self.is_pointer(ty),
            Ty::Closure(id) => {
                let env = self.mono.closures[*id].env_struct_id;
                self.mono.structs[env].fields.iter().any(|(_, t)| self.is_pointer(t))
            }
            _ => false,
        }
    }

    /// Whether an address can be in a value of type `ty` that no `unsafe impl` answers for.
    fn may_hold_address(&self, ty: &Ty, marker: LangItem) -> bool {
        match ty {
            Ty::I64 | Ty::U64 | Ty::I128 | Ty::U128 | Ty::Isize | Ty::Usize | Ty::Closure(_) => true,
            Ty::Tuple(ts) => ts.iter().any(|t| self.may_hold_address(t, marker)),
            Ty::Array { elem, .. } | Ty::Slice(elem) | Ty::SliceMut(elem) => self.may_hold_address(elem, marker),
            Ty::CapturePtr { ty, .. } => self.may_hold_address(ty, marker),
            Ty::Struct(_) | Ty::Enum(_) => {
                let in_std = match ty {
                    Ty::Struct(id) => self.mono.struct_origin[*id].0 == PRELUDE_MOD,
                    Ty::Enum(id) => self.mono.enum_origin[*id].0 == PRELUDE_MOD,
                    _ => false,
                };
                if in_std {
                    self.mono.target_type_args(ty).iter().any(|t| self.may_hold_address(t, marker))
                } else {
                    !self.mono.vouches(marker, ty)
                }
            }
            _ => false,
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
        if !self.may_hold_address(&e.ty, marker) {
            return false;
        }
        match &e.kind {
            HirExprKind::Place(p) | HirExprKind::MoveField(p) => self.place_holds_address(p),
            HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => self.address_locals.contains(id),
            HirExprKind::Call { callee: HirCallee::Builtin(Builtin::PtrAddr(_)), .. } => true,
            HirExprKind::Call { callee, args } => self.call_gets_address(callee, args, marker),
            HirExprKind::CallBoxedFn { args, .. } => {
                args.iter().any(|a| self.holds_address(a, marker) || self.is_pointer(&a.ty))
            }
            HirExprKind::AddrOf(p) => self.place_holds_address(p),
            HirExprKind::Binary { op, lhs, rhs } => {
                let (l, r) = (self.holds_address(lhs, marker), self.holds_address(rhs, marker));
                match op {
                    // A distance is not an address.
                    BinOp::Sub => l != r,
                    BinOp::Add | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => l || r,
                    _ => false,
                }
            }
            HirExprKind::Cast { expr, .. }
            | HirExprKind::Unary { expr, .. }
            | HirExprKind::Try { expr, .. }
            | HirExprKind::Slice { base: expr, .. }
            | HirExprKind::TupleIndex { base: expr, .. } => {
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
