//! Functions that return a place: `-> let T` and `-> inout T`.
//!
//! Such a function returns a pointer (`Ty::CapturePtr`). A call is a place: the pointer goes into
//! a hidden local, and the place is what that local points at. The loan check sees the local as
//! the holder of a view, so a result is checked like a `Slice` or a `SliceMut`. No variable or
//! field can have the pointer type, so a place never outlives the expression it appears in.

use ks_syntax::{Expr, ExprKind, RetPlace, Span};

use crate::hir::*;

use super::moves::{place_root_local, try_expr_root_local};
use super::{err, FnChecker, SemaError};

/// Prefix of the hidden locals; the name of the called function follows.
pub(super) const PLACE_LOCAL: &str = "__place:";

/// The type a function returns at run time.
pub(super) fn place_ret_ty(ty: Ty, place: Option<RetPlace>) -> Ty {
    match place {
        None => ty,
        Some(p) => Ty::CapturePtr { ty: Box::new(ty), mutable: p == RetPlace::Inout },
    }
}

/// True for expressions whose own result comes from inner blocks.
pub(super) fn is_control_flow(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Block(_)
            | ExprKind::Unsafe(_)
            | ExprKind::Relaxed(_)
            | ExprKind::Return(_)
            | ExprKind::Break
            | ExprKind::Continue
    )
}

/// True if `place` is reached through a `Slice`, which only reads.
fn read_only_view(place: &HirPlace) -> bool {
    match &place.kind {
        HirPlaceKind::Index { base, .. } => {
            matches!(base.ty, Ty::Slice(_)) || read_only_view(base)
        }
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => read_only_view(base),
        HirPlaceKind::Local(_) | HirPlaceKind::Call { .. } => false,
    }
}

/// True if `place` lies in storage that its root variable only points at.
fn behind_pointer(place: &HirPlace) -> bool {
    match &place.kind {
        HirPlaceKind::Local(_) => false,
        HirPlaceKind::DerefCapture(_) | HirPlaceKind::Call { .. } => true,
        HirPlaceKind::Index { base, .. } if matches!(base.ty, Ty::Slice(_) | Ty::SliceMut(_)) => true,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::Index { base, .. } => behind_pointer(base),
    }
}

impl FnChecker<'_, '_> {
    /// Turns a call of a function that returns a place into that place.
    pub(super) fn call_place(&mut self, expr: &Expr, mut e: HirExpr) -> HirExpr {
        let Ty::CapturePtr { ty, mutable } = e.ty.clone() else {
            return e;
        };
        let name = match (&expr.kind, &e.kind) {
            (ExprKind::Call { callee: name, .. }, HirExprKind::Call { .. })
            | (ExprKind::MethodCall { method: name, .. }, HirExprKind::Call { .. }) => name,
            _ => return e,
        };
        let ty = *ty;
        let ptr_ty = std::mem::replace(&mut e.ty, ty.clone());
        let taint = self.expr_region_taint(&e);
        e.ty = ptr_ty.clone();
        let local = self.add_hidden_place_local(name, ptr_ty.clone(), mutable);
        self.local_region_taint[local] = taint;
        // What the call points at may be declared outside every region.
        self.local_decl_region[local] = 0;
        let span = e.span;
        let kind = HirPlaceKind::Call { local, call: Box::new(e) };
        let ptr = HirPlace { kind, ty: ptr_ty, span };
        let kind = HirPlaceKind::DerefCapture(Box::new(ptr));
        let place = HirPlace { kind, ty: ty.clone(), span };
        HirExpr { kind: HirExprKind::Place(place), ty, span }
    }

    fn add_hidden_place_local(&mut self, name: &str, ty: Ty, mutable: bool) -> usize {
        self.add_local_with_drop(format!("{PLACE_LOCAL}{name}"), ty, mutable, false, false)
    }

    /// True if `expr` is a place that a call returned, or a part of one.
    pub(super) fn is_call_place(&mut self, expr: &Expr) -> Result<bool, SemaError> {
        let mut root = expr;
        while let ExprKind::Field { base, .. }
        | ExprKind::TupleIndex { base, .. }
        | ExprKind::Index { base, .. } = &root.kind
        {
            root = base;
        }
        if !matches!(root.kind, ExprKind::Call { .. } | ExprKind::MethodCall { .. }) {
            return Ok(false);
        }
        let moved = self.moved.clone();
        let partial = self.partial_moved.clone();
        let e = self.check_expr(root, None);
        self.moved[..moved.len()].copy_from_slice(&moved);
        self.partial_moved[..partial.len()].clone_from_slice(&partial);
        Ok(matches!(e?.kind, HirExprKind::Place(_)))
    }

    /// True if `expr` names storage: a variable, a place that a call returned, or a part of one.
    pub(super) fn is_place_expr(&mut self, expr: &Expr) -> Result<bool, SemaError> {
        Ok(try_expr_root_local(expr, self).is_some() || self.is_call_place(expr)?)
    }

    /// Fails if `place` was returned as `let T` or is reached through a `Slice`: no part of it
    /// may change.
    pub(super) fn check_place_writable(&self, place: &HirPlace, span: Span) -> Result<(), SemaError> {
        if read_only_view(place) {
            return Err(err("cannot mutate through read-only `Slice[T]`; use `SliceMut[T]`", span));
        }
        if place.root_call().is_none() {
            return Ok(());
        }
        let local = &self.locals[place_root_local(place)];
        if local.mutable {
            return Ok(());
        }
        let name = local.name.trim_start_matches(PLACE_LOCAL);
        let mut e = err(
            format!("cannot mutate immutable place: `{name}` returns `{}`", self.show(&local.ty)),
            span,
        );
        e.hint = Some("call a function that returns `inout T`, or copy the value into a `var`".into());
        Err(e)
    }

    /// Fails if `place`, which is about to be moved out of, belongs to someone else.
    pub(super) fn check_call_place_move(&self, place: &HirPlace, span: Span) -> Result<(), SemaError> {
        if place.root_call().is_none() || self.mono.ty_is_copy(&place.ty) {
            return Ok(());
        }
        let local = &self.locals[place_root_local(place)];
        let name = local.name.trim_start_matches(PLACE_LOCAL);
        let mut e = err(
            format!(
                "cannot move out of borrowed place: `{name}` returns `{}`, and `{}` is not `Copy`",
                self.show(&local.ty),
                self.show(&place.ty)
            ),
            span,
        );
        e.hint = Some("use the place directly, or copy it with `.copy()`".into());
        Err(e)
    }

    /// Checks `expr` as the result of a function that returns a place, and takes its address.
    pub(super) fn check_returned_place(
        &mut self,
        expr: &Expr,
        ty: &Ty,
        mutable: bool,
    ) -> Result<HirExpr, SemaError> {
        let span = expr.span;
        let ptr_ty = Ty::CapturePtr { ty: Box::new(ty.clone()), mutable };
        let e = self.check_expr(expr, Some(ty))?;
        let place = match e.kind {
            HirExprKind::Place(p) => p,
            _ => {
                let mut e = err(
                    format!("this function returns a second-class place (`{}`), but this is a new value", self.show(&ptr_ty)),
                    span,
                );
                e.hint = Some("end the body in a variable, field, element or place result that belongs to a parameter, or return the type without `let` or `inout`".into());
                return Err(e);
            }
        };
        if place.ty != *ty {
            return Err(err(
                format!(
                    "return type mismatch: expected `{}`, found `{}`",
                    self.show(ty),
                    self.show(&place.ty)
                ),
                span,
            ));
        }
        if let HirPlaceKind::Index { base, .. } = &place.kind
            && let Ty::Struct(sid) = base.ty
            && self.mono.structs[sid].soa_elem.is_some()
        {
            return Err(err(
                "cannot return a whole element of `@soa` `List[T]` as a place (fields are stored in separate arrays; return a field such as `ps[i].field`)",
                span,
            ));
        }
        let root = place_root_local(&place);
        let is_param = self.local_decl_scope[root] == 1;
        if is_param && !self.locals[root].is_param_ptr && !behind_pointer(&place) {
            let mut e = err(
                format!(
                    "cannot return a second-class place inside `{}`: a parameter of type `{}` is passed by value",
                    self.locals[root].name,
                    self.show(&self.locals[root].ty)
                ),
                span,
            );
            e.hint = Some("return the value itself, or take the parameter as `inout`".into());
            return Err(e);
        }
        if mutable {
            self.check_place_writable(&place, span)?;
            if !self.place_is_mutable(&place) {
                let mut e = err(
                    format!(
                        "cannot pass immutable `{}` on as an `inout` place",
                        self.locals[root].name
                    ),
                    span,
                );
                e.hint = Some("take the parameter as `inout`, or return `let T`".into());
                return Err(e);
            }
        }
        Ok(HirExpr { kind: HirExprKind::AddrOf(place), ty: ptr_ty, span })
    }

    fn show(&self, ty: &Ty) -> String {
        ty.display(&self.mono.structs, &self.mono.enums)
    }
}
