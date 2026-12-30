//! `requires <condition>`: what a function asks of its callers (SPEC §7).
//!
//! The condition is read as linear inequalities over the parameters. The body starts with them as
//! facts, and MIR proves them at every call. Nothing is checked at run time, so a condition that
//! does not fit is an error.

use std::collections::BTreeMap;

use ks_syntax::{BinOp, Expr, Span};

use crate::hir::*;
use crate::iter_index::literal;
use crate::ModuleError;

use super::mono::MonoContext;
use super::{err, FnChecker, SemaError};

/// Larger factors and numbers are not worth it, and with these no sum can overflow.
const MAX_FACTOR: i64 = 1 << 20;
const MAX_NUMBER: i128 = 1 << 64;

/// A sum of terms and a number.
#[derive(Default)]
struct Linear {
    terms: BTreeMap<HirTerm, i64>,
    number: i128,
}

impl Linear {
    fn number(number: i128) -> Self {
        Self { terms: BTreeMap::new(), number }
    }

    fn term(term: HirTerm) -> Self {
        Self { terms: [(term, 1)].into(), number: 0 }
    }

    /// `self + times * other`, if the numbers stay small.
    fn plus(mut self, times: i64, other: Self) -> Option<Self> {
        for (term, factor) in other.terms {
            let sum = self.terms.entry(term).or_default();
            *sum = sum.checked_add(factor.checked_mul(times)?)?;
        }
        self.terms.retain(|_, factor| *factor != 0);
        self.number = self.number.checked_add(other.number.checked_mul(times.into())?)?;
        let small = self.terms.values().all(|f| f.abs() <= MAX_FACTOR) && self.number.abs() <= MAX_NUMBER;
        small.then_some(self)
    }

    fn is_zero(&self) -> bool {
        self.terms.is_empty() && self.number == 0
    }

    fn never_below_zero(&self) -> bool {
        self.number >= 0 && self.terms.values().all(|factor| *factor > 0)
    }

    /// `self <= 0`
    fn not_above_zero(self) -> HirFact {
        HirFact { terms: self.terms.into_iter().collect(), max: -self.number }
    }
}

fn symbol(op: BinOp) -> Option<&'static str> {
    Some(match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        _ => return None,
    })
}

fn unreadable(message: impl Into<String>, span: Span) -> SemaError {
    let mut e = err(message, span);
    e.code = "E0047";
    e.hint = Some(
        "use comparisons joined by `&&`, of `usize` parameters, their `usize` fields, `len()`, `byte_len()` and numbers, \
         with `+`, `-` and `*` by a number, or `n != 0` for an integer parameter; check anything else in the body"
            .into(),
    );
    e
}

/// Every `checked` in front of an argument has to be in front of one that its function requires
/// something of.
pub(super) fn check_marked_args(mono: &MonoContext<'_>) -> Vec<ModuleError> {
    let mut errors = Vec::new();
    for (callee, param, module, span) in &mono.marked_args {
        if mono.requires.get(callee).into_iter().flatten().any(|r| r.is_about(*param)) {
            continue;
        }
        // What a function with an error requires may be unknown.
        if mono.functions[*callee].is_none() {
            continue;
        }
        errors.push(ModuleError {
            mod_idx: module.checked_sub(1),
            code: "E0047",
            message: "`checked` means nothing here: the function requires nothing of this argument".into(),
            hint: Some("remove `checked`".into()),
            span: *span,
            fixes: Vec::new(),
        });
    }
    errors
}

impl FnChecker<'_, '_> {
    /// Reads the condition of the function with these parameters, one entry for each `&&`.
    pub(super) fn check_requires(
        &mut self,
        cond: &Expr,
        params: &[HirParam],
    ) -> Result<Vec<HirRequires>, SemaError> {
        let cond = self.check_expr(cond, Some(&Ty::Bool))?;
        if cond.ty != Ty::Bool {
            return Err(err(
                format!("type mismatch: `requires` needs a `bool`, found `{}`", self.show(&cond.ty)),
                cond.span,
            ));
        }
        let mut out = Vec::new();
        self.conditions(&cond, params, &mut out)?;
        Ok(out)
    }

    fn conditions(
        &self,
        cond: &HirExpr,
        params: &[HirParam],
        out: &mut Vec<HirRequires>,
    ) -> Result<(), SemaError> {
        let HirExprKind::Binary { op, lhs, rhs } = &cond.kind else {
            return Err(unreadable("the compiler cannot prove this kind of condition", cond.span));
        };
        if *op == BinOp::And {
            self.conditions(lhs, params, out)?;
            return self.conditions(rhs, params, out);
        }
        if let Some(requires) = self.not_zero(*op, lhs, rhs, params)? {
            out.push(requires);
            return Ok(());
        }
        let symbol = symbol(*op).filter(|_| cond.ty == Ty::Bool);
        let symbol = symbol.ok_or_else(|| unreadable("the compiler cannot prove this kind of condition", cond.span))?;
        let (a, a_text) = self.linear(lhs, params)?;
        let (b, b_text) = self.linear(rhs, params)?;
        let text = format!("{a_text} {symbol} {b_text}");
        let too_large = || unreadable("a number in this condition is too large", cond.span);
        // `x - y + by <= 0`
        let fact = |x: Linear, y: Linear, by: i128| {
            let sum = x.plus(-1, y).and_then(|sum| sum.plus(1, Linear::number(by)));
            sum.map(Linear::not_above_zero).ok_or_else(too_large)
        };
        let facts = match op {
            BinOp::Lt => vec![fact(a, b, 1)?],
            BinOp::Le => vec![fact(a, b, 0)?],
            BinOp::Gt => vec![fact(b, a, 1)?],
            BinOp::Ge => vec![fact(b, a, 0)?],
            BinOp::Eq => {
                let less = fact(a, b, 0)?;
                let greater = less.terms.iter().map(|(t, factor)| (t.clone(), -factor)).collect();
                vec![HirFact { terms: greater, max: -less.max }, less]
            }
            _ => match (a.is_zero(), b.is_zero()) {
                (false, true) if a.never_below_zero() => vec![fact(b, a, 1)?],
                (true, false) if b.never_below_zero() => vec![fact(a, b, 1)?],
                _ => return Err(unreadable("`!=` can only be proven for `0`", cond.span)),
            },
        };
        out.push(HirRequires { text, facts });
        Ok(())
    }

    /// `n != 0` for a parameter of another type than `usize`.
    fn not_zero(&self, op: BinOp, lhs: &HirExpr, rhs: &HirExpr, params: &[HirParam]) -> Result<Option<HirRequires>, SemaError> {
        let n = match (&lhs.kind, &rhs.kind) {
            (HirExprKind::Place(p), _) if literal(rhs) == Some(0) => p,
            (_, HirExprKind::Place(p)) if literal(lhs) == Some(0) => p,
            _ => return Ok(None),
        };
        let is_followed = n.ty != Ty::Usize && n.ty.is_int() && n.ty.int_bits().is_some_and(|bits| bits <= 64);
        if op != BinOp::Ne || !is_followed || !matches!(n.kind, HirPlaceKind::Local(_)) {
            return Ok(None);
        }
        let (mut term, text) = self.param_place(n, false, params)?;
        term.is_zero = true;
        Ok(Some(HirRequires { text: format!("{text} != 0"), facts: vec![HirFact { terms: vec![(term, 1)], max: 0 }] }))
    }

    /// The value of `e`, and how to write it.
    fn linear(&self, e: &HirExpr, params: &[HirParam]) -> Result<(Linear, String), SemaError> {
        if e.ty != Ty::Usize {
            return Err(unreadable(format!("`requires` compares `usize` values, found `{}`", self.show(&e.ty)), e.span));
        }
        let number = |n: i128| (Linear::number(n), n.to_string());
        match &e.kind {
            HirExprKind::UsizeLit(n) => Ok(number((*n).into())),
            HirExprKind::IntVal(n) if *n < 1 << 64 => Ok(number(*n as i128)),
            HirExprKind::Place(p) => {
                let (term, text) = self.param_place(p, false, params)?;
                Ok((Linear::term(term), text))
            }
            HirExprKind::Call { callee, args } => {
                let len = match callee {
                    HirCallee::Fn(f) => self.mono.len_fns.get(f).cloned(),
                    HirCallee::Builtin(Builtin::SliceLen(_) | Builtin::SliceMutLen(_)) => {
                        Some(LenFn { fields: Vec::new(), is_len: true, is_empty: false })
                    }
                    _ => None,
                };
                match (args.as_slice(), len) {
                    ([HirArg::Value(HirExpr { kind: HirExprKind::Place(p), .. }) | HirArg::Inout(p)], Some(len)) => {
                        let (mut term, text) = self.param_place(p, len.is_len, params)?;
                        term.fields.extend(len.fields);
                        Ok((Linear::term(term), format!("{text}.{}()", if self.mono.is_text(&p.ty) { "byte_len" } else { "len" })))
                    }
                    _ => Err(unreadable("only `len()` of a list or slice, or `byte_len()` of a text, can be called in `requires`", e.span)),
                }
            }
            HirExprKind::Binary { op: op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), lhs, rhs } => {
                let ((a, a_text), (b, b_text)) = (self.linear(lhs, params)?, self.linear(rhs, params)?);
                let inner = |side: &HirExpr, text: String, is_right: bool| match side.kind {
                    HirExprKind::Binary { op: BinOp::Add | BinOp::Sub, .. } if *op == BinOp::Mul || is_right => {
                        format!("({text})")
                    }
                    _ => text,
                };
                let symbol = symbol(*op).expect("an operator with a symbol");
                let text = format!("{} {symbol} {}", inner(lhs, a_text, false), inner(rhs, b_text, true));
                let sum = match op {
                    BinOp::Add => a.plus(1, b),
                    BinOp::Sub => a.plus(-1, b),
                    _ => {
                        let (value, number) = match (a.terms.is_empty(), b.terms.is_empty()) {
                            (_, true) => (a, b.number),
                            (true, _) => (b, a.number),
                            _ => return Err(unreadable("one side of `*` in `requires` must be a number", e.span)),
                        };
                        i64::try_from(number).ok().and_then(|n| Linear::default().plus(n, value))
                    }
                };
                Ok((sum.ok_or_else(|| unreadable("a number in this condition is too large", e.span))?, text))
            }
            _ => Err(unreadable("the compiler cannot prove anything about this value", e.span)),
        }
    }

    /// A parameter or a field of one, and how to write it.
    fn param_place(&self, p: &HirPlace, is_len: bool, params: &[HirParam]) -> Result<(HirTerm, String), SemaError> {
        match &p.kind {
            HirPlaceKind::Local(id) => match params.iter().position(|p| p.local_id == *id) {
                Some(param) => {
                    Ok((HirTerm { param, fields: Vec::new(), is_len, is_zero: false }, params[param].name.clone()))
                }
                None => Err(unreadable("`requires` can only be about parameters", p.span)),
            },
            HirPlaceKind::Field { base, field_idx: field } => {
                let (mut term, text) = self.param_place(base, is_len, params)?;
                term.fields.push(*field);
                let name = match base.ty {
                    Ty::Struct(id) => self.mono.structs[id].fields[*field].0.clone(),
                    _ => field.to_string(),
                };
                Ok((term, format!("{text}.{name}")))
            }
            _ => Err(unreadable("the compiler cannot prove anything about an element", p.span)),
        }
    }
}
