//! Guaranteed compile-time bounds-check elimination (SPEC §7).
//!
//! Tracks sound, locally-proven upper bounds on `usize` variables and container lengths
//! during HIR lowering so proven-in-bounds `Array`, `List` (AoS & `@soa`), `Slice`, and
//! `SliceMut` indexing never emits `icmp ult` / `llvm.trap` in the first place.
//!
//! Safety-first invariant: a check is dropped **only** when a proof holds on every path
//! reaching the index and neither the index variable nor the container's length can have
//! been modified since the proof was established.

use std::collections::{HashMap, HashSet};

use ks_sema::{
    Builtin, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirModule, HirPlace, HirPlaceKind,
    HirStmt, Ty,
};
use ks_syntax::{BinOp, UnaryOp};

/// Maximum HIR node count (statements + expressions) in an innermost `for` loop body
/// eligible for loop versioning, capping code growth from emitting fast + slow copies.
pub(super) const MAX_VERSION_BODY_NODES: usize = 64;

/// Canonical identity of a container place whose length can be tracked across statements.
/// Indexed places (`matrix[r]`) are intentionally excluded (`None`) so dynamic inner
/// containers always keep their checks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum ContainerKey {
    Local(usize),
    Field(Box<ContainerKey>, usize),
}

/// Loop-invariant offset `k` in `base[k + j]`, `base[j + k]`, or `base[j]` (`Zero`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum LoopOffset {
    Zero,
    Const(u64),
    Local(usize),
}

/// A container index `(container, offset, var_local)` proven in-bounds for every iteration
/// of a versioned `for` loop by its pre-loop guard.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct VersionedAccess {
    pub(super) container: ContainerKey,
    pub(super) offset: LoopOffset,
    pub(super) var_local: usize,
}

/// Candidate container access to guard before a versioned loop.
pub(super) struct VersionedGuard<'a> {
    pub(super) access: VersionedAccess,
    pub(super) base_place: &'a HirPlace,
}

impl ContainerKey {
    pub(super) fn from_place(place: &HirPlace) -> Option<Self> {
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

    /// Returns true if `self` is `prefix` or a nested field inside `prefix`.
    pub(super) fn has_prefix(&self, prefix: &ContainerKey) -> bool {
        if self == prefix {
            return true;
        }
        match self {
            Self::Field(base, _) => base.has_prefix(prefix),
            Self::Local(_) => false,
        }
    }

    pub(super) fn root_local(&self) -> usize {
        match self {
            Self::Local(id) => *id,
            Self::Field(base, _) => base.root_local(),
        }
    }
}

/// Conservative summary of locals mutated and containers potentially resized/reassigned
/// inside a block or expression.
#[derive(Debug, Default, Clone)]
pub(super) struct Invalidations {
    pub(super) mutated_locals: HashSet<usize>,
    pub(super) resized_containers: HashSet<ContainerKey>,
}

impl Invalidations {
    pub(super) fn is_container_invalidated(&self, key: &ContainerKey) -> bool {
        if self.mutated_locals.contains(&key.root_local()) {
            return true;
        }
        self.resized_containers
            .iter()
            .any(|r| key.has_prefix(r) || r.has_prefix(key))
    }

    pub(super) fn merge(&mut self, other: Invalidations) {
        self.mutated_locals.extend(other.mutated_locals);
        self.resized_containers.extend(other.resized_containers);
    }

    fn record_place_mutation(&mut self, place: &HirPlace) {
        // Element writes (`xs[i] = v`, `xs[i].f = v`, `foo(&xs[i])`) do NOT resize `xs`.
        if place_contains_index(place) {
            return;
        }
        if let HirPlaceKind::Local(id) = place.kind {
            self.mutated_locals.insert(id);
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

/// Flow-sensitive set of proven bounds at the current lowering point.
#[derive(Debug, Default, Clone)]
pub(super) struct BoundsEnv {
    /// `local_id -> N` means `0 <= local < N`.
    const_lt: HashMap<usize, u64>,
    /// `local_id -> N` means `0 <= local <= N`.
    const_le: HashMap<usize, u64>,
    /// `(local_id, C)` means `0 <= local < C.len()`.
    len_lt: HashSet<(usize, ContainerKey)>,
    /// `(local_id, C)` means `0 <= local <= C.len()`.
    len_le: HashSet<(usize, ContainerKey)>,
    /// `(C, offset, j)` proven in-bounds by a dominating loop-versioning guard.
    versioned_in_bounds: HashSet<VersionedAccess>,
}

impl BoundsEnv {
    pub(super) fn clear(&mut self) {
        self.const_lt.clear();
        self.const_le.clear();
        self.len_lt.clear();
        self.len_le.clear();
        self.versioned_in_bounds.clear();
    }

    pub(super) fn add_versioned_in_bounds(&mut self, access: VersionedAccess) {
        self.versioned_in_bounds.insert(access);
    }

    pub(super) fn add_const_lt(&mut self, local_id: usize, bound: u64) {
        self.const_lt
            .entry(local_id)
            .and_modify(|cur| {
                if bound < *cur {
                    *cur = bound;
                }
            })
            .or_insert(bound);
    }

    pub(super) fn add_const_le(&mut self, local_id: usize, bound: u64) {
        self.const_le
            .entry(local_id)
            .and_modify(|cur| {
                if bound < *cur {
                    *cur = bound;
                }
            })
            .or_insert(bound);
    }

    pub(super) fn add_len_lt(&mut self, local_id: usize, container: ContainerKey) {
        self.len_lt.insert((local_id, container.clone()));
        self.len_le.insert((local_id, container));
    }

    pub(super) fn add_len_le(&mut self, local_id: usize, container: ContainerKey) {
        self.len_le.insert((local_id, container));
    }

    pub(super) fn invalidate_local(&mut self, local_id: usize) {
        self.const_lt.remove(&local_id);
        self.const_le.remove(&local_id);
        self.len_lt
            .retain(|(v, c)| *v != local_id && c.root_local() != local_id);
        self.len_le
            .retain(|(v, c)| *v != local_id && c.root_local() != local_id);
        self.versioned_in_bounds.retain(|a| {
            a.var_local != local_id
                && a.container.root_local() != local_id
                && !matches!(a.offset, LoopOffset::Local(k) if k == local_id)
        });
    }

    pub(super) fn invalidate_container(&mut self, key: &ContainerKey) {
        self.len_lt
            .retain(|(_, c)| !c.has_prefix(key) && !key.has_prefix(c));
        self.len_le
            .retain(|(_, c)| !c.has_prefix(key) && !key.has_prefix(c));
        self.versioned_in_bounds
            .retain(|a| !a.container.has_prefix(key) && !key.has_prefix(&a.container));
    }

    pub(super) fn apply_invalidations(&mut self, inv: &Invalidations) {
        for &id in &inv.mutated_locals {
            self.invalidate_local(id);
        }
        for c in &inv.resized_containers {
            self.invalidate_container(c);
        }
    }

    pub(super) fn invalidate_place_mutation(&mut self, place: &HirPlace) {
        if place_contains_index(place) {
            return;
        }
        if let HirPlaceKind::Local(id) = place.kind {
            self.invalidate_local(id);
        } else if let Some(ckey) = ContainerKey::from_place(place) {
            self.invalidate_container(&ckey);
        }
    }

    /// Records bounds induced by `let local_id = value` (called after `value` is evaluated).
    pub(super) fn record_let_binding(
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

    /// Records bounds for `for var_local in start..end { body }`, filtering out any container
    /// that `body_inv` indicates may be resized/reassigned inside the loop.
    pub(super) fn record_for_bound(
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
        // 1. Constant upper bound: `for i in a..N`
        match &end.kind {
            HirExprKind::UsizeLit(n) => {
                self.add_const_lt(var_local, *n);
            }
            HirExprKind::IntLit(n) if *n >= 0 => {
                self.add_const_lt(var_local, *n as u64);
            }
            _ => {}
        }
        // 2. Direct container length: `for i in a..xs.len()`
        if let Some(ckey) = extract_container_len(end, hir)
            && !body_inv.is_container_invalidated(&ckey)
        {
            self.add_len_lt(var_local, ckey);
        }
        // 3. Local upper bound `b`: `for i in a..b` where `b <= xs.len()` or `b <= N`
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

    /// Extracts proven bounds from a boolean condition `cond` assumed to evaluate to `truth`.
    pub(super) fn apply_cond_facts(&mut self, cond: &HirExpr, truth: bool, hir: &HirModule) {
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
                self.apply_cond_facts(rhs, true, hir);
            }
            HirExprKind::Binary {
                op: BinOp::Or,
                lhs,
                rhs,
            } if !truth => {
                self.apply_cond_facts(lhs, false, hir);
                self.apply_cond_facts(rhs, false, hir);
            }
            HirExprKind::Binary { op, lhs, rhs } => {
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

    /// Returns true if `index` is proven `< len` for an `Array[T, len]`.
    pub(super) fn is_array_index_proven(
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

    /// Returns true if `index` is proven `< base.len()` for a `List`, `@soa List`, `Slice`, or `SliceMut`.
    pub(super) fn is_container_index_proven(&self, base: &HirPlace, index: &HirExpr) -> bool {
        let Some(ckey) = ContainerKey::from_place(base) else {
            return false;
        };
        if let Some(id) = extract_usize_local(index) {
            if self.len_lt.contains(&(id, ckey.clone())) {
                return true;
            }
            if self.versioned_in_bounds.contains(&VersionedAccess {
                container: ckey,
                offset: LoopOffset::Zero,
                var_local: id,
            }) {
                return true;
            }
            return false;
        }
        if !self.versioned_in_bounds.is_empty()
            && index.ty == Ty::Usize
            && let HirExprKind::Binary {
                op: BinOp::Add,
                lhs,
                rhs,
            } = &index.kind
        {
            if let Some(var_local) = extract_usize_local(rhs) {
                if let Some(c) = extract_usize_const(lhs) {
                    let offset = if c == 0 { LoopOffset::Zero } else { LoopOffset::Const(c) };
                    if self.versioned_in_bounds.contains(&VersionedAccess {
                        container: ckey.clone(),
                        offset,
                        var_local,
                    }) {
                        return true;
                    }
                } else if let Some(k_id) = extract_usize_local(lhs) {
                    if self.versioned_in_bounds.contains(&VersionedAccess {
                        container: ckey.clone(),
                        offset: LoopOffset::Local(k_id),
                        var_local,
                    }) {
                        return true;
                    }
                }
            }
            if let Some(var_local) = extract_usize_local(lhs) {
                if let Some(c) = extract_usize_const(rhs) {
                    let offset = if c == 0 { LoopOffset::Zero } else { LoopOffset::Const(c) };
                    if self.versioned_in_bounds.contains(&VersionedAccess {
                        container: ckey.clone(),
                        offset,
                        var_local,
                    }) {
                        return true;
                    }
                } else if let Some(k_id) = extract_usize_local(rhs) {
                    if self.versioned_in_bounds.contains(&VersionedAccess {
                        container: ckey,
                        offset: LoopOffset::Local(k_id),
                        var_local,
                    }) {
                        return true;
                    }
                }
            }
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

/// Recognizes `xs.len()` for `Slice[T]`, `SliceMut[T]`, `List[T]` (AoS & `@soa`),
/// returning the canonical `ContainerKey` of `xs`.
pub(super) fn extract_container_len(expr: &HirExpr, hir: &HirModule) -> Option<ContainerKey> {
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

/// Conservatively collects all locals mutated and containers potentially resized/reassigned
/// anywhere inside `block`.
pub(super) fn collect_block_invalidations(block: &HirBlock) -> Invalidations {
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

pub(super) fn collect_expr_invalidations(expr: &HirExpr, inv: &mut Invalidations) {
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
        | HirExprKind::Break
        | HirExprKind::Continue => {}
        HirExprKind::Place(p) => collect_place_expr_invalidations(p, inv),
        HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => {
            inv.mutated_locals.insert(*id);
            inv.resized_containers.insert(ContainerKey::Local(*id));
        }
        HirExprKind::ClosureLit { fields, .. }
        | HirExprKind::ArrayLit(fields)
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
                collect_expr_invalidations(&arm.body, inv);
            }
        }
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
            inv.merge(collect_block_invalidations(b));
        }
        HirExprKind::Return(opt) => {
            if let Some(e) = opt {
                collect_expr_invalidations(e, inv);
            }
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

fn extract_loop_offset(
    index: &HirExpr,
    var_local: usize,
    body_inv: &Invalidations,
) -> Option<LoopOffset> {
    if index.ty != Ty::Usize {
        return None;
    }
    if extract_usize_local(index) == Some(var_local) {
        return Some(LoopOffset::Zero);
    }
    let HirExprKind::Binary {
        op: BinOp::Add,
        lhs,
        rhs,
    } = &index.kind
    else {
        return None;
    };
    let other = if extract_usize_local(lhs) == Some(var_local) {
        rhs
    } else if extract_usize_local(rhs) == Some(var_local) {
        lhs
    } else {
        return None;
    };
    if let Some(c) = extract_usize_const(other) {
        return Some(if c == 0 { LoopOffset::Zero } else { LoopOffset::Const(c) });
    }
    if let Some(k_id) = extract_usize_local(other)
        && k_id != var_local
        && !body_inv.mutated_locals.contains(&k_id)
    {
        return Some(LoopOffset::Local(k_id));
    }
    None
}

/// Collects unproven `base[k + j]`, `base[j + k]`, and `base[j]` accesses on dynamic
/// containers (`List`, `@soa List`, `Slice`, `SliceMut`) whose length cannot change in `body`.
/// Returns an empty list if every eligible access is already proven in `loop_env`.
pub(super) fn collect_versioned_guards<'a>(
    body: &'a HirBlock,
    var_local: usize,
    loop_env: &BoundsEnv,
    body_inv: &Invalidations,
    hir: &HirModule,
) -> Vec<VersionedGuard<'a>> {
    if body_inv.mutated_locals.contains(&var_local) {
        return Vec::new();
    }
    let mut guards = Vec::new();
    let mut seen = HashSet::new();
    collect_block_guards(body, var_local, loop_env, body_inv, hir, &mut seen, &mut guards);
    guards
}

fn record_place_guards<'a>(
    place: &'a HirPlace,
    var_local: usize,
    loop_env: &BoundsEnv,
    body_inv: &Invalidations,
    hir: &HirModule,
    seen: &mut HashSet<VersionedAccess>,
    guards: &mut Vec<VersionedGuard<'a>>,
) {
    match &place.kind {
        HirPlaceKind::Local(_) => {}
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => {
            record_place_guards(base, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirPlaceKind::Index { base, index } => {
            record_place_guards(base, var_local, loop_env, body_inv, hir, seen, guards);
            record_expr_guards(index, var_local, loop_env, body_inv, hir, seen, guards);
            if is_versionable_container_ty(&base.ty, hir)
                && !loop_env.is_container_index_proven(base, index)
                && let Some(ckey) = ContainerKey::from_place(base)
                && !body_inv.is_container_invalidated(&ckey)
                && let Some(offset) = extract_loop_offset(index, var_local, body_inv)
            {
                let access = VersionedAccess {
                    container: ckey,
                    offset,
                    var_local,
                };
                if seen.insert(access.clone()) {
                    guards.push(VersionedGuard {
                        access,
                        base_place: base,
                    });
                }
            }
        }
    }
}

fn collect_block_guards<'a>(
    block: &'a HirBlock,
    var_local: usize,
    loop_env: &BoundsEnv,
    body_inv: &Invalidations,
    hir: &HirModule,
    seen: &mut HashSet<VersionedAccess>,
    guards: &mut Vec<VersionedGuard<'a>>,
) {
    for stmt in &block.stmts {
        match stmt {
            HirStmt::Let { value, .. } => {
                record_expr_guards(value, var_local, loop_env, body_inv, hir, seen, guards);
            }
            HirStmt::BindBorrow { place, .. } => {
                record_place_guards(place, var_local, loop_env, body_inv, hir, seen, guards);
            }
            HirStmt::Assign { target, value, .. } => {
                record_place_guards(target, var_local, loop_env, body_inv, hir, seen, guards);
                record_expr_guards(value, var_local, loop_env, body_inv, hir, seen, guards);
            }
            HirStmt::Expr(e) => {
                record_expr_guards(e, var_local, loop_env, body_inv, hir, seen, guards);
            }
            HirStmt::Defer(b) | HirStmt::ErrDefer(b) => {
                collect_block_guards(b, var_local, loop_env, body_inv, hir, seen, guards);
            }
            HirStmt::For { .. } | HirStmt::While { .. } | HirStmt::Loop { .. } => {}
        }
    }
    if let Some(tail) = &block.tail {
        record_expr_guards(tail, var_local, loop_env, body_inv, hir, seen, guards);
    }
}

fn record_expr_guards<'a>(
    expr: &'a HirExpr,
    var_local: usize,
    loop_env: &BoundsEnv,
    body_inv: &Invalidations,
    hir: &HirModule,
    seen: &mut HashSet<VersionedAccess>,
    guards: &mut Vec<VersionedGuard<'a>>,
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
        | HirExprKind::Break
        | HirExprKind::Continue => {}
        HirExprKind::Place(p) => {
            record_place_guards(p, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirExprKind::ClosureLit { fields, .. }
        | HirExprKind::ArrayLit(fields)
        | HirExprKind::TupleLit(fields)
        | HirExprKind::StructLit { fields, .. }
        | HirExprKind::EnumLit { fields, .. } => {
            for f in fields {
                record_expr_guards(f, var_local, loop_env, body_inv, hir, seen, guards);
            }
        }
        HirExprKind::BoxClosure { closure_expr, .. }
        | HirExprKind::ThreadSpawn { closure_expr, .. } => {
            record_expr_guards(closure_expr, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirExprKind::CallBoxedFn { callee, args } => {
            record_expr_guards(callee, var_local, loop_env, body_inv, hir, seen, guards);
            for a in args {
                record_expr_guards(a, var_local, loop_env, body_inv, hir, seen, guards);
            }
        }
        HirExprKind::ScopeSpawn {
            scope_expr,
            closure_expr,
            ..
        } => {
            record_expr_guards(scope_expr, var_local, loop_env, body_inv, hir, seen, guards);
            record_expr_guards(closure_expr, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirExprKind::TaskGroupSpawn {
            group_expr,
            closure_expr,
            ..
        } => {
            record_expr_guards(group_expr, var_local, loop_env, body_inv, hir, seen, guards);
            record_expr_guards(closure_expr, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirExprKind::GuardWithMut {
            guard_expr,
            closure_expr,
            ..
        } => {
            record_expr_guards(guard_expr, var_local, loop_env, body_inv, hir, seen, guards);
            record_expr_guards(closure_expr, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirExprKind::RcAccess {
            rc_expr,
            closure_expr,
            ..
        } => {
            record_expr_guards(rc_expr, var_local, loop_env, body_inv, hir, seen, guards);
            record_expr_guards(closure_expr, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirExprKind::AddrAccess {
            addr_expr,
            closure_expr,
            ..
        } => {
            record_expr_guards(addr_expr, var_local, loop_env, body_inv, hir, seen, guards);
            record_expr_guards(closure_expr, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirExprKind::ParFor { .. } | HirExprKind::VectorFor { .. } => {}
        HirExprKind::Slice { base, start, end } => {
            record_expr_guards(base, var_local, loop_env, body_inv, hir, seen, guards);
            if let Some(s) = start {
                record_expr_guards(s, var_local, loop_env, body_inv, hir, seen, guards);
            }
            if let Some(e) = end {
                record_expr_guards(e, var_local, loop_env, body_inv, hir, seen, guards);
            }
        }
        HirExprKind::TupleIndex { base, .. }
        | HirExprKind::Try { expr: base, .. }
        | HirExprKind::ArrayFilled { value: base, .. }
        | HirExprKind::Cast { expr: base, .. }
        | HirExprKind::TryCast { expr: base, .. }
        | HirExprKind::Unary { expr: base, .. } => {
            record_expr_guards(base, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirExprKind::Call { args, .. } => {
            for arg in args {
                match arg {
                    HirArg::Value(e) => {
                        record_expr_guards(e, var_local, loop_env, body_inv, hir, seen, guards);
                    }
                    HirArg::Inout(p) => {
                        record_place_guards(p, var_local, loop_env, body_inv, hir, seen, guards);
                    }
                }
            }
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            record_expr_guards(lhs, var_local, loop_env, body_inv, hir, seen, guards);
            record_expr_guards(rhs, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            record_expr_guards(cond, var_local, loop_env, body_inv, hir, seen, guards);
            collect_block_guards(then_block, var_local, loop_env, body_inv, hir, seen, guards);
            if let Some(eb) = else_branch {
                record_expr_guards(eb, var_local, loop_env, body_inv, hir, seen, guards);
            }
        }
        HirExprKind::Match { scrutinee, arms } => {
            record_expr_guards(scrutinee, var_local, loop_env, body_inv, hir, seen, guards);
            for arm in arms {
                record_expr_guards(&arm.body, var_local, loop_env, body_inv, hir, seen, guards);
            }
        }
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
            collect_block_guards(b, var_local, loop_env, body_inv, hir, seen, guards);
        }
        HirExprKind::Return(opt) => {
            if let Some(e) = opt {
                record_expr_guards(e, var_local, loop_env, body_inv, hir, seen, guards);
            }
        }
    }
}

/// Returns true if `block` contains any nested loop (`for`, `while`, `loop`, `par for`, `vector for`).
pub(super) fn block_has_nested_loop(block: &HirBlock) -> bool {
    for stmt in &block.stmts {
        match stmt {
            HirStmt::For { .. } | HirStmt::While { .. } | HirStmt::Loop { .. } => return true,
            HirStmt::Let { value, .. } | HirStmt::Assign { value, .. } | HirStmt::Expr(value) => {
                if expr_has_nested_loop(value) {
                    return true;
                }
            }
            HirStmt::Defer(b) | HirStmt::ErrDefer(b) => {
                if block_has_nested_loop(b) {
                    return true;
                }
            }
            HirStmt::BindBorrow { .. } => {}
        }
    }
    block.tail.as_deref().is_some_and(expr_has_nested_loop)
}

fn expr_has_nested_loop(expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::ParFor { .. } | HirExprKind::VectorFor { .. } => true,
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_has_nested_loop(b),
        HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            expr_has_nested_loop(cond)
                || block_has_nested_loop(then_block)
                || else_branch.as_deref().is_some_and(expr_has_nested_loop)
        }
        HirExprKind::Match { scrutinee, arms } => {
            expr_has_nested_loop(scrutinee) || arms.iter().any(|a| expr_has_nested_loop(&a.body))
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            expr_has_nested_loop(lhs) || expr_has_nested_loop(rhs)
        }
        HirExprKind::Call { args, .. } => args.iter().any(|a| match a {
            HirArg::Value(e) => expr_has_nested_loop(e),
            HirArg::Inout(_) => false,
        }),
        HirExprKind::Unary { expr: e, .. }
        | HirExprKind::Cast { expr: e, .. }
        | HirExprKind::TryCast { expr: e, .. }
        | HirExprKind::Try { expr: e, .. }
        | HirExprKind::TupleIndex { base: e, .. }
        | HirExprKind::ArrayFilled { value: e, .. } => expr_has_nested_loop(e),
        HirExprKind::Return(opt) => opt.as_deref().is_some_and(expr_has_nested_loop),
        _ => false,
    }
}

/// Counts HIR statements and expressions in `block` to bound loop-versioning code growth.
pub(super) fn count_block_nodes(block: &HirBlock) -> usize {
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
            HirStmt::For { start, end, body, .. } => {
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
        HirPlaceKind::Index { base, index } => 1 + count_place_nodes(base) + count_expr_nodes(index),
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
        HirExprKind::Return(opt) => opt.as_deref().map_or(0, count_expr_nodes),
        _ => 0,
    }
}
