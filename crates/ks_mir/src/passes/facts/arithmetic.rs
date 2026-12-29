//! What arithmetic, conversions and comparisons say about their result.

use std::sync::Arc;

use ks_syntax::{BinOp, UnaryOp};

use crate::passes::bounds::{not_zero, Prover};
use crate::ir::*;

use super::locals::{range, whole_local};
use super::loops::MAX_STEP;
use super::products::product;
use super::state::{Because, MAX_FACTOR, Open, State, Sum, Terms, at_most};
use super::Facts;

/// What `op by` multiplies with, or divides by, if facts can have it as a factor.
pub(super) fn factor(op: BinOp, by: i128) -> Option<i64> {
    let by = match op {
        BinOp::Shl | BinOp::Shr => 1i64.checked_shl(u32::try_from(by).ok()?)?,
        _ => i64::try_from(by).ok()?,
    };
    (1..=MAX_FACTOR).contains(&by).then_some(by)
}

pub(super) fn is_comparison(op: BinOp) -> bool {
    matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne)
}

pub(super) fn is_arithmetic(op: BinOp) -> bool {
    use BinOp::*;
    matches!(op, Add | Sub | Mul | Div | Rem | Shl | Shr | BitAnd)
}

impl<'a> Facts<'a> {
    /// The operator that this call is, with where the result goes and what it is about.
    pub(super) fn bit_op<'t>(&self, t: &'t TerminatorKind) -> Option<(&'t Place, BinOp, &'t Operand, &'t Operand)> {
        let TerminatorKind::Call { callee: MirCallee::Fn(f), args, destination: Some(dst), .. } = t else { return None };
        let [MirArg::Operand(lhs), MirArg::Operand(rhs)] = args.as_slice() else { return None };
        let op = *self.locals.cx.bit_ops.get(f)?;
        dst.projection.is_empty().then_some((dst, op, lhs, rhs))
    }

    /// What holds after `x = x + y` or `x = x - y`.
    pub(super) fn next_value(&self, block: usize, s: &StatementKind, state: &State) -> Vec<(Fact, Source)> {
        let StatementKind::Assign(dst, Rvalue::BinaryOp { op: op @ (BinOp::Add | BinOp::Sub), lhs, rhs, .. }) = s else {
            return Vec::new();
        };
        let Some(x) = self.term(dst) else {
            return Vec::new();
        };
        let is_x = |v: &Option<Sum>| matches!(v, Some((Some(t), _)) if *t == x);
        let by = match (self.number(lhs), self.number(rhs)) {
            (a, Some(by)) if is_x(&a) => by,
            (Some(by), b) if is_x(&b) && *op == BinOp::Add => by,
            _ => return Vec::new(),
        };
        if by.0.as_ref() == Some(&x) {
            return Vec::new();
        }
        let minus = *op == BinOp::Sub;
        let exact = self.exact(&(Some(x.clone()), 0), &by, minus, &x, state);
        // It may be anything, and not only smaller or larger.
        if x.is_signed() && exact.is_none() {
            return Vec::new();
        }
        let mut next = state.moved(&x, &by, minus, exact.is_some());
        let at = BasicBlockId(block as u32);
        let is_exact = exact.is_some();
        let steps: Arc<[Step]> = exact.unwrap_or_default().into();
        let exact_source = is_exact.then(|| Source::Computed(at, steps.clone()));
        next.iter_mut().for_each(|(_, source)| *source = Source::Computed(at, steps.clone()));
        // Another name of `x` has a new value too.
        self.locals.statement_changes(s, &mut |c| {
            next.retain(|(fact, _)| !fact.terms.iter().any(|(t, _)| *t != x && c.affects(t)));
        });
        if let (Term::Local(id), (None, by @ 1..=MAX_STEP), false, false) = (&x, by, minus, self.roots.is_empty())
            && let Some(source) = exact_source
        {
            let mut is_alone = true;
            self.locals.statement_changes(s, &mut |c| is_alone &= c.is_local(*id));
            if is_alone {
                next.extend(state.moved_products(*id, by as i64, &self.roots).into_iter().map(|fact| (fact, source.clone())));
            }
        }
        next
    }

    /// What holds if the condition `s` is true, for the ones that `CallCheck` is about.
    pub fn compared(&self, s: &StatementKind) -> Option<Fact> {
        let (op, lhs, rhs) = match s {
            StatementKind::Assign(_, Rvalue::BinaryOp { op, lhs, rhs, .. }) => (op, lhs, rhs),
            StatementKind::Assign(_, Rvalue::AtMost { terms, max }) => return self.sum_at_most(terms, *max),
            _ => return None,
        };
        let (a, b) = (self.number(lhs)?, self.number(rhs)?);
        match op {
            BinOp::Lt => Some(at_most(&a, &b, -1)),
            BinOp::Le => Some(at_most(&a, &b, 0)),
            BinOp::Ge => Some(at_most(&b, &a, 0)),
            BinOp::Ne if b == (None, 0) => self.differs_from_zero(&a),
            _ => None,
        }
    }

    fn sum_at_most(&self, terms: &[(Operand, i64)], max: i128) -> Option<Fact> {
        terms.iter().try_fold(Fact::new([], max), |sum, (op, factor)| {
            let (t, number) = self.number(op)?;
            Some(sum.plus(*factor, &Fact::new(t.map(|t| (t, 1)), -number)))
        })
    }

    /// Steps that show that `a + b`, or `a - b` if `minus`, does not wrap. `x`, the
    /// result, has the same type.
    pub(super) fn exact(&self, a: &Sum, b: &Sum, minus: bool, x: &Term, state: &State) -> Option<Vec<Step>> {
        let (smallest, largest) = self.range(x);
        if x.is_signed() {
            let zero = (None, 0);
            let value = at_most(a, &zero, 0).plus(if minus { -1 } else { 1 }, &at_most(b, &zero, 0));
            // `at_most` has the number on the other side.
            let change = if minus { -b.1 } else { b.1 };
            let upper = Fact { max: value.max + largest, ..value.clone() };
            let below = Fact::new([], 0).plus(-1, &value);
            let lower = Fact { max: below.max - smallest, ..below };
            // A step up cannot get too small, nor one down too large.
            let mut steps = Vec::new();
            if b.0.is_some() || change > 0 {
                steps = self.prove(&upper, state)?;
            }
            if b.0.is_some() || change < 0 {
                steps.extend(self.prove(&lower, state)?);
            }
            return Some(steps);
        }
        let goal = if minus {
            at_most(b, a, 0)
        } else {
            let terms = a.0.iter().chain(&b.0).map(|t| (t.clone(), 1));
            Fact::new(terms, largest - a.1 - b.1)
        };
        // The start of a row is a product, and may take both searches to see that the row fits.
        if goal.terms.len() < 2 || minus {
            return self.prove(&goal, state);
        }
        Prover { facts: self, state, extra: Vec::new() }.prove_fits(&goal)
    }

    /// What `x = value as T` says about `x`.
    pub(super) fn converted(&self, x: &Term, value: &Operand, block: usize, state: &mut State) {
        let (Some(y), Some((from_low, from_high))) = (self.number(value), range(value.ty())) else { return };
        let (low, high) = self.range(x);
        let (zero, x_sum) = ((None, 0), (Some(x.clone()), 0));
        let from_signed = from_low < 0;
        let at = BasicBlockId(block as u32);
        let too_small = (from_low < low).then(|| at_most(&zero, &y, -low));
        let too_large = (from_high > high).then(|| at_most(&y, &zero, high));
        let steps = [too_small, too_large].into_iter().flatten().try_fold(Vec::new(), |mut steps, fits| {
            steps.extend(self.prove(&fits, state)?);
            Some(steps)
        });
        // Bits that are cut off, or that become the sign, only make a number smaller. One below zero
        // gets larger if its type loses the sign and no bits.
        let is_wide = high - low >= from_high - from_low;
        let is_less = !from_signed || steps.is_some();
        let is_more = from_signed && low == 0 && is_wide || steps.is_some();
        let is_exact = steps.is_some();
        let steps: Arc<[Step]> = steps.unwrap_or_default().into();
        for (fact, holds) in [(at_most(&x_sum, &y, 0), is_less), (at_most(&y, &x_sum, 0), is_more)] {
            if holds {
                state.learn(fact, Source::Computed(at, steps.clone()));
            }
        }
        // No other number has the same bits.
        if let (Some(t), 0) = &y
            && is_wide
            && let Some(steps) = self.prove(&not_zero(t), state)
        {
            state.learn(not_zero(x), Source::Computed(at, steps.into()));
        }
        if is_exact {
            // It is a factor only if this is known about it alone.
            if x.is_signed() && !from_signed && !self.roots.is_empty() {
                state.learn(at_most(&zero, &x_sum, 0), Source::Computed(at, steps));
            }
        }
    }

    /// What `x = lhs op rhs` says about `x`, which is none of the operands.
    pub(super) fn computed(&self, x: &Term, op: BinOp, lhs: &Operand, rhs: &Operand, block: usize, state: &mut State) {
        let (a, b) = (self.number(lhs), self.number(rhs));
        let signed = x.is_signed();
        let (_, largest) = self.range(x);
        let bits = i128::BITS - largest.leading_zeros();
        if signed && op == BinOp::BitAnd {
            // One side that is not below zero has no sign bit, so the result has none, nor a bit that
            // this side has not.
            for side in [&a, &b].into_iter().flatten() {
                let zero = (None, 0);
                match side {
                    (None, most) => self.masked(x, *most, block, state),
                    side => {
                        let Some(steps) = self.prove(&at_most(&zero, side, 0), state) else { continue };
                        let source = Source::Computed(BasicBlockId(block as u32), steps.into());
                        let x = (Some(x.clone()), 0);
                        state.learn(at_most(&x, side, 0), source.clone());
                        state.learn(at_most(&zero, &x, 0), source);
                    }
                }
            }
        }
        if signed && !matches!(op, BinOp::Add | BinOp::Sub) {
            return;
        }
        let x = (Some(x.clone()), 0);
        let mut learn = |fact: Fact, steps: Vec<Step>| {
            state.learn(fact, Source::Computed(BasicBlockId(block as u32), steps.into()));
        };
        // The number of bits may have another type.
        let b = match (op, rhs) {
            (BinOp::Shl | BinOp::Shr, Operand::Const(MirConst::Int { val, .. })) => Some((None, *val)),
            _ => b,
        };
        // Only the lower bits of the number of bits count, so with more than there are it is another one.
        let b = b.filter(|b| !matches!(op, BinOp::Shl | BinOp::Shr) || b.0.is_none() && (0..bits.into()).contains(&b.1));
        // The upper bits of any number.
        let learn_top = |learn: &mut dyn FnMut(Fact, Vec<Step>)| {
            if let (BinOp::Shr, Some((None, by))) = (op, &b) {
                learn(at_most(&x, &(None, 0), largest >> by), Vec::new());
            }
        };
        match (op, &a, &b) {
            (BinOp::Add | BinOp::Sub, Some(a), Some(b)) => {
                let minus = op == BinOp::Sub;
                let open = Open { a: a.clone(), b: b.clone(), minus };
                let x = x.0.as_ref().expect("a term");
                let (always, unwrapped) = open.facts(x);
                let exact = self.exact(a, b, minus, x, state);
                if !signed {
                    state.learn(always.clone(), Source::Computed(BasicBlockId(block as u32), Arc::new([])));
                }
                if let Some(steps) = exact {
                    if signed {
                        state.learn(always, Source::Computed(BasicBlockId(block as u32), steps.clone().into()));
                    }
                    state.learn(unwrapped, Source::Computed(BasicBlockId(block as u32), steps.into()));
                } else if !signed {
                    // The same sum has the same value.
                    let same = state.open.iter().find(|(_, o)| **o == open).map(|(y, _)| y.clone());
                    if let Some(y) = same {
                        self.learn_equal(&(Some(x.clone()), 0), &(Some(y), 0), block, state);
                    }
                    state.open.insert(x.clone(), open);
                }
            }
            (BinOp::Rem, a, b) => {
                a.iter().for_each(|a| learn(at_most(&x, a, 0), Vec::new()));
                // Zero as the divisor traps.
                b.iter().for_each(|b| learn(at_most(&x, b, -1), Vec::new()));
            }
            (BinOp::Mul | BinOp::Shl, Some(a), Some((None, by))) | (BinOp::Mul, Some((None, by)), Some(a)) => {
                let Some(by) = factor(op, *by) else { return };
                let zero = (None, 0);
                // `by * a <= 0`, and then `by * a <= largest`
                let times = Fact::new([], 0).plus(by, &at_most(a, &zero, 0));
                let goal = Fact { max: times.max + largest, terms: times.terms.clone() };
                if let Some(steps) = self.prove(&goal, state) {
                    let steps: Arc<[Step]> = steps.into();
                    let upper = at_most(&x, &zero, 0).plus(-1, &times);
                    let lower = Fact::new([], 0).plus(-1, &upper);
                    for fact in [upper, lower] {
                        state.learn(fact, Source::Computed(BasicBlockId(block as u32), steps.clone()));
                    }
                }
            }
            (BinOp::Mul, Some((Some(Term::Local(a)), 0)), Some((Some(Term::Local(b)), 0))) if !self.roots.is_empty() && bits == 64 => {
                let all = Fact::new([(product(*a, *b, &self.roots), 1)], 0);
                learn(at_most(&x, &(None, 0), 0).plus(-1, &all), Vec::new());
                let fits = Fact { max: u64::MAX.into(), ..all.clone() };
                if let Some(steps) = (Prover { facts: self, state, extra: Vec::new() }).prove_fits(&fits) {
                    let at = BasicBlockId(block as u32);
                    state.learn(all.plus(-1, &at_most(&x, &(None, 0), 0)), Source::Computed(at, steps.into()));
                }
            }
            (BinOp::Div | BinOp::Shr, Some(a), b) => {
                if let Some(by) = b.as_ref().filter(|b| b.0.is_none()).and_then(|b| factor(op, b.1)) {
                    // `by * x <= a <= by * x + by - 1`
                    let zero = (None, 0);
                    let lower = at_most(&zero, a, 0).plus(by, &at_most(&x, &zero, 0));
                    learn(Fact::new([], i128::from(by) - 1).plus(-1, &lower), Vec::new());
                    learn(lower, Vec::new());
                }
                if let (BinOp::Div, Some((Some(Term::Local(b)), 0)), Some(Term::Local(q)), false) = (op, b, &x.0, self.roots.is_empty()) {
                    learn(at_most(&(Some(product(*q, *b, &self.roots)), 0), a, 0), Vec::new());
                }
                learn(at_most(&x, a, 0), Vec::new());
                learn_top(&mut learn);
            }
            (BinOp::Shr, None, _) => learn_top(&mut learn),
            (BinOp::BitAnd, a, b) => {
                a.iter().chain(b).for_each(|v| learn(at_most(&x, v, 0), Vec::new()));
            }
            _ => {}
        }
    }

    /// `x` has only bits that `mask` has. One below zero has the sign bit.
    pub(super) fn masked(&self, x: &Term, mask: i128, block: usize, state: &mut State) {
        if mask < 0 {
            return;
        }
        let source = Source::Computed(BasicBlockId(block as u32), Arc::new([]));
        let (x, zero) = ((Some(x.clone()), 0), (None, 0));
        state.learn(at_most(&x, &zero, mask), source.clone());
        state.learn(at_most(&zero, &x, 0), source);
    }

    /// True if `flag` cannot be `value`: that would say something that is known to be wrong.
    pub(super) fn never(&self, flag: LocalId, value: bool, state: &State) -> bool {
        let said = state.when.iter().filter(|((f, v, _), _)| *f == flag && *v == value);
        let opposite = |(terms, max): (&Terms, i128)| Fact::new(terms.iter().map(|(t, factor)| (t.clone(), -factor)), -max - 1);
        said.map(|((.., terms), (max, _))| opposite((terms, *max))).any(|fact| self.prove(&fact, state).is_some())
    }

    /// What `flag = rv` says about other values.
    pub(super) fn flag(&self, flag: LocalId, rv: &Rvalue, block: usize, state: &mut State) {
        let learn = |value: bool, fact: Fact, source: Because, state: &mut State| {
            if !fact.terms.is_empty() {
                state.when.insert((flag, value, Arc::new(fact.terms)), (fact.max, source));
            }
        };
        // `flag` is `now` only if `op` is `if_is`.
        let follow = |op: &Operand, if_is: bool, now: bool, state: &mut State| {
            let Some(from) = whole_local(op).filter(|f| *f != flag) else {
                return;
            };
            let same: Vec<_> = (state.when.iter())
                .filter(|((f, v, _), _)| *f == from && *v == if_is)
                .map(|((_, _, terms), (max, source))| (Fact { terms: terms.to_vec(), max: *max }, source.clone()))
                .collect();
            for (fact, source) in same {
                learn(now, fact, source, state);
            }
        };
        match rv {
            Rvalue::Use(Operand::Const(MirConst::Bool(b))) => {
                state.known.insert(flag, *b);
            }
            Rvalue::Use(op) => [true, false].into_iter().for_each(|v| follow(op, v, v, state)),
            Rvalue::UnaryOp { op: UnaryOp::Not, operand, .. } => {
                [true, false].into_iter().for_each(|v| follow(operand, !v, v, state));
            }
            Rvalue::BinaryOp { op: op @ (BinOp::BitAnd | BinOp::BitOr), lhs, rhs, .. } => {
                let v = *op == BinOp::BitAnd;
                follow(lhs, v, v, state);
                follow(rhs, v, v, state);
            }
            Rvalue::AtMost { terms, max } if self.locals.cx.level >= 13 => {
                let Some(yes) = self.sum_at_most(terms, *max) else { return };
                let no = Fact::new(yes.terms.iter().map(|(t, factor)| (t.clone(), -factor)), -yes.max - 1);
                learn(true, yes, Because::Flag(Vec::new()), state);
                learn(false, no, Because::Flag(Vec::new()), state);
            }
            Rvalue::BinaryOp { op, lhs, rhs, .. } if is_comparison(*op) => {
                let (Some(a), Some(b)) = (self.number(lhs), self.number(rhs)) else {
                    return;
                };
                let (less, not_greater) = (at_most(&a, &b, -1), at_most(&a, &b, 0));
                let (greater, not_less) = (at_most(&b, &a, -1), at_most(&b, &a, 0));
                // If one is known not to be more than the other, and they differ, it is less.
                let differ = || {
                    let sides = [(&not_greater, &less), (&not_less, &greater)];
                    let known = sides.into_iter().filter(|(f, _)| self.prove(f, state).is_some()).map(|(_, f)| f.clone());
                    // A signed number may be on either side of zero.
                    let signed = match (&a, &b) {
                        ((Some(t), 0), (None, 0)) | ((None, 0), (Some(t), 0)) if t.is_signed() => Some(not_zero(t)),
                        _ => None,
                    };
                    known.chain(signed).collect()
                };
                let (yes, no) = match op {
                    BinOp::Lt => {
                        let is = |op: &Operand, id: LocalId| whole_local(op) == Some(id);
                        let stride = self.strides.iter().find(|s| s.header == block && is(lhs, s.counter) && is(rhs, s.split));
                        let end = stride.and_then(|s| Some(at_most(&a, &self.number(&s.end)?, -s.width)));
                        let start = stride.and_then(|s| Some(at_most(&self.number(&s.start)?, &b, 0)));
                        ([less].into_iter().chain(end).collect(), [not_less].into_iter().chain(start).collect())
                    }
                    BinOp::Le => (vec![not_greater], vec![greater]),
                    BinOp::Gt => (vec![greater], vec![not_greater]),
                    BinOp::Ge => (vec![not_less], vec![less]),
                    BinOp::Eq => {
                        let no: Vec<Fact> = differ();
                        (vec![not_greater, not_less], no)
                    }
                    _ => {
                        let yes: Vec<Fact> = differ();
                        (yes, vec![not_greater, not_less])
                    }
                };
                yes.into_iter().for_each(|f| learn(true, f, Because::Flag(Vec::new()), state));
                no.into_iter().for_each(|f| learn(false, f, Because::Flag(Vec::new()), state));
            }
            _ => {}
        }
    }
}
