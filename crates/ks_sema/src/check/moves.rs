use ks_syntax::{Expr, ExprKind, Span};

use crate::hir::*;

use super::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn add_local(
        &mut self,
        name: String,
        ty: Ty,
        mutable: bool,
        is_param_ptr: bool,
    ) -> usize {
        let needs_drop = !is_param_ptr && self.mono.ty_needs_drop(&ty);
        self.add_local_with_drop(name, ty, mutable, is_param_ptr, needs_drop)
    }

    pub(super) fn add_local_with_drop(
        &mut self,
        name: String,
        ty: Ty,
        mutable: bool,
        is_param_ptr: bool,
        needs_drop: bool,
    ) -> usize {
        let id = self.locals.len();
        self.locals.push(HirLocal {
            name: name.clone(),
            ty,
            mutable,
            is_param_ptr,
            needs_drop,
        });
        self.moved.push(false);
        if name != "_" {
            self.scopes.last_mut().unwrap().insert(name, id);
        }
        id
    }

    /// Moves a local variable out if its type is non-`Copy` (move-by-default semantics).
    pub(super) fn consume_if_non_copy(&mut self, expr: HirExpr) -> HirExpr {
        if let HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(id),
            ..
        }) = &expr.kind
            && !self.mono.ty_is_copy(&expr.ty)
        {
            let id = *id;
            self.mark_moved(id);
            return HirExpr {
                kind: HirExprKind::MoveLocal(id),
                ty: expr.ty,
                span: expr.span,
            };
        }
        expr
    }

    pub(super) fn lookup_local(&self, name: &str) -> Option<usize> {
        for scope in self.scopes.iter().rev() {
            if let Some(&id) = scope.get(name) {
                return Some(id);
            }
        }
        None
    }

    pub(super) fn check_not_moved(&self, local_id: usize, span: Span) -> Result<(), SemaError> {
        if self.moved[local_id] {
            return Err(err(
                format!("use of moved value `{}`", self.locals[local_id].name),
                span,
            ));
        }
        Ok(())
    }

    pub(super) fn mark_moved(&mut self, local_id: usize) {
        self.moved[local_id] = true;
    }

    pub(super) fn check_exclusivity(
        &self,
        inout_roots: &[(usize, Span)],
        read_roots: &[(usize, Span)],
    ) -> Result<(), SemaError> {
        for i in 0..inout_roots.len() {
            let (r1, s1) = inout_roots[i];
            for &(r2, s2) in &inout_roots[(i + 1)..] {
                if r1 == r2 {
                    return Err(err(
                        format!(
                            "exclusivity violation: `{}` passed as `inout` more than once in the same call",
                            self.locals[r1].name
                        ),
                        s1.merge(s2),
                    ));
                }
            }
            for &(r2, s2) in read_roots {
                if r1 == r2 {
                    return Err(err(
                        format!(
                            "exclusivity violation: `{}` cannot be both read and mutated (`&`) in the same call",
                            self.locals[r1].name
                        ),
                        s1.merge(s2),
                    ));
                }
            }
        }
        Ok(())
    }
}

pub(super) fn place_root_local(place: &HirPlace) -> usize {
    match &place.kind {
        HirPlaceKind::Local(id) => *id,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::Index { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_root_local(base),
    }
}

pub(super) fn try_expr_root_local(expr: &Expr, checker: &FnChecker<'_, '_>) -> Option<usize> {
    match &expr.kind {
        ExprKind::Ident(name) => checker.lookup_local(name),
        ExprKind::Field { base, .. }
        | ExprKind::TupleIndex { base, .. }
        | ExprKind::Index { base, .. } => try_expr_root_local(base, checker),
        _ => None,
    }
}
