use std::collections::{HashMap, HashSet};

use ks_syntax::{ArgMark, BinOp, Block, Expr, ExprKind, Stmt, StmtKind};

use crate::hir::*;

use crate::check::modules::PRELUDE_MOD;
use crate::check::{err, FnChecker, SemaError};

#[derive(Clone)]
pub(in crate::check) struct DisjointWriteInfo;

impl<'a, 'm> FnChecker<'a, 'm> {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::check) fn analyze_par_block(
        &self,
        block: &Block,
        loop_var: Option<&str>,
        inner_loop_depth: usize,
        outer_locals: &HashMap<String, (usize, Ty, bool)>,
        local_bound: &mut HashSet<String>,
        inner_bounds: &mut HashMap<String, Expr>,
        written_outer: &mut HashMap<String, DisjointWriteInfo>,
        read_outer: &mut HashSet<String>,
    ) -> Result<(), SemaError> {
        let mut inner_local = local_bound.clone();
        for s in &block.stmts {
            self.analyze_par_stmt(
                s,
                loop_var,
                inner_loop_depth,
                outer_locals,
                &mut inner_local,
                inner_bounds,
                written_outer,
                read_outer,
            )?;
        }
        if let Some(t) = &block.tail {
            self.analyze_par_expr(
                t,
                loop_var,
                inner_loop_depth,
                outer_locals,
                &inner_local,
                inner_bounds,
                written_outer,
                read_outer,
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn analyze_par_stmt(
        &self,
        stmt: &Stmt,
        loop_var: Option<&str>,
        inner_loop_depth: usize,
        outer_locals: &HashMap<String, (usize, Ty, bool)>,
        local_bound: &mut HashSet<String>,
        inner_bounds: &mut HashMap<String, Expr>,
        written_outer: &mut HashMap<String, DisjointWriteInfo>,
        read_outer: &mut HashSet<String>,
    ) -> Result<(), SemaError> {
        match &stmt.kind {
            StmtKind::Binding { name, value, .. } => {
                self.analyze_par_expr(
                    value,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                local_bound.insert(name.clone());
            }
            StmtKind::TupleBinding { names, value, .. } => {
                self.analyze_par_expr(
                    value,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                for n in names {
                    local_bound.insert(n.clone());
                }
            }
            StmtKind::Assign { target, value, .. } => {
                self.analyze_par_expr(
                    value,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                let root = expr_root_ident(target);
                if let Some(rname) = root {
                    if local_bound.contains(rname) {
                        // Iteration-local write: check any index expressions inside target.
                        self.analyze_par_expr(
                            target,
                            loop_var,
                            inner_loop_depth,
                            outer_locals,
                            local_bound,
                            inner_bounds,
                            written_outer,
                            read_outer,
                        )?;
                    } else if let Some((_, oty, omut)) = outer_locals.get(rname) {
                        // Outer variable write: MUST be proven disjoint indexed write!
                        if let ExprKind::Index { base, index } = &target.kind
                            && matches!(&base.kind, ExprKind::Ident(b) if b == rname)
                        {
                            if !*omut && !matches!(oty, Ty::SliceMut(_)) {
                                return Err(err(
                                    format!(
                                        "par for error: cannot write to immutable outer `{rname}`"
                                    ),
                                    stmt.span,
                                ));
                            }
                            let Some(lv) = loop_var else {
                                return Err(err(
                                    format!(
                                        "par for error: cannot write to outer `{rname}` inside element `par for`; use index range `par for i in 0..n`"
                                    ),
                                    stmt.span,
                                ));
                            };
                            if !is_disjoint_index(index, lv, inner_bounds) {
                                return Err(err(
                                    format!(
                                        "par for error: cannot prove index into `{rname}` is disjoint across iterations (use `{rname}[{lv}]` or `{rname}[{lv} * stride + j]`)"
                                    ),
                                    index.span,
                                ));
                            }
                            self.analyze_par_expr(
                                index,
                                loop_var,
                                inner_loop_depth,
                                outer_locals,
                                local_bound,
                                inner_bounds,
                                written_outer,
                                read_outer,
                            )?;
                            written_outer.insert(
                                rname.to_string(),
                                DisjointWriteInfo,
                            );
                        } else {
                            return Err(err(
                                format!(
                                    "par for error: cannot mutate outer variable `{rname}` inside `par for`; use `reduce(+: init)` for reductions or `Atomic*`/`Mutex[T]`"
                                ),
                                stmt.span,
                            ));
                        }
                    }
                }
            }
            StmtKind::For {
                var,
                start,
                end,
                body,
            } => {
                self.analyze_par_expr(
                    start,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_expr(
                    end,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                let mut inner_l = local_bound.clone();
                inner_l.insert(var.clone());
                let prev = if is_zero_lit(start) {
                    inner_bounds.insert(var.clone(), end.clone())
                } else {
                    None
                };
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    &mut inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                if is_zero_lit(start) {
                    if let Some(p) = prev {
                        inner_bounds.insert(var.clone(), p);
                    } else {
                        inner_bounds.remove(var);
                    }
                }
            }
            StmtKind::ForIter {
                bindings,
                iter,
                body,
                ..
            } => {
                self.analyze_par_expr(
                    iter,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                let mut inner_l = local_bound.clone();
                for b in bindings {
                    inner_l.insert(b.clone());
                }
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    &mut inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            StmtKind::While { cond, body } => {
                self.analyze_par_expr(
                    cond,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            StmtKind::Loop { body } => {
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            StmtKind::Defer(b) | StmtKind::ErrDefer(b) => {
                self.analyze_par_block(
                    b,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            StmtKind::Expr(e) => {
                self.analyze_par_expr(
                    e,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn analyze_par_expr(
        &self,
        expr: &Expr,
        loop_var: Option<&str>,
        inner_loop_depth: usize,
        outer_locals: &HashMap<String, (usize, Ty, bool)>,
        local_bound: &HashSet<String>,
        inner_bounds: &mut HashMap<String, Expr>,
        written_outer: &mut HashMap<String, DisjointWriteInfo>,
        read_outer: &mut HashSet<String>,
    ) -> Result<(), SemaError> {
        match &expr.kind {
            ExprKind::Return(_) => {
                return Err(err(
                    "par for error: `return` is not allowed inside `par for`",
                    expr.span,
                ));
            }
            ExprKind::Try(_) => {
                return Err(err(
                    "par for error: `?` is not allowed inside `par for`",
                    expr.span,
                ));
            }
            ExprKind::Break => {
                if inner_loop_depth == 0 {
                    return Err(err(
                        "par for error: `break` is not allowed to exit a `par for` loop",
                        expr.span,
                    ));
                }
            }
            ExprKind::Ident(n) => {
                if !local_bound.contains(n) && outer_locals.contains_key(n) {
                    read_outer.insert(n.clone());
                }
            }
            ExprKind::Call { args, .. } => {
                for a in args {
                    if a.mark == ArgMark::Inout
                        && let Some(rn) = expr_root_ident(&a.expr)
                        && !local_bound.contains(rn)
                        && outer_locals.contains_key(rn)
                    {
                        return Err(err(
                            format!(
                                "par for error: cannot pass outer variable `&{rn}` as `inout` inside `par for`"
                            ),
                            a.span,
                        ));
                    }
                    self.analyze_par_expr(
                        &a.expr,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::MethodCall {
                base, method, args, ..
            } => {
                if let Some(rn) = expr_root_ident(base)
                    && !local_bound.contains(rn)
                    && let Some((_, oty, _)) = outer_locals.get(rn)
                {
                    // Reject mutating (`inout self`) methods on outer containers (e.g. `push`, `set`, `insert`).
                    let is_sync_interior = matches!(
                        oty,
                        Ty::Struct(sid) if self.mono.struct_origin[*sid].0 == PRELUDE_MOD
                            && matches!(
                                self.mono.struct_origin[*sid].1.as_str(),
                                "AtomicI64" | "AtomicU64" | "AtomicUsize" | "AtomicBool" | "AtomicPtr" | "Mutex" | "RwLock"
                            )
                    );
                    if !is_sync_interior
                        && matches!(
                            method.as_str(),
                            "push"
                                | "pop"
                                | "set"
                                | "insert"
                                | "remove"
                                | "clear"
                                | "push_slice"
                                | "push_str"
                                | "push_char"
                                | "push_byte"
                                | "sort"
                                | "sort_by"
                                | "retain"
                                | "swap"
                                | "update"
                                | "reserve"
                        )
                    {
                        return Err(err(
                            format!(
                                "par for error: cannot call mutating method `.{method}()` on outer variable `{rn}` inside `par for`; wrap in `Mutex[T]` or write to disjoint indices"
                            ),
                            expr.span,
                        ));
                    }
                }
                self.analyze_par_expr(
                    base,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                for a in args {
                    if a.mark == ArgMark::Inout
                        && let Some(rn) = expr_root_ident(&a.expr)
                        && !local_bound.contains(rn)
                        && outer_locals.contains_key(rn)
                    {
                        return Err(err(
                            format!(
                                "par for error: cannot pass outer variable `&{rn}` as `inout` inside `par for`"
                            ),
                            a.span,
                        ));
                    }
                    self.analyze_par_expr(
                        &a.expr,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::Index { base, index } => {
                self.analyze_par_expr(
                    base,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_expr(
                    index,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::Slice { base, start, end } => {
                self.analyze_par_expr(
                    base,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                if let Some(s) = start {
                    self.analyze_par_expr(
                        s,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
                if let Some(e) = end {
                    self.analyze_par_expr(
                        e,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Unary { expr: base, .. }
            | ExprKind::Move(base) => {
                self.analyze_par_expr(
                    base,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                self.analyze_par_expr(
                    lhs,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_expr(
                    rhs,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::ArrayLit(es) | ExprKind::TupleLit(es) => {
                for e in es {
                    self.analyze_par_expr(
                        e,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::StructLit { fields, .. } => {
                for f in fields {
                    self.analyze_par_expr(
                        &f.value,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.analyze_par_expr(
                    cond,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_block(
                    then_block,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    &mut local_bound.clone(),
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                if let Some(eb) = else_branch {
                    self.analyze_par_expr(
                        eb,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.analyze_par_expr(
                    scrutinee,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                for arm in arms {
                    let mut inner_l = local_bound.clone();
                    collect_pat_idents(&arm.pattern, &mut inner_l);
                    self.analyze_par_expr(
                        &arm.body,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        &inner_l,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::Block(b)
            | ExprKind::Unsafe(b)
            | ExprKind::Relaxed(b)
            | ExprKind::Comptime(b) => {
                self.analyze_par_block(
                    b,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    &mut local_bound.clone(),
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::Closure {
                captures,
                params,
                body,
                ..
            } => {
                for c in captures {
                    if !local_bound.contains(&c.name) && outer_locals.contains_key(&c.name) {
                        if c.mode == ks_syntax::CaptureMode::Inout {
                            return Err(err(
                                format!(
                                    "par for error: cannot mutably capture `&{}` inside `par for`",
                                    c.name
                                ),
                                c.span,
                            ));
                        }
                        read_outer.insert(c.name.clone());
                    }
                }
                let mut inner_l = local_bound.clone();
                for p in params {
                    inner_l.insert(p.name.clone());
                }
                self.analyze_par_expr(
                    body,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    &inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::FStr(parts) => {
                for p in parts {
                    if let ks_syntax::FStrPart::Placeholder { expr: pe, .. } = p {
                        self.analyze_par_expr(
                            pe,
                            loop_var,
                            inner_loop_depth,
                            outer_locals,
                            local_bound,
                            inner_bounds,
                            written_outer,
                            read_outer,
                        )?;
                    }
                }
            }
            ExprKind::TaskGroup { name, body } | ExprKind::Region { name, body } => {
                let mut inner_l = local_bound.clone();
                inner_l.insert(name.clone());
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    &mut inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::VectorFor {
                var,
                start,
                end,
                body,
                ..
            } => {
                self.analyze_par_expr(
                    start,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_expr(
                    end,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                let mut inner_l = local_bound.clone();
                inner_l.insert(var.clone());
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    &mut inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::ParFor { idx_var, var, body, .. } => {
                let mut inner_l = local_bound.clone();
                if let Some(iv) = idx_var {
                    inner_l.insert(iv.clone());
                }
                inner_l.insert(var.clone());
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    &mut inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            _ => {}
        }
        Ok(())
    }

    pub(in crate::check) fn verify_written_reads_block(
        &self,
        block: &Block,
        loop_var: Option<&str>,
        written_outer: &HashMap<String, DisjointWriteInfo>,
        local_bound: &mut HashSet<String>,
        inner_bounds: &mut HashMap<String, Expr>,
    ) -> Result<(), SemaError> {
        let mut inner_l = local_bound.clone();
        for s in &block.stmts {
            match &s.kind {
                StmtKind::Binding { name, value, .. } => {
                    self.verify_written_reads_expr(value, loop_var, written_outer, &inner_l, inner_bounds)?;
                    inner_l.insert(name.clone());
                }
                StmtKind::TupleBinding { names, value, .. } => {
                    self.verify_written_reads_expr(value, loop_var, written_outer, &inner_l, inner_bounds)?;
                    for n in names {
                        inner_l.insert(n.clone());
                    }
                }
                StmtKind::Assign { value, .. } => {
                    self.verify_written_reads_expr(value, loop_var, written_outer, &inner_l, inner_bounds)?;
                }
                StmtKind::For {
                    var,
                    start,
                    end,
                    body,
                } => {
                    let mut il = inner_l.clone();
                    il.insert(var.clone());
                    let prev = if is_zero_lit(start) {
                        inner_bounds.insert(var.clone(), end.clone())
                    } else {
                        None
                    };
                    self.verify_written_reads_block(body, loop_var, written_outer, &mut il, inner_bounds)?;
                    if is_zero_lit(start) {
                        if let Some(p) = prev {
                            inner_bounds.insert(var.clone(), p);
                        } else {
                            inner_bounds.remove(var);
                        }
                    }
                }
                StmtKind::While { cond, body } => {
                    self.verify_written_reads_expr(cond, loop_var, written_outer, &inner_l, inner_bounds)?;
                    self.verify_written_reads_block(body, loop_var, written_outer, &mut inner_l, inner_bounds)?;
                }
                StmtKind::Loop { body } | StmtKind::Defer(body) | StmtKind::ErrDefer(body) => {
                    self.verify_written_reads_block(body, loop_var, written_outer, &mut inner_l, inner_bounds)?;
                }
                StmtKind::ForIter { bindings, iter, body, .. } => {
                    self.verify_written_reads_expr(iter, loop_var, written_outer, &inner_l, inner_bounds)?;
                    let mut il = inner_l.clone();
                    for b in bindings {
                        il.insert(b.clone());
                    }
                    self.verify_written_reads_block(body, loop_var, written_outer, &mut il, inner_bounds)?;
                }
                StmtKind::Expr(e) => {
                    self.verify_written_reads_expr(e, loop_var, written_outer, &inner_l, inner_bounds)?;
                }
            }
        }
        if let Some(t) = &block.tail {
            self.verify_written_reads_expr(t, loop_var, written_outer, &inner_l, inner_bounds)?;
        }
        Ok(())
    }

    fn verify_written_reads_expr(
        &self,
        expr: &Expr,
        loop_var: Option<&str>,
        written_outer: &HashMap<String, DisjointWriteInfo>,
        local_bound: &HashSet<String>,
        inner_bounds: &mut HashMap<String, Expr>,
    ) -> Result<(), SemaError> {
        match &expr.kind {
            ExprKind::Index { base, index } => {
                if let ExprKind::Ident(n) = &base.kind
                    && !local_bound.contains(n)
                    && written_outer.contains_key(n)
                {
                    let ok = loop_var
                        .is_some_and(|lv| is_disjoint_index(index, lv, inner_bounds));
                    if !ok {
                        return Err(err(
                            format!(
                                "par for error: reading `{n}` at a non-disjoint index while writing to `{n}` causes a data race"
                            ),
                            expr.span,
                        ));
                    }
                }
                self.verify_written_reads_expr(index, loop_var, written_outer, local_bound, inner_bounds)?;
            }
            ExprKind::Slice { base, start, end } => {
                if let ExprKind::Ident(n) = &base.kind
                    && !local_bound.contains(n)
                    && written_outer.contains_key(n)
                {
                    return Err(err(
                        format!(
                            "par for error: slicing `{n}` while writing to `{n}` causes a data race"
                        ),
                        expr.span,
                    ));
                }
                self.verify_written_reads_expr(base, loop_var, written_outer, local_bound, inner_bounds)?;
                if let Some(s) = start {
                    self.verify_written_reads_expr(s, loop_var, written_outer, local_bound, inner_bounds)?;
                }
                if let Some(e) = end {
                    self.verify_written_reads_expr(e, loop_var, written_outer, local_bound, inner_bounds)?;
                }
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                self.verify_written_reads_expr(lhs, loop_var, written_outer, local_bound, inner_bounds)?;
                self.verify_written_reads_expr(rhs, loop_var, written_outer, local_bound, inner_bounds)?;
            }
            ExprKind::Unary { expr: e, .. }
            | ExprKind::Field { base: e, .. }
            | ExprKind::TupleIndex { base: e, .. }
            | ExprKind::Move(e) => {
                self.verify_written_reads_expr(e, loop_var, written_outer, local_bound, inner_bounds)?;
            }
            ExprKind::Call { args, .. } => {
                for a in args {
                    self.verify_written_reads_expr(&a.expr, loop_var, written_outer, local_bound, inner_bounds)?;
                }
            }
            ExprKind::MethodCall { base, args, .. } => {
                self.verify_written_reads_expr(base, loop_var, written_outer, local_bound, inner_bounds)?;
                for a in args {
                    self.verify_written_reads_expr(&a.expr, loop_var, written_outer, local_bound, inner_bounds)?;
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.verify_written_reads_expr(cond, loop_var, written_outer, local_bound, inner_bounds)?;
                self.verify_written_reads_block(then_block, loop_var, written_outer, &mut local_bound.clone(), inner_bounds)?;
                if let Some(eb) = else_branch {
                    self.verify_written_reads_expr(eb, loop_var, written_outer, local_bound, inner_bounds)?;
                }
            }
            ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Relaxed(b) => {
                self.verify_written_reads_block(b, loop_var, written_outer, &mut local_bound.clone(), inner_bounds)?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn expr_root_ident(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Ident(s) => Some(s.as_str()),
        ExprKind::Field { base, .. }
        | ExprKind::TupleIndex { base, .. }
        | ExprKind::Index { base, .. } => expr_root_ident(base),
        _ => None,
    }
}

fn strip_int_cast(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::MethodCall {
            base, method, args, ..
        } if args.is_empty() && matches!(method.as_str(), "to_usize" | "to_i64" | "to_isize") => {
            strip_int_cast(base)
        }
        _ => e,
    }
}

fn is_zero_lit(e: &Expr) -> bool {
    matches!(strip_int_cast(e).kind, ExprKind::IntLit(0, _))
}

fn expr_syntactically_eq(a: &Expr, b: &Expr) -> bool {
    let a = strip_int_cast(a);
    let b = strip_int_cast(b);
    match (&a.kind, &b.kind) {
        (ExprKind::Ident(x), ExprKind::Ident(y)) => x == y,
        (ExprKind::IntLit(x, _), ExprKind::IntLit(y, _)) => x == y,
        (
            ExprKind::Binary {
                op: op1,
                lhs: l1,
                rhs: r1,
            },
            ExprKind::Binary {
                op: op2,
                lhs: l2,
                rhs: r2,
            },
        ) => op1 == op2 && expr_syntactically_eq(l1, l2) && expr_syntactically_eq(r1, r2),
        _ => false,
    }
}

/// Checks whether `idx` is provably injective/disjoint across iterations of `loop_var`:
/// - `loop_var` (with optional `.to_usize()`/`.to_i64()`)
/// - `loop_var * stride + offset` (or `stride * loop_var + offset`) where `offset` is either
///   an inner loop variable bounded by `0..stride` or an integer constant `< stride`.
fn is_disjoint_index(idx: &Expr, loop_var: &str, inner_bounds: &HashMap<String, Expr>) -> bool {
    let idx = strip_int_cast(idx);
    if matches!(&idx.kind, ExprKind::Ident(n) if n == loop_var) {
        return true;
    }
    if let ExprKind::Binary {
        op: BinOp::Add,
        lhs,
        rhs,
    } = &idx.kind
    {
        if let Some(stride) = extract_mul_by_var(lhs, loop_var)
            && is_bounded_by_stride(rhs, stride, inner_bounds)
        {
            return true;
        }
        if let Some(stride) = extract_mul_by_var(rhs, loop_var)
            && is_bounded_by_stride(lhs, stride, inner_bounds)
        {
            return true;
        }
    }
    false
}

fn extract_mul_by_var<'a>(e: &'a Expr, var: &str) -> Option<&'a Expr> {
    let e = strip_int_cast(e);
    if let ExprKind::Binary {
        op: BinOp::Mul,
        lhs,
        rhs,
    } = &e.kind
    {
        if matches!(&strip_int_cast(lhs).kind, ExprKind::Ident(n) if n == var) {
            return Some(rhs);
        }
        if matches!(&strip_int_cast(rhs).kind, ExprKind::Ident(n) if n == var) {
            return Some(lhs);
        }
    }
    None
}

fn is_bounded_by_stride(
    offset: &Expr,
    stride: &Expr,
    inner_bounds: &HashMap<String, Expr>,
) -> bool {
    let off = strip_int_cast(offset);
    let st = strip_int_cast(stride);
    match &off.kind {
        ExprKind::Ident(n) => {
            if let Some(bound) = inner_bounds.get(n) {
                return expr_syntactically_eq(bound, st);
            }
            false
        }
        ExprKind::IntLit(c, _) => {
            if let ExprKind::IntLit(s, _) = &st.kind {
                return *c < *s;
            }
            false
        }
        _ => false,
    }
}

fn collect_pat_idents(pat: &ks_syntax::Pattern, out: &mut HashSet<String>) {
    match &pat.kind {
        ks_syntax::PatternKind::Ident(s) => {
            out.insert(s.clone());
        }
        ks_syntax::PatternKind::Variant { bindings, .. } => {
            for b in bindings {
                out.insert(b.clone());
            }
        }
        ks_syntax::PatternKind::Tuple(ps) => {
            for p in ps {
                collect_pat_idents(p, out);
            }
        }
        _ => {}
    }
}
