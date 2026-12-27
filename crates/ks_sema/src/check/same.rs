//! Mistakes that a comparison of two pieces of code shows: a value assigned to itself or compared
//! with itself, a condition that was false already, an empty range, a shift by the whole width.
//!
//! A generic body is compiled once for each set of types and values. What is wrong in one copy may
//! be right in another, so there only what does not depend on them is an error.

use ks_syntax::{BinOp, Expr, ExprKind, Span, UnaryOp};

use crate::hir::*;

use super::silent::silent;
use super::{FnChecker, SemaError};

impl FnChecker<'_, '_> {
    /// True if the types here are the same in every copy of the body. Those of a stand-in are, as
    /// long as no number stands in.
    fn types_are_fixed(&self) -> bool {
        !self.varies
            || self.subst.values().any(|t| self.mono.is_stand_in(t)) && !self.subst.values().any(|t| t.is_numeric())
    }

    /// The number `e`, if it is known here and in every copy of the body.
    fn known_int(&self, written: &Expr, e: &HirExpr) -> Option<i128> {
        if self.varies && !is_literal(written) { None } else { int_value(e) }
    }

    pub(super) fn check_not_same(&self, target: &HirPlace, value: &HirExpr, span: Span) -> Result<(), SemaError> {
        match &value.kind {
            HirExprKind::Place(p) if self.is_same_place(target, p) => {
                Err(silent("E0054", "this assigns a value to itself".into(), "one side should be something else, as in `self.x = x`", span))
            }
            _ => Ok(()),
        }
    }

    pub(super) fn check_compared(&self, op: BinOp, l: &HirExpr, r: &HirExpr, span: Span) -> Result<(), SemaError> {
        let (HirExprKind::Place(a), HirExprKind::Place(b)) = (&l.kind, &r.kind) else { return Ok(()) };
        let always = match op {
            BinOp::Eq | BinOp::Le | BinOp::Ge => "true",
            BinOp::Ne | BinOp::Lt | BinOp::Gt => "false",
            _ => return Ok(()),
        };
        // A float is not equal to itself if it is NaN.
        if !l.ty.is_int() || !self.types_are_fixed() || !self.is_same_place(a, b) {
            return Ok(());
        }
        Err(silent("E0054", format!("this compares a value with itself, which is always {always}"), "one side should be something else", span))
    }

    pub(super) fn check_shift(&self, ty: &Ty, written: &Expr, amount: &HirExpr) -> Result<(), SemaError> {
        let bits = match ty {
            Ty::Simd { elem, .. } => elem.int_bits(),
            // It has no shift at all.
            Ty::Char => None,
            _ => ty.int_bits(),
        };
        let (Some(bits), Some(by)) = (bits, self.known_int(written, amount)) else { return Ok(()) };
        if (0..i128::from(bits)).contains(&by) || !self.types_are_fixed() {
            return Ok(());
        }
        let ty = ty.display(&self.mono.structs, &self.mono.enums);
        let hint = format!("only the amount modulo {bits} would count; shift by 0 to {}, or use a wider type", bits - 1);
        Err(silent("E0055", format!("a shift by {by} is too far for `{ty}`, which has {bits} bits"), &hint, written.span))
    }

    pub(super) fn check_range(&self, start: (&Expr, &HirExpr), end: (&Expr, &HirExpr)) -> Result<(), SemaError> {
        match (self.known_int(start.0, start.1), self.known_int(end.0, end.1)) {
            (Some(a), Some(b)) if a > b => {
                let hint = format!("a range goes up, from the smaller number; to count down, use `for i in {b}..{a}` and `{} - i`", a.saturating_add(b).saturating_sub(1));
                Err(silent("E0051", format!("this loop never runs: `{a}..{b}` is empty"), &hint, start.0.span.merge(end.0.span)))
            }
            _ => Ok(()),
        }
    }

    /// `cond` was false when a condition in `rest`, the `else` of its `if`, is tested. So the same
    /// condition there is false too, unless one in between may change it.
    pub(super) fn check_conditions(&self, cond: &HirExpr, rest: &HirExpr) -> Result<(), SemaError> {
        if !matches!(rest.kind, HirExprKind::If { .. }) || !self.is_plain(cond) {
            return Ok(());
        }
        let mut rest = Some(rest);
        while let Some(HirExpr { kind: HirExprKind::If { cond: other, else_branch, .. }, .. }) = rest {
            if self.is_same(cond, other) {
                let what = "this branch never runs: the same condition was false before";
                return Err(silent("E0051", what.into(), "test something else here, or remove the branch", other.span));
            }
            if !self.is_plain(other) && !self.is_constant(cond) {
                break;
            }
            rest = else_branch.as_deref();
        }
        Ok(())
    }

    /// True if evaluating `e` changes nothing, and gives the same again as long as nothing changes.
    fn is_plain(&self, e: &HirExpr) -> bool {
        self.is_same(e, e)
    }

    /// True if nothing can change the variables in `e`, which is plain.
    fn is_constant(&self, e: &HirExpr) -> bool {
        let place = |p: &HirPlace| !self.locals[super::moves::place_root_local(p)].mutable && !reads_pointer(p);
        match &e.kind {
            HirExprKind::Place(p) => place(p),
            HirExprKind::Unary { expr, .. } | HirExprKind::Cast { expr, .. } => self.is_constant(expr),
            HirExprKind::Binary { lhs, rhs, .. } => self.is_constant(lhs) && self.is_constant(rhs),
            HirExprKind::Call { args, .. } => args.iter().all(|a| matches!(a, HirArg::Value(v) if self.is_constant(v))),
            _ => true,
        }
    }

    /// True if `a` and `b` are the same code without effects.
    fn is_same(&self, a: &HirExpr, b: &HirExpr) -> bool {
        use HirExprKind::*;
        a.ty == b.ty
            && match (&a.kind, &b.kind) {
                (IntLit(x), IntLit(y)) => x == y,
                (U8Lit(x), U8Lit(y)) => x == y,
                (UsizeLit(x), UsizeLit(y)) => x == y,
                (IntVal(x), IntVal(y)) => x == y,
                (FloatLit(x), FloatLit(y)) => x == y,
                (BoolLit(x), BoolLit(y)) => x == y,
                (CharLit(x), CharLit(y)) => x == y,
                (StrLit(x), StrLit(y)) => x == y,
                (Place(x), Place(y)) => self.is_same_place(x, y),
                (Unary { op: o, expr: x }, Unary { op: p, expr: y }) => o == p && self.is_same(x, y),
                (Cast { expr: x, to: t, .. }, Cast { expr: y, to: u, .. }) => t == u && self.is_same(x, y),
                (Binary { op: o, lhs: a, rhs: b, .. }, Binary { op: p, lhs: c, rhs: d, .. }) => {
                    o == p && self.is_same(a, c) && self.is_same(b, d)
                }
                (Call { callee: HirCallee::Fn(f), args: xs }, Call { callee: HirCallee::Fn(g), args: ys }) => {
                    f == g
                        && xs.len() == ys.len()
                        && self.is_plain_call(*f, xs, &a.ty)
                        && xs.iter().zip(ys).all(|(x, y)| match (x, y) {
                            (HirArg::Value(x), HirArg::Value(y)) => self.is_same(x, y),
                            _ => false,
                        })
                }
                _ => false,
            }
    }

    /// The length of a std container, or a std function from text to text or a length, or that
    /// compares two texts.
    fn is_plain_call(&self, f: usize, args: &[HirArg], ret: &Ty) -> bool {
        let is_text = |ty: &Ty| match ty {
            Ty::Str => true,
            Ty::Struct(id) => self.mono.structs[*id].lang == Some(LangItem::String),
            _ => false,
        };
        self.mono.std_len_fns.contains(&f)
            || args.iter().all(|a| matches!(a, HirArg::Value(v) if is_text(&v.ty)))
                && (*ret == Ty::Str || *ret == Ty::Bool && args.len() == 2 || *ret == Ty::Usize)
                && self.is_std_fn(f)
    }

    /// True if std declares `f`, whether its body was checked already or not.
    fn is_std_fn(&self, f: usize) -> bool {
        self.mono.fn_in_prelude(f)
    }

    fn is_same_place(&self, a: &HirPlace, b: &HirPlace) -> bool {
        use HirPlaceKind::*;
        match (&a.kind, &b.kind) {
            (Local(x), Local(y)) => x == y,
            (Field { base: a, field_idx: x }, Field { base: b, field_idx: y }) => x == y && self.is_same_place(a, b),
            (TupleIndex { base: a, index: x }, TupleIndex { base: b, index: y }) => x == y && self.is_same_place(a, b),
            // What a raw pointer names may be a device.
            (Index { base: a, index: x }, Index { base: b, index: y }) => {
                !matches!(a.ty, Ty::Ptr(_)) && self.is_same(x, y) && self.is_same_place(a, b)
            }
            (DerefCapture(a), DerefCapture(b)) => self.is_same_place(a, b),
            _ => false,
        }
    }

    /// True if a value of type `ty` holds a guard: a view, so it owns nothing, that still does
    /// something when it is dropped. That can only be to end the access that it stands for.
    pub(super) fn holds_guard(&self, ty: &Ty) -> bool {
        self.mono.ty_needs_drop(ty) && self.mono.ty_is_second_class(ty) && self.find_guard(ty, &mut Vec::new())
    }

    fn find_guard(&self, ty: &Ty, seen: &mut Vec<Ty>) -> bool {
        if seen.contains(ty) {
            return false;
        }
        seen.push(ty.clone());
        match ty {
            Ty::Struct(id) => {
                let def = &self.mono.structs[*id];
                def.flags.second_class && self.mono.ty_has_own_drop(ty) || def.fields.iter().any(|(_, t)| self.find_guard(t, seen))
            }
            Ty::Enum(id) => self.mono.enums[*id].variants.iter().flat_map(|v| &v.fields).any(|(_, t)| self.find_guard(t, seen)),
            Ty::Tuple(es) => es.iter().any(|t| self.find_guard(t, seen)),
            Ty::Array { elem, .. } => self.find_guard(elem, seen),
            _ => false,
        }
    }

    pub(super) fn guard_dropped(&self, ty: &Ty, span: Span) -> SemaError {
        let ty = ty.display(&self.mono.structs, &self.mono.enums);
        let hint = "give the guard a name, and it holds the lock until the end of the block: `let guard = m.lock()`";
        silent("E0056", format!("this `{ty}` is dropped at once, which ends the lock"), hint, span)
    }

    /// `let _ = value`: drops the value here, and not at the end of the block.
    pub(super) fn discard(&mut self, bind: HirStmt, ty: &Ty, span: Span, out: &mut Vec<HirStmt>) {
        if !self.mono.ty_needs_drop(ty) {
            out.push(bind);
            return;
        }
        let partial_drops = self.snapshot_partial_drops();
        let block = HirBlock { stmts: vec![bind], tail: None, ty: Ty::Unit, partial_drops };
        out.push(HirStmt::Expr(HirExpr { kind: HirExprKind::Block(block), ty: Ty::Unit, span }));
    }
}

fn reads_pointer(p: &HirPlace) -> bool {
    match &p.kind {
        HirPlaceKind::Local(_) => false,
        HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } => reads_pointer(base),
        _ => true,
    }
}

/// Only made of numbers, so it does not depend on a comptime parameter.
fn is_literal(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::IntLit(..) => true,
        ExprKind::Unary { op: UnaryOp::Neg, expr } => is_literal(expr),
        ExprKind::Binary { lhs, rhs, .. } => is_literal(lhs) && is_literal(rhs),
        _ => false,
    }
}

/// The value of an integer that is known while compiling.
fn int_value(e: &HirExpr) -> Option<i128> {
    let value = match &e.kind {
        HirExprKind::IntLit(v) => i128::from(*v),
        HirExprKind::U8Lit(v) => i128::from(*v),
        HirExprKind::UsizeLit(v) => i128::from(*v),
        HirExprKind::IntVal(v) => i128::try_from(*v).unwrap_or(*v as i128),
        // The literal `9223372036854775808` has wrapped.
        HirExprKind::Unary { op: UnaryOp::Neg, expr } if matches!(expr.kind, HirExprKind::IntLit(i64::MIN)) => i128::from(i64::MIN),
        HirExprKind::Unary { op: UnaryOp::Neg, expr } => int_value(expr)?.checked_neg()?,
        HirExprKind::Binary { op, lhs, rhs, .. } => {
            let (a, b) = (int_value(lhs)?, int_value(rhs)?);
            match op {
                BinOp::Add => a.checked_add(b)?,
                BinOp::Sub => a.checked_sub(b)?,
                BinOp::Mul => a.checked_mul(b)?,
                _ => return None,
            }
        }
        _ => return None,
    };
    let bits = e.ty.int_bits().filter(|b| *b < 128)?;
    // What wraps is another matter.
    let fits = if e.ty.is_signed_int() { -(1i128 << (bits - 1)) <= value && value < 1i128 << (bits - 1) } else { 0 <= value && value < 1i128 << bits };
    // `128` in `-128i8`.
    (fits || e.ty.is_signed_int() && value == 1i128 << (bits - 1)).then_some(value)
}
