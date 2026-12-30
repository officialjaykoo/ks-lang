use std::cell::Cell;
use std::collections::HashSet;

use ks_syntax::{Expr, ExprKind, Span};

use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::{err, FnChecker, SemaError};

// What has moved is no error in code that nothing gets to: a mistake that never runs would only stand beside the one that ends the
// way (E0051), and `if true { return }` in front of a body is there to try something out. See `FnChecker::gone`.

/// A loop around the current statement.
pub(super) struct LoopFrame {
    /// `partial_moved` at its start.
    pub(super) entry_partial: Vec<HashSet<Vec<usize>>>,
    /// `partial_moved` where the loop is left, once there is such a place.
    pub(super) left_partial: Option<Vec<HashSet<Vec<usize>>>>,
    /// A `break` leaves it.
    pub(super) breaks: bool,
    /// What may be moved where the loop is left, by a `break` or by the condition of a `while`.
    pub(super) left: Vec<bool>,
    /// What may be moved at the start of the next iteration.
    pub(super) next: Vec<bool>,
    /// How many of `moved_in_defer` are from outside of it.
    pub(super) deferred: usize,
}

/// See `FnChecker::go_back`.
pub(super) struct LocalsState {
    count: usize,
    moved: Vec<bool>,
    partial_moved: Vec<HashSet<Vec<usize>>>,
    borrowed: Vec<bool>,
    decl_region: Vec<usize>,
    decl_scope: Vec<usize>,
    scopes: usize,
    moved_in_defer: usize,
}

pub(super) fn join_moved(into: &mut [bool], moved: &[bool]) {
    for (a, b) in into.iter_mut().zip(moved) {
        *a |= b;
    }
}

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
        self.read.truncate(id);
        self.read.push(Cell::new(false));
        self.assigned.remove(&id);
        self.moved.push(false);
        self.partial_moved.push(HashSet::new());
        self.borrowed.push(false);
        self.local_decl_region.push(self.region_depth);
        self.local_decl_scope.push(self.scopes.len());
        self.address_locals.remove(&id);
        self.broken.remove(&id);
        self.forgiven.remove(&id);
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

    pub(super) fn is_owned_local(&self, local_id: usize) -> bool {
        !self.borrowed[local_id]
    }

    pub(super) fn check_can_move(&self, local_id: usize, span: Span) -> Result<(), SemaError> {
        if !self.is_owned_local(local_id) {
            let e = err(
                format!(
                    "cannot move out of borrowed value `{}`; call `.clone()` or declare parameter as `move`",
                    self.locals[local_id].name
                ),
                span,
            );
            return Err(self.or_derive_copy(e, &self.locals[local_id].ty));
        }
        // Its memory is there until its block ends: what points into it has no loan that a move would end.
        if self.mod_id != PRELUDE_MOD && self.std_item(&self.locals[local_id].ty) == Some(LangItem::Region) {
            let mut e = err(format!("region escape: region `{}` cannot be moved: its memory is freed when its block ends", self.locals[local_id].name), span);
            e.hint = Some("lend it with `&`, to a parameter `inout r: Region`".into());
            return Err(e);
        }
        Ok(())
    }

    fn moved_error(&self, local_id: usize, span: Span) -> SemaError {
        let name = &self.locals[local_id].name;
        let mut e = err(format!("use of moved value `{name}`"), span);
        if self.moved_by_loop.contains(&local_id) {
            e = err(format!("use of moved value `{name}`: an earlier iteration of the loop moved it"), span);
            e.hint = Some(format!("move `{name}.clone()`, or give `{name}` a new value before the next iteration"));
        }
        // A written `move` takes a `Copy` value too.
        if self.moved_unmarked.contains(&(local_id, Vec::new())) {
            e = self.or_derive_copy(e, &self.locals[local_id].ty);
        }
        e
    }

    /// `e` is about the field at `path`, which moved.
    fn moved_field_error(&self, e: SemaError, root: usize, path: &[usize]) -> SemaError {
        if !self.moved_unmarked.contains(&(root, path.to_vec())) {
            return e;
        }
        let mut ty = &self.locals[root].ty;
        for &i in path {
            ty = match ty {
                Ty::Struct(sid) => &self.mono.structs[*sid].fields[i].1,
                Ty::Tuple(parts) => &parts[i],
                _ => return e,
            };
        }
        self.or_derive_copy(e, ty)
    }

    /// Checks a `break` or `continue`, and notes what is moved there.
    pub(super) fn leave_iteration(&mut self, breaks: bool, span: Span) -> Result<(), SemaError> {
        let Some(mut frame) = self.loops.pop() else {
            return Ok(());
        };
        if self.gone {
            frame.breaks |= breaks;
            self.loops.push(frame);
            return Ok(());
        }
        let checked = if breaks {
            self.check_exit_partial_moves(&mut frame, span)
        } else {
            self.check_loop_partial_moves(&frame.entry_partial, span)
        };
        let into = if breaks { &mut frame.left } else { &mut frame.next };
        join_moved(into, &self.moved);
        // The `defer`s of the blocks that it leaves run now.
        let known = into.len();
        for &id in self.moved_in_defer[frame.deferred..].iter().filter(|&&id| id < known) {
            into[id] = true;
        }
        frame.breaks |= breaks;
        self.loops.push(frame);
        checked
    }

    pub(super) fn locals_state(&self) -> LocalsState {
        LocalsState {
            count: self.locals.len(),
            moved: self.moved.clone(),
            partial_moved: self.partial_moved.clone(),
            borrowed: self.borrowed.clone(),
            decl_region: self.local_decl_region.clone(),
            decl_scope: self.local_decl_scope.clone(),
            scopes: self.scopes.len(),
            moved_in_defer: self.moved_in_defer.len(),
        }
    }

    /// Forgets all locals since `state`, to check the same code again.
    pub(super) fn go_back(&mut self, state: LocalsState) {
        self.locals.truncate(state.count);
        self.moved = state.moved;
        self.partial_moved = state.partial_moved;
        self.borrowed = state.borrowed;
        self.local_decl_region = state.decl_region;
        self.local_decl_scope = state.decl_scope;
        self.scopes.truncate(state.scopes);
        self.moved_in_defer.truncate(state.moved_in_defer);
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
                        cur.ty.display(&self.mono.structs, &self.mono.enums)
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

    /// A closure may run more than once, so it may not move a captured value out. One that is started once,
    /// as a thread or a task, has these in variables of its own.
    fn check_capture_move(&mut self, root: usize, path: &[usize], span: Span) -> Result<(), SemaError> {
        let Some(closure) = self.body_id.checked_sub(1).and_then(|id| self.mono.closures.get(id)) else {
            return Ok(());
        };
        let env = closure.env_struct_id;
        if root != 0 || self.locals[0].ty != Ty::Struct(env) {
            return Ok(());
        }
        let name = &self.mono.structs[env].fields[path[0]].0;
        let mut e = err(
            format!("cannot move out of borrowed value `{name}`: the closure captured it and may run more than once"),
            span,
        );
        e.hint = Some("call `.clone()`, or move it inside a closure given directly to `thread_spawn`, `s.spawn` or `g.start`".into());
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
                self.check_no_drop_along_path(place, span)?;
                self.check_capture_move(root, &path, span)?;
                self.mark_field_moved(root, path.clone());
                if !explicit_move {
                    self.moved_unmarked.insert((root, path));
                }
                return Ok(Some(HirExpr {
                    kind: HirExprKind::MoveField(place.clone()),
                    ty: ty.clone(),
                    span,
                }));
            } else if explicit_move {
                let e = err(
                    format!(
                        "cannot move out of borrowed value `{}`; call `.clone()` or declare parameter as `move`",
                        self.locals[root].name
                    ),
                    span,
                );
                return Err(self.or_derive_copy(e, ty));
            }
        }
        Ok(None)
    }

    /// Moves a local variable or owned struct field out if its type is non-`Copy`
    /// (move-by-default semantics). A part of something else (`a[i]`, borrowed `p.f`) stays where
    /// it is: copying it takes a written `.clone()`.
    pub(super) fn consume_if_non_copy(&mut self, expr: HirExpr) -> Result<HirExpr, SemaError> {
        if let HirExprKind::Place(ref place) = expr.kind
            && !self.mono.ty_is_copy(&expr.ty)
        {
            self.check_call_place_move(place, expr.span)?;
            if let HirPlaceKind::Local(id) = place.kind {
                self.check_can_move(id, expr.span)?;
                self.mark_moved(id);
                self.moved_unmarked.insert((id, Vec::new()));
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
            return Err(self.owned_part_error(place, expr.span));
        }
        Ok(expr)
    }

    /// The error for a use that needs to own `place`, which belongs to something else.
    fn owned_part_error(&self, place: &HirPlace, span: Span) -> SemaError {
        let ty = place.ty.display(&self.mono.structs, &self.mono.enums);
        let copy = self.mono.lang_key(LangItem::Clone);
        let copy = if self.mono.implements_trait(&copy, &place.ty) {
            "copy it with `.clone()`".to_string()
        } else {
            format!("implement `Clone` for `{ty}` and copy it with `.clone()`")
        };
        // `check_match` takes "borrowed value" as a sign to try again with an owned scrutinee.
        let (what, take) = match (&place.kind, extract_field_path(place)) {
            (HirPlaceKind::Index { base, .. }, _) if self.mono.list_elem_ty(&base.ty).is_some() => (
                "cannot move an element out by index".to_string(),
                ", or take it out of the list with `.swap_remove(i)`, `.remove(i)` or `.pop()`",
            ),
            (HirPlaceKind::Index { .. }, _) => ("cannot move an element out by index".to_string(), ""),
            (_, Some((root, path))) => {
                let path = self.format_field_path(root, &path);
                (format!("cannot move out of borrowed value `{path}`"), "")
            }
            (HirPlaceKind::DerefCapture(p), _) if matches!(p.kind, HirPlaceKind::Local(_)) => {
                let name = &self.locals[place_root_local(p)].name;
                (format!("cannot move out of borrowed value `{name}`"), "")
            }
            _ => ("cannot move out of borrowed place".to_string(), ""),
        };
        let mut e = err(format!("{what}: `{ty}` is not `Copy`"), span);
        e.code = "E0011";
        e.hint = Some(format!("use it in place, {copy}{take}"));
        self.or_derive_copy(e, &place.ty)
    }

    /// Fails for an element of an `@soa` list: nothing holds it as a whole, so it cannot be captured.
    pub(super) fn check_has_place(&self, id: usize, span: Span) -> Result<(), SemaError> {
        if !self.soa_elem_bindings.contains_key(&id) && !self.soa_mut_iter_bindings.contains_key(&id) {
            return Ok(());
        }
        let name = &self.locals[id].name;
        let mut e = err(format!("cannot capture `{name}`: it is an element of an `@soa` list, whose fields are in arrays of their own"), span);
        e.code = "E0026";
        e.hint = Some(format!("read the fields that are needed into variables first, as in `let x = {name}.x`, and capture those"));
        Err(e)
    }

    pub(super) fn lookup_local(&self, name: &str) -> Option<usize> {
        let id = self.find_local(name)?;
        if self.broken.contains(&id) {
            self.uses_broken.set(true);
        }
        self.read[id].set(true);
        Some(id)
    }

    /// `lookup_local` for a name that is not used there.
    pub(super) fn find_local(&self, name: &str) -> Option<usize> {
        for scope in self.scopes.iter().rev() {
            if let Some(&id) = scope.get(name) {
                return Some(id);
            }
        }
        None
    }

    pub(super) fn check_not_moved(&self, local_id: usize, span: Span) -> Result<(), SemaError> {
        if self.gone {
            return Ok(());
        }
        if self.moved[local_id] {
            return Err(self.moved_error(local_id, span));
        }
        if !self.partial_moved[local_id].is_empty() {
            let mut paths: Vec<&Vec<usize>> = self.partial_moved[local_id].iter().collect();
            paths.sort();
            let mp = paths[0];
            let e = err(
                format!(
                    "use of partially moved value `{}` (field `{}` was moved)",
                    self.locals[local_id].name,
                    self.format_field_path(local_id, mp)
                ),
                span,
            );
            return Err(self.moved_field_error(e, local_id, mp));
        }
        Ok(())
    }

    pub(super) fn check_place_not_moved(
        &self,
        place: &HirPlace,
        span: Span,
    ) -> Result<(), SemaError> {
        let Some((root, path)) = extract_place_field_prefix(place).filter(|_| !self.gone) else {
            return Ok(());
        };
        let span = indexed(place).map_or(span, |base| base.span);
        if self.moved[root] {
            return Err(self.moved_error(root, span));
        }
        if self.partial_moved[root].is_empty() {
            return Ok(());
        }
        let mut paths: Vec<&Vec<usize>> = self.partial_moved[root].iter().collect();
        paths.sort();
        for mp in paths {
            if path.starts_with(mp.as_slice()) {
                let e = err(format!("use of moved field `{}`", self.format_field_path(root, mp)), span);
                return Err(self.moved_field_error(e, root, mp));
            }
            if mp.starts_with(path.as_slice()) {
                let e = err(
                    format!(
                        "use of partially moved value `{}` (field `{}` was moved)",
                        self.format_field_path(root, &path),
                        self.format_field_path(root, mp)
                    ),
                    span,
                );
                return Err(self.moved_field_error(e, root, mp));
            }
        }
        Ok(())
    }

    /// Checks that the field `place` can get a new value: what it is a part of has to be there.
    pub(super) fn check_field_target(&self, place: &HirPlace, span: Span) -> Result<(), SemaError> {
        let Some((root, path)) = extract_field_path(place) else {
            return self.check_place_not_moved(place, span);
        };
        let gone = if self.gone {
            return Ok(());
        } else if self.moved[root] {
            self.locals[root].name.clone()
        } else if let Some(part) = self.partial_moved[root].iter().find(|part| path.len() > part.len() && path.starts_with(part)) {
            self.format_field_path(root, part)
        } else {
            return Ok(());
        };
        Err(err(format!("cannot assign to field of moved value `{gone}`"), span))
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
        self.moved_unmarked.remove(&(local_id, Vec::new()));
        self.partial_moved[local_id].clear();
    }

    pub(super) fn mark_field_moved(&mut self, local_id: usize, path: Vec<usize>) {
        self.partial_moved[local_id].retain(|p| !p.starts_with(path.as_slice()));
        self.moved_unmarked.remove(&(local_id, path.clone()));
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

    /// Which fields are moved after the loop has to be known, so every way out has to agree.
    fn check_exit_partial_moves(&self, frame: &mut LoopFrame, span: Span) -> Result<(), SemaError> {
        let now = &self.partial_moved[..frame.entry_partial.len()];
        let left = frame.left_partial.get_or_insert_with(|| now.to_vec());
        let Some(i) = (0..now.len()).find(|&i| now[i] != left[i]) else {
            return Ok(());
        };
        let name = &self.locals[i].name;
        Err(err(format!("cannot partially move field of `{name}` at only some of the places that leave the loop"), span))
    }

    pub(super) fn check_loop_partial_moves(
        &self,
        entry: &[HashSet<Vec<usize>>],
        span: Span,
    ) -> Result<(), SemaError> {
        for (i, entry_set) in entry.iter().enumerate() {
            if !self.gone && self.partial_moved[i] != *entry_set {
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
        self.check_in_place_change(place, span)?;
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
        if self.capture_map.get(name).is_some_and(|cb| !cb.is_ptr) && self.mono.closures[self.body_id - 1].is_frozen {
            return Err(self.frozen_capture_error(name, span));
        }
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
/// The place in front of the first index in `place`: only that can have moved.
fn indexed(place: &HirPlace) -> Option<&HirPlace> {
    match &place.kind {
        HirPlaceKind::Index { base, .. } => Some(indexed(base).unwrap_or(base)),
        HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } => indexed(base),
        _ => None,
    }
}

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

/// True for a captured variable or a part of one.
pub(super) fn is_captured_place(expr: &Expr, checker: &FnChecker<'_, '_>) -> bool {
    match &expr.kind {
        ExprKind::Ident(name) => checker.lookup_local(name).is_none() && checker.capture_map.contains_key(name),
        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } | ExprKind::Index { base, .. } => is_captured_place(base, checker),
        _ => false,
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
