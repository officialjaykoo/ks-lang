//! Rejects uses of a view (slice, iterator, `Str`, or a closure or tuple holding one) after the
//! value it borrows from changed (E0041).
//!
//! Runs over the finished HIR of one function body, where `break`, `return`, `?`, and `defer` are
//! explicit. The state maps each view-holding local to the values it borrows from, and records
//! whether each of those changed since the view was made. Loops run until the state is stable.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use ks_syntax::{AssignOp, BinOp, ParamConv, Span};

use crate::hir::*;

use super::moves::{CaptureRoot, RefCapture};
use super::{err, FnChecker, SemaError};

/// Storage a view points into: a value plus the field path inside it, up to the first index.
type Source = (CaptureRoot, Vec<usize>);
/// What a view borrows from. `Some` once that source changed after the view was made.
type Sources = BTreeMap<Source, Option<Change>>;

#[derive(Debug, Clone)]
struct Change {
    name: String,
    moved: bool,
}

#[derive(Clone, Default)]
struct Flow {
    live: bool,
    views: BTreeMap<CaptureRoot, Sources>,
}

impl Flow {
    /// Merges `other` into `self`; returns true if `self` gained a source or a change.
    fn join(&mut self, other: &Flow) -> bool {
        if !other.live {
            return false;
        }
        if !self.live {
            *self = other.clone();
            return true;
        }
        let mut grew = false;
        for (holder, sources) in &other.views {
            grew |= join_sources(self.views.entry(*holder).or_default(), sources);
        }
        grew
    }
}

fn join_sources(into: &mut Sources, from: &Sources) -> bool {
    let mut grew = false;
    for (source, change) in from {
        match into.get_mut(source) {
            None => {
                into.insert(source.clone(), change.clone());
                grew = true;
            }
            Some(have) if have.is_none() && change.is_some() => {
                *have = change.clone();
                grew = true;
            }
            Some(_) => {}
        }
    }
    grew
}

struct LoopExits {
    defer_depth: usize,
    breaks: Flow,
    continues: Flow,
}

struct ViewFlow<'c, 'a, 'm, 'h> {
    ck: &'c FnChecker<'a, 'm>,
    st: Flow,
    /// Locals that are pointers into another value, although their type is not a view.
    by_ref: HashSet<usize>,
    /// Pending `defer` blocks, and whether each is an `errdefer`.
    defers: Vec<(&'h HirBlock, bool)>,
    loops: Vec<LoopExits>,
    holds_view: RefCell<HashMap<Ty, bool>>,
}

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_stale_views(&self, body: &HirBlock) -> Result<(), SemaError> {
        let any_view = self.locals.iter().map(|l| &l.ty)
            .chain(self.capture_map.values().map(|cb| &cb.ty))
            .any(|t| self.mono.ty_holds_view(t));
        if !any_view {
            return Ok(());
        }
        // Views captured by this closure start out valid: capturing a stale one is an error.
        let views = self
            .capture_map
            .values()
            .filter_map(|cb| {
                let roots = self.view_roots.get(&cb.root)?;
                Some((cb.root, roots.iter().map(|r| ((*r, Vec::new()), None)).collect()))
            })
            .collect();
        let mut flow = ViewFlow {
            ck: self,
            st: Flow { live: true, views },
            by_ref: HashSet::new(),
            defers: Vec::new(),
            loops: Vec::new(),
            holds_view: RefCell::new(HashMap::new()),
        };
        flow.block(body)?;
        Ok(())
    }
}

impl<'h> ViewFlow<'_, '_, '_, 'h> {
    fn holds_view(&self, ty: &Ty) -> bool {
        if let Some(v) = self.holds_view.borrow().get(ty) {
            return *v;
        }
        let v = self.ck.mono.ty_holds_view(ty);
        self.holds_view.borrow_mut().insert(ty.clone(), v);
        v
    }

    fn root_name(&self, root: CaptureRoot) -> String {
        if let Some((name, _)) = self.ck.capture_map.iter().find(|(_, cb)| cb.root == root) {
            return name.clone();
        }
        match root {
            CaptureRoot::Local { level, id } if level == self.ck.fn_level => {
                self.ck.locals[id].name.clone()
            }
            _ => "_".into(),
        }
    }

    fn source_of(&self, place: &HirPlace) -> Source {
        fn walk(ck: &FnChecker<'_, '_>, p: &HirPlace, path: &mut Vec<usize>) -> CaptureRoot {
            match &p.kind {
                HirPlaceKind::Local(id) => ck.local_root(*id),
                HirPlaceKind::Field { base, field_idx } => {
                    let root = ck.capture_root(p);
                    if matches!(base.kind, HirPlaceKind::Local(0)) && root != ck.local_root(0) {
                        return root;
                    }
                    let root = walk(ck, base, path);
                    path.push(*field_idx);
                    root
                }
                HirPlaceKind::TupleIndex { base, index } => {
                    let root = walk(ck, base, path);
                    path.push(*index);
                    root
                }
                HirPlaceKind::Index { base, .. } | HirPlaceKind::DerefCapture(base) => {
                    walk(ck, base, path)
                }
            }
        }
        // Elements are not told apart, so the path ends at the outermost container indexed.
        let mut container = place;
        let mut cur = place;
        loop {
            match &cur.kind {
                HirPlaceKind::Local(_) => break,
                HirPlaceKind::Index { base, .. } => {
                    container = base;
                    cur = base;
                }
                HirPlaceKind::Field { base, .. }
                | HirPlaceKind::TupleIndex { base, .. }
                | HirPlaceKind::DerefCapture(base) => cur = base,
            }
        }
        let mut path = Vec::new();
        let root = walk(self.ck, container, &mut path);
        (root, path)
    }

    /// True if `place` is reached through a slice, so its storage belongs to another value.
    fn through_view(&self, place: &HirPlace) -> bool {
        match &place.kind {
            HirPlaceKind::Local(_) => false,
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::Index { base, .. }
            | HirPlaceKind::DerefCapture(base) => is_fat_view(&base.ty) || self.through_view(base),
        }
    }

    fn is_by_ref(&self, root: CaptureRoot) -> bool {
        matches!(root, CaptureRoot::Local { level, id }
            if level == self.ck.fn_level && self.by_ref.contains(&id))
    }

    fn touches_view(&self, place: &HirPlace) -> bool {
        self.holds_view(&place.ty)
            || self.through_view(place)
            || self.is_by_ref(self.ck.capture_root(place))
    }

    fn place_sources(&self, place: &HirPlace) -> Sources {
        if !self.touches_view(place) {
            return Sources::new();
        }
        let root = self.ck.capture_root(place);
        self.st.views.get(&root).cloned().unwrap_or_default()
    }

    /// Sources of a view made into `place`.
    fn storage_sources(&self, place: &HirPlace) -> Sources {
        let mut out = self.place_sources(place);
        if !is_fat_view(&place.ty) && !self.through_view(place) {
            out.entry(self.source_of(place)).or_insert(None);
        }
        out
    }

    /// Whether a call returning `ret` may return a view into the storage of an `op` operand. An
    /// operand that already holds a view (an iterator) hands out what it borrows from instead.
    fn lends_storage(&self, op: &Ty, ret: &Ty) -> bool {
        let second_class = |t: &Ty| self.ck.mono.ty_is_second_class(t);
        op.is_aggregate()
            && !second_class(op)
            && (!self.holds_view(op) || second_class(ret))
    }

    fn check_fresh(&self, root: CaptureRoot, span: Span) -> Result<(), SemaError> {
        let Some(change) = self.st.views.get(&root).and_then(|s| s.values().flatten().next()) else {
            return Ok(());
        };
        let view = self.root_name(root);
        let source = &change.name;
        let what = if change.moved { "was moved" } else { "changed" };
        let msg = if view.starts_with("__") {
            format!("this loop iterates over a view of `{source}`, but `{source}` {what} during the loop")
        } else {
            format!("use of `{view}` after `{source}` {what}: it borrows from `{source}`")
        };
        Err(err(msg, span))
    }

    fn use_place(&self, place: &HirPlace, span: Span) -> Result<(), SemaError> {
        if self.touches_view(place) {
            self.check_fresh(self.ck.capture_root(place), span)?;
        }
        Ok(())
    }

    fn change(&mut self, source: &Source, name: &str, moved: bool) {
        for sources in self.st.views.values_mut() {
            for ((root, path), change) in sources.iter_mut() {
                if change.is_none()
                    && *root == source.0
                    && path.iter().zip(&source.1).all(|(a, b)| a == b)
                {
                    *change = Some(Change {
                        name: name.to_string(),
                        moved,
                    });
                }
            }
        }
    }

    /// Writing through a slice does not count: other views of the same value stay in bounds.
    fn change_place(&mut self, place: &HirPlace, moved: bool) {
        if !self.through_view(place) {
            let source = self.source_of(place);
            let name = self.root_name(source.0);
            self.change(&source, &name, moved);
        }
    }

    fn captures_of<'t>(&self, tys: impl Iterator<Item = &'t Ty>) -> Vec<RefCapture> {
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        for ty in tys {
            self.ck.collect_ty_ref_captures(ty, &mut visited, &mut out);
        }
        out.into_iter().cloned().collect()
    }

    /// A call may run every closure its operands hold: they use what they captured by reference,
    /// and change what they captured by `&`.
    fn run_closures(&mut self, captured: &[RefCapture], span: Span) -> Result<(), SemaError> {
        for cap in captured {
            self.check_fresh(cap.root, span)?;
        }
        for cap in captured.iter().filter(|c| c.mutable) {
            self.change(&(cap.root, Vec::new()), &cap.name, false);
        }
        Ok(())
    }

    /// Evaluates the index expressions inside `place`.
    fn walk_place(&mut self, place: &'h HirPlace) -> Result<(), SemaError> {
        match &place.kind {
            HirPlaceKind::Local(_) => Ok(()),
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::DerefCapture(base) => self.walk_place(base),
            HirPlaceKind::Index { base, index } => {
                self.walk_place(base)?;
                self.expr(index)?;
                Ok(())
            }
        }
    }

    fn operand(&mut self, e: &'h HirExpr, ret: &Ty) -> Result<Sources, SemaError> {
        let mut out = self.expr(e)?;
        if let HirExprKind::Place(p) = &e.kind {
            if self.lends_storage(&p.ty, ret) {
                join_sources(&mut out, &self.storage_sources(p));
            } else if self.is_by_ref(self.ck.capture_root(p)) {
                join_sources(&mut out, &self.place_sources(p));
            }
        }
        Ok(out)
    }

    fn all(&mut self, es: &'h [HirExpr]) -> Result<Sources, SemaError> {
        let mut out = Sources::new();
        for e in es {
            join_sources(&mut out, &self.expr(e)?);
        }
        Ok(out)
    }

    /// Evaluates `e` and returns what its value borrows from.
    fn expr(&mut self, e: &'h HirExpr) -> Result<Sources, SemaError> {
        let out = self.expr_inner(e)?;
        Ok(if self.holds_view(&e.ty) { out } else { Sources::new() })
    }

    fn expr_inner(&mut self, e: &'h HirExpr) -> Result<Sources, SemaError> {
        match &e.kind {
            HirExprKind::IntLit(_)
            | HirExprKind::U8Lit(_)
            | HirExprKind::UsizeLit(_)
            | HirExprKind::IntVal(_)
            | HirExprKind::FloatLit(_)
            | HirExprKind::BoolLit(_)
            | HirExprKind::CharLit(_)
            | HirExprKind::StrLit(_)
            | HirExprKind::UnitLit
            | HirExprKind::FnItemLit(_)
            | HirExprKind::CFnPtr(_)
            // A closure sees by-reference captures as they are when it runs (`run_closures`).
            | HirExprKind::AddrOfLocal(_) => Ok(Sources::new()),
            HirExprKind::Place(p) => {
                self.walk_place(p)?;
                self.use_place(p, e.span)?;
                Ok(self.place_sources(p))
            }
            HirExprKind::MoveLocal(id) => {
                let root = self.ck.local_root(*id);
                if self.holds_view(&e.ty) {
                    self.check_fresh(root, e.span)?;
                }
                let out = self.st.views.get(&root).cloned().unwrap_or_default();
                let name = self.root_name(root);
                self.change(&(root, Vec::new()), &name, true);
                Ok(out)
            }
            HirExprKind::MoveField(p) => {
                self.walk_place(p)?;
                self.use_place(p, e.span)?;
                let out = self.place_sources(p);
                self.change_place(p, true);
                Ok(out)
            }
            HirExprKind::ClosureLit { fields, .. }
            | HirExprKind::ArrayLit(fields)
            | HirExprKind::TupleLit(fields)
            | HirExprKind::StructLit { fields, .. }
            | HirExprKind::EnumLit { fields, .. }
            | HirExprKind::SimdOp { args: fields, .. } => self.all(fields),
            HirExprKind::BoxClosure { closure_expr: x, .. }
            | HirExprKind::ThreadSpawn { closure_expr: x, .. }
            | HirExprKind::TupleIndex { base: x, .. }
            | HirExprKind::ArrayFilled { value: x, .. }
            | HirExprKind::Cast { expr: x, .. }
            | HirExprKind::TryCast { expr: x, .. }
            | HirExprKind::Unary { expr: x, .. } => self.expr(x),
            HirExprKind::CallBoxedFn { callee, args } => {
                let mut out = self.expr(callee)?;
                for a in args {
                    let s = self.operand(a, &e.ty)?;
                    join_sources(&mut out, &s);
                }
                let captured = self.captures_of(args.iter().map(|a| &a.ty));
                self.run_closures(&captured, e.span)?;
                Ok(out)
            }
            HirExprKind::ScopeSpawn { scope_expr: x, closure_expr, .. }
            | HirExprKind::TaskGroupSpawn { group_expr: x, closure_expr, .. } => {
                self.expr(x)?;
                self.expr(closure_expr)?;
                let captured = self.captures_of([&closure_expr.ty].into_iter());
                self.run_closures(&captured, e.span)?;
                Ok(Sources::new())
            }
            HirExprKind::GuardWithMut { guard_expr, closure_id, closure_expr } => {
                self.access(guard_expr, container_place(guard_expr), *closure_id, closure_expr, e)
            }
            HirExprKind::RcAccess { rc_expr, closure_id, closure_expr, .. } => {
                self.access(rc_expr, container_place(rc_expr), *closure_id, closure_expr, e)
            }
            HirExprKind::AddrAccess { addr_expr, closure_id, closure_expr, .. } => {
                self.access(addr_expr, container_place(addr_expr), *closure_id, closure_expr, e)
            }
            HirExprKind::ParFor { start, end, grain, env_fields, reduce_init, .. } => {
                self.expr(start)?;
                self.expr(end)?;
                if let Some(g) = grain {
                    self.expr(g)?;
                }
                if let Some(r) = reduce_init {
                    self.expr(r)?;
                }
                for f in env_fields {
                    self.expr(f)?;
                    if let HirExprKind::AddrOfLocal(id) = &f.kind {
                        self.check_fresh(self.ck.local_root(*id), e.span)?;
                    }
                }
                for f in env_fields {
                    if let HirExprKind::AddrOfLocal(id) = &f.kind
                        && matches!(f.ty, Ty::CapturePtr { mutable: true, .. })
                    {
                        let root = self.ck.local_root(*id);
                        let name = self.root_name(root);
                        self.change(&(root, Vec::new()), &name, false);
                    }
                }
                Ok(Sources::new())
            }
            HirExprKind::VectorFor { start, end, body, .. } => {
                self.expr(start)?;
                self.expr(end)?;
                self.run_loop(None, body, true)?;
                Ok(Sources::new())
            }
            HirExprKind::Slice { base, start, end } => {
                let mut out = self.expr(base)?;
                if let HirExprKind::Place(p) = &base.kind {
                    join_sources(&mut out, &self.storage_sources(p));
                }
                for bound in [start, end].into_iter().flatten() {
                    self.expr(bound)?;
                }
                Ok(out)
            }
            HirExprKind::Try { expr, .. } => {
                let out = self.expr(expr)?;
                let ok = self.st.clone();
                self.run_defers(0, true)?;
                self.st = ok;
                Ok(out)
            }
            HirExprKind::Call { args, .. } => {
                let mut out = Sources::new();
                for a in args {
                    let s = match a {
                        HirArg::Value(v) => self.operand(v, &e.ty)?,
                        HirArg::Inout(p) => {
                            self.walk_place(p)?;
                            self.use_place(p, p.span)?;
                            if self.lends_storage(&p.ty, &e.ty) {
                                self.storage_sources(p)
                            } else {
                                self.place_sources(p)
                            }
                        }
                    };
                    join_sources(&mut out, &s);
                }
                let captured = self.captures_of(args.iter().map(|a| match a {
                    HirArg::Value(v) => &v.ty,
                    HirArg::Inout(p) => &p.ty,
                }));
                self.run_closures(&captured, e.span)?;
                for a in args {
                    if let HirArg::Inout(p) = a {
                        self.change_place(p, false);
                    }
                }
                Ok(out)
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                self.expr(lhs)?;
                let skipped = matches!(op, BinOp::And | BinOp::Or).then(|| self.st.clone());
                self.expr(rhs)?;
                if let Some(skipped) = skipped {
                    self.st.join(&skipped);
                }
                Ok(Sources::new())
            }
            HirExprKind::If { cond, then_block, else_branch } => {
                self.expr(cond)?;
                let entry = self.st.clone();
                let mut out = self.block(then_block)?;
                let then_end = std::mem::replace(&mut self.st, entry);
                if let Some(eb) = else_branch {
                    let s = self.expr(eb)?;
                    join_sources(&mut out, &s);
                }
                self.st.join(&then_end);
                Ok(out)
            }
            HirExprKind::Match { scrutinee, arms } => {
                let mut bound = self.expr(scrutinee)?;
                let borrowed = match &scrutinee.kind {
                    HirExprKind::Place(p) => {
                        bound = self.place_sources(p);
                        Some(self.storage_sources(p))
                    }
                    _ => None,
                };
                let entry = self.st.clone();
                let mut end = Flow::default();
                let mut out = Sources::new();
                for arm in arms {
                    self.st = entry.clone();
                    self.bind_pattern(&arm.pattern, &bound, borrowed.as_ref());
                    let s = self.expr(&arm.body)?;
                    join_sources(&mut out, &s);
                    end.join(&self.st);
                }
                self.st = end;
                Ok(out)
            }
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => self.block(b),
            HirExprKind::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v)?;
                }
                self.run_defers(0, true)?;
                self.st = Flow::default();
                Ok(Sources::new())
            }
            HirExprKind::Break { .. } | HirExprKind::Continue { .. } => {
                if let Some(depth) = self.loops.last().map(|l| l.defer_depth) {
                    self.run_defers(depth, false)?;
                    let st = std::mem::take(&mut self.st);
                    let exits = self.loops.last_mut().unwrap();
                    if matches!(e.kind, HirExprKind::Break { .. }) {
                        exits.breaks.join(&st);
                    } else {
                        exits.continues.join(&st);
                    }
                }
                Ok(Sources::new())
            }
            HirExprKind::SimdLoad { src, idx, .. } => {
                self.expr(src)?;
                self.expr(idx)
            }
            HirExprKind::SimdStore { vec, dst_place, idx, .. } => {
                self.expr(vec)?;
                self.walk_place(dst_place)?;
                self.expr(idx)?;
                self.use_place(dst_place, e.span)?;
                self.change_place(dst_place, false);
                Ok(Sources::new())
            }
        }
    }

    /// `rc.get_mut(f)`, `pool.with_ref(h, f)`, and the other in-place accesses.
    fn access(
        &mut self,
        base: &'h HirExpr,
        container: Option<&'h HirPlace>,
        closure_id: usize,
        closure: &'h HirExpr,
        e: &HirExpr,
    ) -> Result<Sources, SemaError> {
        let mut out = self.expr(base)?;
        join_sources(&mut out, &self.expr(closure)?);
        let captured = self.captures_of([&closure.ty].into_iter());
        // A guard or element view also must not lose what it borrows from.
        let borrowed = container.map(|p| self.place_sources(p)).unwrap_or_default();
        if let Some(cap) = captured
            .iter()
            .find(|c| c.mutable && borrowed.keys().any(|(root, _)| *root == c.root))
        {
            let how = "borrowed by a view used";
            return Err(self.ck.closure_exclusivity_err(&cap.name, how, true, e.span));
        }
        self.run_closures(&captured, e.span)?;
        if let Some(p) = container {
            join_sources(&mut out, &self.storage_sources(p));
            let call = self.ck.mono.closures[closure_id].call_fn_id;
            let param = self.ck.mono.fn_sigs[call].params.get(1);
            if param.is_some_and(|(conv, _)| *conv == ParamConv::Inout) {
                self.change_place(p, false);
            }
        }
        Ok(out)
    }

    /// `borrowed` is set when the scrutinee is matched in place, so non-`Copy` payloads are
    /// bound as pointers into it.
    fn bind_pattern(&mut self, pat: &HirPattern, views: &Sources, borrowed: Option<&Sources>) {
        match pat {
            HirPattern::Bind(id) => self.bind_payload(*id, views, borrowed),
            HirPattern::Variant { bindings, .. } => {
                for id in bindings.iter().flatten() {
                    self.bind_payload(*id, views, borrowed);
                }
            }
            HirPattern::Tuple(pats) => {
                for p in pats {
                    self.bind_pattern(p, views, borrowed);
                }
            }
            HirPattern::Wildcard
            | HirPattern::IntLit(_)
            | HirPattern::BoolLit(_)
            | HirPattern::CharLit(_) => {}
        }
    }

    fn bind_payload(&mut self, id: usize, views: &Sources, borrowed: Option<&Sources>) {
        let ty = &self.ck.locals[id].ty;
        match borrowed {
            Some(b) if !self.ck.mono.ty_is_copy(ty) => {
                self.by_ref.insert(id);
                self.set_local(id, b.clone());
            }
            _ => {
                let views = if self.holds_view(ty) { views.clone() } else { Sources::new() };
                self.set_local(id, views);
            }
        }
    }

    fn set_local(&mut self, id: usize, sources: Sources) {
        let root = self.ck.local_root(id);
        if sources.is_empty() {
            self.st.views.remove(&root);
        } else {
            self.st.views.insert(root, sources);
        }
    }

    fn run_defers(&mut self, from: usize, on_error: bool) -> Result<(), SemaError> {
        for i in (from..self.defers.len()).rev() {
            let (block, is_err) = self.defers[i];
            if is_err && !on_error {
                continue;
            }
            let rest = self.defers.split_off(i);
            self.block(block)?;
            self.defers.extend(rest);
        }
        Ok(())
    }

    fn block(&mut self, b: &'h HirBlock) -> Result<Sources, SemaError> {
        let depth = self.defers.len();
        for s in &b.stmts {
            self.stmt(s)?;
        }
        let out = match &b.tail {
            Some(t) => self.expr(t)?,
            None => Sources::new(),
        };
        self.run_defers(depth, false)?;
        self.defers.truncate(depth);
        Ok(out)
    }

    fn stmt(&mut self, s: &'h HirStmt) -> Result<(), SemaError> {
        match s {
            HirStmt::Let { local_id, value } => {
                let mut sources = self.expr(value)?;
                if let Some(ptr_sources) = self.loop_pointer(*local_id, value) {
                    self.by_ref.insert(*local_id);
                    sources = ptr_sources;
                }
                self.set_local(*local_id, sources);
            }
            HirStmt::BindBorrow { local_id, place } => {
                self.walk_place(place)?;
                self.use_place(place, place.span)?;
                let sources = self.storage_sources(place);
                self.by_ref.insert(*local_id);
                self.set_local(*local_id, sources);
            }
            HirStmt::Assign { target, op, value, .. } => {
                let sources = self.expr(value)?;
                self.walk_place(target)?;
                if *op != AssignOp::Assign || self.through_view(target) {
                    self.use_place(target, target.span)?;
                }
                self.change_place(target, false);
                if self.through_view(target) {
                    return Ok(());
                }
                let (root, path) = self.source_of(target);
                let is_whole = path.is_empty() && !has_index(target);
                if *op == AssignOp::Assign && is_whole {
                    self.st.views.insert(root, sources);
                } else if !sources.is_empty() {
                    join_sources(self.st.views.entry(root).or_default(), &sources);
                }
            }
            HirStmt::For { start, end, body, .. } => {
                self.expr(start)?;
                self.expr(end)?;
                self.run_loop(None, body, true)?;
            }
            HirStmt::While { cond, body } => self.run_loop(Some(cond), body, false)?,
            HirStmt::Loop { body } => self.run_loop(None, body, false)?,
            HirStmt::Defer(b) => self.defers.push((b, false)),
            HirStmt::ErrDefer(b) => self.defers.push((b, true)),
            HirStmt::Expr(e) => {
                self.expr(e)?;
            }
        }
        Ok(())
    }

    /// `for x in slice` keeps a raw pointer to the elements and makes `x` from it: both borrow
    /// what the slice borrows from.
    fn loop_pointer(&self, local: usize, value: &HirExpr) -> Option<Sources> {
        let HirExprKind::Call { callee: HirCallee::Builtin(b), args } = &value.kind else {
            return None;
        };
        let HirArg::Value(HirExpr { kind: HirExprKind::Place(src), .. }) = args.first()? else {
            return None;
        };
        let HirPlaceKind::Local(src_id) = src.kind else {
            return None;
        };
        let name = |id: usize| self.ck.locals[id].name.as_str();
        let derived = match b {
            Builtin::SliceRawPtr(_) | Builtin::SliceMutRawPtr(_) => name(local) == "__for_ptr",
            Builtin::PtrOffsetUsize(_) => name(src_id) == "__for_ptr",
            _ => false,
        };
        derived.then(|| self.place_sources(src))
    }

    /// `exits_at_head`: the loop may end before running its body (`for`).
    fn run_loop(
        &mut self,
        cond: Option<&'h HirExpr>,
        body: &'h HirBlock,
        exits_at_head: bool,
    ) -> Result<(), SemaError> {
        loop {
            let mut head = self.st.clone();
            self.loops.push(LoopExits {
                defer_depth: self.defers.len(),
                breaks: Flow::default(),
                continues: Flow::default(),
            });
            if let Some(c) = cond {
                self.expr(c)?;
            }
            let normal_exit = (exits_at_head || cond.is_some()).then(|| self.st.clone());
            self.block(body)?;
            let mut exits = self.loops.pop().unwrap();
            self.st.join(&exits.continues);
            if !head.join(&self.st) {
                if let Some(n) = normal_exit {
                    exits.breaks.join(&n);
                }
                self.st = exits.breaks;
                return Ok(());
            }
            self.st = head;
        }
    }
}

fn has_index(place: &HirPlace) -> bool {
    match &place.kind {
        HirPlaceKind::Local(_) => false,
        HirPlaceKind::Index { .. } => true,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => has_index(base),
    }
}

fn is_fat_view(ty: &Ty) -> bool {
    matches!(ty, Ty::Slice(_) | Ty::SliceMut(_) | Ty::Str)
}

/// The container an in-place access reads its address from: the place itself, the pool passed to
/// `__slot_addr`, or the `RegionBox` whose pointer field is read.
pub(super) fn container_place(base: &HirExpr) -> Option<&HirPlace> {
    match &base.kind {
        HirExprKind::Place(p) => Some(p),
        HirExprKind::Call { args, .. } => match args.first()? {
            HirArg::Value(HirExpr { kind: HirExprKind::Place(p), .. }) => Some(p),
            _ => None,
        },
        _ => None,
    }
}
