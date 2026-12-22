//! The race check of `par for`, over what the loop body does to the values it captures
//! (`check::loans::ParLog`).
//!
//! All iterations overlap in time. So every write must reach an element that only its own
//! iteration selects (`xs[i]` or `xs[i * K + j]`, see `crate::iter_index`), and every other access
//! that can reach the written storage must select it the same way.

use ks_syntax::{BinOp, Span};

use crate::access::{Elem, Step};
use crate::check::loans::{ParAccess, ParLog};
use crate::check::{err, SemaError};
use crate::hir::*;
use crate::iter_index::literal;

use super::chunks::{bin_expr, local_expr, usize_lit};
use super::ParCapture;

/// Strides up to this need no check: `i * K` could only wrap after more iterations than can run.
const MAX_UNCHECKED_STRIDE: u128 = 1 << 16;

/// Finds the captures the body writes, or two accesses that race.
pub(super) fn check_races(
    captures: &[ParCapture],
    locals: &[usize],
    log: &ParLog,
    index: Option<&str>,
) -> Result<Vec<bool>, SemaError> {
    let name = |a: &ParAccess| {
        let at = locals.iter().position(|id| *id == a.local).expect("access to a capture");
        captures[at].name.as_str()
    };
    let writes = || log.accesses.iter().filter(|a| a.write);
    for w in writes().filter(|w| may_race(&w.steps, &w.steps)) {
        let name = name(w);
        let message = if !w.steps.iter().any(|s| matches!(s, Step::Index(_))) {
            format!("every iteration may change `{name}`; use `reduce(+: init)` for reductions, or `Atomic*`/`Mutex[T]`")
        } else if let Some(i) = index {
            format!("cannot prove that each iteration writes its own elements of `{name}` (use `{name}[{i}]`, or `{name}[{i} * stride + j]` with `j < stride` and a stride made outside the loop)")
        } else {
            format!("this loop has no index to write its own elements of `{name}` with; loop over an index range `par for i in 0..n`")
        };
        return Err(race(&message, w.span));
    }
    for w in writes() {
        let others = log.accesses.iter().filter(|a| a.local == w.local);
        let Some(other) = others.into_iter().find(|a| may_race(&w.steps, &a.steps)) else {
            continue;
        };
        let name = name(w);
        let does = if other.write { "writes" } else { "reads" };
        let message = if own_stride(&w.steps).is_some() && own_stride(&other.steps).is_some() {
            format!("`{name}` is indexed with two different strides, so iterations can reach each other's elements")
        } else {
            format!("this {does} `{name}` at elements that other iterations write")
        };
        return Err(race(&message, other.span));
    }
    Ok(locals.iter().map(|id| writes().any(|w| w.local == *id)).collect())
}

fn race(message: &str, span: Span) -> SemaError {
    err(format!("par for error: {message}"), span)
}

fn own_stride(steps: &[Step]) -> Option<usize> {
    steps.iter().find_map(|s| match s {
        Step::Index(Elem::Own(k)) => Some(*k),
        _ => None,
    })
}

/// True if two iterations can reach the same storage, one through `a` and the other through `b`.
fn may_race(a: &[Step], b: &[Step]) -> bool {
    let common = a.len().min(b.len());
    for (at, (x, y)) in a.iter().zip(b).enumerate() {
        match (x, y) {
            (Step::Index(Elem::Own(j)), Step::Index(Elem::Own(k))) if j == k => return false,
            _ if x.may_equal(*y) => {}
            // A final `Deref` stands for everything the views in the value point at.
            _ => {
                return a[at..] == [Step::Deref] && b[at..].contains(&Step::Deref)
                    || b[at..] == [Step::Deref] && a[at..].contains(&Step::Deref);
            }
        }
    }
    // Reading the variable that holds a view does not touch what the view points at.
    !a[common..].iter().chain(&b[common..]).any(|s| *s == Step::Deref)
}

/// The strides that writes depend on and that may be large enough for `i * K` to wrap.
pub(super) fn strides_to_check(log: &ParLog) -> Vec<HirExpr> {
    let used = |k: usize| {
        let mut steps = log.accesses.iter().filter(|a| a.write).flat_map(|a| &a.steps);
        steps.any(|s| *s == Step::Index(Elem::Own(k)))
    };
    let strides = log.strides.iter().enumerate();
    strides
        .filter(|(k, e)| used(*k) && literal(e).is_none_or(|n| n > MAX_UNCHECKED_STRIDE))
        .map(|(_, e)| e.clone())
        .collect()
}

/// Rewrites a stride from the locals of the kernel to those of the enclosing function.
pub(super) fn in_caller(e: &HirExpr, outer: &dyn Fn(usize) -> usize) -> HirExpr {
    let map = |e: &HirExpr| Box::new(in_caller(e, outer));
    let kind = match &e.kind {
        HirExprKind::Place(p) => HirExprKind::Place(place_in_caller(p, outer)),
        HirExprKind::Cast { expr, to, kind } => {
            HirExprKind::Cast { expr: map(expr), to: to.clone(), kind: *kind }
        }
        HirExprKind::Binary { op, lhs, rhs } => {
            HirExprKind::Binary { op: *op, lhs: map(lhs), rhs: map(rhs) }
        }
        _ => return e.clone(),
    };
    HirExpr { kind, ty: e.ty.clone(), span: e.span }
}

fn place_in_caller(p: &HirPlace, outer: &dyn Fn(usize) -> usize) -> HirPlace {
    let map = |p: &HirPlace| Box::new(place_in_caller(p, outer));
    let kind = match &p.kind {
        HirPlaceKind::Local(id) => HirPlaceKind::Local(outer(*id)),
        HirPlaceKind::Field { base, field_idx } => {
            HirPlaceKind::Field { base: map(base), field_idx: *field_idx }
        }
        HirPlaceKind::TupleIndex { base, index } => {
            HirPlaceKind::TupleIndex { base: map(base), index: *index }
        }
        _ => unreachable!("a stride is a value, a field or a tuple element"),
    };
    HirPlace { kind, ty: p.ty.clone(), span: p.span }
}

/// Asserts that `i * stride` cannot wrap for any `i` in `start..end` (`i64` locals).
pub(super) fn stride_check(
    start: usize,
    end: usize,
    may_be_negative: bool,
    stride: &HirExpr,
    span: Span,
) -> HirStmt {
    let int = |n: i64| match stride.ty {
        Ty::Usize => usize_lit(n as u64, span),
        _ => HirExpr { kind: HirExprKind::IntLit(n), ty: Ty::I64, span },
    };
    let bound = |id: usize| {
        let e = local_expr(id, &Ty::I64, span);
        if stride.ty != Ty::Usize {
            return e;
        }
        let (to, kind) = (Ty::Usize, CastKind::Wrapping);
        HirExpr { kind: HirExprKind::Cast { expr: Box::new(e), to, kind }, ty: Ty::Usize, span }
    };
    let test = |op, a, b| bin_expr(op, a, b, Ty::Bool, span);
    let largest = || bin_expr(BinOp::Div, int(i64::MAX), stride.clone(), stride.ty.clone(), span);
    let mut fits = test(BinOp::Le, bound(end), largest());
    if may_be_negative && stride.ty != Ty::Usize {
        let least = bin_expr(BinOp::Sub, int(0), largest(), stride.ty.clone(), span);
        fits = test(BinOp::And, fits, test(BinOp::Ge, bound(start), least));
    }
    let empty = test(BinOp::Ge, local_expr(start, &Ty::I64, span), local_expr(end, &Ty::I64, span));
    // With a stride of zero or less, `0 <= j < stride` holds for no `j`.
    let unused = test(BinOp::Le, stride.clone(), int(0));
    let ok = test(BinOp::Or, empty, test(BinOp::Or, unused, fits));
    HirStmt::Expr(HirExpr {
        kind: HirExprKind::Call {
            callee: HirCallee::Builtin(Builtin::Assert),
            args: vec![HirArg::Value(ok)],
        },
        ty: Ty::Unit,
        span,
    })
}
