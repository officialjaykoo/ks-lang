//! Which indexes inside a `par for` body belong to one iteration only.
//!
//! `i` and `i * K + j` with `0 <= j < K` give every iteration its own elements, as long as `K` is
//! the same in all of them and `i * K` does not wrap. The stride `K` is reported to the caller,
//! which checks the wrap once before the loop.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use ks_syntax::BinOp;

use crate::access::Elem;
use crate::hir::*;

pub(crate) struct IterIndex<'h> {
    /// The local that counts iterations.
    iter: usize,
    /// Locals that hold values from outside the loop. No iteration may change them, except for
    /// elements of its own.
    outer: HashSet<usize>,
    lets: HashMap<usize, &'h HirExpr>,
    /// Bounds of the loop variables inside the body.
    ranges: HashMap<usize, (&'h HirExpr, &'h HirExpr)>,
    strides: RefCell<Vec<HirExpr>>,
}

impl<'h> IterIndex<'h> {
    pub(crate) fn new(iter: usize, outer: HashSet<usize>) -> Self {
        let strides = RefCell::new(Vec::new());
        IterIndex { iter, outer, lets: HashMap::new(), ranges: HashMap::new(), strides }
    }

    /// The strides that [`Elem::Own`] refers to, written in terms of the outer locals.
    pub(crate) fn into_strides(self) -> Vec<HirExpr> {
        self.strides.into_inner()
    }

    pub(crate) fn record_let(&mut self, id: usize, value: &'h HirExpr) {
        self.lets.insert(id, value);
    }

    pub(crate) fn record_range(&mut self, id: usize, start: &'h HirExpr, end: &'h HirExpr) {
        if id != self.iter {
            self.ranges.insert(id, (start, end));
        }
    }

    pub(crate) fn classify(&self, index: &HirExpr) -> Elem {
        let index = self.peel(index);
        if self.is_iter(index) {
            let one = HirExpr { kind: HirExprKind::UsizeLit(1), ty: Ty::Usize, span: index.span };
            return self.own(one);
        }
        match &index.kind {
            HirExprKind::Binary { op: BinOp::Mul, .. } => match self.stride(index) {
                Some(k) if literal(&k).is_some_and(|k| k > 0) => self.own(k),
                _ => Elem::Any,
            },
            HirExprKind::Binary { op: BinOp::Add, lhs, rhs } => {
                for (scaled, offset) in [(lhs, rhs), (rhs, lhs)] {
                    if let Some(k) = self.stride(scaled)
                        && self.is_below(offset, &k)
                    {
                        return self.own(k);
                    }
                }
                Elem::Any
            }
            _ => Elem::Any,
        }
    }

    fn own(&self, stride: HirExpr) -> Elem {
        let mut strides = self.strides.borrow_mut();
        let known = strides.iter().position(|k| same(k, &stride));
        Elem::Own(known.unwrap_or_else(|| {
            strides.push(stride);
            strides.len() - 1
        }))
    }

    /// Looks through immutable locals and casts that keep all 64 bits.
    fn peel<'e>(&'e self, mut e: &'e HirExpr) -> &'e HirExpr {
        loop {
            e = strip_cast(e);
            match &e.kind {
                HirExprKind::Place(HirPlace { kind: HirPlaceKind::Local(id), .. })
                    if self.lets.contains_key(id) =>
                {
                    e = self.lets[id];
                }
                _ => return e,
            }
        }
    }

    fn is_iter(&self, e: &HirExpr) -> bool {
        matches!(&e.kind, HirExprKind::Place(HirPlace { kind: HirPlaceKind::Local(id), .. }) if *id == self.iter)
    }

    /// `K` if `e` is `i * K`.
    fn stride(&self, e: &HirExpr) -> Option<HirExpr> {
        let HirExprKind::Binary { op: BinOp::Mul, lhs, rhs } = &self.peel(e).kind else {
            return None;
        };
        if self.is_iter(self.peel(lhs)) {
            return self.fixed(rhs);
        }
        if self.is_iter(self.peel(rhs)) { self.fixed(lhs) } else { None }
    }

    /// True if `0 <= e < k`.
    fn is_below(&self, e: &HirExpr, k: &HirExpr) -> bool {
        let below = |n: Option<u128>| matches!((n, literal(k)), (Some(n), Some(k)) if n < k);
        let e = self.peel(e);
        if below(literal(e)) {
            return true;
        }
        let HirExprKind::Place(HirPlace { kind: HirPlaceKind::Local(id), ty, .. }) = &e.kind else {
            return false;
        };
        let Some((start, end)) = self.ranges.get(id) else {
            return false;
        };
        (*ty == Ty::Usize || literal(self.peel(start)).is_some())
            && self.fixed(end).is_some_and(|end| {
                same(&end, k) || matches!((literal(&end), literal(k)), (Some(e), Some(k)) if e <= k)
            })
    }

    /// `e` without locals of the body, if it has the same value in every iteration. Only
    /// expressions that cannot fail, as the caller evaluates them before the loop.
    fn fixed(&self, e: &HirExpr) -> Option<HirExpr> {
        let kind = match &e.kind {
            HirExprKind::IntLit(_)
            | HirExprKind::U8Lit(_)
            | HirExprKind::UsizeLit(_)
            | HirExprKind::IntVal(_) => return Some(e.clone()),
            HirExprKind::Place(p) => {
                if let HirPlaceKind::Local(id) = p.kind
                    && let Some(value) = self.lets.get(&id)
                {
                    return self.fixed(value);
                }
                return self.is_outer(p).then(|| e.clone());
            }
            HirExprKind::Cast { expr, to, kind } => {
                HirExprKind::Cast { expr: Box::new(self.fixed(expr)?), to: to.clone(), kind: *kind }
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                let (lhs, rhs) = (Box::new(self.fixed(lhs)?), Box::new(self.fixed(rhs)?));
                match op {
                    BinOp::Add | BinOp::Mul => {}
                    BinOp::Div | BinOp::Rem if literal(&rhs).is_some_and(|n| n > 0) => {}
                    _ => return None,
                }
                HirExprKind::Binary { op: *op, lhs, rhs }
            }
            _ => return None,
        };
        Some(HirExpr { kind, ty: e.ty.clone(), span: e.span })
    }

    fn is_outer(&self, p: &HirPlace) -> bool {
        match &p.kind {
            HirPlaceKind::Local(id) => self.outer.contains(id),
            HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } => {
                self.is_outer(base)
            }
            _ => false,
        }
    }
}

fn strip_cast(mut e: &HirExpr) -> &HirExpr {
    let is_wide = |t: &Ty| matches!(t, Ty::I64 | Ty::Usize | Ty::Isize);
    while let HirExprKind::Cast { expr, to, kind: CastKind::Normal | CastKind::Wrapping } = &e.kind
        && is_wide(to)
        && is_wide(&expr.ty)
    {
        e = expr;
    }
    e
}

pub(crate) fn literal(e: &HirExpr) -> Option<u128> {
    match strip_cast(e).kind {
        HirExprKind::IntLit(n) => u128::try_from(n).ok(),
        HirExprKind::U8Lit(n) => Some(n.into()),
        HirExprKind::UsizeLit(n) => Some(n.into()),
        HirExprKind::IntVal(n) => Some(n),
        _ => None,
    }
}

/// True if two results of [`IterIndex::fixed`] are written the same way.
fn same(a: &HirExpr, b: &HirExpr) -> bool {
    if let (Some(a), Some(b)) = (literal(a), literal(b)) {
        return a == b;
    }
    let (a, b) = (strip_cast(a), strip_cast(b));
    match (&a.kind, &b.kind) {
        (HirExprKind::Place(a), HirExprKind::Place(b)) => same_place(a, b),
        (
            HirExprKind::Cast { expr: a, to: ta, kind: ka },
            HirExprKind::Cast { expr: b, to: tb, kind: kb },
        ) => ta == tb && ka == kb && same(a, b),
        (
            HirExprKind::Binary { op: oa, lhs: la, rhs: ra },
            HirExprKind::Binary { op: ob, lhs: lb, rhs: rb },
        ) => oa == ob && same(la, lb) && same(ra, rb),
        _ => false,
    }
}

fn same_place(a: &HirPlace, b: &HirPlace) -> bool {
    match (&a.kind, &b.kind) {
        (HirPlaceKind::Local(a), HirPlaceKind::Local(b)) => a == b,
        (
            HirPlaceKind::Field { base: a, field_idx: fa },
            HirPlaceKind::Field { base: b, field_idx: fb },
        ) => fa == fb && same_place(a, b),
        (
            HirPlaceKind::TupleIndex { base: a, index: ia },
            HirPlaceKind::TupleIndex { base: b, index: ib },
        ) => ia == ib && same_place(a, b),
        _ => false,
    }
}
