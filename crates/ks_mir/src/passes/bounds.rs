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

use ks_sema::{
    Builtin, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirModule, HirPattern, HirPlace,
    HirPlaceKind, HirStmt, Ty,
};
use ks_syntax::{BinOp, UnaryOp};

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
            | HirPlaceKind::DerefCapture(_) => None,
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

/// Conservative summary of locals mutated and containers potentially resized/reassigned
/// inside a block or expression.
#[derive(Debug, Default, Clone)]
pub(crate) struct Invalidations {
    pub(crate) mutated_locals: HashSet<usize>,
    pub(crate) assigned_locals: HashSet<usize>,
    pub(crate) resized_containers: HashSet<ContainerKey>,
    /// Locals whose address a closure captures by `&`, plus borrow bindings into them.
    ref_captured: HashSet<usize>,
    /// `(local, root of the borrowed place)` for each `BindBorrow`, in source order.
    borrow_roots: Vec<(usize, usize)>,
}

impl Invalidations {
    pub(crate) fn is_container_invalidated(&self, key: &ContainerKey) -> bool {
        if self.mutated_locals.contains(&key.root_local()) {
            return true;
        }
        self.resized_containers
            .iter()
            .any(|r| key.has_prefix(r) || r.has_prefix(key))
    }

    pub(crate) fn merge(&mut self, other: Invalidations) {
        self.mutated_locals.extend(other.mutated_locals);
        self.assigned_locals.extend(other.assigned_locals);
        self.resized_containers.extend(other.resized_containers);
        self.ref_captured.extend(other.ref_captured);
        self.borrow_roots.extend(other.borrow_roots);
    }

    fn record_place_mutation(&mut self, place: &HirPlace) {
        if place_contains_index(place) {
            return;
        }
        if let HirPlaceKind::Local(id) = place.kind {
            self.mutated_locals.insert(id);
            self.assigned_locals.insert(id);
            self.resized_containers.insert(ContainerKey::Local(id));
        } else if let Some(ckey) = ContainerKey::from_place(place) {
            self.resized_containers.insert(ckey);
        }
    }
}

fn place_contains_index(place: &HirPlace) -> bool {
    match &place.kind {
        HirPlaceKind::Index { .. } => true,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_contains_index(base),
        HirPlaceKind::Local(_) => false,
    }
}

fn place_root_local(place: &HirPlace) -> usize {
    match &place.kind {
        HirPlaceKind::Local(id) => *id,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::Index { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_root_local(base),
    }
}

/// Locals of a function that a closure may mutate through a `&` capture. The closure can be
/// stored, passed on or boxed, so any later call may run it: no fact about these locals is
/// ever recorded.
fn collect_untracked_locals(body: &HirBlock) -> HashSet<usize> {
    let inv = collect_block_invalidations(body);
    let mut out = inv.ref_captured;
    // A borrow binding is declared after the local it borrows, so one pass in order suffices.
    for (local, root) in inv.borrow_roots {
        if out.contains(&root) {
            out.insert(local);
        }
    }
    out
}

fn collect_pattern_locals(pat: &HirPattern, out: &mut HashSet<usize>) {
    match pat {
        HirPattern::Bind(id) => {
            out.insert(*id);
        }
        HirPattern::Variant { bindings, .. } => out.extend(bindings.iter().flatten()),
        HirPattern::Tuple(subs) => {
            for sub in subs {
                collect_pattern_locals(sub, out);
            }
        }
        HirPattern::Wildcard
        | HirPattern::BoolLit(_)
        | HirPattern::IntLit(_)
        | HirPattern::CharLit(_) => {}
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
    /// See [`collect_untracked_locals`].
    untracked: HashSet<usize>,
}

impl BoundsEnv {
    pub(crate) fn for_fn_body(body: &HirBlock) -> Self {
        Self {
            untracked: collect_untracked_locals(body),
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

    pub(crate) fn apply_invalidations(&mut self, inv: &Invalidations) {
        for &id in &inv.mutated_locals {
            self.invalidate_local(id);
        }
        for c in &inv.resized_containers {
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
        hir: &HirModule,
    ) {
        self.invalidate_local(local_id);
        if value.ty != Ty::Usize {
            return;
        }
        if let Some(ckey) = extract_container_len(value, hir) {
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
        body_inv: &Invalidations,
        hir: &HirModule,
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
        if let Some(ckey) = extract_container_len(end, hir)
            && !body_inv.is_container_invalidated(&ckey)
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
                .filter(|(v, c)| *v == b_id && !body_inv.is_container_invalidated(c))
                .map(|(_, c)| c.clone())
                .collect();
            for c in bounded_cs {
                self.add_len_lt(var_local, c);
            }
        }
    }

    pub(crate) fn apply_cond_facts(&mut self, cond: &HirExpr, truth: bool, hir: &HirModule) {
        match &cond.kind {
            HirExprKind::Unary {
                op: UnaryOp::Not,
                expr,
            } => self.apply_cond_facts(expr, !truth, hir),
            HirExprKind::Binary {
                op: BinOp::And,
                lhs,
                rhs,
            } if truth => {
                self.apply_cond_facts(lhs, true, hir);
                let mut rhs_inv = Invalidations::default();
                collect_expr_invalidations(rhs, &mut rhs_inv);
                self.apply_invalidations(&rhs_inv);
                self.apply_cond_facts(rhs, true, hir);
            }
            HirExprKind::Binary {
                op: BinOp::Or,
                lhs,
                rhs,
            } if !truth => {
                self.apply_cond_facts(lhs, false, hir);
                let mut rhs_inv = Invalidations::default();
                collect_expr_invalidations(rhs, &mut rhs_inv);
                self.apply_invalidations(&rhs_inv);
                self.apply_cond_facts(rhs, false, hir);
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                let mut rhs_inv = Invalidations::default();
                collect_expr_invalidations(rhs, &mut rhs_inv);
                if !rhs_inv.mutated_locals.is_empty() || !rhs_inv.resized_containers.is_empty() {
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
                    BinOp::Lt => self.record_lt_fact(lhs, rhs, hir),
                    BinOp::Le => self.record_le_fact(lhs, rhs, hir),
                    BinOp::Gt => self.record_lt_fact(rhs, lhs, hir),
                    BinOp::Ge => self.record_le_fact(rhs, lhs, hir),
                    BinOp::Eq => {
                        self.record_le_fact(lhs, rhs, hir);
                        self.record_le_fact(rhs, lhs, hir);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn record_lt_fact(&mut self, lhs: &HirExpr, rhs: &HirExpr, hir: &HirModule) {
        let Some(lhs_id) = extract_usize_local(lhs) else {
            return;
        };
        if let Some(n) = extract_usize_const(rhs) {
            self.add_const_lt(lhs_id, n);
        }
        if let Some(ckey) = extract_container_len(rhs, hir) {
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

    fn record_le_fact(&mut self, lhs: &HirExpr, rhs: &HirExpr, hir: &HirModule) {
        let Some(lhs_id) = extract_usize_local(lhs) else {
            return;
        };
        if let Some(n) = extract_usize_const(rhs) {
            self.add_const_le(lhs_id, n);
        }
        if let Some(ckey) = extract_container_len(rhs, hir) {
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
        HirCallee::Fn(fid) => hir.functions.get(*fid).is_some_and(|f| {
            f.name.starts_with("List__len__")
                || f.name.starts_with("__soa_List__len__")
                || f.name.starts_with("Slice__len__")
                || f.name.starts_with("SliceMut__len__")
        }),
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

pub(crate) fn collect_block_invalidations(block: &HirBlock) -> Invalidations {
    let mut inv = Invalidations::default();
    for stmt in &block.stmts {
        collect_stmt_invalidations(stmt, &mut inv);
    }
    if let Some(tail) = &block.tail {
        collect_expr_invalidations(tail, &mut inv);
    }
    inv
}

fn collect_stmt_invalidations(stmt: &HirStmt, inv: &mut Invalidations) {
    match stmt {
        HirStmt::Let { local_id, value } => {
            collect_expr_invalidations(value, inv);
            inv.mutated_locals.insert(*local_id);
        }
        HirStmt::BindBorrow { local_id, place } => {
            collect_place_expr_invalidations(place, inv);
            inv.mutated_locals.insert(*local_id);
            inv.assigned_locals.insert(*local_id);
            inv.borrow_roots.push((*local_id, place_root_local(place)));
        }
        HirStmt::Assign { target, value, .. } => {
            collect_place_expr_invalidations(target, inv);
            collect_expr_invalidations(value, inv);
            inv.record_place_mutation(target);
        }
        HirStmt::For {
            var_local,
            start,
            end,
            body,
        } => {
            collect_expr_invalidations(start, inv);
            collect_expr_invalidations(end, inv);
            inv.mutated_locals.insert(*var_local);
            inv.merge(collect_block_invalidations(body));
        }
        HirStmt::While { cond, body } => {
            collect_expr_invalidations(cond, inv);
            inv.merge(collect_block_invalidations(body));
        }
        HirStmt::Loop { body } | HirStmt::Defer(body) | HirStmt::ErrDefer(body) => {
            inv.merge(collect_block_invalidations(body));
        }
        HirStmt::Expr(e) => collect_expr_invalidations(e, inv),
    }
}

fn collect_place_expr_invalidations(place: &HirPlace, inv: &mut Invalidations) {
    match &place.kind {
        HirPlaceKind::Local(_) => {}
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => collect_place_expr_invalidations(base, inv),
        HirPlaceKind::Index { base, index } => {
            collect_place_expr_invalidations(base, inv);
            collect_expr_invalidations(index, inv);
        }
    }
}

pub(crate) fn collect_expr_invalidations(expr: &HirExpr, inv: &mut Invalidations) {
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
        | HirExprKind::Break { .. }
        | HirExprKind::Continue { .. } => {}
        HirExprKind::Place(p) | HirExprKind::MoveField(p) => {
            collect_place_expr_invalidations(p, inv)
        }
        HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => {
            inv.mutated_locals.insert(*id);
            inv.assigned_locals.insert(*id);
            inv.resized_containers.insert(ContainerKey::Local(*id));
        }
        HirExprKind::ClosureLit { fields, .. } => {
            for f in fields {
                if let Ty::CapturePtr { mutable: true, .. } = f.ty {
                    match &f.kind {
                        HirExprKind::AddrOfLocal(id) => {
                            inv.ref_captured.insert(*id);
                        }
                        // Re-capture of an enclosing closure's own `&` capture.
                        HirExprKind::Place(p) => {
                            inv.ref_captured.insert(place_root_local(p));
                        }
                        _ => {}
                    }
                }
                collect_expr_invalidations(f, inv);
            }
        }
        HirExprKind::ArrayLit(fields)
        | HirExprKind::TupleLit(fields)
        | HirExprKind::StructLit { fields, .. }
        | HirExprKind::EnumLit { fields, .. } => {
            for f in fields {
                collect_expr_invalidations(f, inv);
            }
        }
        HirExprKind::BoxClosure { closure_expr, .. }
        | HirExprKind::ThreadSpawn { closure_expr, .. } => {
            collect_expr_invalidations(closure_expr, inv);
        }
        HirExprKind::CallBoxedFn { callee, args } => {
            collect_expr_invalidations(callee, inv);
            for a in args {
                collect_expr_invalidations(a, inv);
            }
        }
        HirExprKind::ScopeSpawn {
            scope_expr,
            closure_expr,
            ..
        } => {
            collect_expr_invalidations(scope_expr, inv);
            collect_expr_invalidations(closure_expr, inv);
        }
        HirExprKind::TaskGroupSpawn {
            group_expr,
            closure_expr,
            ..
        } => {
            collect_expr_invalidations(group_expr, inv);
            collect_expr_invalidations(closure_expr, inv);
        }
        HirExprKind::GuardWithMut {
            guard_expr,
            closure_expr,
            ..
        } => {
            collect_expr_invalidations(guard_expr, inv);
            collect_expr_invalidations(closure_expr, inv);
        }
        HirExprKind::RcAccess {
            rc_expr,
            closure_expr,
            ..
        } => {
            collect_expr_invalidations(rc_expr, inv);
            collect_expr_invalidations(closure_expr, inv);
        }
        HirExprKind::AddrAccess {
            addr_expr,
            closure_expr,
            ..
        } => {
            collect_expr_invalidations(addr_expr, inv);
            collect_expr_invalidations(closure_expr, inv);
        }
        HirExprKind::ParFor {
            start,
            end,
            grain,
            env_fields,
            reduce_init,
            ..
        } => {
            collect_expr_invalidations(start, inv);
            collect_expr_invalidations(end, inv);
            if let Some(g) = grain {
                collect_expr_invalidations(g, inv);
            }
            for f in env_fields {
                collect_expr_invalidations(f, inv);
            }
            if let Some(r) = reduce_init {
                collect_expr_invalidations(r, inv);
            }
        }
        HirExprKind::VectorFor {
            var_local,
            start,
            end,
            body,
            ..
        } => {
            collect_expr_invalidations(start, inv);
            collect_expr_invalidations(end, inv);
            inv.mutated_locals.insert(*var_local);
            inv.merge(collect_block_invalidations(body));
        }
        HirExprKind::Slice { base, start, end } => {
            collect_expr_invalidations(base, inv);
            if let Some(s) = start {
                collect_expr_invalidations(s, inv);
            }
            if let Some(e) = end {
                collect_expr_invalidations(e, inv);
            }
        }
        HirExprKind::TupleIndex { base, .. }
        | HirExprKind::Try { expr: base, .. }
        | HirExprKind::ArrayFilled { value: base, .. }
        | HirExprKind::Cast { expr: base, .. }
        | HirExprKind::TryCast { expr: base, .. }
        | HirExprKind::Unary { expr: base, .. } => collect_expr_invalidations(base, inv),
        HirExprKind::Call { args, .. } => {
            for arg in args {
                match arg {
                    HirArg::Value(e) => collect_expr_invalidations(e, inv),
                    HirArg::Inout(p) => {
                        collect_place_expr_invalidations(p, inv);
                        inv.record_place_mutation(p);
                    }
                }
            }
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            collect_expr_invalidations(lhs, inv);
            collect_expr_invalidations(rhs, inv);
        }
        HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            collect_expr_invalidations(cond, inv);
            inv.merge(collect_block_invalidations(then_block));
            if let Some(eb) = else_branch {
                collect_expr_invalidations(eb, inv);
            }
        }
        HirExprKind::Match { scrutinee, arms } => {
            collect_expr_invalidations(scrutinee, inv);
            for arm in arms {
                collect_pattern_locals(&arm.pattern, &mut inv.mutated_locals);
                collect_expr_invalidations(&arm.body, inv);
            }
        }
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
            inv.merge(collect_block_invalidations(b));
        }
        HirExprKind::Return { value: opt, .. } => {
            if let Some(e) = opt {
                collect_expr_invalidations(e, inv);
            }
        }
        HirExprKind::SimdOp { args, .. } => {
            for a in args {
                collect_expr_invalidations(a, inv);
            }
        }
        HirExprKind::SimdLoad { src, idx, .. } => {
            collect_expr_invalidations(src, inv);
            collect_expr_invalidations(idx, inv);
        }
        HirExprKind::SimdStore {
            vec, dst_place, idx, ..
        } => {
            collect_expr_invalidations(vec, inv);
            collect_place_expr_invalidations(dst_place, inv);
            collect_expr_invalidations(idx, inv);
            inv.record_place_mutation(dst_place);
        }
    }
}

fn is_versionable_container_ty(ty: &Ty, hir: &HirModule) -> bool {
    match ty {
        Ty::Slice(_) | Ty::SliceMut(_) => true,
        Ty::Struct(sid) => {
            let s = &hir.structs[*sid];
            s.name.starts_with("List__") || s.soa_elem.is_some()
        }
        _ => false,
    }
}

fn parse_index_expr(
    expr: &HirExpr,
    active_loop_vars: &HashSet<usize>,
    root_inv: &Invalidations,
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
        if !root_inv.mutated_locals.contains(&id) {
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
            let l = parse_index_expr(lhs, active_loop_vars, root_inv, let_aliases, depth + 1)?;
            let r = parse_index_expr(rhs, active_loop_vars, root_inv, let_aliases, depth + 1)?;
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
            let l = parse_index_expr(lhs, active_loop_vars, root_inv, let_aliases, depth + 1)?;
            let r = parse_index_expr(rhs, active_loop_vars, root_inv, let_aliases, depth + 1)?;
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
    root_inv: &'b Invalidations,
    hir: &'b HirModule,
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
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::DerefCapture(base) => {
                self.visit_place(base, env, let_aliases);
            }
            HirPlaceKind::Index { base, index } => {
                self.visit_place(base, env, let_aliases);
                self.visit_expr(index, env, let_aliases);
                if is_versionable_container_ty(&base.ty, self.hir)
                    && !env.is_container_index_proven(base, index)
                    && let Some(ckey) = ContainerKey::from_place(base)
                    && !self.root_inv.is_container_invalidated(&ckey)
                    && let Some(idx_expr) = parse_index_expr(
                        index,
                        &self.active_loop_vars,
                        self.root_inv,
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
                        && !self.root_inv.assigned_locals.contains(local_id)
                        && let Some(parsed) = parse_index_expr(
                            value,
                            &self.active_loop_vars,
                            self.root_inv,
                            &let_aliases,
                            0,
                        )
                    {
                        let_aliases.insert(*local_id, parsed);
                    } else {
                        let_aliases.remove(local_id);
                    }
                    env.record_let_binding(*local_id, value, self.hir);
                }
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
                    let inner_inv = collect_block_invalidations(body);
                    if start.ty == Ty::Usize
                        && !self.seen_inner_vars.contains(var_local)
                        && !self.active_loop_vars.contains(var_local)
                        && !inner_inv.mutated_locals.contains(var_local)
                        && !env.untracked.contains(var_local)
                        && let Some(end_expr) = parse_index_expr(
                            end,
                            &self.active_loop_vars,
                            self.root_inv,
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
                        inner_env.apply_invalidations(&inner_inv);
                        inner_env.record_for_bound(*var_local, start, end, &inner_inv, self.hir);
                        self.active_loop_vars.insert(*var_local);
                        self.visit_block(body, &inner_env, &let_aliases);
                        self.active_loop_vars.remove(var_local);
                    }
                    env.apply_invalidations(&inner_inv);
                    env.invalidate_local(*var_local);
                }
                HirStmt::While { cond, body } => {
                    let mut w_inv = collect_block_invalidations(body);
                    collect_expr_invalidations(cond, &mut w_inv);
                    env.apply_invalidations(&w_inv);
                }
                HirStmt::Loop { body } => {
                    let l_inv = collect_block_invalidations(body);
                    env.apply_invalidations(&l_inv);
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
            HirExprKind::Place(p) | HirExprKind::MoveField(p) => {
                self.visit_place(p, env, let_aliases);
            }
            HirExprKind::ClosureLit { fields, .. }
            | HirExprKind::ArrayLit(fields)
            | HirExprKind::TupleLit(fields)
            | HirExprKind::StructLit { fields, .. }
            | HirExprKind::EnumLit { fields, .. } => {
                for f in fields {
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
            HirExprKind::GuardWithMut {
                guard_expr,
                closure_expr,
                ..
            } => {
                self.visit_expr(guard_expr, env, let_aliases);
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
                then_env.apply_cond_facts(cond, true, self.hir);
                self.visit_block(then_block, &then_env, let_aliases);
                if let Some(eb) = else_branch {
                    let mut else_env = env.clone();
                    else_env.apply_cond_facts(cond, false, self.hir);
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
    root_inv: &Invalidations,
    hir: &HirModule,
) -> Option<NestVersionPlan<'a>> {
    // Locals a closure may mutate are never invariant, whether or not the nest names them.
    let mut root_inv = root_inv.clone();
    root_inv.mutated_locals.extend(&root_env.untracked);
    root_inv.assigned_locals.extend(&root_env.untracked);
    let root_inv = &root_inv;
    if root_inv.mutated_locals.contains(&root_var) {
        return None;
    }
    let mut active_loop_vars = HashSet::new();
    active_loop_vars.insert(root_var);
    let mut collector = NestCollector {
        root_inv,
        hir,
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
            HirStmt::Loop { body } => n += count_block_nodes(body),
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
