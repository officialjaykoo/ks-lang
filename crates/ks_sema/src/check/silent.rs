//! Mistakes that would compile and quietly do something else: a value that nobody uses, code that
//! never runs, and a variable whose value nobody reads.

use std::collections::HashSet;

use ks_syntax::{Applicability, Expr, ExprKind, Fix, Span, Stmt, StmtKind};

use crate::hir::*;

use super::closures::collect_free_vars_expr;
use super::stmts::hir_expr_diverges;
use super::{FnChecker, SemaError};

pub(super) fn silent(code: &'static str, message: String, hint: &str, span: Span) -> SemaError {
    SemaError { code, message, hint: Some(hint.into()), span, fixes: Vec::new() }
}

/// A variable that a block declares, for [`FnChecker::check_read`].
pub(super) struct Declared {
    local: usize,
    span: Span,
    /// There is another variable with its name around it.
    shadows: bool,
}

impl FnChecker<'_, '_> {
    /// The value of a statement must be used, unless it is `()` or the statement never ends.
    pub(super) fn check_used(&self, written: &Expr, e: &HirExpr) -> Result<(), SemaError> {
        if matches!(e.ty, Ty::Unit | Ty::Never) || hir_expr_diverges(e) {
            return Ok(());
        }
        if self.holds_guard(&e.ty) {
            return Err(self.guard_dropped(&e.ty, written.span));
        }
        let ty = e.ty.display(&self.mono.structs, &self.mono.enums);
        if matches!(e.ty, Ty::Enum(id) if self.mono.enums[id].lang == Some(LangItem::Result)) {
            return Err(silent(
                "E0049",
                format!("this `{ty}` is not used: a failure would be lost"),
                "pass a failure on with `?`, handle both cases with `match`, or ignore it on purpose with `let _ = ...`",
                written.span,
            ));
        }
        let hint = match &written.kind {
            ExprKind::Binary { op: ks_syntax::BinOp::Eq, .. } => "`==` only compares; `=` assigns",
            _ if matches!(e.ty, Ty::FnItem(_) | Ty::Closure(_)) => "`f` only names a function; `f()` calls it",
            _ => "use the value, or ignore it on purpose with `let _ = ...`",
        };
        let what = match e.ty {
            Ty::FnItem(_) | Ty::Closure(_) => "this function is not used, and not called".into(),
            _ => format!("this value of type `{ty}` is not used"),
        };
        let mut error = silent("E0049", what, hint, written.span);
        // Without its value, arithmetic does nothing at all, and `x.wrapping_add(4)` neither: to
        // ignore it cannot be what is meant.
        let is_number = |a: &HirArg| matches!(a, HirArg::Value(v) if v.ty.is_numeric());
        let does_something = match (&written.kind, &e.kind) {
            (ExprKind::MethodCall { .. }, HirExprKind::Call { callee: HirCallee::Fn(_), args }) => !args.iter().all(is_number),
            (ExprKind::Call { .. }, HirExprKind::Call { .. }) => true,
            _ => false,
        };
        if does_something {
            let start = Span::new(written.span.start, written.span.start);
            error.fixes.push(Fix::single("ignore the value", Applicability::MachineApplicable, start, "let _ = "));
        }
        Err(error)
    }

    pub(super) fn out_of_range(&self, v: u128, is_negated: bool, ty: &Ty, span: Span) -> SemaError {
        let sign = if is_negated { "-" } else { "" };
        let ty = ty.display(&self.mono.structs, &self.mono.enums);
        let hint = "use a type that holds it: write the type at the variable, or behind the number, as in `300u16`";
        silent("E0053", format!("`{sign}{v}` does not fit in `{ty}`"), hint, span)
    }

    /// `check_used` for the last expression of a block whose value nobody gets.
    pub(super) fn check_tail_used(&self, written: &ks_syntax::Block, block: &HirBlock) -> Result<(), SemaError> {
        match (&written.tail, &block.tail) {
            (Some(w), Some(e)) => self.check_used(w, e),
            _ => Ok(()),
        }
    }

    /// The error for what comes after a statement that never ends.
    pub(super) fn never_runs(&self, span: Span) -> SemaError {
        silent("E0051", "this never runs: the statement before it never ends".into(), "remove it, or move it up", span)
    }

    /// Every arm must match a value that no arm before it does.
    pub(super) fn check_arms_reached(&self, arms: &[HirMatchArm], written: &[ks_syntax::MatchArm]) -> Result<(), SemaError> {
        let mut rows: Vec<Vec<&HirPattern>> = Vec::with_capacity(arms.len());
        for (arm, w) in arms.iter().zip(written) {
            let row = vec![&arm.pattern];
            if !self.is_useful(&rows, &row) {
                let catch_all = rows.iter().any(|r| is_wild(r[0]));
                let why = if catch_all { "an arm before it matches everything" } else { "the arms before it match all of its values" };
                let hint = if catch_all { "put the arm that matches everything last" } else { "remove it, or correct its pattern" };
                return Err(silent("E0051", format!("this arm is never reached: {why}"), hint, w.pattern.span));
            }
            rows.push(row);
        }
        Ok(())
    }

    /// True if `row` matches a value that none of `rows` does (Maranget's matrix algorithm).
    fn is_useful(&self, rows: &[Vec<&HirPattern>], row: &[&HirPattern]) -> bool {
        let Some((&first, rest)) = row.split_first() else {
            return rows.is_empty();
        };
        if !is_wild(first) {
            let subs = parts(first);
            let next: Vec<&HirPattern> = subs.iter().chain(rest.iter().copied()).collect();
            return self.is_useful(&opened(rows, first, subs.len()), &next);
        }
        // One pattern for each constructor in the first column.
        let mut heads: Vec<&HirPattern> = Vec::new();
        for r in rows {
            if !is_wild(r[0]) && !heads.iter().any(|h| same_head(h, r[0])) {
                heads.push(r[0]);
            }
        }
        let is_complete = match heads.first() {
            None => false,
            Some(HirPattern::BoolLit(_)) => heads.len() == 2,
            Some(HirPattern::Variant { enum_id, .. }) => {
                let def = &self.mono.enums[*enum_id];
                heads.len() == def.variants.len() && !self.can_grow(*enum_id)
            }
            Some(HirPattern::Tuple(_) | HirPattern::Struct(_)) => true,
            Some(_) => false,
        };
        if !is_complete {
            let others: Vec<Vec<&HirPattern>> = rows.iter().filter(|r| is_wild(r[0])).map(|r| r[1..].to_vec()).collect();
            return self.is_useful(&others, rest);
        }
        heads.into_iter().any(|h| {
            let len = parts(h).len();
            let mut next: Vec<&HirPattern> = vec![&HirPattern::Wildcard; len];
            next.extend(rest);
            self.is_useful(&opened(rows, h, len), &next)
        })
    }

    /// The names that `stmt` is about to declare, and whether each hides another variable.
    pub(super) fn hidden_by(&self, stmt: &Stmt) -> Vec<bool> {
        match &stmt.kind {
            StmtKind::Binding { name, .. } => vec![self.find_local(name).is_some()],
            StmtKind::TupleBinding { names, .. } => names.iter().map(|n| self.find_local(n).is_some()).collect(),
            _ => Vec::new(),
        }
    }

    /// Notes the variables that `stmt` declared, which became `made`.
    pub(super) fn note_declared(&self, stmt: &Stmt, hides: &[bool], made: &[HirStmt], out: &mut Vec<Declared>) {
        let names: &[String] = match &stmt.kind {
            StmtKind::Binding { name, .. } => std::slice::from_ref(name),
            StmtKind::TupleBinding { names, .. } => names,
            _ => return,
        };
        for (name, &shadows) in names.iter().zip(hides) {
            if name.starts_with('_') {
                continue;
            }
            let local = made.iter().rev().find_map(|s| match s {
                HirStmt::Let { local_id, .. } if self.locals[*local_id].name == *name => Some(*local_id),
                _ => None,
            });
            out.extend(local.map(|local| Declared { local, span: stmt.span, shadows }));
        }
    }

    /// A variable that hides another one, or that is assigned later, must be read somewhere. Other
    /// variables may stay unread: nothing says that something else was meant.
    pub(super) fn check_read(&self, declared: &[Declared]) -> Result<(), SemaError> {
        // A branch that was left out may read it.
        if self.skips_branch {
            return Ok(());
        }
        for d in declared {
            let local = &self.locals[d.local];
            if self.read[d.local].get() || local.needs_drop {
                continue;
            }
            let name = &local.name;
            if d.shadows {
                let hint = format!("to change the outer `{name}`, declare that one with `var` and write `{name} = ...`");
                return Err(silent("E0052", format!("this new variable `{name}` is never read: it hides the `{name}` outside"), &hint, d.span));
            }
            if self.assigned.contains(&d.local) {
                let hint = match local.ty {
                    Ty::Struct(_) => format!("`{name}` is a copy; to change the original, assign to it directly"),
                    _ => format!("use `{name}`, or remove it"),
                };
                return Err(silent("E0052", format!("`{name}` is assigned, but never read"), &hint, d.span));
            }
        }
        Ok(())
    }

    /// The variable that an assignment to `target` changes, if it is one that nobody read so far
    /// and `value` does not read it.
    pub(super) fn only_written(&self, target: &Expr, value: &Expr) -> Option<usize> {
        let mut root = target;
        while let ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } = &root.kind {
            root = base;
        }
        let ExprKind::Ident(name) = &root.kind else { return None };
        let id = self.find_local(name)?;
        let is_plain = matches!(self.locals[id].ty, Ty::Struct(_) | Ty::Tuple(_)) || self.locals[id].ty.is_int() || self.locals[id].ty.is_float() || self.locals[id].ty == Ty::Bool;
        if self.read[id].get() || !is_plain || !self.mono.owns_nothing(&self.locals[id].ty) {
            return None;
        }
        let mut used = Vec::new();
        collect_free_vars_expr(value, &mut HashSet::new(), &mut used);
        (!used.contains(name)).then_some(id)
    }
}

fn is_wild(p: &HirPattern) -> bool {
    matches!(p, HirPattern::Wildcard | HirPattern::Bind(_))
}

/// The patterns in a pattern.
fn parts(p: &HirPattern) -> &[HirPattern] {
    match p {
        HirPattern::Variant { fields, .. } | HirPattern::Tuple(fields) | HirPattern::Struct(fields) => fields,
        _ => &[],
    }
}

fn same_head(a: &HirPattern, b: &HirPattern) -> bool {
    match (a, b) {
        (HirPattern::IntLit(a), HirPattern::IntLit(b)) => a == b,
        (HirPattern::BoolLit(a), HirPattern::BoolLit(b)) => a == b,
        (HirPattern::CharLit(a), HirPattern::CharLit(b)) => a == b,
        (HirPattern::Variant { variant_idx: a, .. }, HirPattern::Variant { variant_idx: b, .. }) => a == b,
        (HirPattern::Tuple(_), HirPattern::Tuple(_)) | (HirPattern::Struct(_), HirPattern::Struct(_)) => true,
        _ => false,
    }
}

/// The rows that can match a value with the constructor of `head`, whose `len` parts come first.
fn opened<'p>(rows: &[Vec<&'p HirPattern>], head: &HirPattern, len: usize) -> Vec<Vec<&'p HirPattern>> {
    let mut out = Vec::new();
    for r in rows {
        let mut row: Vec<&HirPattern> = if is_wild(r[0]) {
            vec![&HirPattern::Wildcard; len]
        } else if same_head(r[0], head) {
            parts(r[0]).iter().collect()
        } else {
            continue;
        };
        row.extend_from_slice(&r[1..]);
        out.push(row);
    }
    out
}
