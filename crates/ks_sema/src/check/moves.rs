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
        self.borrow_locked.push(0);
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

    pub(super) fn check_not_borrow_locked(&self, local_id: usize, span: Span) -> Result<(), SemaError> {
        if self.borrow_locked[local_id] > 0 {
            return Err(err(
                format!(
                    "cannot mutate or move `{}` while it is borrowed",
                    self.locals[local_id].name
                ),
                span,
            ));
        }
        Ok(())
    }

    pub(super) fn check_can_move(&self, local_id: usize, span: Span) -> Result<(), SemaError> {
        if self.borrowed[local_id] {
            return Err(err(
                format!(
                    "cannot move out of borrowed value `{}`; call `.copy()` or declare parameter as `move`",
                    self.locals[local_id].name
                ),
                span,
            ));
        }
        self.check_not_borrow_locked(local_id, span)?;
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
        inout_paths: &[(PlacePath, Span)],
        read_paths: &[(PlacePath, Span)],
    ) -> Result<(), SemaError> {
        for i in 0..inout_paths.len() {
            let (p1, s1) = &inout_paths[i];
            for (p2, s2) in &inout_paths[(i + 1)..] {
                if place_paths_overlap(p1, p2) {
                    return Err(err(
                        format!(
                            "exclusivity violation: `{}` passed as `inout` more than once in the same call",
                            self.locals[p1.root].name
                        ),
                        s1.merge(*s2),
                    ));
                }
            }
            for (p2, s2) in read_paths {
                if place_paths_overlap(p1, p2) {
                    return Err(err(
                        format!(
                            "exclusivity violation: `{}` cannot be both read and mutated (`&`) in the same call",
                            self.locals[p1.root].name
                        ),
                        s1.merge(*s2),
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PlaceStep {
    Field(String),
    TupleIndex(usize),
    Index,
}

#[derive(Debug, Clone)]
pub(super) struct PlacePath {
    pub(super) root: usize,
    pub(super) steps: Vec<PlaceStep>,
}

fn place_paths_overlap(a: &PlacePath, b: &PlacePath) -> bool {
    if a.root != b.root {
        return false;
    }
    for (sa, sb) in a.steps.iter().zip(b.steps.iter()) {
        match (sa, sb) {
            (PlaceStep::Field(f1), PlaceStep::Field(f2)) if f1 != f2 => return false,
            (PlaceStep::TupleIndex(i1), PlaceStep::TupleIndex(i2)) if i1 != i2 => return false,
            _ => {}
        }
    }
    true
}

pub(super) fn try_expr_place_path(expr: &Expr, checker: &FnChecker<'_, '_>) -> Option<PlacePath> {
    let mut steps = Vec::new();
    let mut cur = expr;
    loop {
        match &cur.kind {
            ExprKind::Ident(name) => {
                let root = checker.lookup_local(name)?;
                steps.reverse();
                return Some(PlacePath { root, steps });
            }
            ExprKind::Field { base, field } => {
                steps.push(PlaceStep::Field(field.clone()));
                cur = base;
            }
            ExprKind::TupleIndex { base, index } => {
                steps.push(PlaceStep::TupleIndex(*index));
                cur = base;
            }
            ExprKind::Index { base, .. } => {
                steps.push(PlaceStep::Index);
                cur = base;
            }
            _ => return None,
        }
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
