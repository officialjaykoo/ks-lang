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
        // Ids are reused after a rolled-back `match`: drop roots left by the old local.
        let root = self.local_root(id);
        self.view_roots.remove(&root);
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
                self.check_not_borrow_locked(self.capture_root(place), span)?;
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

    /// Rejects a call that reaches the same value both through an argument and through a
    /// closure held by an argument (or by the called closure itself):
    /// - an `inout` or moved value may not be captured by reference at all;
    /// - a value read by pointer, or borrowed by a view (slice, iterator, `Str`), may not be
    ///   captured by `&`, since the closure could change or free it under the callee;
    /// - a value locked by an enclosing loop or `match` may not be captured by `&` either.
    pub(super) fn check_closure_exclusivity(&self, args: &[HirArg]) -> Result<(), SemaError> {
        if self.closure_ref_captures.values().all(|caps| caps.is_empty()) {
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
            if let Some(cap) = captured
                .iter()
                .find(|cap| cap.mutable && self.is_root_locked(cap.root))
            {
                return Err(err(
                    format!(
                        "exclusivity violation: `{}` is borrowed here and also captured by `&` in a closure this call can run",
                        cap.name
                    ),
                    cspan,
                ));
            }
            for (ai, arg) in args.iter().enumerate() {
                let (uses, aspan) = self.arg_uses(arg);
                for (root, access) in uses {
                    // The closure's own environment is not a second access, but a view stored
                    // next to it (an iterator adapter) is.
                    if ai == ci && access != ArgAccess::Borrow {
                        continue;
                    }
                    let exclusive = matches!(access, ArgAccess::Mutate | ArgAccess::Move);
                    if let Some(cap) = captured
                        .iter()
                        .find(|cap| cap.root == root && (cap.mutable || exclusive))
                    {
                        let how = match access {
                            ArgAccess::Mutate => "mutated (`&`)",
                            ArgAccess::Move => "moved",
                            ArgAccess::Read => "read",
                            ArgAccess::Borrow => "borrowed by a view used",
                        };
                        return Err(self.closure_exclusivity_err(
                            &cap.name,
                            how,
                            cap.mutable,
                            aspan.merge(cspan),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Rejects an in-place access (`rc.get_mut(f)`, `pool.with_mut(h, f)`, ...) whose closure can
    /// replace or mutate the container while it holds a pointer into it.
    pub(super) fn check_container_access(
        &self,
        container: Option<&HirPlace>,
        closure_ty: &Ty,
        is_mut_op: bool,
        span: Span,
    ) -> Result<(), SemaError> {
        let Some(place) = container else {
            return Ok(());
        };
        let root = self.capture_root(place);
        let mut captured = Vec::new();
        self.collect_ty_ref_captures(closure_ty, &mut HashSet::new(), &mut captured);
        let how = if is_mut_op { "mutated (`&`)" } else { "read" };
        match captured.iter().find(|cap| cap.mutable && cap.root == root) {
            Some(cap) => Err(self.closure_exclusivity_err(&cap.name, how, true, span)),
            None => Ok(()),
        }
    }

    pub(super) fn closure_exclusivity_err(
        &self,
        name: &str,
        how: &str,
        mutable: bool,
        span: Span,
    ) -> SemaError {
        let capture = if mutable { "captured by `&`" } else { "read" };
        err(
            format!(
                "exclusivity violation: `{name}` is {how} by this call and also {capture} in a closure this call can run"
            ),
            span,
        )
    }

    /// Every value `arg` lets the callee reach by pointer.
    fn arg_uses(&self, arg: &HirArg) -> (Vec<(CaptureRoot, ArgAccess)>, Span) {
        let mut uses = Vec::new();
        let span = match arg {
            HirArg::Inout(p) => {
                uses.push((self.capture_root(p), ArgAccess::Mutate));
                // `&view[i]` mutates the viewed value; `&view` only advances or replaces the view.
                let access = if self.mono.ty_holds_view(&p.ty) {
                    ArgAccess::Borrow
                } else {
                    ArgAccess::Mutate
                };
                uses.extend(self.place_view_roots(p).iter().map(|r| (*r, access)));
                p.span
            }
            HirArg::Value(e) => {
                match &e.kind {
                    HirExprKind::MoveLocal(id) => uses.push((self.local_root(*id), ArgAccess::Move)),
                    HirExprKind::MoveField(p) => uses.push((self.capture_root(p), ArgAccess::Move)),
                    // Scalars are passed by value, so the callee cannot see the mutation.
                    HirExprKind::Place(p) if p.ty.is_aggregate() => {
                        uses.push((self.capture_root(p), ArgAccess::Read));
                        uses.extend(self.place_view_roots(p).iter().map(|r| (*r, ArgAccess::Borrow)));
                    }
                    _ => {}
                }
                uses.extend(self.expr_view_roots(e).into_iter().map(|r| (r, ArgAccess::Borrow)));
                e.span
            }
        };
        (uses, span)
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
            HirPlaceKind::Local(id) => self.local_root(*id),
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

    pub(super) fn add_view_roots(&mut self, local_id: usize, roots: Vec<CaptureRoot>) {
        if !roots.is_empty() {
            let key = self.local_root(local_id);
            self.view_roots.entry(key).or_default().extend(roots);
        }
    }

    fn place_view_roots(&self, place: &HirPlace) -> &[CaptureRoot] {
        self.view_roots
            .get(&self.capture_root(place))
            .map_or(&[], |v| v.as_slice())
    }

    /// Values whose storage a view into `place` would point at.
    fn place_storage_roots(&self, place: &HirPlace, out: &mut Vec<CaptureRoot>) {
        out.extend(self.place_view_roots(place));
        let mut cur = place;
        loop {
            // Past a slice, the storage belongs to the values the slice borrows from.
            if matches!(cur.ty, Ty::Slice(_) | Ty::SliceMut(_) | Ty::Str) {
                return;
            }
            match &cur.kind {
                HirPlaceKind::Local(_) => break,
                HirPlaceKind::Field { base, .. }
                | HirPlaceKind::TupleIndex { base, .. }
                | HirPlaceKind::Index { base, .. }
                | HirPlaceKind::DerefCapture(base) => cur = base,
            }
        }
        out.push(self.capture_root(place));
    }

    /// Values that the views held by `expr` borrow from.
    pub(super) fn expr_view_roots(&self, expr: &HirExpr) -> Vec<CaptureRoot> {
        let mut out = Vec::new();
        self.collect_view_roots(expr, &mut out);
        out
    }

    fn collect_view_roots(&self, expr: &HirExpr, out: &mut Vec<CaptureRoot>) {
        if !self.mono.ty_holds_view(&expr.ty) {
            return;
        }
        match &expr.kind {
            HirExprKind::Place(p) | HirExprKind::MoveField(p) => out.extend(self.place_view_roots(p)),
            HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => {
                out.extend(self.view_roots.get(&self.local_root(*id)).into_iter().flatten());
            }
            HirExprKind::Slice { base, .. } => self.collect_borrowed_operand(base, out),
            HirExprKind::Call { args, .. } => {
                for a in args {
                    match a {
                        HirArg::Value(e) => self.collect_borrowed_operand(e, out),
                        HirArg::Inout(p) => self.place_storage_roots(p, out),
                    }
                }
            }
            HirExprKind::CallBoxedFn { args, .. } => {
                for a in args {
                    self.collect_borrowed_operand(a, out);
                }
            }
            HirExprKind::ClosureLit { fields, .. }
            | HirExprKind::StructLit { fields, .. }
            | HirExprKind::EnumLit { fields, .. }
            | HirExprKind::TupleLit(fields)
            | HirExprKind::ArrayLit(fields) => {
                for f in fields {
                    self.collect_view_roots(f, out);
                }
            }
            HirExprKind::TupleIndex { base, .. }
            | HirExprKind::Try { expr: base, .. }
            | HirExprKind::ArrayFilled { value: base, .. }
            | HirExprKind::Cast { expr: base, .. } => self.collect_view_roots(base, out),
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
                if let Some(tail) = &b.tail {
                    self.collect_view_roots(tail, out);
                }
            }
            HirExprKind::If {
                then_block,
                else_branch,
                ..
            } => {
                if let Some(tail) = &then_block.tail {
                    self.collect_view_roots(tail, out);
                }
                if let Some(eb) = else_branch {
                    self.collect_view_roots(eb, out);
                }
            }
            HirExprKind::Match { arms, .. } => {
                for arm in arms {
                    self.collect_view_roots(&arm.body, out);
                }
            }
            _ => {}
        }
    }

    /// `expr` is an operand a view is made from: owned places lend their own storage.
    fn collect_borrowed_operand(&self, expr: &HirExpr, out: &mut Vec<CaptureRoot>) {
        match &expr.kind {
            HirExprKind::Place(p) if p.ty.is_aggregate() => self.place_storage_roots(p, out),
            _ => self.collect_view_roots(expr, out),
        }
    }
    /// Collects the by-reference captures of every closure stored in a value of type `ty`, including
    /// closures held by structs, tuples, iterator adapters, or captured by other closures.
    pub(super) fn collect_ty_ref_captures<'c>(
        &'c self,
        ty: &Ty,
        visited: &mut HashSet<Ty>,
        out: &mut Vec<&'c RefCapture>,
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

/// A value a closure can capture, named the same way in every nested closure body: a local of
/// the function or closure body `body` (see `FnChecker::body_id`), or a value that closure owns in its own
/// environment (a copied or moved capture).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum CaptureRoot {
    Local { body: usize, id: usize },
    EnvField { body: usize, field: usize },
}

/// One by-reference capture of a closure.
#[derive(Debug, Clone)]
pub(super) struct RefCapture {
    pub(super) root: CaptureRoot,
    pub(super) name: String,
    pub(super) mutable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArgAccess {
    Mutate,
    Move,
    Read,
    Borrow,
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
