use std::collections::HashSet;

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
        self.partial_moved.push(HashSet::new());
        self.borrowed.push(false);
        self.borrow_locked.push(0);
        self.local_decl_region.push(self.region_depth);
        self.local_decl_scope.push(self.scopes.len());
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

    pub(super) fn is_owned_local(&self, local_id: usize) -> bool {
        !self.borrowed[local_id]
    }

    pub(super) fn check_can_move(&self, local_id: usize, span: Span) -> Result<(), SemaError> {
        if !self.is_owned_local(local_id) {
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

    pub(super) fn format_field_path(&self, local_id: usize, path: &[usize]) -> String {
        let mut out = self.locals[local_id].name.clone();
        let mut cur_ty = &self.locals[local_id].ty;
        for &fi in path {
            if let Ty::Struct(sid) = cur_ty {
                let (fname, fty) = &self.mono.structs[*sid].fields[fi];
                out.push('.');
                out.push_str(fname);
                cur_ty = fty;
            } else {
                break;
            }
        }
        out
    }

    /// Verifies that no enclosing struct along `place`'s base chain implements `Drop`.
    pub(super) fn check_no_drop_along_path(
        &self,
        place: &HirPlace,
        span: Span,
    ) -> Result<(), SemaError> {
        let mut cur = match &place.kind {
            HirPlaceKind::Field { base, .. } => base.as_ref(),
            _ => return Ok(()),
        };
        loop {
            if let Ty::Struct(sid) = cur.ty
                && self.mono.ty_has_own_drop(&Ty::Struct(sid))
            {
                return Err(err(
                    format!(
                        "cannot move out of field of type `{}` because it implements `Drop`",
                        self.mono.structs[sid].name
                    ),
                    span,
                ));
            }
            match &cur.kind {
                HirPlaceKind::Field { base, .. } => cur = base.as_ref(),
                _ => return Ok(()),
            }
        }
    }

    /// Attempts to partially move a non-Copy field out of an owned struct local.
    /// Returns `Ok(Some(MoveField))` when the place is an owned struct field chain,
    /// `Ok(None)` when the place is not an owned struct field chain (unless `explicit_move`
    /// is set on a borrowed local, which returns an error).
    pub(super) fn try_move_field_place(
        &mut self,
        place: &HirPlace,
        ty: &Ty,
        span: Span,
        explicit_move: bool,
    ) -> Result<Option<HirExpr>, SemaError> {
        if let Some((root, path)) = extract_field_path(place) {
            if self.is_owned_local(root) {
                self.check_not_borrow_locked(root, span)?;
                self.check_no_drop_along_path(place, span)?;
                self.mark_field_moved(root, path);
                return Ok(Some(HirExpr {
                    kind: HirExprKind::MoveField(place.clone()),
                    ty: ty.clone(),
                    span,
                }));
            } else if explicit_move {
                return Err(err(
                    format!(
                        "cannot move out of borrowed value `{}`; call `.copy()` or declare parameter as `move`",
                        self.locals[root].name
                    ),
                    span,
                ));
            }
        }
        Ok(None)
    }

    /// Moves a local variable or owned struct field out if its type is non-`Copy`
    /// (move-by-default semantics), or clones a borrowed/indexed projected place (`a[i]`,
    /// borrowed `p.f`) via `Copyable.copy` when consuming a non-`Copy` element.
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
            if let Some(moved_field) =
                self.try_move_field_place(place, &expr.ty, expr.span, false)?
            {
                return Ok(moved_field);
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
        if !self.partial_moved[local_id].is_empty() {
            let mut paths: Vec<&Vec<usize>> = self.partial_moved[local_id].iter().collect();
            paths.sort();
            let mp = paths[0];
            return Err(err(
                format!(
                    "use of partially moved value `{}` (field `{}` was moved)",
                    self.locals[local_id].name,
                    self.format_field_path(local_id, mp)
                ),
                span,
            ));
        }
        Ok(())
    }

    pub(super) fn check_place_not_moved(
        &self,
        place: &HirPlace,
        span: Span,
    ) -> Result<(), SemaError> {
        let Some((root, path)) = extract_place_field_prefix(place) else {
            return Ok(());
        };
        if self.moved[root] {
            return Err(err(
                format!("use of moved value `{}`", self.locals[root].name),
                span,
            ));
        }
        if self.partial_moved[root].is_empty() {
            return Ok(());
        }
        let mut paths: Vec<&Vec<usize>> = self.partial_moved[root].iter().collect();
        paths.sort();
        for mp in paths {
            if path.starts_with(mp.as_slice()) {
                return Err(err(
                    format!("use of moved field `{}`", self.format_field_path(root, mp)),
                    span,
                ));
            }
            if mp.starts_with(path.as_slice()) {
                return Err(err(
                    format!(
                        "use of partially moved value `{}` (field `{}` was moved)",
                        self.format_field_path(root, &path),
                        self.format_field_path(root, mp)
                    ),
                    span,
                ));
            }
        }
        Ok(())
    }

    pub(super) fn mark_moved(&mut self, local_id: usize) {
        self.moved[local_id] = true;
        self.partial_moved[local_id].clear();
    }

    pub(super) fn mark_field_moved(&mut self, local_id: usize, path: Vec<usize>) {
        self.partial_moved[local_id].retain(|p| !p.starts_with(path.as_slice()));
        self.partial_moved[local_id].insert(path);
    }

    pub(super) fn clear_field_moved(&mut self, local_id: usize, path: &[usize]) {
        self.partial_moved[local_id].retain(|p| !p.starts_with(path));
    }

    /// Computes how an overwriting assignment to `target` must drop its old value.
    pub(super) fn compute_assign_drop(&self, target: &HirPlace) -> AssignDrop {
        if let HirPlaceKind::Local(id) = target.kind {
            if self.partial_moved[id].is_empty() {
                return AssignDrop::Full;
            }
            let mut paths: Vec<Vec<usize>> = self.partial_moved[id].iter().cloned().collect();
            paths.sort();
            return AssignDrop::Partial(paths);
        }
        if let Some((root, path)) = extract_field_path(target) {
            if self.partial_moved[root].is_empty() {
                return AssignDrop::Full;
            }
            if self
                .partial_moved[root]
                .iter()
                .any(|mp| path.starts_with(mp.as_slice()))
            {
                return AssignDrop::Skip;
            }
            let mut sub: Vec<Vec<usize>> = self.partial_moved[root]
                .iter()
                .filter(|mp| mp.starts_with(path.as_slice()))
                .map(|mp| mp[path.len()..].to_vec())
                .collect();
            if !sub.is_empty() {
                sub.sort();
                return AssignDrop::Partial(sub);
            }
        }
        AssignDrop::Full
    }

    /// Snapshots all currently partially-moved locals for scope/control-flow drop lowering.
    pub(super) fn snapshot_partial_drops(&self) -> PartialDrops {
        let mut out = Vec::new();
        for (id, set) in self.partial_moved.iter().enumerate() {
            if !set.is_empty() && !self.moved[id] {
                let mut paths: Vec<Vec<usize>> = set.iter().cloned().collect();
                paths.sort();
                out.push((id, paths));
            }
        }
        out
    }

    pub(super) fn check_loop_partial_moves(
        &self,
        entry: &[HashSet<Vec<usize>>],
        span: Span,
    ) -> Result<(), SemaError> {
        for (i, entry_set) in entry.iter().enumerate() {
            if self.partial_moved[i] != *entry_set {
                return Err(err(
                    format!(
                        "cannot partially move field of `{}` inside a loop without re-initializing it",
                        self.locals[i].name
                    ),
                    span,
                ));
            }
        }
        Ok(())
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

    /// Rejects a call where one argument reaches a value by pointer (`&x`, `move x`, or a
    /// by-reference read) and another argument holds a closure that captured the same value
    /// by `&`: the callee could mutate it through the closure behind the argument's back.
    pub(super) fn check_closure_exclusivity(&self, args: &[HirArg]) -> Result<(), SemaError> {
        if self.closure_ref_captures.values().all(|roots| roots.is_empty()) {
            return Ok(());
        }
        for (ci, carg) in args.iter().enumerate() {
            let (cty, cspan) = match carg {
                HirArg::Value(e) => (&e.ty, e.span),
                HirArg::Inout(p) => (&p.ty, p.span),
            };
            let mut captured = Vec::new();
            self.collect_ty_ref_captures(cty, &mut HashSet::new(), &mut captured);
            if captured.is_empty() {
                continue;
            }
            for (ai, arg) in args.iter().enumerate() {
                if ai == ci {
                    continue;
                }
                let (root, aspan, how) = match arg {
                    HirArg::Inout(p) => (self.capture_root(p), p.span, "mutated (`&`)"),
                    HirArg::Value(e) => match &e.kind {
                        HirExprKind::MoveLocal(id) => (CaptureRoot::Local(*id), e.span, "moved"),
                        HirExprKind::MoveField(p) => (self.capture_root(p), e.span, "moved"),
                        // Scalars are passed by value, so the callee cannot see the mutation.
                        HirExprKind::Place(p) if p.ty.is_aggregate() => {
                            (self.capture_root(p), e.span, "read")
                        }
                        _ => continue,
                    },
                };
                if captured.contains(&root) {
                    return Err(self.closure_exclusivity_err(root, how, aspan.merge(cspan)));
                }
            }
        }
        Ok(())
    }

    pub(super) fn closure_exclusivity_err(
        &self,
        root: CaptureRoot,
        how: &str,
        span: Span,
    ) -> SemaError {
        err(
            format!(
                "exclusivity violation: `{}` is {how} by this call and also captured by `&` in a closure passed to the same call",
                self.capture_root_name(root)
            ),
            span,
        )
    }

    pub(super) fn capture_root(&self, place: &HirPlace) -> CaptureRoot {
        match &place.kind {
            HirPlaceKind::Local(id) => CaptureRoot::Local(*id),
            HirPlaceKind::Field { base, field_idx }
                if matches!(base.kind, HirPlaceKind::Local(0)) && !self.capture_map.is_empty() =>
            {
                CaptureRoot::EnvField(*field_idx)
            }
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::Index { base, .. }
            | HirPlaceKind::DerefCapture(base) => self.capture_root(base),
        }
    }

    fn capture_root_name(&self, root: CaptureRoot) -> &str {
        match root {
            CaptureRoot::Local(id) => &self.locals[id].name,
            CaptureRoot::EnvField(fi) => self
                .capture_map
                .iter()
                .find(|(_, cb)| cb.field_idx == fi)
                .map_or("_", |(name, _)| name),
        }
    }

    /// Collects the `&` captures of every closure stored in a value of type `ty`, including
    /// closures held by structs, tuples, iterator adapters, or captured by other closures.
    fn collect_ty_ref_captures(
        &self,
        ty: &Ty,
        visited: &mut HashSet<Ty>,
        out: &mut Vec<CaptureRoot>,
    ) {
        match ty {
            Ty::Closure(cid) => {
                if !visited.insert(ty.clone()) {
                    return;
                }
                if let Some(roots) = self.closure_ref_captures.get(cid) {
                    out.extend(roots);
                }
                let env = Ty::Struct(self.mono.closures[*cid].env_struct_id);
                self.collect_ty_ref_captures(&env, visited, out);
            }
            Ty::Struct(sid) => {
                if visited.insert(ty.clone()) {
                    for (_, fty) in &self.mono.structs[*sid].fields {
                        self.collect_ty_ref_captures(fty, visited, out);
                    }
                }
            }
            Ty::Enum(eid) => {
                if visited.insert(ty.clone()) {
                    for (_, fty) in self.mono.enums[*eid].variants.iter().flat_map(|v| &v.fields) {
                        self.collect_ty_ref_captures(fty, visited, out);
                    }
                }
            }
            Ty::Tuple(elems) => {
                for t in elems {
                    self.collect_ty_ref_captures(t, visited, out);
                }
            }
            Ty::CapturePtr { ty: inner, .. }
            | Ty::Ptr(inner)
            | Ty::Slice(inner)
            | Ty::SliceMut(inner)
            | Ty::Array { elem: inner, .. } => self.collect_ty_ref_captures(inner, visited, out),
            _ => {}
        }
    }
}

/// A value a closure can capture: a local of the current function or, inside a closure body,
/// a field of that closure's own environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum CaptureRoot {
    Local(usize),
    EnvField(usize),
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

pub(super) fn place_paths_overlap(a: &PlacePath, b: &PlacePath) -> bool {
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

/// If `place` is a non-empty chain of struct `Field` projections rooted at `Local(root)`
/// (with no `Index`, `TupleIndex`, or `DerefCapture`), returns `Some((root, field_indices))`.
pub(super) fn extract_field_path(place: &HirPlace) -> Option<(usize, Vec<usize>)> {
    let mut path = Vec::new();
    let mut cur = place;
    loop {
        match &cur.kind {
            HirPlaceKind::Local(id) => {
                if path.is_empty() {
                    return None;
                }
                path.reverse();
                return Some((*id, path));
            }
            HirPlaceKind::Field { base, field_idx } => {
                path.push(*field_idx);
                cur = base;
            }
            HirPlaceKind::TupleIndex { .. }
            | HirPlaceKind::Index { .. }
            | HirPlaceKind::DerefCapture(_) => return None,
        }
    }
}

/// Walks `place` down to its root `Local(root)` (returning `None` for captured places) and
/// returns the leading chain of struct `Field` indices from `root` before any `Index`/`TupleIndex`.
pub(super) fn extract_place_field_prefix(place: &HirPlace) -> Option<(usize, Vec<usize>)> {
    enum Step {
        Field(usize),
        Other,
    }
    let mut rev_steps = Vec::new();
    let mut cur = place;
    let root = loop {
        match &cur.kind {
            HirPlaceKind::Local(id) => break *id,
            HirPlaceKind::Field { base, field_idx } => {
                rev_steps.push(Step::Field(*field_idx));
                cur = base;
            }
            HirPlaceKind::TupleIndex { base, .. } | HirPlaceKind::Index { base, .. } => {
                rev_steps.push(Step::Other);
                cur = base;
            }
            HirPlaceKind::DerefCapture(_) => return None,
        }
    };
    let mut prefix = Vec::new();
    for step in rev_steps.into_iter().rev() {
        match step {
            Step::Field(fi) => prefix.push(fi),
            Step::Other => break,
        }
    }
    Some((root, prefix))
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
