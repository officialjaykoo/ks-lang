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
        self.borrowed.push(false);
        self.local_decl_region.push(self.region_depth);
        self.local_region_taint.push(0);
        if name != "_" {
            self.scopes.last_mut().unwrap().insert(name, id);
        }
        id
    }

    pub(super) fn add_borrowed_local(&mut self, name: String, ty: Ty) -> usize {
        let id = self.add_local_with_drop(name, ty, false, false, false);
        self.borrowed[id] = true;
        id
    }

    pub(super) fn check_can_move(&self, local_id: usize, span: Span) -> Result<(), SemaError> {
        if self.borrowed[local_id] {
            return Err(err(
                format!(
                    "cannot move out of borrowed value `{}`; call `.copy()` or declare parameter as `sink`",
                    self.locals[local_id].name
                ),
                span,
            ));
        }
        Ok(())
    }

    /// Moves a local variable out if its type is non-`Copy` (move-by-default semantics),
    /// or clones a projected place (`a[i]`, `a.f`) via `Copyable.copy` when consuming a non-`Copy`
    /// element so borrowed place chains (`a[i][j]`, `a[i].f`, `a[i].len()`) never copy intermediates.
    pub(super) fn consume_if_non_copy(&mut self, expr: HirExpr) -> Result<HirExpr, SemaError> {
        if let HirExprKind::Place(ref place) = expr.kind
            && !self.mono.ty_is_copy(&expr.ty)
        {
            if let HirPlaceKind::Local(id) = place.kind {
                self.check_can_move(id, expr.span)?;
                self.mark_moved(id);
                return Ok(HirExpr {
                    kind: HirExprKind::MoveLocal(id),
                    ty: expr.ty,
                    span: expr.span,
                });
            }
            let copy_trait = (super::modules::PRELUDE_MOD, "Copyable".to_string());
            if let Some((copy_fid, _)) = self.mono.instantiate_trait_method(
                &copy_trait,
                &expr.ty,
                "copy",
                Vec::new(),
                expr.span,
            )? {
                let ty = expr.ty.clone();
                let span = expr.span;
                return Ok(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(copy_fid),
                        args: vec![HirArg::Value(expr)],
                    },
                    ty,
                    span,
                });
            }
            return Err(err(
                format!(
                    "cannot move non-Copyable value of type `{}` out of indexed/field place",
                    expr.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                expr.span,
            ));
        }
        Ok(expr)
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
