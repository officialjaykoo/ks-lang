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

    pub(super) fn check_not_borrow_locked(&self, root: CaptureRoot, span: Span) -> Result<(), SemaError> {
        if !self.is_root_locked(root) {
            return Ok(());
        }
        let name = match root {
            CaptureRoot::Local { body, id } if body == self.body_id => &self.locals[id].name,
            _ => self
                .capture_map
                .iter()
                .find(|(_, cb)| cb.root == root)
                .map_or("_", |(name, _)| name),
        };
        Err(err(format!("cannot mutate or move `{name}` while it is borrowed"), span))
    }

    /// Keeps `root` from being changed or moved until the matching `unlock_root`.
    pub(super) fn lock_root(&mut self, root: CaptureRoot) {
        *self.borrow_locked.entry(root).or_default() += 1;
    }

    pub(super) fn unlock_root(&mut self, root: CaptureRoot) {
        *self.borrow_locked.get_mut(&root).expect("unlock without a lock") -= 1;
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
        self.check_not_borrow_locked(self.local_root(local_id), span)?;
        Ok(())
    }

    pub(super) fn format_field_path(&self, local_id: usize, path: &[usize]) -> String {
        let mut out = self.locals[local_id].name.clone();
        let mut cur_ty = &self.locals[local_id].ty;
        for &fi in path {
            out.push('.');
            match cur_ty {
                Ty::Struct(sid) => {
                    let (fname, fty) = &self.mono.structs[*sid].fields[fi];
                    out.push_str(fname);
                    cur_ty = fty;
                }
                Ty::Tuple(elems) => {
                    out.push_str(&fi.to_string());
                    cur_ty = &elems[fi];
                }
                _ => unreachable!("a path goes through structs and tuples"),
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
            HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } => base.as_ref(),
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
                HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } => cur = base.as_ref(),
                _ => return Ok(()),
            }
        }
    }

    /// A closure may run more than once, so only one that is started once as a thread or a task may
    /// move a captured value out.
    fn check_capture_move(&mut self, root: usize, path: &[usize], span: Span) -> Result<(), SemaError> {
        let Some(closure) = self.body_id.checked_sub(1).and_then(|id| self.mono.closures.get(id)) else {
            return Ok(());
        };
        let env = closure.env_struct_id;
        if root != 0 || self.locals[0].ty != Ty::Struct(env) {
            return Ok(());
        }
        self.moved_captures = true;
        if self.may_move_captures {
            return Ok(());
        }
        let name = &self.mono.structs[env].fields[path[0]].0;
        let mut e = err(
            format!("cannot move out of borrowed value `{name}`: the closure captured it and may run more than once"),
            span,
        );
        e.hint = Some("call `.copy()`, or move it inside a closure given directly to `thread_spawn`, `s.spawn` or `g.start`".into());
        Err(e)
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
                self.check_not_borrow_locked(self.capture_root(place), span)?;
                self.check_no_drop_along_path(place, span)?;
                self.check_capture_move(root, &path, span)?;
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
            self.check_call_place_move(place, expr.span)?;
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
            let copy_trait = self.mono.lang_key(LangItem::Copyable);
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

    /// An `inout` argument may not be moved away by a later argument of the same call.
    pub(super) fn check_inout_not_moved(&self, args: &[HirArg]) -> Result<(), SemaError> {
        args.iter().try_for_each(|a| match a {
            HirArg::Inout(p) => self.check_place_not_moved(p, p.span),
            HirArg::Value(_) => Ok(()),
        })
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

    /// Rejects `inout` use of a value the enclosing closure captured without `&`.
    pub(super) fn check_captured_mutable(
        &self,
        place: &HirPlace,
        span: Span,
    ) -> Result<(), SemaError> {
        if self.capture_map.is_empty()
            || place_root_local(place) != 0
            || self.place_is_mutable(place)
        {
            return Ok(());
        }
        let root = self.capture_root(place);
        let name = self
            .capture_map
            .iter()
            .find(|(_, cb)| cb.root == root)
            .map_or("_", |(name, _)| name);
        let mut e = err(
            format!("cannot mutate `{name}` in a closure that captured it read-only"),
            span,
        );
        e.hint = Some(format!("capture it by `&`: `fn[&{name}](...)`"));
        Err(e)
    }

    pub(super) fn local_root(&self, id: usize) -> CaptureRoot {
        CaptureRoot::Local {
            body: self.body_id,
            id,
        }
    }

    pub(super) fn capture_root(&self, place: &HirPlace) -> CaptureRoot {
        match &place.kind {
            HirPlaceKind::Local(id) | HirPlaceKind::Call { local: id, .. } => self.local_root(*id),
            HirPlaceKind::Field { base, field_idx } => {
                if matches!(base.kind, HirPlaceKind::Local(0))
                    && let Some(cb) = self
                        .capture_map
                        .values()
                        .find(|cb| cb.field_idx == *field_idx)
                {
                    return cb.root;
                }
                self.capture_root(base)
            }
            HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::Index { base, .. }
            | HirPlaceKind::DerefCapture(base) => self.capture_root(base),
        }
    }

    fn is_root_locked(&self, root: CaptureRoot) -> bool {
        self.borrow_locked.get(&root).is_some_and(|n| *n > 0)
    }

}

/// A value a closure can capture, named the same way in every nested closure body: a local of
/// the function or closure body `body` (see `FnChecker::body_id`), or a value that closure owns in its own
/// environment (a copied or moved capture).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum CaptureRoot {
    Local { body: usize, id: usize },
    EnvField { body: usize, field: usize },
}

pub(super) fn place_root_local(place: &HirPlace) -> usize {
    place.root_local()
}

/// If `place` is a non-empty chain of struct and tuple fields of `Local(root)`
/// (with no `Index` or `DerefCapture`), returns `Some((root, field_indices))`.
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
            HirPlaceKind::Field { base, field_idx: index } | HirPlaceKind::TupleIndex { base, index } => {
                path.push(*index);
                cur = base;
            }
            HirPlaceKind::Index { .. }
            | HirPlaceKind::DerefCapture(_)
            | HirPlaceKind::Call { .. } => return None,
        }
    }
}

/// Walks `place` down to its root `Local(root)` (returning `None` for captured places) and
/// returns the leading chain of struct and tuple field indices from `root` before any `Index`.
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
            HirPlaceKind::Field { base, field_idx: index } | HirPlaceKind::TupleIndex { base, index } => {
                rev_steps.push(Step::Field(*index));
                cur = base;
            }
            HirPlaceKind::Index { base, .. } => {
                rev_steps.push(Step::Other);
                cur = base;
            }
            HirPlaceKind::DerefCapture(_) | HirPlaceKind::Call { .. } => return None,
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
