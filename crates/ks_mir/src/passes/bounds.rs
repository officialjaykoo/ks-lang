//! Guaranteed compile-time bounds-check elimination (SPEC §7).
//!
//! Tracks sound, locally-proven upper bounds on `usize` variables and container lengths
//! during HIR -> MIR lowering so proven-in-bounds `Array`, `List` (AoS & `@soa`), `Slice`, and
//! `SliceMut` indexing emits `PlaceElem::IndexUnchecked` and never emits `icmp ult` / `llvm.trap`.
//!
//! Safety-first invariant: a check is dropped **only** when a proof holds on every path
//! reaching the index and neither the index variable nor the container's length can have
//! been modified since the proof was established.

use std::collections::{HashMap, HashSet};

use ks_sema::access::{
    block_access_list, expr_access_list, AccessCx, AccessKind, AccessOp, Base, CaptureSource, Path,
    Step, Val,
};
use ks_sema::{
    in_order, Builtin, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirLocal, HirModule, HirPlace,
    HirPlaceKind, HirStmt, Ty,
};
use ks_syntax::{BinOp, ParamConv, UnaryOp};

/// Maximum HIR node count (statements + expressions) in an outermost `for` loop nest
/// eligible for RyuJIT-style loop cloning, capping code growth from fast + slow copies.
pub(crate) const MAX_VERSION_BODY_NODES: usize = 128;

/// Recursion depth cap for symbolic index expressions in loop-nest versioning.
const MAX_INDEX_EXPR_DEPTH: usize = 12;

#[inline]
fn expr_ptr_key(expr: &HirExpr) -> usize {
    expr as *const HirExpr as usize
}

/// Canonical identity of a container place whose length can be tracked across statements.
/// Indexed places (`matrix[r]`) are intentionally excluded (`None`) so dynamic inner
/// containers always keep their checks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum ContainerKey {
    Local(usize),
    Field(Box<ContainerKey>, usize),
}

/// Monotone non-decreasing unsigned (`usize`) index expression over loop-nest variables
/// and loop-invariant `usize` locals/constants.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum IndexExpr {
    Const(u64),
    InvariantLocal(usize),
    LoopVar(usize),
    Add(Box<IndexExpr>, Box<IndexExpr>),
    Mul(Box<IndexExpr>, Box<IndexExpr>),
}

impl IndexExpr {
    pub(crate) fn collect_loop_vars(&self, out: &mut HashSet<usize>) {
        match self {
            Self::Const(_) | Self::InvariantLocal(_) => {}
            Self::LoopVar(v) => {
                out.insert(*v);
            }
            Self::Add(l, r) | Self::Mul(l, r) => {
                l.collect_loop_vars(out);
                r.collect_loop_vars(out);
            }
        }
    }
}

/// Upper bound (`end`) of an inner counted `usize` loop inside a versioned nest.
#[derive(Debug, Clone)]
pub(crate) struct NestLoopBound {
    pub(crate) var_local: usize,
    pub(crate) end_expr: IndexExpr,
}

/// Deduplicated container guard hoisted before the outermost loop of a nest.
pub(crate) struct VersionedGuard<'a> {
    pub(crate) base_place: &'a HirPlace,
    pub(crate) max_index: IndexExpr,
    /// Exact `(container, expr_ptr)` index sites inside the nest covered by this guard.
    pub(crate) covered_exprs: Vec<(ContainerKey, usize)>,
}

/// Complete loop-nest versioning plan rooted at an outermost counted `usize` `for` loop.
pub(crate) struct NestVersionPlan<'a> {
    pub(crate) root_var: usize,
    /// Inner counted `usize` loops referenced by `guards`, in outer-to-inner order.
    pub(crate) inner_loops: Vec<NestLoopBound>,
    pub(crate) guards: Vec<VersionedGuard<'a>>,
}

impl ContainerKey {
    pub(crate) fn from_place(place: &HirPlace) -> Option<Self> {
        match &place.kind {
            HirPlaceKind::Local(id) => Some(Self::Local(*id)),
            HirPlaceKind::Field { base, field_idx } => {
                Some(Self::Field(Box::new(Self::from_place(base)?), *field_idx))
            }
            HirPlaceKind::TupleIndex { .. }
            | HirPlaceKind::Index { .. }
            | HirPlaceKind::DerefCapture(_)
            | HirPlaceKind::Call { .. } => None,
        }
    }

    pub(crate) fn has_prefix(&self, prefix: &ContainerKey) -> bool {
        if self == prefix {
            return true;
        }
        match self {
            Self::Field(base, _) => base.has_prefix(prefix),
            Self::Local(_) => false,
        }
    }

    pub(crate) fn root_local(&self) -> usize {
        match self {
            Self::Local(id) => *id,
            Self::Field(base, _) => base.root_local(),
        }
    }
}

/// The function a bounds proof is about.
#[derive(Clone, Copy)]
pub(crate) struct BodyCx<'a> {
    pub(crate) hir: &'a HirModule,
    pub(crate) locals: &'a [HirLocal],
}

impl BodyCx<'_> {
    pub(crate) fn block_changes(self, block: &HirBlock) -> Changes {
        self.changes(|cx| block_access_list(cx, self.locals, block))
    }

    pub(crate) fn expr_changes(self, expr: &HirExpr) -> Changes {
        self.changes(|cx| expr_access_list(cx, self.locals, expr))
    }

    fn changes(self, list: impl FnOnce(&AccessCx<'_>) -> Vec<AccessOp>) -> Changes {
        // Only changes matter here, so what decides how views are lent can stay coarse.
        let ops = list(&AccessCx {
            enums: &self.hir.enums,
            is_copy: &|t| !t.is_aggregate(),
            param_conv: &|_, _| ParamConv::Let,
            is_exclusive: &|_| false,
            is_direct: &|_| false,
            is_std: &|_| false,
            clears: &|_| false,
            reads_len: &|_| false,
        });
        let mut changes = Changes::default();
        changes.collect(&ops);
        changes
    }
}

/// What a block or expression may change, read from its access list.
#[derive(Debug, Default, Clone)]
pub(crate) struct Changes {
    /// Locals that get a new value, including locals declared inside.
    locals: HashSet<usize>,
    /// The part of `locals` that is written after its declaration.
    assigned: HashSet<usize>,
    /// Containers that may be replaced or resized.
    containers: HashSet<ContainerKey>,
    /// Locals that a closure may change through a `&` capture, and pointers into them.
    ref_captured: HashSet<usize>,
    /// The locals that a pointer value points into.
    pointers: HashMap<Val, Vec<usize>>,
}

impl Changes {
    pub(crate) fn merge(&mut self, other: Changes) {
        self.locals.extend(other.locals);
        self.assigned.extend(other.assigned);
        self.containers.extend(other.containers);
        self.ref_captured.extend(other.ref_captured);
    }

    fn is_empty(&self) -> bool {
        self.locals.is_empty() && self.containers.is_empty()
    }

    fn may_resize(&self, key: &ContainerKey) -> bool {
        self.locals.contains(&key.root_local())
            || self.containers.iter().any(|r| key.has_prefix(r) || r.has_prefix(key))
    }

    fn collect(&mut self, ops: &[AccessOp]) {
        for op in ops {
            match op {
                AccessOp::Access { kind, path, .. } if *kind != AccessKind::Read => {
                    self.change(path);
                }
                AccessOp::Borrow { path: Path { base: Base::Local(id), .. }, out, .. } => {
                    self.pointers.insert(*out, vec![*id]);
                }
                AccessOp::Derive { out, from, .. } => {
                    let into: Vec<usize> =
                        from.iter().filter_map(|v| self.pointers.get(v)).flatten().copied().collect();
                    if !into.is_empty() {
                        self.pointers.entry(*out).or_default().extend(into);
                    }
                }
                AccessOp::Bind { local, val, by_ref } => {
                    self.locals.insert(*local);
                    let into = self.pointers.get(val).into_iter().flatten();
                    if *by_ref && into.into_iter().any(|id| self.ref_captured.contains(id)) {
                        self.ref_captured.insert(*local);
                    }
                }
                AccessOp::Closure { captures, .. } => {
                    for c in captures {
                        if let CaptureSource::Ref { path, mutable: true } = c
                            && let Base::Local(id) = path.base
                        {
                            self.ref_captured.insert(id);
                            self.change(&Path { base: path.base, steps: Vec::new() });
                        }
                    }
                }
                AccessOp::Call { args, .. } | AccessOp::ParFor { captures: args, .. } => {
                    args.iter().filter_map(|a| a.place.as_ref()).for_each(|p| self.change(p));
                }
                AccessOp::Branch(arms) => arms.iter().for_each(|a| self.collect(a)),
                AccessOp::Loop(body) => self.collect(body),
                _ => {}
            }
        }
    }

    /// `path` is written. Writing an element changes no length that is tracked.
    fn change(&mut self, path: &Path) {
        let Base::Local(id) = path.base else {
            return;
        };
        if path.steps.iter().any(|s| matches!(s, Step::Index(_))) {
            return;
        }
        if path.steps.is_empty() {
            self.locals.insert(id);
            self.assigned.insert(id);
        }
        let mut key = ContainerKey::Local(id);
        for step in &path.steps {
            // Other steps are not tracked, so whatever is tracked around them counts as changed.
            let Step::Field(f) = step else {
                break;
            };
            key = ContainerKey::Field(Box::new(key), *f);
        }
        self.containers.insert(key);
    }
}

fn place_contains_index(place: &HirPlace) -> bool {
    match &place.kind {
        HirPlaceKind::Index { .. } => true,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_contains_index(base),
        HirPlaceKind::Local(_) | HirPlaceKind::Call { .. } => false,
    }
}

/// Flow-sensitive set of proven bounds at the current lowering point.
#[derive(Debug, Default, Clone)]
pub(crate) struct BoundsEnv {
    const_lt: HashMap<usize, u64>,
    const_le: HashMap<usize, u64>,
    len_lt: HashSet<(usize, ContainerKey)>,
    len_le: HashSet<(usize, ContainerKey)>,
    versioned_exprs: HashSet<(ContainerKey, usize)>,
    /// Locals that a closure may change through a `&` capture. The closure can be stored, passed
    /// on or boxed, so any later call may run it: nothing is ever recorded about them.
    untracked: HashSet<usize>,
}

impl BoundsEnv {
    pub(crate) fn for_fn_body(cx: BodyCx<'_>, body: &HirBlock) -> Self {
        Self {
            untracked: cx.block_changes(body).ref_captured,
            ..Self::default()
        }
    }

    pub(crate) fn add_versioned_expr(&mut self, container: ContainerKey, expr_ptr: usize) {
        self.versioned_exprs.insert((container, expr_ptr));
    }

    pub(crate) fn add_const_lt(&mut self, local_id: usize, bound: u64) {
        if self.untracked.contains(&local_id) {
            return;
        }
        self.const_lt
            .entry(local_id)
            .and_modify(|cur| {
                if bound < *cur {
                    *cur = bound;
                }
            })
            .or_insert(bound);
    }

    pub(crate) fn add_const_le(&mut self, local_id: usize, bound: u64) {
        if self.untracked.contains(&local_id) {
            return;
        }
        self.const_le
            .entry(local_id)
            .and_modify(|cur| {
                if bound < *cur {
                    *cur = bound;
                }
            })
            .or_insert(bound);
    }

    pub(crate) fn add_len_lt(&mut self, local_id: usize, container: ContainerKey) {
        if self.untracked.contains(&local_id) || self.untracked.contains(&container.root_local()) {
            return;
        }
        self.len_lt.insert((local_id, container.clone()));
        self.len_le.insert((local_id, container));
    }

    pub(crate) fn add_len_le(&mut self, local_id: usize, container: ContainerKey) {
        if self.untracked.contains(&local_id) || self.untracked.contains(&container.root_local()) {
            return;
        }
        self.len_le.insert((local_id, container));
    }

    pub(crate) fn invalidate_local(&mut self, local_id: usize) {
        self.const_lt.remove(&local_id);
        self.const_le.remove(&local_id);
        self.len_lt
            .retain(|(v, c)| *v != local_id && c.root_local() != local_id);
        self.len_le
            .retain(|(v, c)| *v != local_id && c.root_local() != local_id);
        self.versioned_exprs
            .retain(|(c, _)| c.root_local() != local_id);
    }

    pub(crate) fn invalidate_container(&mut self, key: &ContainerKey) {
        self.len_lt
            .retain(|(_, c)| !c.has_prefix(key) && !key.has_prefix(c));
        self.len_le
            .retain(|(_, c)| !c.has_prefix(key) && !key.has_prefix(c));
        self.versioned_exprs
            .retain(|(c, _)| !c.has_prefix(key) && !key.has_prefix(c));
    }

    pub(crate) fn apply_changes(&mut self, changes: &Changes) {
        for &id in &changes.locals {
            self.invalidate_local(id);
        }
        for c in &changes.containers {
            self.invalidate_container(c);
        }
    }

    pub(crate) fn invalidate_place_mutation(&mut self, place: &HirPlace) {
        if place_contains_index(place) {
            return;
        }
        if let HirPlaceKind::Local(id) = place.kind {
            self.invalidate_local(id);
        } else if let Some(ckey) = ContainerKey::from_place(place) {
            self.invalidate_container(&ckey);
        }
    }

    pub(crate) fn record_let_binding(
        &mut self,
        local_id: usize,
        value: &HirExpr,
        cx: BodyCx<'_>,
    ) {
        self.invalidate_local(local_id);
        if value.ty != Ty::Usize {
            return;
        }
        if let Some(ckey) = extract_container_len(value, cx.hir) {
            self.add_len_le(local_id, ckey);
            return;
        }
        match &value.kind {
            HirExprKind::UsizeLit(k) => {
                self.add_const_le(local_id, *k);
                if let Some(next) = k.checked_add(1) {
                    self.add_const_lt(local_id, next);
                }
            }
            HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(src_id),
                ..
            }) => {
                if let Some(&b) = self.const_lt.get(src_id) {
                    self.add_const_lt(local_id, b);
                }
                if let Some(&b) = self.const_le.get(src_id) {
                    self.add_const_le(local_id, b);
                }
                let lt_cs: Vec<ContainerKey> = self
                    .len_lt
                    .iter()
                    .filter(|(v, _)| *v == *src_id)
                    .map(|(_, c)| c.clone())
                    .collect();
                for c in lt_cs {
                    self.add_len_lt(local_id, c);
                }
                let le_cs: Vec<ContainerKey> = self
                    .len_le
                    .iter()
                    .filter(|(v, _)| *v == *src_id)
                    .map(|(_, c)| c.clone())
                    .collect();
                for c in le_cs {
                    self.add_len_le(local_id, c);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn record_for_bound(
        &mut self,
        var_local: usize,
        start: &HirExpr,
        end: &HirExpr,
        body_changes: &Changes,
        cx: BodyCx<'_>,
    ) {
        let start_nonneg =
            start.ty == Ty::Usize || matches!(start.kind, HirExprKind::IntLit(n) if n >= 0);
        if !start_nonneg {
            return;
        }
        match &end.kind {
            HirExprKind::UsizeLit(n) => {
                self.add_const_lt(var_local, *n);
            }
            HirExprKind::IntLit(n) if *n >= 0 => {
                self.add_const_lt(var_local, *n as u64);
            }
            _ => {}
        }
        if let Some(ckey) = extract_container_len(end, cx.hir)
            && !body_changes.may_resize(&ckey)
        {
            self.add_len_lt(var_local, ckey);
        }
        if let Some(b_id) = extract_usize_local(end) {
            if let Some(&n) = self.const_le.get(&b_id) {
                self.add_const_lt(var_local, n);
            }
            if let Some(&n) = self.const_lt.get(&b_id) {
                self.add_const_lt(var_local, n);
            }
            let bounded_cs: Vec<ContainerKey> = self
                .len_le
                .iter()
                .filter(|(v, c)| *v == b_id && !body_changes.may_resize(c))
                .map(|(_, c)| c.clone())
                .collect();
            for c in bounded_cs {
                self.add_len_lt(var_local, c);
            }
        }
    }

    pub(crate) fn apply_cond_facts(&mut self, cond: &HirExpr, truth: bool, cx: BodyCx<'_>) {
        match &cond.kind {
            HirExprKind::Unary {
                op: UnaryOp::Not,
                expr,
            } => self.apply_cond_facts(expr, !truth, cx),
            HirExprKind::Binary {
                op: BinOp::And,
                lhs,
                rhs,
            } if truth => {
                self.apply_cond_facts(lhs, true, cx);
                self.apply_changes(&cx.expr_changes(rhs));
                self.apply_cond_facts(rhs, true, cx);
            }
            HirExprKind::Binary {
                op: BinOp::Or,
                lhs,
                rhs,
            } if !truth => {
                self.apply_cond_facts(lhs, false, cx);
                self.apply_changes(&cx.expr_changes(rhs));
                self.apply_cond_facts(rhs, false, cx);
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                if !cx.expr_changes(rhs).is_empty() {
                    return;
                }
                let effective_op = if truth {
                    *op
                } else {
                    match op {
                        BinOp::Lt => BinOp::Ge,
                        BinOp::Le => BinOp::Gt,
                        BinOp::Gt => BinOp::Le,
                        BinOp::Ge => BinOp::Lt,
                        BinOp::Eq => BinOp::Ne,
                        BinOp::Ne => BinOp::Eq,
                        _ => return,
                    }
                };
                match effective_op {
                    BinOp::Lt => self.record_lt_fact(lhs, rhs, cx),
                    BinOp::Le => self.record_le_fact(lhs, rhs, cx),
                    BinOp::Gt => self.record_lt_fact(rhs, lhs, cx),
                    BinOp::Ge => self.record_le_fact(rhs, lhs, cx),
                    BinOp::Eq => {
                        self.record_le_fact(lhs, rhs, cx);
                        self.record_le_fact(rhs, lhs, cx);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn record_lt_fact(&mut self, lhs: &HirExpr, rhs: &HirExpr, cx: BodyCx<'_>) {
        let Some(lhs_id) = extract_usize_local(lhs) else {
            return;
        };
        if let Some(n) = extract_usize_const(rhs) {
            self.add_const_lt(lhs_id, n);
        }
        if let Some(ckey) = extract_container_len(rhs, cx.hir) {
            self.add_len_lt(lhs_id, ckey);
        }
        if let Some(rhs_id) = extract_usize_local(rhs) {
            if let Some(&n) = self.const_le.get(&rhs_id) {
                self.add_const_lt(lhs_id, n);
            }
            if let Some(&n) = self.const_lt.get(&rhs_id) {
                self.add_const_lt(lhs_id, n);
            }
            let cs: Vec<ContainerKey> = self
                .len_le
                .iter()
                .filter(|(v, _)| *v == rhs_id)
                .map(|(_, c)| c.clone())
                .collect();
            for c in cs {
                self.add_len_lt(lhs_id, c);
            }
        }
    }

    fn record_le_fact(&mut self, lhs: &HirExpr, rhs: &HirExpr, cx: BodyCx<'_>) {
        let Some(lhs_id) = extract_usize_local(lhs) else {
            return;
        };
        if let Some(n) = extract_usize_const(rhs) {
            self.add_const_le(lhs_id, n);
        }
        if let Some(ckey) = extract_container_len(rhs, cx.hir) {
            self.add_len_le(lhs_id, ckey);
        }
        if let Some(rhs_id) = extract_usize_local(rhs) {
            if let Some(&n) = self.const_le.get(&rhs_id) {
                self.add_const_le(lhs_id, n);
            }
            if let Some(&n) = self.const_lt.get(&rhs_id) {
                self.add_const_lt(lhs_id, n);
            }
            let cs: Vec<ContainerKey> = self
                .len_le
                .iter()
                .filter(|(v, _)| *v == rhs_id)
                .map(|(_, c)| c.clone())
                .collect();
            for c in cs {
                self.add_len_le(lhs_id, c);
            }
        }
    }

    pub(crate) fn is_array_index_proven(
        &self,
        base: &HirPlace,
        index: &HirExpr,
        len: usize,
    ) -> bool {
        let len64 = len as u64;
        if let Some(k) = extract_usize_const(index) {
            return k < len64;
        }
        if let Some(id) = extract_usize_local(index) {
            if self.const_lt.get(&id).is_some_and(|&b| b <= len64) {
                return true;
            }
            if self.const_le.get(&id).is_some_and(|&b| b < len64) {
                return true;
            }
            if let Some(ckey) = ContainerKey::from_place(base)
                && self.len_lt.contains(&(id, ckey))
            {
                return true;
            }
        }
        false
    }

    pub(crate) fn is_container_index_proven(&self, base: &HirPlace, index: &HirExpr) -> bool {
        let Some(ckey) = ContainerKey::from_place(base) else {
            return false;
        };
        if !self.versioned_exprs.is_empty()
            && self
                .versioned_exprs
                .contains(&(ckey.clone(), expr_ptr_key(index)))
        {
            return true;
        }
        if let Some(id) = extract_usize_local(index)
            && self.len_lt.contains(&(id, ckey))
        {
            return true;
        }
        false
    }
}

fn extract_usize_local(expr: &HirExpr) -> Option<usize> {
    if expr.ty != Ty::Usize {
        return None;
    }
    match &expr.kind {
        HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(id),
            ..
        }) => Some(*id),
        _ => None,
    }
}

fn extract_usize_const(expr: &HirExpr) -> Option<u64> {
    match &expr.kind {
        HirExprKind::UsizeLit(k) => Some(*k),
        HirExprKind::IntLit(k) if *k >= 0 => Some(*k as u64),
        _ => None,
    }
}

pub(crate) fn extract_container_len(expr: &HirExpr, hir: &HirModule) -> Option<ContainerKey> {
    let HirExprKind::Call { callee, args } = &expr.kind else {
        return None;
    };
    if args.len() != 1 {
        return None;
    }
    let is_len_call = match callee {
        HirCallee::Builtin(Builtin::SliceLen(_) | Builtin::SliceMutLen(_)) => true,
        HirCallee::Fn(fid) => hir.len_fns.contains(fid),
        _ => false,
    };
    if !is_len_call {
        return None;
    }
    match &args[0] {
        HirArg::Value(HirExpr {
            kind: HirExprKind::Place(p),
            ..
        })
        | HirArg::Inout(p) => ContainerKey::from_place(p),
        _ => None,
    }
}

fn is_versionable_container_ty(ty: &Ty, hir: &HirModule) -> bool {
    match ty {
        Ty::Slice(_) | Ty::SliceMut(_) => true,
        Ty::Struct(sid) => hir.is_list(*sid),
        _ => false,
    }
}

fn parse_index_expr(
    expr: &HirExpr,
    active_loop_vars: &HashSet<usize>,
    root_changes: &Changes,
    let_aliases: &HashMap<usize, IndexExpr>,
    depth: usize,
) -> Option<IndexExpr> {
    if depth > MAX_INDEX_EXPR_DEPTH || expr.ty != Ty::Usize {
        return None;
    }
    if let Some(c) = extract_usize_const(expr) {
        return Some(IndexExpr::Const(c));
    }
    if let Some(id) = extract_usize_local(expr) {
        if active_loop_vars.contains(&id) {
            return Some(IndexExpr::LoopVar(id));
        }
        if let Some(aliased) = let_aliases.get(&id) {
            return Some(aliased.clone());
        }
        if !root_changes.locals.contains(&id) {
            return Some(IndexExpr::InvariantLocal(id));
        }
        return None;
    }
    match &expr.kind {
        HirExprKind::Binary {
            op: BinOp::Add,
            lhs,
            rhs,
        } => {
            let l = parse_index_expr(lhs, active_loop_vars, root_changes, let_aliases, depth + 1)?;
            let r = parse_index_expr(rhs, active_loop_vars, root_changes, let_aliases, depth + 1)?;
            match (l, r) {
                (IndexExpr::Const(0), other) | (other, IndexExpr::Const(0)) => Some(other),
                (IndexExpr::Const(a), IndexExpr::Const(b)) => {
                    a.checked_add(b).map(IndexExpr::Const)
                }
                (l, r) => Some(IndexExpr::Add(Box::new(l), Box::new(r))),
            }
        }
        HirExprKind::Binary {
            op: BinOp::Mul,
            lhs,
            rhs,
        } => {
            let l = parse_index_expr(lhs, active_loop_vars, root_changes, let_aliases, depth + 1)?;
            let r = parse_index_expr(rhs, active_loop_vars, root_changes, let_aliases, depth + 1)?;
            match (l, r) {
                (IndexExpr::Const(0), _) | (_, IndexExpr::Const(0)) => Some(IndexExpr::Const(0)),
                (IndexExpr::Const(1), other) | (other, IndexExpr::Const(1)) => Some(other),
                (IndexExpr::Const(a), IndexExpr::Const(b)) => {
                    a.checked_mul(b).map(IndexExpr::Const)
                }
                (l, r) => Some(IndexExpr::Mul(Box::new(l), Box::new(r))),
            }
        }
        _ => None,
    }
}

struct NestCollector<'a, 'b> {
    root_changes: &'b Changes,
    cx: BodyCx<'b>,
    active_loop_vars: HashSet<usize>,
    inner_loops: Vec<NestLoopBound>,
    seen_inner_vars: HashSet<usize>,
    guard_index: HashMap<(ContainerKey, IndexExpr), usize>,
    guards: Vec<VersionedGuard<'a>>,
}

impl<'a, 'b> NestCollector<'a, 'b> {
    fn visit_place(
        &mut self,
        place: &'a HirPlace,
        env: &BoundsEnv,
        let_aliases: &HashMap<usize, IndexExpr>,
    ) {
        match &place.kind {
            HirPlaceKind::Local(_) => {}
            HirPlaceKind::Call { call, .. } => self.visit_expr(call, env, let_aliases),
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::DerefCapture(base) => {
                self.visit_place(base, env, let_aliases);
            }
            HirPlaceKind::Index { base, index } => {
                self.visit_place(base, env, let_aliases);
                self.visit_expr(index, env, let_aliases);
                if is_versionable_container_ty(&base.ty, self.cx.hir)
                    && !env.is_container_index_proven(base, index)
                    && let Some(ckey) = ContainerKey::from_place(base)
                    && !self.root_changes.may_resize(&ckey)
                    && let Some(idx_expr) = parse_index_expr(
                        index,
                        &self.active_loop_vars,
                        self.root_changes,
                        let_aliases,
                        0,
                    )
                {
                    let key = (ckey.clone(), idx_expr.clone());
                    let site = (ckey.clone(), expr_ptr_key(index));
                    if let Some(&gi) = self.guard_index.get(&key) {
                        self.guards[gi].covered_exprs.push(site);
                    } else {
                        let gi = self.guards.len();
                        self.guard_index.insert(key, gi);
                        self.guards.push(VersionedGuard {
                            base_place: base,
                            max_index: idx_expr,
                            covered_exprs: vec![site],
                        });
                    }
                }
            }
        }
    }

    fn visit_block(
        &mut self,
        block: &'a HirBlock,
        parent_env: &BoundsEnv,
        parent_aliases: &HashMap<usize, IndexExpr>,
    ) {
        let mut env = parent_env.clone();
        let mut let_aliases = parent_aliases.clone();
        for stmt in &block.stmts {
            match stmt {
                HirStmt::Let { local_id, value } => {
                    self.visit_expr(value, &env, &let_aliases);
                    if value.ty == Ty::Usize
                        && !self.root_changes.assigned.contains(local_id)
                        && let Some(parsed) = parse_index_expr(
                            value,
                            &self.active_loop_vars,
                            self.root_changes,
                            &let_aliases,
                            0,
                        )
                    {
                        let_aliases.insert(*local_id, parsed);
                    } else {
                        let_aliases.remove(local_id);
                    }
                    env.record_let_binding(*local_id, value, self.cx);
                }
                HirStmt::Hold { .. } => {}
                HirStmt::BindBorrow { local_id, place } => {
                    self.visit_place(place, &env, &let_aliases);
                    let_aliases.remove(local_id);
                    env.invalidate_local(*local_id);
                }
                HirStmt::Assign { target, value, .. } => {
                    self.visit_place(target, &env, &let_aliases);
                    self.visit_expr(value, &env, &let_aliases);
                    env.invalidate_place_mutation(target);
                }
                HirStmt::Expr(e) => {
                    self.visit_expr(e, &env, &let_aliases);
                }
                HirStmt::Defer(b) | HirStmt::ErrDefer(b) => {
                    self.visit_block(b, &env, &let_aliases);
                }
                HirStmt::For {
                    var_local,
                    start,
                    end,
                    body,
                } => {
                    self.visit_expr(start, &env, &let_aliases);
                    self.visit_expr(end, &env, &let_aliases);
                    let inner = self.cx.block_changes(body);
                    if start.ty == Ty::Usize
                        && !self.seen_inner_vars.contains(var_local)
                        && !self.active_loop_vars.contains(var_local)
                        && !inner.locals.contains(var_local)
                        && !env.untracked.contains(var_local)
                        && let Some(end_expr) = parse_index_expr(
                            end,
                            &self.active_loop_vars,
                            self.root_changes,
                            &let_aliases,
                            0,
                        )
                    {
                        self.seen_inner_vars.insert(*var_local);
                        self.inner_loops.push(NestLoopBound {
                            var_local: *var_local,
                            end_expr,
                        });
                        let mut inner_env = env.clone();
                        inner_env.apply_changes(&inner);
                        inner_env.record_for_bound(*var_local, start, end, &inner, self.cx);
                        self.active_loop_vars.insert(*var_local);
                        self.visit_block(body, &inner_env, &let_aliases);
                        self.active_loop_vars.remove(var_local);
                    }
                    env.apply_changes(&inner);
                    env.invalidate_local(*var_local);
                }
                HirStmt::While { cond, body } => {
                    env.apply_changes(&self.cx.block_changes(body));
                    env.apply_changes(&self.cx.expr_changes(cond));
                }
                HirStmt::Loop { body, .. } => {
                    env.apply_changes(&self.cx.block_changes(body));
                }
            }
        }
        if let Some(tail) = &block.tail {
            self.visit_expr(tail, &env, &let_aliases);
        }
    }

    fn visit_expr(
        &mut self,
        expr: &'a HirExpr,
        env: &BoundsEnv,
        let_aliases: &HashMap<usize, IndexExpr>,
    ) {
        match &expr.kind {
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
            | HirExprKind::MoveLocal(_)
            | HirExprKind::AddrOfLocal(_)
            | HirExprKind::Break { .. }
            | HirExprKind::Continue { .. } => {}
            HirExprKind::Place(p) | HirExprKind::MoveField(p) | HirExprKind::AddrOf(p) => {
                self.visit_place(p, env, let_aliases);
            }
            HirExprKind::ClosureLit { fields, .. }
            | HirExprKind::ArrayLit(fields)
            | HirExprKind::TupleLit(fields) => {
                for f in fields {
                    self.visit_expr(f, env, let_aliases);
                }
            }
            HirExprKind::StructLit { fields, order, .. }
            | HirExprKind::EnumLit { fields, order, .. } => {
                for (_, f) in in_order(fields, order) {
                    self.visit_expr(f, env, let_aliases);
                }
            }
            HirExprKind::BoxClosure { closure_expr, .. }
            | HirExprKind::ThreadSpawn { closure_expr, .. } => {
                self.visit_expr(closure_expr, env, let_aliases);
            }
            HirExprKind::CallBoxedFn { callee, args } => {
                self.visit_expr(callee, env, let_aliases);
                for a in args {
                    self.visit_expr(a, env, let_aliases);
                }
            }
            HirExprKind::ScopeSpawn {
                scope_expr,
                closure_expr,
                ..
            } => {
                self.visit_expr(scope_expr, env, let_aliases);
                self.visit_expr(closure_expr, env, let_aliases);
            }
            HirExprKind::TaskGroupSpawn {
                group_expr,
                closure_expr,
                ..
            } => {
                self.visit_expr(group_expr, env, let_aliases);
                self.visit_expr(closure_expr, env, let_aliases);
            }
            HirExprKind::MutElemAccess {
                elem_expr,
                closure_expr,
                ..
            } => {
                self.visit_expr(elem_expr, env, let_aliases);
                self.visit_expr(closure_expr, env, let_aliases);
            }
            HirExprKind::RcAccess {
                rc_expr,
                closure_expr,
                ..
            } => {
                self.visit_expr(rc_expr, env, let_aliases);
                self.visit_expr(closure_expr, env, let_aliases);
            }
            HirExprKind::AddrAccess {
                addr_expr,
                closure_expr,
                ..
            } => {
                self.visit_expr(addr_expr, env, let_aliases);
                self.visit_expr(closure_expr, env, let_aliases);
            }
            HirExprKind::ParFor { .. } | HirExprKind::VectorFor { .. } => {}
            HirExprKind::Slice { base, start, end } => {
                self.visit_expr(base, env, let_aliases);
                if let Some(s) = start {
                    self.visit_expr(s, env, let_aliases);
                }
                if let Some(e) = end {
                    self.visit_expr(e, env, let_aliases);
                }
            }
            HirExprKind::TupleIndex { base, .. }
            | HirExprKind::Try { expr: base, .. }
            | HirExprKind::ArrayFilled { value: base, .. }
            | HirExprKind::Cast { expr: base, .. }
            | HirExprKind::TryCast { expr: base, .. }
            | HirExprKind::Unary { expr: base, .. } => {
                self.visit_expr(base, env, let_aliases);
            }
            HirExprKind::Call { args, .. } => {
                for arg in args {
                    match arg {
                        HirArg::Value(e) => self.visit_expr(e, env, let_aliases),
                        HirArg::Inout(p) => self.visit_place(p, env, let_aliases),
                    }
                }
            }
            HirExprKind::Binary { lhs, rhs, .. } => {
                self.visit_expr(lhs, env, let_aliases);
                self.visit_expr(rhs, env, let_aliases);
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.visit_expr(cond, env, let_aliases);
                let mut then_env = env.clone();
                then_env.apply_cond_facts(cond, true, self.cx);
                self.visit_block(then_block, &then_env, let_aliases);
                if let Some(eb) = else_branch {
                    let mut else_env = env.clone();
                    else_env.apply_cond_facts(cond, false, self.cx);
                    self.visit_expr(eb, &else_env, let_aliases);
                }
            }
            HirExprKind::Match { scrutinee, arms } => {
                self.visit_expr(scrutinee, env, let_aliases);
                for arm in arms {
                    self.visit_expr(&arm.body, env, let_aliases);
                }
            }
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
                self.visit_block(b, env, let_aliases);
            }
            HirExprKind::Return { value: opt, .. } => {
                if let Some(e) = opt {
                    self.visit_expr(e, env, let_aliases);
                }
            }
            HirExprKind::SimdOp { args, .. } => {
                for a in args {
                    self.visit_expr(a, env, let_aliases);
                }
            }
            HirExprKind::SimdLoad { src, idx, .. } => {
                self.visit_expr(src, env, let_aliases);
                self.visit_expr(idx, env, let_aliases);
            }
            HirExprKind::SimdStore {
                vec, dst_place, idx, ..
            } => {
                self.visit_expr(vec, env, let_aliases);
                self.visit_place(dst_place, env, let_aliases);
                self.visit_expr(idx, env, let_aliases);
            }
        }
    }
}

pub(crate) fn collect_nest_version_plan<'a>(
    body: &'a HirBlock,
    root_var: usize,
    root_env: &BoundsEnv,
    root_changes: &Changes,
    cx: BodyCx<'_>,
) -> Option<NestVersionPlan<'a>> {
    // Locals a closure may mutate are never invariant, whether or not the nest names them.
    let mut root_changes = root_changes.clone();
    root_changes.locals.extend(&root_env.untracked);
    root_changes.assigned.extend(&root_env.untracked);
    let root_changes = &root_changes;
    if root_changes.locals.contains(&root_var) {
        return None;
    }
    let mut active_loop_vars = HashSet::new();
    active_loop_vars.insert(root_var);
    let mut collector = NestCollector {
        root_changes,
        cx,
        active_loop_vars,
        inner_loops: Vec::new(),
        seen_inner_vars: HashSet::new(),
        guard_index: HashMap::new(),
        guards: Vec::new(),
    };
    let empty_aliases = HashMap::new();
    collector.visit_block(body, root_env, &empty_aliases);
    if collector.guards.is_empty() {
        return None;
    }

    let mut needed_vars = HashSet::new();
    for g in &collector.guards {
        g.max_index.collect_loop_vars(&mut needed_vars);
    }
    for lb in collector.inner_loops.iter().rev() {
        if needed_vars.contains(&lb.var_local) {
            lb.end_expr.collect_loop_vars(&mut needed_vars);
        }
    }
    let inner_loops: Vec<NestLoopBound> = collector
        .inner_loops
        .into_iter()
        .filter(|lb| needed_vars.contains(&lb.var_local))
        .collect();

    Some(NestVersionPlan {
        root_var,
        inner_loops,
        guards: collector.guards,
    })
}

pub(crate) fn count_block_nodes(block: &HirBlock) -> usize {
    let mut n = 0usize;
    for stmt in &block.stmts {
        n += 1;
        match stmt {
            HirStmt::Let { value, .. } | HirStmt::Expr(value) => n += count_expr_nodes(value),
            // Generates no code.
            HirStmt::Hold { .. } => n -= 1,
            HirStmt::BindBorrow { place, .. } => n += count_place_nodes(place),
            HirStmt::Assign { target, value, .. } => {
                n += count_place_nodes(target) + count_expr_nodes(value);
            }
            HirStmt::Defer(b) | HirStmt::ErrDefer(b) => n += count_block_nodes(b),
            HirStmt::For {
                start, end, body, ..
            } => {
                n += count_expr_nodes(start) + count_expr_nodes(end) + count_block_nodes(body);
            }
            HirStmt::While { cond, body } => n += count_expr_nodes(cond) + count_block_nodes(body),
            HirStmt::Loop { body, .. } => n += count_block_nodes(body),
        }
    }
    if let Some(tail) = &block.tail {
        n += count_expr_nodes(tail);
    }
    n
}

fn count_place_nodes(place: &HirPlace) -> usize {
    match &place.kind {
        HirPlaceKind::Local(_) => 1,
        HirPlaceKind::Call { call, .. } => 1 + count_expr_nodes(call),
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => 1 + count_place_nodes(base),
        HirPlaceKind::Index { base, index } => {
            1 + count_place_nodes(base) + count_expr_nodes(index)
        }
    }
}

fn count_expr_nodes(expr: &HirExpr) -> usize {
    1 + match &expr.kind {
        HirExprKind::Place(p) => count_place_nodes(p),
        HirExprKind::Binary { lhs, rhs, .. } => count_expr_nodes(lhs) + count_expr_nodes(rhs),
        HirExprKind::Unary { expr: e, .. }
        | HirExprKind::Cast { expr: e, .. }
        | HirExprKind::TryCast { expr: e, .. }
        | HirExprKind::Try { expr: e, .. }
        | HirExprKind::TupleIndex { base: e, .. }
        | HirExprKind::ArrayFilled { value: e, .. } => count_expr_nodes(e),
        HirExprKind::Call { args, .. } => args
            .iter()
            .map(|a| match a {
                HirArg::Value(e) => count_expr_nodes(e),
                HirArg::Inout(p) => count_place_nodes(p),
            })
            .sum(),
        HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            count_expr_nodes(cond)
                + count_block_nodes(then_block)
                + else_branch.as_deref().map_or(0, count_expr_nodes)
        }
        HirExprKind::Match { scrutinee, arms } => {
            count_expr_nodes(scrutinee)
                + arms.iter().map(|a| count_expr_nodes(&a.body)).sum::<usize>()
        }
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => count_block_nodes(b),
        HirExprKind::ClosureLit { fields, .. }
        | HirExprKind::ArrayLit(fields)
        | HirExprKind::TupleLit(fields)
        | HirExprKind::StructLit { fields, .. }
        | HirExprKind::EnumLit { fields, .. } => fields.iter().map(count_expr_nodes).sum(),
        HirExprKind::Slice { base, start, end } => {
            count_expr_nodes(base)
                + start.as_deref().map_or(0, count_expr_nodes)
                + end.as_deref().map_or(0, count_expr_nodes)
        }
        HirExprKind::Return { value: opt, .. } => opt.as_deref().map_or(0, count_expr_nodes),
        HirExprKind::SimdOp { args, .. } => args.iter().map(count_expr_nodes).sum(),
        HirExprKind::SimdLoad { src, idx, .. } => count_expr_nodes(src) + count_expr_nodes(idx),
        HirExprKind::SimdStore {
            vec, dst_place, idx, ..
        } => count_expr_nodes(vec) + count_place_nodes(dst_place) + count_expr_nodes(idx),
        _ => 0,
    }
}
