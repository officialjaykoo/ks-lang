//! Lengths of containers: after a copy, a new value, a slice or a call.

use std::collections::BTreeSet;

use ks_sema::{Builtin, LangItem, LenEffect, Ty};

use crate::passes::bounds::has_len;
use crate::ir::*;

use super::locals::container;
use super::state::{MAX_SUMS, State, Sum, Terms, at_most};
use super::Facts;

impl<'a> Facts<'a> {
    pub(super) fn len(&self, c: Container) -> Option<Term> {
        (!self.locals.is_shared(c.local)).then_some(Term::Len(c))
    }

    /// Says about `x`, which is `y` now, what is known about `y`. Only if `x` may be something else
    /// on another way: where they meet, both have to say the same.
    pub(super) fn copy_facts(&self, dst: &Place, x: &Term, y: &Term, state: &mut State) {
        if !dst.projection.is_empty() || !self.varies[dst.local.0 as usize] {
            return;
        }
        let swap = Fact::new([(y.clone(), 1), (x.clone(), -1)], 0);
        let about = |(terms, max, source, factor): (&Terms, i128, &Source, i64)| {
            (Fact { terms: terms.clone(), max }.plus(-factor, &swap), source.clone())
        };
        let facts: Vec<(Fact, Source)> = state.about(y).map(about).collect();
        if facts.len() <= MAX_SUMS {
            facts.into_iter().for_each(|(fact, source)| state.learn(fact, source));
        }
    }

    /// The lengths and `usize` fields in `to`, which has the type `ty`, are those in `from`.
    pub(super) fn same_lengths(&self, to: &Container, from: &Container, ty: &Ty, block: usize, state: &mut State) {
        if to.local != from.local && !self.locals.is_shared(to.local) && !self.locals.is_shared(from.local) {
            self.learn_same_lengths(to, from, ty, block, state);
        }
    }

    pub(super) fn learn_same_lengths(&self, to: &Container, from: &Container, ty: &Ty, block: usize, state: &mut State) {
        if has_len(ty, self.locals.cx.tables) || *ty == Ty::Str {
            let [x, y] = [to, from].map(|c| (Some(Term::Len(c.clone())), 0));
            self.learn_equal(&x, &y, block, state);
        } else if matches!(ty, Ty::Struct(_) | Ty::Tuple(_)) {
            let is_inside = |t: &&Term| match t {
                Term::Len(c) | Term::Field(c) => c.local == from.local && c.fields.starts_with(&from.fields),
                Term::Product(..) | Term::Local(_) | Term::Signed(_) | Term::IsZero(_) => false,
            };
            let inside: BTreeSet<Term> =
                state.facts.keys().flat_map(|terms| terms.iter()).map(|(t, _)| t).filter(is_inside).cloned().collect();
            for y in inside {
                let moved = |c: &Container| {
                    let rest = &c.fields[from.fields.len()..];
                    Container { local: to.local, fields: [&to.fields, rest].concat() }
                };
                let x = match &y {
                    Term::Len(c) => Term::Len(moved(c)),
                    Term::Field(c) => Term::Field(moved(c)),
                    Term::Product(..) | Term::Local(_) | Term::Signed(_) | Term::IsZero(_) => continue,
                };
                self.learn_equal(&(Some(x), 0), &(Some(y), 0), block, state);
            }
        }
    }

    /// The lengths in `to` after it got the value `rv`.
    pub(super) fn lengths(&self, to: &Container, rv: &Rvalue, block: usize, state: &mut State) {
        let from = |op: &Operand| match op {
            Operand::Copy(p) | Operand::Move(p) => container(p.local, &p.projection),
            Operand::Const(_) => None,
        };
        // Numbers from before `to` had a new value. If they were in it, they are gone.
        let other = |v: &Sum| match &v.0 {
            Some(t) => !t.roots().contains(&to.local),
            None => true,
        };
        match rv {
            Rvalue::Use(Operand::Const(MirConst::Str(s))) => {
                self.learn_equal(&(Some(Term::Len(to.clone())), 0), &(None, s.len() as i128), block, state);
            }
            Rvalue::Use(op) => {
                if let Some(from) = from(op) {
                    self.same_lengths(to, &from, op.ty(), block, state);
                }
            }
            Rvalue::Aggregate { kind: kind @ (AggregateKind::Struct(_) | AggregateKind::Tuple), operands } => {
                for (i, op) in operands.iter().enumerate() {
                    let mut to = to.clone();
                    to.fields.push(if matches!(kind, AggregateKind::Tuple) { Part::Tuple(i) } else { Part::Field(i) });
                    if *op.ty() == Ty::Usize {
                        if let Some(y) = self.number(op).filter(other) {
                            self.learn_equal(&(Some(Term::Field(to)), 0), &y, block, state);
                        }
                    } else if let Some(from) = from(op) {
                        self.same_lengths(&to, &from, op.ty(), block, state);
                    }
                }
            }
            // The range is in the container, so nothing here wraps.
            Rvalue::Slice { base, start, end, .. } => {
                let start = start.as_ref().map_or(Some((None, 0)), |op| self.number(op)).filter(other);
                let end = end.as_ref().map_or_else(|| self.base_len(base), |op| self.number(op)).filter(other);
                if let (Some(start), Some(end)) = (start, end) {
                    // `len + start - end` is zero.
                    let len = at_most(&(Some(Term::Len(to.clone())), 0), &end, 0);
                    let sum = len.plus(1, &at_most(&start, &(None, 0), 0));
                    let source = Source::Assign(BasicBlockId(block as u32));
                    state.learn(Fact::new([], 0).plus(-1, &sum), source.clone());
                    state.learn(sum, source);
                }
            }
            _ => {}
        }
    }

    /// The number of elements of what a slice or a vector is taken from.
    pub fn base_len(&self, base: &MirSliceBase) -> Option<Sum> {
        match base {
            MirSliceBase::Place(p) | MirSliceBase::Operand(Operand::Copy(p) | Operand::Move(p)) => self.place_len(p),
            MirSliceBase::Operand(Operand::Const(MirConst::Str(s))) => Some((None, s.len() as i128)),
            MirSliceBase::Operand(Operand::Const(_)) => None,
        }
    }

    pub fn place_len(&self, p: &Place) -> Option<Sum> {
        match &p.ty {
            // The list in it.
            Ty::Struct(id) if matches!(self.locals.cx.tables.structs[*id].lang, Some(LangItem::Bytes | LangItem::String)) => {
                let mut list = container(p.local, &p.projection)?;
                list.fields.push(Part::Field(0));
                Some((Some(self.len(list)?), 0))
            }
            Ty::Array { len, .. } => Some((None, *len as i128)),
            Ty::Str => Some((Some(self.len(container(p.local, &p.projection)?)?), 0)),
            Ty::Struct(id) if self.locals.cx.tables.structs[*id].lang == Some(LangItem::Deque) => {
                let len = self.locals.cx.tables.structs[*id].fields.iter().position(|(name, _)| name == "len")?;
                let mut p = p.clone();
                p.projection.push(PlaceElem::Field(len));
                p.ty = Ty::Usize;
                Some((Some(self.locals.field(&p)?), 0))
            }
            ty if has_len(ty, self.locals.cx.tables) => {
                Some((Some(self.len(container(p.local, &p.projection)?)?), 0))
            }
            _ => None,
        }
    }

    /// What holds after a list got one element more or less.
    pub(super) fn resized(&self, block: usize, t: &TerminatorKind, state: &State) -> Vec<(Fact, Source)> {
        let TerminatorKind::Call { callee, args, .. } = t else { return Vec::new() };
        let (Some(effect), Some(MirArg::Inout(p))) = (self.locals.effect(callee), args.first()) else { return Vec::new() };
        if !matches!(effect, LenEffect::Push | LenEffect::Remove | LenEffect::Pop) {
            return Vec::new();
        }
        let Some((Some(len), _)) = self.place_len(p) else { return Vec::new() };
        let at = BasicBlockId(block as u32);
        // No list has as many elements as there are numbers, and what gets removed was there.
        let (exact, source) = match effect {
            LenEffect::Pop => match self.prove(&Fact::new([(len.clone(), -1)], -1), state) {
                Some(steps) => (true, Source::Computed(at, steps.into())),
                None => (false, Source::Assign(at)),
            },
            _ => (true, Source::Assign(at)),
        };
        let mut next = state.moved(&len, &(None, 1), effect != LenEffect::Push, exact);
        if !exact {
            // An empty list stays empty, and none gets longer.
            let upper = state.about(&len).filter(|(.., factor)| *factor > 0);
            next.extend(upper.map(|(terms, max, source, _)| (Fact { terms: terms.clone(), max }, source.clone())));
        }
        next.iter_mut().for_each(|(_, from)| *from = source.clone());
        self.locals.terminator_changes(t, &mut |c| {
            next.retain(|(fact, _)| !fact.terms.iter().any(|(t, _)| *t != len && c.affects(t)));
        });
        next
    }

    /// The lengths that a function of `List`, `Bytes`, `Str` or `String` leaves.
    pub(super) fn call_lengths(&self, callee: &MirCallee, args: &[MirArg], to: Option<&Place>, block: usize, state: &mut State) {
        if let (MirCallee::Builtin(Builtin::SliceFromParts(_) | Builtin::SliceMutFromParts(_)), [_, MirArg::Operand(n)]) =
            (callee, args)
        {
            if let (Some(len), Some(n)) = (to.and_then(|p| self.place_len(p)), self.number(n)) {
                self.learn_equal(&len, &n, block, state);
            }
            return;
        }
        let Some(effect) = self.locals.effect(callee) else { return };
        let first = args.first().and_then(|a| match a {
            MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) | MirArg::Inout(p) => self.place_len(p),
            MirArg::Operand(Operand::Const(MirConst::Str(s))) => Some((None, s.len() as i128)),
            MirArg::Operand(Operand::Const(_)) => None,
        });
        let result = to.and_then(|p| self.place_len(p));
        let (len, now) = match effect {
            LenEffect::View => (result, first),
            LenEffect::Empty => (result, Some((None, 0))),
            LenEffect::Filled => match args.first() {
                Some(MirArg::Operand(n)) => (result, self.number(n)),
                _ => return,
            },
            LenEffect::Clear => (first, Some((None, 0))),
            LenEffect::Push | LenEffect::Remove | LenEffect::Pop | LenEffect::Keep => return,
        };
        if let (Some(len), Some(now)) = (len, now) {
            self.learn_equal(&len, &now, block, state);
        }
    }
}
