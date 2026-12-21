//! Copy-out / copy-back optimization (Swift SIL copy-forwarding / modify accessors,
//! rustc MIR dest-prop style).
//!
//! Matches `var x = arr[i]` ... `arr[i] = x` on `Copy` (non-`Drop`) struct/tuple elements:
//! 1. **In-place copy forwarding** (preferred): when `arr` is uniquely owned (no external
//!    aliasing), `var x = arr[i]` and `arr[i] = x` are sibling statements in the same block
//!    with no early exit (`return`/`break`/`continue`) in between, every intervening read or
//!    write to `arr` uses a provably disjoint index (e.g. `j in (i+1)..n`), no non-pure call
//!    or raw-memory/alias operation runs in between, `i` is not reassigned, `x` is only
//!    mutated through its fields, and `x` is not used after `arr[i] = x` — lower `x` as an
//!    in-place pointer (`borrow_ptr_locals`) to `&arr[i]` and elide `arr[i] = x` completely.
//! 2. **Dirty-field partial writeback** (fallback): when forwarding cannot be proven (e.g.
//!    `arr[i]` is read in between, `x` is read after `arr[i] = x`, an early exit exists, or
//!    a safe non-aliasing call runs in between) but no intervening write can alias `arr[i]`,
//!    write back only the fields of `x` that may have been modified.
//! 3. **Full store** (conservative fallback): any unprovable aliasing write, index
//!    reassignment, whole-local overwrite, or opaque call leaves the full aggregate store
//!    intact.

use std::collections::{HashMap, HashSet};

use ks_sema::{
    Builtin, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirFn, HirModule, HirPlace,
    HirPlaceKind, HirStmt, Ty,
};
use ks_syntax::{AssignOp, BinOp};

use super::bounds::ContainerKey;
use super::ty_can_alias;

#[derive(Debug, Default)]
pub(super) struct CopyBackPlan {
    /// Locals lowered as in-place pointers (`borrow_ptr_locals[id] = true`) to `&arr[i]`.
    pub(super) forwarded_locals: HashSet<usize>,
    /// `HirStmt::Let` pointer identities that bind a forwarded local to `&arr[i]`.
    pub(super) forwarded_lets: HashSet<usize>,
    /// `HirStmt::Assign` pointer identities whose copy-back (`arr[i] = x`) is elided.
    pub(super) elided_assigns: HashSet<usize>,
    /// `HirStmt::Assign` pointer identities that write back only the listed dirty fields.
    pub(super) partial_assigns: HashMap<usize, Vec<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CopyBackIndex {
    Local(usize),
    Const(u64),
}

impl CopyBackIndex {
    fn from_expr(expr: &HirExpr) -> Option<Self> {
        match &expr.kind {
            HirExprKind::Place(p) => match p.kind {
                HirPlaceKind::Local(id) => Some(Self::Local(id)),
                _ => None,
            },
            HirExprKind::IntLit(v) if *v >= 0 => Some(Self::Const(*v as u64)),
            HirExprKind::UsizeLit(v) => Some(Self::Const(*v)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DisjointFact {
    /// Local `a` != Local `b` (symmetric).
    NotEqLocals(usize, usize),
    /// Local `v` >= constant `c` (so `v != k` for any `k < c`).
    LocalGeConst(usize, u64),
    /// Local `v` < constant `c` (so `v != k` for any `k >= c`).
    LocalLtConst(usize, u64),
}

#[derive(Debug, Clone)]
struct CopyBackEntry {
    container: ContainerKey,
    index: CopyBackIndex,
    ty: Ty,
    dirty_fields: Vec<bool>,
    loop_depth: usize,
    /// True if the container may alias another slice/pointer or escaped local.
    may_alias_externally: bool,
}

impl CopyBackEntry {
    fn all_dirty(&self) -> bool {
        self.dirty_fields.iter().all(|&d| d)
    }

    fn dirty_field_indices(&self) -> Vec<usize> {
        self.dirty_fields
            .iter()
            .enumerate()
            .filter_map(|(i, &d)| d.then_some(i))
            .collect()
    }
}

struct Analyzer<'a> {
    f: &'a HirFn,
    hir: &'a HirModule,
    addr_taken_locals: HashSet<usize>,
    plan: CopyBackPlan,
    loop_depth: usize,
}

/// Analyzes `f` for in-place copy forwarding and dirty-field partial writeback opportunities.
pub(super) fn analyze_fn(f: &HirFn, hir: &HirModule) -> CopyBackPlan {
    let mut addr_taken_locals = HashSet::new();
    collect_addr_taken_block(&f.body, &mut addr_taken_locals);

    let mut analyzer = Analyzer {
        f,
        hir,
        addr_taken_locals,
        plan: CopyBackPlan::default(),
        loop_depth: 0,
    };
    let mut env = HashMap::new();
    let mut disjoint = Vec::new();
    analyzer.analyze_block(&f.body, &mut env, &mut disjoint);
    analyzer.plan
}

impl<'a> Analyzer<'a> {
    fn analyze_block(
        &mut self,
        block: &HirBlock,
        env: &mut HashMap<usize, CopyBackEntry>,
        disjoint: &mut Vec<DisjointFact>,
    ) {
        self.try_plan_forward_in_block(block, disjoint);
        for stmt in &block.stmts {
            self.analyze_stmt(stmt, env, disjoint);
        }
        if let Some(tail) = &block.tail {
            self.analyze_expr(tail, env, disjoint);
        }
    }

    /// Scans direct sibling statements in `block` for `var x = arr[i]` ... `arr[i] = x`
    /// pairs that can be safely forwarded in place (`x` lowered as `&arr[i]`, copy-back elided).
    fn try_plan_forward_in_block(&mut self, block: &HirBlock, disjoint: &[DisjointFact]) {
        let stmts = &block.stmts;
        for (let_idx, stmt) in stmts.iter().enumerate() {
            let HirStmt::Let { local_id: x, value } = stmt else {
                continue;
            };
            if self.addr_taken_locals.contains(x) || self.plan.forwarded_locals.contains(x) {
                continue;
            }
            let Some(entry) = self.try_make_entry(value) else {
                continue;
            };
            if entry.may_alias_externally {
                continue;
            }

            // Find the matching sibling copy-back `arr[i] = x`.
            let Some(assign_idx) = ((let_idx + 1)..stmts.len()).find(|&k| {
                matches!(
                    &stmts[k],
                    HirStmt::Assign { target, op: AssignOp::Assign, value: rhs }
                        if extract_local_copy_src(rhs) == Some(*x)
                            && target.ty == entry.ty
                            && matches!(
                                &target.kind,
                                HirPlaceKind::Index { base, index }
                                    if ContainerKey::from_place(base).as_ref() == Some(&entry.container)
                                        && CopyBackIndex::from_expr(index) == Some(entry.index)
                            )
                )
            }) else {
                continue;
            };

            // `x` must not be used anywhere after the copy-back in this block.
            if stmts_or_tail_uses_local(&stmts[assign_idx + 1..], block.tail.as_deref(), *x) {
                continue;
            }

            // Every intervening statement must be free of early exits, non-pure calls,
            // index mutations, whole-local writes to `x`, and non-disjoint reads/writes of `arr`.
            let mut d_stack = disjoint.to_vec();
            let all_safe = stmts[let_idx + 1..assign_idx].iter().all(|s| {
                stmt_safe_for_forwarding(s, *x, &entry.container, entry.index, &mut d_stack, 0)
            });
            if !all_safe {
                continue;
            }

            let let_ptr = &stmts[let_idx] as *const HirStmt as usize;
            let assign_ptr = &stmts[assign_idx] as *const HirStmt as usize;
            self.plan.forwarded_locals.insert(*x);
            self.plan.forwarded_lets.insert(let_ptr);
            self.plan.elided_assigns.insert(assign_ptr);
        }
    }

    fn analyze_stmt(
        &mut self,
        stmt: &HirStmt,
        env: &mut HashMap<usize, CopyBackEntry>,
        disjoint: &mut Vec<DisjointFact>,
    ) {
        let stmt_ptr = stmt as *const HirStmt as usize;
        match stmt {
            HirStmt::Let { local_id, value } => {
                self.analyze_expr(value, env, disjoint);
                // Any entry depending on `local_id` (re-bound) is invalidated.
                invalidate_local(env, *local_id);
                if !self.plan.forwarded_lets.contains(&stmt_ptr)
                    && let Some(entry) = self.try_make_entry(value)
                {
                    env.insert(*local_id, entry);
                }
            }
            HirStmt::BindBorrow { local_id, place } => {
                self.analyze_place_indices(place, env, disjoint);
                invalidate_local(env, *local_id);
                // Conservatively treat a borrow as a potential write to `place`.
                self.record_place_write(place, env, disjoint);
            }
            HirStmt::Assign { target, op, value } => {
                if self.plan.elided_assigns.contains(&stmt_ptr) {
                    // The forwarded local mutated `target` in place, so invalidate any
                    // outer copy-out entries in `env` that may overlap `target`.
                    self.record_place_write(target, env, disjoint);
                    return;
                }
                // Check for dirty-field copy-back `C[idx] = x` before analyzing `value` / `target`.
                if *op == AssignOp::Assign
                    && let HirPlaceKind::Index { base, index } = &target.kind
                    && let Some(src_local) = extract_local_copy_src(value)
                    && let Some(entry) = env.get(&src_local)
                    && entry.loop_depth == self.loop_depth
                    && entry.ty == target.ty
                    && ContainerKey::from_place(base).as_ref() == Some(&entry.container)
                    && CopyBackIndex::from_expr(index) == Some(entry.index)
                {
                    if !entry.all_dirty() {
                        self.plan
                            .partial_assigns
                            .insert(stmt_ptr, entry.dirty_field_indices());
                    }
                    // After `C[idx] = x`, `x` is synced back to `C[idx]`; reset dirty bits
                    // and invalidate any other entry whose container/index may overlap `C[idx]`.
                    let ckey = entry.container.clone();
                    let idx = entry.index;
                    let target_may_alias_slice = matches!(base.ty, Ty::SliceMut(_));
                    env.retain(|&lid, e| {
                        if lid == src_local {
                            return true;
                        }
                        if e.may_alias_externally && target_may_alias_slice {
                            return false;
                        }
                        if e.container.has_prefix(&ckey) || ckey.has_prefix(&e.container) {
                            return e.container == ckey
                                && indices_provably_disjoint_keys(e.index, idx, disjoint);
                        }
                        true
                    });
                    if let Some(e) = env.get_mut(&src_local) {
                        for d in &mut e.dirty_fields {
                            *d = false;
                        }
                    }
                    return;
                }

                self.analyze_expr(value, env, disjoint);
                self.analyze_place_indices(target, env, disjoint);
                self.record_place_write(target, env, disjoint);
            }
            HirStmt::For {
                var_local,
                start,
                end,
                body,
            } => {
                self.analyze_expr(start, env, disjoint);
                self.analyze_expr(end, env, disjoint);
                invalidate_local(env, *var_local);

                let saved_disjoint_len = disjoint.len();
                if !block_assigns_local(body, *var_local) {
                    push_for_disjoint_facts(*var_local, start, end, body, disjoint);
                }

                self.loop_depth += 1;
                self.analyze_block(body, env, disjoint);
                self.loop_depth -= 1;

                // Drop entries created inside the loop body (out of scope now).
                let cur_depth = self.loop_depth;
                env.retain(|_, e| e.loop_depth <= cur_depth);
                disjoint.truncate(saved_disjoint_len);
            }
            HirStmt::While { cond, body } => {
                self.analyze_expr(cond, env, disjoint);
                self.loop_depth += 1;
                self.analyze_block(body, env, disjoint);
                self.loop_depth -= 1;
                let cur_depth = self.loop_depth;
                env.retain(|_, e| e.loop_depth <= cur_depth);
            }
            HirStmt::Loop { body } => {
                self.loop_depth += 1;
                self.analyze_block(body, env, disjoint);
                self.loop_depth -= 1;
                let cur_depth = self.loop_depth;
                env.retain(|_, e| e.loop_depth <= cur_depth);
            }
            HirStmt::Defer(_) | HirStmt::ErrDefer(_) => {
                env.clear();
            }
            HirStmt::Expr(e) => {
                self.analyze_expr(e, env, disjoint);
            }
        }
    }

    fn analyze_expr(
        &mut self,
        expr: &HirExpr,
        env: &mut HashMap<usize, CopyBackEntry>,
        disjoint: &mut Vec<DisjointFact>,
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
            | HirExprKind::Break
            | HirExprKind::Continue => {}
            HirExprKind::Place(p) => {
                self.analyze_place_indices(p, env, disjoint);
            }
            HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => {
                invalidate_local(env, *id);
            }
            HirExprKind::ClosureLit { fields, .. }
            | HirExprKind::StructLit { fields, .. }
            | HirExprKind::EnumLit { fields, .. } => {
                for f in fields {
                    self.analyze_expr(f, env, disjoint);
                }
            }
            HirExprKind::ArrayLit(elems) | HirExprKind::TupleLit(elems) => {
                for e in elems {
                    self.analyze_expr(e, env, disjoint);
                }
            }
            HirExprKind::ArrayFilled { value, .. }
            | HirExprKind::TupleIndex { base: value, .. }
            | HirExprKind::Try { expr: value, .. }
            | HirExprKind::Cast { expr: value, .. }
            | HirExprKind::TryCast { expr: value, .. }
            | HirExprKind::Unary { expr: value, .. }
            | HirExprKind::BoxClosure {
                closure_expr: value,
                ..
            } => {
                self.analyze_expr(value, env, disjoint);
            }
            HirExprKind::Slice { base, start, end } => {
                self.analyze_expr(base, env, disjoint);
                if let Some(s) = start {
                    self.analyze_expr(s, env, disjoint);
                }
                if let Some(e) = end {
                    self.analyze_expr(e, env, disjoint);
                }
            }
            HirExprKind::Binary { lhs, rhs, .. } => {
                self.analyze_expr(lhs, env, disjoint);
                self.analyze_expr(rhs, env, disjoint);
            }
            HirExprKind::Return(opt) => {
                if let Some(e) = opt {
                    self.analyze_expr(e, env, disjoint);
                }
            }
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
                self.analyze_block(b, env, disjoint);
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.analyze_expr(cond, env, disjoint);

                let mut then_env = env.clone();
                let saved_len = disjoint.len();
                push_cond_disjoint_facts(cond, true, then_block, disjoint);
                self.analyze_block(then_block, &mut then_env, disjoint);
                disjoint.truncate(saved_len);

                let mut else_env = env.clone();
                if let Some(eb) = else_branch {
                    if let HirExprKind::Block(eb_blk) = &eb.kind {
                        push_cond_disjoint_facts(cond, false, eb_blk, disjoint);
                    }
                    self.analyze_expr(eb, &mut else_env, disjoint);
                    disjoint.truncate(saved_len);
                }

                merge_branch_envs(env, &[then_env, else_env]);
            }
            HirExprKind::Match { scrutinee, arms } => {
                self.analyze_expr(scrutinee, env, disjoint);
                if arms.is_empty() {
                    return;
                }
                let mut arm_envs = Vec::with_capacity(arms.len());
                for arm in arms {
                    let mut arm_env = env.clone();
                    self.analyze_expr(&arm.body, &mut arm_env, disjoint);
                    arm_envs.push(arm_env);
                }
                merge_branch_envs(env, &arm_envs);
            }
            HirExprKind::Call { callee, args } => {
                for arg in args {
                    match arg {
                        HirArg::Value(e) => self.analyze_expr(e, env, disjoint),
                        HirArg::Inout(p) => {
                            self.analyze_place_indices(p, env, disjoint);
                            self.record_place_write(p, env, disjoint);
                        }
                    }
                }
                match callee {
                    HirCallee::Builtin(b) if is_pure_builtin(b) => {}
                    HirCallee::Fn(_) => {
                        // Safe KS calls cannot mutate uniquely owned non-address-taken containers
                        // that were not passed as `inout`, but may mutate aliased slices/pointers.
                        env.retain(|_, e| !e.may_alias_externally);
                    }
                    HirCallee::Builtin(_) | HirCallee::ExternFn(_) => {
                        env.clear();
                    }
                }
            }
            HirExprKind::CallBoxedFn { .. }
            | HirExprKind::ThreadSpawn { .. }
            | HirExprKind::ScopeSpawn { .. }
            | HirExprKind::TaskGroupSpawn { .. }
            | HirExprKind::GuardWithMut { .. }
            | HirExprKind::RcAccess { .. }
            | HirExprKind::AddrAccess { .. }
            | HirExprKind::ParFor { .. }
            | HirExprKind::VectorFor { .. } => {
                env.clear();
            }
        }
    }

    fn analyze_place_indices(
        &mut self,
        place: &HirPlace,
        env: &mut HashMap<usize, CopyBackEntry>,
        disjoint: &mut Vec<DisjointFact>,
    ) {
        match &place.kind {
            HirPlaceKind::Local(_) => {}
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::DerefCapture(base) => {
                self.analyze_place_indices(base, env, disjoint);
            }
            HirPlaceKind::Index { base, index } => {
                self.analyze_place_indices(base, env, disjoint);
                self.analyze_expr(index, env, disjoint);
            }
        }
    }

    fn try_make_entry(&self, value: &HirExpr) -> Option<CopyBackEntry> {
        let HirExprKind::Place(src_place) = &value.kind else {
            return None;
        };
        let HirPlaceKind::Index { base, index } = &src_place.kind else {
            return None;
        };
        if self.hir.ty_needs_drop(&value.ty) {
            return None;
        }
        let num_fields = match &value.ty {
            Ty::Struct(sid) => self.hir.structs[*sid].fields.len(),
            Ty::Tuple(elems) => elems.len(),
            _ => return None,
        };
        if num_fields < 2 {
            return None;
        }
        // Skip `@soa` lists (they already scatter column-by-column).
        let is_supported_container = match &base.ty {
            Ty::Array { .. } | Ty::SliceMut(_) => true,
            Ty::Struct(sid) => {
                let s = &self.hir.structs[*sid];
                s.name.starts_with("List__") && s.soa_elem.is_none()
            }
            _ => false,
        };
        if !is_supported_container {
            return None;
        }
        let container = ContainerKey::from_place(base)?;
        let idx = CopyBackIndex::from_expr(index)?;
        let root_local = container.root_local();
        let may_alias_externally = matches!(base.ty, Ty::SliceMut(_))
            || self.f.has_shared_ref_param
            || self.addr_taken_locals.contains(&root_local)
            || ty_can_alias(&self.f.locals[root_local].ty, self.hir);

        Some(CopyBackEntry {
            container,
            index: idx,
            ty: value.ty.clone(),
            dirty_fields: vec![false; num_fields],
            loop_depth: self.loop_depth,
            may_alias_externally,
        })
    }

    fn record_place_write(
        &self,
        place: &HirPlace,
        env: &mut HashMap<usize, CopyBackEntry>,
        disjoint: &[DisjointFact],
    ) {
        let write_root = place_root_local(place);
        let write_container_idx = place_container_index(place);
        let write_whole_container = if write_container_idx.is_none() {
            ContainerKey::from_place(place)
        } else {
            None
        };
        let writes_slice_or_deref = place_touches_slice_or_deref(place);

        // First, check if this write targets an active copy-out local `x` directly.
        if let Some(root_id) = write_root
            && let Some(entry) = env.get_mut(&root_id)
        {
            if let Some(fi) = place_top_field_of_local(place, root_id) {
                if fi < entry.dirty_fields.len() {
                    entry.dirty_fields[fi] = true;
                } else {
                    env.remove(&root_id);
                }
            } else {
                // Whole-local write (`x = ...`) or unanalyzable projection -> invalidate.
                env.remove(&root_id);
            }
        }

        // Next, check invalidations on all remaining entries.
        env.retain(|&lid, entry| {
            // Skip `write_root` if it was a field write on `lid` itself (already marked dirty).
            if write_root == Some(lid) {
                return true;
            }
            // If the write mutates `entry.index`, invalidate.
            if let CopyBackIndex::Local(idx_id) = entry.index
                && write_root == Some(idx_id)
            {
                return false;
            }
            // If `entry` may alias externally and this write touches a slice/deref, invalidate.
            if entry.may_alias_externally && writes_slice_or_deref {
                return false;
            }
            // Check container overlap.
            if let Some((ref w_ckey, w_idx_expr)) = write_container_idx {
                if entry.container == *w_ckey {
                    // Same container: keep only if write index is provably != entry.index.
                    return indices_provably_disjoint_expr(entry.index, w_idx_expr, disjoint);
                }
                if entry.container.has_prefix(w_ckey) || w_ckey.has_prefix(&entry.container) {
                    return false;
                }
            } else if let Some(ref w_ckey) = write_whole_container {
                if entry.container.has_prefix(w_ckey) || w_ckey.has_prefix(&entry.container) {
                    return false;
                }
            } else if let Some(root_id) = write_root {
                // Unstructured place rooted at `root_id` (e.g. `matrix[i][j]`, `DerefCapture`):
                // invalidate if it shares the same root local as `entry.container`.
                if entry.container.root_local() == root_id {
                    return false;
                }
            } else {
                return false;
            }
            true
        });
    }
}

// ---------------------------------------------------------------------------
// In-place copy forwarding safety verifier
// ---------------------------------------------------------------------------

fn place_access_safe_for_forwarding(
    place: &HirPlace,
    is_write: bool,
    fwd_local: usize,
    ckey: &ContainerKey,
    idx: CopyBackIndex,
    disjoint: &mut Vec<DisjointFact>,
    inner_loop_depth: usize,
) -> bool {
    if !place_indices_safe_for_forwarding(
        place,
        fwd_local,
        ckey,
        idx,
        disjoint,
        inner_loop_depth,
    ) {
        return false;
    }

    let root = place_root_local(place);
    if is_write {
        // Index local must never be mutated in between.
        if let CopyBackIndex::Local(idx_id) = idx
            && root == Some(idx_id)
        {
            return false;
        }
        // Only field writes on `fwd_local` are allowed (no whole-local overwrite).
        if root == Some(fwd_local) {
            return place_top_field_of_local(place, fwd_local).is_some();
        }
    } else if root == Some(fwd_local) {
        return true;
    }

    // Any read or write touching `ckey` (or its root local) must be an indexed access
    // `ckey[j]` with `j` provably disjoint from `idx`.
    if let Some((p_ckey, p_idx_expr)) = place_container_index(place) {
        if p_ckey == *ckey {
            return indices_provably_disjoint_expr(idx, p_idx_expr, disjoint);
        }
        if ckey.has_prefix(&p_ckey) || p_ckey.has_prefix(ckey) {
            return false;
        }
        return true;
    }
    if let Some(p_ckey) = ContainerKey::from_place(place) {
        if ckey.has_prefix(&p_ckey) || p_ckey.has_prefix(ckey) {
            return false;
        }
        return true;
    }
    // Unstructured place (e.g. nested index `matrix[i][j]`, `DerefCapture`): reject if it
    // touches `ckey`'s root local or dereferences a capture/slice/pointer.
    if place_touches_slice_or_deref(place) || root == Some(ckey.root_local()) {
        return false;
    }
    true
}

fn place_indices_safe_for_forwarding(
    place: &HirPlace,
    fwd_local: usize,
    ckey: &ContainerKey,
    idx: CopyBackIndex,
    disjoint: &mut Vec<DisjointFact>,
    inner_loop_depth: usize,
) -> bool {
    match &place.kind {
        HirPlaceKind::Local(_) => true,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_indices_safe_for_forwarding(
            base,
            fwd_local,
            ckey,
            idx,
            disjoint,
            inner_loop_depth,
        ),
        HirPlaceKind::Index { base, index } => {
            place_indices_safe_for_forwarding(
                base,
                fwd_local,
                ckey,
                idx,
                disjoint,
                inner_loop_depth,
            ) && expr_safe_for_forwarding(index, fwd_local, ckey, idx, disjoint, inner_loop_depth)
        }
    }
}

fn block_safe_for_forwarding(
    block: &HirBlock,
    fwd_local: usize,
    ckey: &ContainerKey,
    idx: CopyBackIndex,
    disjoint: &mut Vec<DisjointFact>,
    inner_loop_depth: usize,
) -> bool {
    block.stmts.iter().all(|s| {
        stmt_safe_for_forwarding(s, fwd_local, ckey, idx, disjoint, inner_loop_depth)
    }) && block.tail.as_ref().is_none_or(|e| {
        expr_safe_for_forwarding(e, fwd_local, ckey, idx, disjoint, inner_loop_depth)
    })
}

fn stmt_safe_for_forwarding(
    stmt: &HirStmt,
    fwd_local: usize,
    ckey: &ContainerKey,
    idx: CopyBackIndex,
    disjoint: &mut Vec<DisjointFact>,
    inner_loop_depth: usize,
) -> bool {
    match stmt {
        HirStmt::Let { local_id, value } => {
            if *local_id == fwd_local
                || *local_id == ckey.root_local()
                || idx == CopyBackIndex::Local(*local_id)
            {
                return false;
            }
            expr_safe_for_forwarding(value, fwd_local, ckey, idx, disjoint, inner_loop_depth)
        }
        HirStmt::BindBorrow { .. } | HirStmt::Defer(_) | HirStmt::ErrDefer(_) => false,
        HirStmt::Assign { target, value, .. } => {
            expr_safe_for_forwarding(value, fwd_local, ckey, idx, disjoint, inner_loop_depth)
                && place_access_safe_for_forwarding(
                    target,
                    true,
                    fwd_local,
                    ckey,
                    idx,
                    disjoint,
                    inner_loop_depth,
                )
        }
        HirStmt::For {
            var_local,
            start,
            end,
            body,
        } => {
            if *var_local == fwd_local
                || *var_local == ckey.root_local()
                || idx == CopyBackIndex::Local(*var_local)
            {
                return false;
            }
            if !expr_safe_for_forwarding(start, fwd_local, ckey, idx, disjoint, inner_loop_depth)
                || !expr_safe_for_forwarding(end, fwd_local, ckey, idx, disjoint, inner_loop_depth)
            {
                return false;
            }
            let saved_len = disjoint.len();
            if !block_assigns_local(body, *var_local) {
                push_for_disjoint_facts(*var_local, start, end, body, disjoint);
            }
            let ok = block_safe_for_forwarding(
                body,
                fwd_local,
                ckey,
                idx,
                disjoint,
                inner_loop_depth + 1,
            );
            disjoint.truncate(saved_len);
            ok
        }
        HirStmt::While { cond, body } => {
            expr_safe_for_forwarding(cond, fwd_local, ckey, idx, disjoint, inner_loop_depth)
                && block_safe_for_forwarding(
                    body,
                    fwd_local,
                    ckey,
                    idx,
                    disjoint,
                    inner_loop_depth + 1,
                )
        }
        HirStmt::Loop { body } => block_safe_for_forwarding(
            body,
            fwd_local,
            ckey,
            idx,
            disjoint,
            inner_loop_depth + 1,
        ),
        HirStmt::Expr(e) => {
            expr_safe_for_forwarding(e, fwd_local, ckey, idx, disjoint, inner_loop_depth)
        }
    }
}

fn expr_safe_for_forwarding(
    expr: &HirExpr,
    fwd_local: usize,
    ckey: &ContainerKey,
    idx: CopyBackIndex,
    disjoint: &mut Vec<DisjointFact>,
    inner_loop_depth: usize,
) -> bool {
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
        | HirExprKind::CFnPtr(_) => true,
        // `break`/`continue` are safe only when targeting a nested loop inside the forwarded region.
        HirExprKind::Break | HirExprKind::Continue => inner_loop_depth > 0,
        // `return` could skip the copy-back `arr[i] = x`, exposing premature mutations to `arr[i]`.
        HirExprKind::Return(_) => false,
        HirExprKind::Place(p) => place_access_safe_for_forwarding(
            p,
            false,
            fwd_local,
            ckey,
            idx,
            disjoint,
            inner_loop_depth,
        ),
        HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => {
            *id != fwd_local && *id != ckey.root_local() && idx != CopyBackIndex::Local(*id)
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            expr_safe_for_forwarding(lhs, fwd_local, ckey, idx, disjoint, inner_loop_depth)
                && expr_safe_for_forwarding(rhs, fwd_local, ckey, idx, disjoint, inner_loop_depth)
        }
        HirExprKind::Unary { expr: e, .. }
        | HirExprKind::Cast { expr: e, .. }
        | HirExprKind::TryCast { expr: e, .. }
        | HirExprKind::TupleIndex { base: e, .. }
        | HirExprKind::ArrayFilled { value: e, .. } => {
            expr_safe_for_forwarding(e, fwd_local, ckey, idx, disjoint, inner_loop_depth)
        }
        // `?` can early-return before the copy-back.
        HirExprKind::Try { .. } => false,
        HirExprKind::ArrayLit(es)
        | HirExprKind::TupleLit(es)
        | HirExprKind::StructLit { fields: es, .. }
        | HirExprKind::EnumLit { fields: es, .. }
        | HirExprKind::ClosureLit { fields: es, .. } => es
            .iter()
            .all(|e| expr_safe_for_forwarding(e, fwd_local, ckey, idx, disjoint, inner_loop_depth)),
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
            block_safe_for_forwarding(b, fwd_local, ckey, idx, disjoint, inner_loop_depth)
        }
        HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            if !expr_safe_for_forwarding(cond, fwd_local, ckey, idx, disjoint, inner_loop_depth) {
                return false;
            }
            let saved_len = disjoint.len();
            push_cond_disjoint_facts(cond, true, then_block, disjoint);
            let then_ok = block_safe_for_forwarding(
                then_block,
                fwd_local,
                ckey,
                idx,
                disjoint,
                inner_loop_depth,
            );
            disjoint.truncate(saved_len);
            if !then_ok {
                return false;
            }
            if let Some(eb) = else_branch {
                if let HirExprKind::Block(eb_blk) = &eb.kind {
                    push_cond_disjoint_facts(cond, false, eb_blk, disjoint);
                }
                let else_ok =
                    expr_safe_for_forwarding(eb, fwd_local, ckey, idx, disjoint, inner_loop_depth);
                disjoint.truncate(saved_len);
                else_ok
            } else {
                true
            }
        }
        HirExprKind::Match { scrutinee, arms } => {
            expr_safe_for_forwarding(scrutinee, fwd_local, ckey, idx, disjoint, inner_loop_depth)
                && arms.iter().all(|a| {
                    expr_safe_for_forwarding(
                        &a.body,
                        fwd_local,
                        ckey,
                        idx,
                        disjoint,
                        inner_loop_depth,
                    )
                })
        }
        HirExprKind::Call { callee, args } => {
            // Only pure builtins (e.g. `sqrt`, `ctz`, `popcnt`) are allowed inside a forwarded region.
            if !matches!(callee, HirCallee::Builtin(b) if is_pure_builtin(b)) {
                return false;
            }
            args.iter().all(|arg| match arg {
                HirArg::Value(e) => {
                    expr_safe_for_forwarding(e, fwd_local, ckey, idx, disjoint, inner_loop_depth)
                }
                HirArg::Inout(_) => false,
            })
        }
        // Slicing, closures, raw pointers, spawns, and parallel loops conservatively block forwarding.
        HirExprKind::Slice { .. }
        | HirExprKind::BoxClosure { .. }
        | HirExprKind::CallBoxedFn { .. }
        | HirExprKind::ThreadSpawn { .. }
        | HirExprKind::ScopeSpawn { .. }
        | HirExprKind::TaskGroupSpawn { .. }
        | HirExprKind::GuardWithMut { .. }
        | HirExprKind::RcAccess { .. }
        | HirExprKind::AddrAccess { .. }
        | HirExprKind::ParFor { .. }
        | HirExprKind::VectorFor { .. } => false,
    }
}

fn stmts_or_tail_uses_local(stmts: &[HirStmt], tail: Option<&HirExpr>, local_id: usize) -> bool {
    stmts.iter().any(|s| stmt_uses_local(s, local_id))
        || tail.is_some_and(|e| expr_uses_local(e, local_id))
}

fn block_uses_local(block: &HirBlock, local_id: usize) -> bool {
    stmts_or_tail_uses_local(&block.stmts, block.tail.as_deref(), local_id)
}

fn place_uses_local(place: &HirPlace, local_id: usize) -> bool {
    match &place.kind {
        HirPlaceKind::Local(id) => *id == local_id,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_uses_local(base, local_id),
        HirPlaceKind::Index { base, index } => {
            place_uses_local(base, local_id) || expr_uses_local(index, local_id)
        }
    }
}

fn stmt_uses_local(stmt: &HirStmt, local_id: usize) -> bool {
    match stmt {
        HirStmt::Let { local_id: id, value } => {
            *id == local_id || expr_uses_local(value, local_id)
        }
        HirStmt::BindBorrow {
            local_id: id,
            place,
        } => *id == local_id || place_uses_local(place, local_id),
        HirStmt::Assign { target, value, .. } => {
            place_uses_local(target, local_id) || expr_uses_local(value, local_id)
        }
        HirStmt::For {
            var_local,
            start,
            end,
            body,
        } => {
            *var_local == local_id
                || expr_uses_local(start, local_id)
                || expr_uses_local(end, local_id)
                || block_uses_local(body, local_id)
        }
        HirStmt::While { cond, body } => {
            expr_uses_local(cond, local_id) || block_uses_local(body, local_id)
        }
        HirStmt::Loop { body } | HirStmt::Defer(body) | HirStmt::ErrDefer(body) => {
            block_uses_local(body, local_id)
        }
        HirStmt::Expr(e) => expr_uses_local(e, local_id),
    }
}

fn expr_uses_local(expr: &HirExpr, local_id: usize) -> bool {
    match &expr.kind {
        HirExprKind::Place(p) => place_uses_local(p, local_id),
        HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => *id == local_id,
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_uses_local(b, local_id),
        HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            expr_uses_local(cond, local_id)
                || block_uses_local(then_block, local_id)
                || else_branch
                    .as_ref()
                    .is_some_and(|e| expr_uses_local(e, local_id))
        }
        HirExprKind::Match { scrutinee, arms } => {
            expr_uses_local(scrutinee, local_id)
                || arms.iter().any(|a| expr_uses_local(&a.body, local_id))
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            expr_uses_local(lhs, local_id) || expr_uses_local(rhs, local_id)
        }
        HirExprKind::Unary { expr: e, .. }
        | HirExprKind::Cast { expr: e, .. }
        | HirExprKind::TryCast { expr: e, .. }
        | HirExprKind::Try { expr: e, .. }
        | HirExprKind::TupleIndex { base: e, .. }
        | HirExprKind::ArrayFilled { value: e, .. }
        | HirExprKind::BoxClosure {
            closure_expr: e, ..
        } => expr_uses_local(e, local_id),
        HirExprKind::Slice { base, start, end } => {
            expr_uses_local(base, local_id)
                || start.as_ref().is_some_and(|e| expr_uses_local(e, local_id))
                || end.as_ref().is_some_and(|e| expr_uses_local(e, local_id))
        }
        HirExprKind::ArrayLit(es)
        | HirExprKind::TupleLit(es)
        | HirExprKind::StructLit { fields: es, .. }
        | HirExprKind::EnumLit { fields: es, .. }
        | HirExprKind::ClosureLit { fields: es, .. } => {
            es.iter().any(|e| expr_uses_local(e, local_id))
        }
        HirExprKind::Call { args, .. } => args.iter().any(|a| match a {
            HirArg::Value(e) => expr_uses_local(e, local_id),
            HirArg::Inout(p) => place_uses_local(p, local_id),
        }),
        HirExprKind::Return(opt) => opt.as_ref().is_some_and(|e| expr_uses_local(e, local_id)),
        HirExprKind::CallBoxedFn { callee, args } => {
            expr_uses_local(callee, local_id) || args.iter().any(|a| expr_uses_local(a, local_id))
        }
        HirExprKind::ThreadSpawn { closure_expr, .. } => expr_uses_local(closure_expr, local_id),
        HirExprKind::ScopeSpawn {
            scope_expr,
            closure_expr,
            ..
        } => expr_uses_local(scope_expr, local_id) || expr_uses_local(closure_expr, local_id),
        HirExprKind::TaskGroupSpawn {
            group_expr,
            closure_expr,
            ..
        } => expr_uses_local(group_expr, local_id) || expr_uses_local(closure_expr, local_id),
        HirExprKind::GuardWithMut {
            guard_expr,
            closure_expr,
            ..
        } => expr_uses_local(guard_expr, local_id) || expr_uses_local(closure_expr, local_id),
        HirExprKind::RcAccess {
            rc_expr,
            closure_expr,
            ..
        } => expr_uses_local(rc_expr, local_id) || expr_uses_local(closure_expr, local_id),
        HirExprKind::AddrAccess {
            addr_expr,
            closure_expr,
            ..
        } => expr_uses_local(addr_expr, local_id) || expr_uses_local(closure_expr, local_id),
        HirExprKind::ParFor {
            start,
            end,
            grain,
            env_fields,
            reduce_init,
            ..
        } => {
            expr_uses_local(start, local_id)
                || expr_uses_local(end, local_id)
                || grain.as_ref().is_some_and(|g| expr_uses_local(g, local_id))
                || env_fields.iter().any(|f| expr_uses_local(f, local_id))
                || reduce_init
                    .as_ref()
                    .is_some_and(|r| expr_uses_local(r, local_id))
        }
        HirExprKind::VectorFor {
            start, end, body, ..
        } => {
            expr_uses_local(start, local_id)
                || expr_uses_local(end, local_id)
                || block_uses_local(body, local_id)
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn extract_local_copy_src(value: &HirExpr) -> Option<usize> {
    match &value.kind {
        HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(id),
            ..
        })
        | HirExprKind::MoveLocal(id) => Some(*id),
        _ => None,
    }
}

fn invalidate_local(env: &mut HashMap<usize, CopyBackEntry>, local_id: usize) {
    env.remove(&local_id);
    env.retain(|_, e| {
        e.container.root_local() != local_id && e.index != CopyBackIndex::Local(local_id)
    });
}

fn merge_branch_envs(
    out: &mut HashMap<usize, CopyBackEntry>,
    branches: &[HashMap<usize, CopyBackEntry>],
) {
    let Some((first, rest)) = branches.split_first() else {
        out.clear();
        return;
    };
    let mut merged = HashMap::new();
    for (&lid, entry) in first {
        let mut combined = entry.clone();
        let mut alive_in_all = true;
        for other in rest {
            let Some(oe) = other.get(&lid) else {
                alive_in_all = false;
                break;
            };
            if oe.container != combined.container
                || oe.index != combined.index
                || oe.ty != combined.ty
                || oe.dirty_fields.len() != combined.dirty_fields.len()
            {
                alive_in_all = false;
                break;
            }
            for (d, &od) in combined.dirty_fields.iter_mut().zip(&oe.dirty_fields) {
                *d |= od;
            }
        }
        if alive_in_all {
            merged.insert(lid, combined);
        }
    }
    *out = merged;
}

fn indices_provably_disjoint_keys(
    a: CopyBackIndex,
    b: CopyBackIndex,
    disjoint: &[DisjointFact],
) -> bool {
    match (a, b) {
        (CopyBackIndex::Const(x), CopyBackIndex::Const(y)) => x != y,
        (CopyBackIndex::Local(x), CopyBackIndex::Local(y)) => {
            x != y
                && disjoint.iter().any(|f| {
                    matches!(
                        *f,
                        DisjointFact::NotEqLocals(u, v) if (u == x && v == y) || (u == y && v == x)
                    )
                })
        }
        (CopyBackIndex::Const(k), CopyBackIndex::Local(v))
        | (CopyBackIndex::Local(v), CopyBackIndex::Const(k)) => disjoint.iter().any(|f| match *f {
            DisjointFact::LocalGeConst(x, c) if x == v => k < c,
            DisjointFact::LocalLtConst(x, c) if x == v => k >= c,
            _ => false,
        }),
    }
}

fn indices_provably_disjoint_expr(
    entry_idx: CopyBackIndex,
    write_idx_expr: &HirExpr,
    disjoint: &[DisjointFact],
) -> bool {
    if let Some(w_key) = CopyBackIndex::from_expr(write_idx_expr) {
        return indices_provably_disjoint_keys(entry_idx, w_key, disjoint);
    }
    // `i + 1` or `1 + i` is never equal to `i` in two's-complement arithmetic.
    if let CopyBackIndex::Local(i) = entry_idx
        && is_local_plus_one(write_idx_expr, i)
    {
        return true;
    }
    false
}

fn is_local_plus_one(expr: &HirExpr, local_id: usize) -> bool {
    let HirExprKind::Binary {
        op: BinOp::Add,
        lhs,
        rhs,
    } = &expr.kind
    else {
        return false;
    };
    let is_local = |e: &HirExpr| {
        matches!(
            &e.kind,
            HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(id),
                ..
            }) if *id == local_id
        )
    };
    let is_one = |e: &HirExpr| matches!(e.kind, HirExprKind::IntLit(1) | HirExprKind::UsizeLit(1));
    (is_local(lhs) && is_one(rhs)) || (is_one(lhs) && is_local(rhs))
}

fn extract_local_plus_one(expr: &HirExpr) -> Option<usize> {
    let HirExprKind::Binary {
        op: BinOp::Add,
        lhs,
        rhs,
    } = &expr.kind
    else {
        return None;
    };
    let as_local = |e: &HirExpr| match &e.kind {
        HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(id),
            ..
        }) => Some(*id),
        _ => None,
    };
    let is_one = |e: &HirExpr| matches!(e.kind, HirExprKind::IntLit(1) | HirExprKind::UsizeLit(1));
    if let Some(id) = as_local(lhs)
        && is_one(rhs)
    {
        return Some(id);
    }
    if let Some(id) = as_local(rhs)
        && is_one(lhs)
    {
        return Some(id);
    }
    None
}

fn push_for_disjoint_facts(
    var_local: usize,
    start: &HirExpr,
    end: &HirExpr,
    body: &HirBlock,
    disjoint: &mut Vec<DisjointFact>,
) {
    // `for j in (i + 1)..end`: for any signed/unsigned integer `i` and any `end`,
    // if `i < MAX` then `j >= i + 1 > i`, and if `i == MAX` then `j < end <= MAX == i`.
    // In both cases `j != i` holds on every iteration provided `i` is not reassigned in `body`.
    if let Some(i) = extract_local_plus_one(start)
        && i != var_local
        && !block_assigns_local(body, i)
    {
        disjoint.push(DisjointFact::NotEqLocals(var_local, i));
    }
    // `for j in start..i`: loop condition guarantees `j < i` on every iteration.
    if let HirExprKind::Place(HirPlace {
        kind: HirPlaceKind::Local(i),
        ..
    }) = &end.kind
        && *i != var_local
        && !block_assigns_local(body, *i)
    {
        disjoint.push(DisjointFact::NotEqLocals(var_local, *i));
    }
    match start.kind {
        HirExprKind::IntLit(s) if s >= 0 => {
            disjoint.push(DisjointFact::LocalGeConst(var_local, s as u64));
        }
        HirExprKind::UsizeLit(s) => {
            disjoint.push(DisjointFact::LocalGeConst(var_local, s));
        }
        _ => {}
    }
    match end.kind {
        HirExprKind::IntLit(e) if e >= 0 => {
            disjoint.push(DisjointFact::LocalLtConst(var_local, e as u64));
        }
        HirExprKind::UsizeLit(e) => {
            disjoint.push(DisjointFact::LocalLtConst(var_local, e));
        }
        _ => {}
    }
}

fn push_cond_disjoint_facts(
    cond: &HirExpr,
    truth: bool,
    branch_block: &HirBlock,
    disjoint: &mut Vec<DisjointFact>,
) {
    let HirExprKind::Binary { op, lhs, rhs } = &cond.kind else {
        return;
    };
    let is_neq = if truth {
        matches!(op, BinOp::Ne | BinOp::Lt | BinOp::Gt)
    } else {
        matches!(op, BinOp::Eq)
    };
    if !is_neq {
        return;
    }
    if let (
        HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(a),
            ..
        }),
        HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(b),
            ..
        }),
    ) = (&lhs.kind, &rhs.kind)
        && a != b
        && !block_assigns_local(branch_block, *a)
        && !block_assigns_local(branch_block, *b)
    {
        disjoint.push(DisjointFact::NotEqLocals(*a, *b));
    }
}

fn place_root_local(place: &HirPlace) -> Option<usize> {
    match &place.kind {
        HirPlaceKind::Local(id) => Some(*id),
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::Index { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_root_local(base),
    }
}

fn place_top_field_of_local(place: &HirPlace, local_id: usize) -> Option<usize> {
    match &place.kind {
        HirPlaceKind::Field { base, field_idx } => {
            if matches!(base.kind, HirPlaceKind::Local(id) if id == local_id) {
                Some(*field_idx)
            } else {
                place_top_field_of_local(base, local_id)
            }
        }
        HirPlaceKind::TupleIndex { base, index } => {
            if matches!(base.kind, HirPlaceKind::Local(id) if id == local_id) {
                Some(*index)
            } else {
                place_top_field_of_local(base, local_id)
            }
        }
        HirPlaceKind::Index { base, .. } | HirPlaceKind::DerefCapture(base) => {
            place_top_field_of_local(base, local_id)
        }
        HirPlaceKind::Local(_) => None,
    }
}

fn place_container_index<'a>(place: &'a HirPlace) -> Option<(ContainerKey, &'a HirExpr)> {
    match &place.kind {
        HirPlaceKind::Index { base, index } => {
            ContainerKey::from_place(base).map(|ck| (ck, index.as_ref()))
        }
        HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } => {
            place_container_index(base)
        }
        HirPlaceKind::Local(_) | HirPlaceKind::DerefCapture(_) => None,
    }
}

fn place_touches_slice_or_deref(place: &HirPlace) -> bool {
    if matches!(place.ty, Ty::SliceMut(_) | Ty::Ptr(_)) {
        return true;
    }
    match &place.kind {
        HirPlaceKind::DerefCapture(_) => true,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::Index { base, .. } => place_touches_slice_or_deref(base),
        HirPlaceKind::Local(_) => false,
    }
}

fn is_pure_builtin(b: &Builtin) -> bool {
    matches!(
        b,
        Builtin::Sqrt
            | Builtin::Assert
            | Builtin::Abort
            | Builtin::CtzU32
            | Builtin::PopcntU32
            | Builtin::MemSizeOf(_)
            | Builtin::MemAlignOf(_)
            | Builtin::TyIsCopy(_)
            | Builtin::TySortKind(_)
            | Builtin::SortKeyEncode(_)
            | Builtin::SortDispatchEnabled
            | Builtin::BitAndU64
            | Builtin::BitOrU64
            | Builtin::BitXorU64
            | Builtin::BitShlU64
            | Builtin::BitShrU64
            | Builtin::WrappingMulU64
            | Builtin::WrappingAddU64
            | Builtin::BitAndU8
            | Builtin::BitOrU8
            | Builtin::BitShlU8
            | Builtin::BitShrU8
            | Builtin::BitAndBool
            | Builtin::BitOrBool
            | Builtin::BoolToU8
            | Builtin::HashSeed
            | Builtin::FoldedMulU64
            | Builtin::SimdHasAvx2
            | Builtin::SimdMatchU8x16
    )
}

fn block_assigns_local(block: &HirBlock, local_id: usize) -> bool {
    block.stmts.iter().any(|s| stmt_assigns_local(s, local_id))
        || block
            .tail
            .as_ref()
            .is_some_and(|e| expr_assigns_local(e, local_id))
}

fn stmt_assigns_local(stmt: &HirStmt, local_id: usize) -> bool {
    match stmt {
        HirStmt::Let { local_id: id, value } => {
            *id == local_id || expr_assigns_local(value, local_id)
        }
        HirStmt::BindBorrow {
            local_id: id,
            place,
        } => *id == local_id || place_root_local(place) == Some(local_id),
        HirStmt::Assign { target, value, .. } => {
            place_root_local(target) == Some(local_id)
                || place_indices_assign_local(target, local_id)
                || expr_assigns_local(value, local_id)
        }
        HirStmt::For {
            var_local,
            start,
            end,
            body,
        } => {
            *var_local == local_id
                || expr_assigns_local(start, local_id)
                || expr_assigns_local(end, local_id)
                || block_assigns_local(body, local_id)
        }
        HirStmt::While { cond, body } => {
            expr_assigns_local(cond, local_id) || block_assigns_local(body, local_id)
        }
        HirStmt::Loop { body } | HirStmt::Defer(body) | HirStmt::ErrDefer(body) => {
            block_assigns_local(body, local_id)
        }
        HirStmt::Expr(e) => expr_assigns_local(e, local_id),
    }
}

fn place_indices_assign_local(place: &HirPlace, local_id: usize) -> bool {
    match &place.kind {
        HirPlaceKind::Local(_) => false,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_indices_assign_local(base, local_id),
        HirPlaceKind::Index { base, index } => {
            place_indices_assign_local(base, local_id) || expr_assigns_local(index, local_id)
        }
    }
}

fn expr_assigns_local(expr: &HirExpr, local_id: usize) -> bool {
    match &expr.kind {
        HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => *id == local_id,
        HirExprKind::Place(p) => place_indices_assign_local(p, local_id),
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_assigns_local(b, local_id),
        HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            expr_assigns_local(cond, local_id)
                || block_assigns_local(then_block, local_id)
                || else_branch
                    .as_ref()
                    .is_some_and(|e| expr_assigns_local(e, local_id))
        }
        HirExprKind::Match { scrutinee, arms } => {
            expr_assigns_local(scrutinee, local_id)
                || arms.iter().any(|a| expr_assigns_local(&a.body, local_id))
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            expr_assigns_local(lhs, local_id) || expr_assigns_local(rhs, local_id)
        }
        HirExprKind::Unary { expr: e, .. }
        | HirExprKind::Cast { expr: e, .. }
        | HirExprKind::TryCast { expr: e, .. }
        | HirExprKind::Try { expr: e, .. }
        | HirExprKind::TupleIndex { base: e, .. }
        | HirExprKind::ArrayFilled { value: e, .. }
        | HirExprKind::BoxClosure {
            closure_expr: e, ..
        } => expr_assigns_local(e, local_id),
        HirExprKind::Slice { base, start, end } => {
            expr_assigns_local(base, local_id)
                || start.as_ref().is_some_and(|e| expr_assigns_local(e, local_id))
                || end.as_ref().is_some_and(|e| expr_assigns_local(e, local_id))
        }
        HirExprKind::ArrayLit(es)
        | HirExprKind::TupleLit(es)
        | HirExprKind::StructLit { fields: es, .. }
        | HirExprKind::EnumLit { fields: es, .. }
        | HirExprKind::ClosureLit { fields: es, .. } => {
            es.iter().any(|e| expr_assigns_local(e, local_id))
        }
        HirExprKind::Call { args, .. } => args.iter().any(|a| match a {
            HirArg::Value(e) => expr_assigns_local(e, local_id),
            HirArg::Inout(p) => {
                place_root_local(p) == Some(local_id) || place_indices_assign_local(p, local_id)
            }
        }),
        HirExprKind::Return(opt) => opt.as_ref().is_some_and(|e| expr_assigns_local(e, local_id)),
        HirExprKind::CallBoxedFn { .. }
        | HirExprKind::ThreadSpawn { .. }
        | HirExprKind::ScopeSpawn { .. }
        | HirExprKind::TaskGroupSpawn { .. }
        | HirExprKind::GuardWithMut { .. }
        | HirExprKind::RcAccess { .. }
        | HirExprKind::AddrAccess { .. }
        | HirExprKind::ParFor { .. }
        | HirExprKind::VectorFor { .. } => true,
        _ => false,
    }
}

fn collect_addr_taken_block(block: &HirBlock, out: &mut HashSet<usize>) {
    for stmt in &block.stmts {
        collect_addr_taken_stmt(stmt, out);
    }
    if let Some(tail) = &block.tail {
        collect_addr_taken_expr(tail, out);
    }
}

fn collect_addr_taken_stmt(stmt: &HirStmt, out: &mut HashSet<usize>) {
    match stmt {
        HirStmt::Let { value, .. } | HirStmt::Expr(value) => collect_addr_taken_expr(value, out),
        HirStmt::BindBorrow { place, .. } => {
            if let Some(r) = place_root_local(place) {
                out.insert(r);
            }
            collect_addr_taken_place_indices(place, out);
        }
        HirStmt::Assign { target, value, .. } => {
            collect_addr_taken_place_indices(target, out);
            collect_addr_taken_expr(value, out);
        }
        HirStmt::For {
            start, end, body, ..
        } => {
            collect_addr_taken_expr(start, out);
            collect_addr_taken_expr(end, out);
            collect_addr_taken_block(body, out);
        }
        HirStmt::While { cond, body } => {
            collect_addr_taken_expr(cond, out);
            collect_addr_taken_block(body, out);
        }
        HirStmt::Loop { body } | HirStmt::Defer(body) | HirStmt::ErrDefer(body) => {
            collect_addr_taken_block(body, out);
        }
    }
}

fn collect_addr_taken_place_indices(place: &HirPlace, out: &mut HashSet<usize>) {
    match &place.kind {
        HirPlaceKind::Local(_) => {}
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => collect_addr_taken_place_indices(base, out),
        HirPlaceKind::Index { base, index } => {
            collect_addr_taken_place_indices(base, out);
            collect_addr_taken_expr(index, out);
        }
    }
}

fn collect_addr_taken_expr(expr: &HirExpr, out: &mut HashSet<usize>) {
    match &expr.kind {
        HirExprKind::AddrOfLocal(id) => {
            out.insert(*id);
        }
        HirExprKind::Place(p) => collect_addr_taken_place_indices(p, out),
        HirExprKind::Slice { base, start, end } => {
            if let HirExprKind::Place(p) = &base.kind
                && let Some(r) = place_root_local(p)
            {
                out.insert(r);
            }
            collect_addr_taken_expr(base, out);
            if let Some(s) = start {
                collect_addr_taken_expr(s, out);
            }
            if let Some(e) = end {
                collect_addr_taken_expr(e, out);
            }
        }
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => collect_addr_taken_block(b, out),
        HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            collect_addr_taken_expr(cond, out);
            collect_addr_taken_block(then_block, out);
            if let Some(eb) = else_branch {
                collect_addr_taken_expr(eb, out);
            }
        }
        HirExprKind::Match { scrutinee, arms } => {
            collect_addr_taken_expr(scrutinee, out);
            for a in arms {
                collect_addr_taken_expr(&a.body, out);
            }
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            collect_addr_taken_expr(lhs, out);
            collect_addr_taken_expr(rhs, out);
        }
        HirExprKind::Unary { expr: e, .. }
        | HirExprKind::Cast { expr: e, .. }
        | HirExprKind::TryCast { expr: e, .. }
        | HirExprKind::Try { expr: e, .. }
        | HirExprKind::TupleIndex { base: e, .. }
        | HirExprKind::ArrayFilled { value: e, .. }
        | HirExprKind::BoxClosure {
            closure_expr: e, ..
        } => collect_addr_taken_expr(e, out),
        HirExprKind::ArrayLit(es)
        | HirExprKind::TupleLit(es)
        | HirExprKind::StructLit { fields: es, .. }
        | HirExprKind::EnumLit { fields: es, .. }
        | HirExprKind::ClosureLit { fields: es, .. } => {
            for e in es {
                collect_addr_taken_expr(e, out);
            }
        }
        HirExprKind::Call { callee, args } => {
            let takes_ptr = matches!(
                callee,
                HirCallee::Builtin(
                    Builtin::PtrOf(_)
                        | Builtin::SyncAddrOf(_)
                        | Builtin::SliceRawPtr(_)
                        | Builtin::SliceMutRawPtr(_)
                        | Builtin::SlicePtr(_)
                        | Builtin::SliceMutPtr(_)
                )
            );
            for a in args {
                match a {
                    HirArg::Value(e) => {
                        if takes_ptr
                            && let HirExprKind::Place(p) = &e.kind
                            && let Some(r) = place_root_local(p)
                        {
                            out.insert(r);
                        }
                        collect_addr_taken_expr(e, out);
                    }
                    HirArg::Inout(p) => {
                        if takes_ptr
                            && let Some(r) = place_root_local(p)
                        {
                            out.insert(r);
                        }
                        collect_addr_taken_place_indices(p, out);
                    }
                }
            }
        }
        HirExprKind::Return(opt) => {
            if let Some(e) = opt {
                collect_addr_taken_expr(e, out);
            }
        }
        HirExprKind::CallBoxedFn { callee, args } => {
            collect_addr_taken_expr(callee, out);
            for a in args {
                collect_addr_taken_expr(a, out);
            }
        }
        HirExprKind::ThreadSpawn { closure_expr, .. } => {
            collect_addr_taken_expr(closure_expr, out);
        }
        HirExprKind::ScopeSpawn {
            scope_expr,
            closure_expr,
            ..
        } => {
            collect_addr_taken_expr(scope_expr, out);
            collect_addr_taken_expr(closure_expr, out);
        }
        HirExprKind::TaskGroupSpawn {
            group_expr,
            closure_expr,
            ..
        } => {
            collect_addr_taken_expr(group_expr, out);
            collect_addr_taken_expr(closure_expr, out);
        }
        HirExprKind::GuardWithMut {
            guard_expr,
            closure_expr,
            ..
        } => {
            collect_addr_taken_expr(guard_expr, out);
            collect_addr_taken_expr(closure_expr, out);
        }
        HirExprKind::RcAccess {
            rc_expr,
            closure_expr,
            ..
        } => {
            collect_addr_taken_expr(rc_expr, out);
            collect_addr_taken_expr(closure_expr, out);
        }
        HirExprKind::AddrAccess {
            addr_expr,
            closure_expr,
            ..
        } => {
            collect_addr_taken_expr(addr_expr, out);
            collect_addr_taken_expr(closure_expr, out);
        }
        HirExprKind::ParFor {
            start,
            end,
            grain,
            env_fields,
            reduce_init,
            ..
        } => {
            collect_addr_taken_expr(start, out);
            collect_addr_taken_expr(end, out);
            if let Some(g) = grain {
                collect_addr_taken_expr(g, out);
            }
            for f in env_fields {
                collect_addr_taken_expr(f, out);
            }
            if let Some(r) = reduce_init {
                collect_addr_taken_expr(r, out);
            }
        }
        HirExprKind::VectorFor {
            start, end, body, ..
        } => {
            collect_addr_taken_expr(start, out);
            collect_addr_taken_expr(end, out);
            collect_addr_taken_block(body, out);
        }
        _ => {}
    }
}
