//! What a statement or the end of a block does to the facts. `arithmetic` and `sizes` have the details.

use std::sync::Arc;

use ks_sema::{Builtin, Ty};
use ks_syntax::{BinOp, UnaryOp};

use crate::passes::bounds::{divisor, divisor_goals, goal, not_zero, range_goals, Prover};
use crate::passes::soa::type_after;
use crate::ir::*;

use super::locals::{Change, constant, container, has_size, range, whole_local};
use super::state::{Because, State, Sum, at_most};
use super::used::checked_places;
use super::Facts;

impl<'a> Facts<'a> {
    /// What holds at the start of `block`; `None` if it cannot run.
    pub fn at_entry(&self, block: usize) -> Option<&State> {
        self.entry[block].as_deref()
    }

    pub fn number(&self, op: &Operand) -> Option<Sum> {
        match op {
            Operand::Const(c) => Some((None, constant(c)?)),
            Operand::Copy(p) | Operand::Move(p) => {
                let t = self.term(p)?;
                match t.as_local().and_then(|id| self.locals.constant(id)) {
                    Some(c) => Some((None, c)),
                    None => Some((Some(t), 0)),
                }
            }
        }
    }

    pub(super) fn term(&self, p: &Place) -> Option<Term> {
        if p.projection.is_empty() { self.local(p.local) } else { self.locals.field(p) }
    }

    pub(super) fn local(&self, id: LocalId) -> Option<Term> {
        if !self.used[id.0 as usize] || self.locals.is_shared(id) {
            return None;
        }
        let (low, _) = self.locals.ranges[id.0 as usize]?;
        Some(if low < 0 { Term::Signed(id) } else { Term::Local(id) })
    }

    /// The smallest and the largest value of the type that `t` has. A local of a kernel, which is not
    /// one of this body (see `around`), counts as one with 64 bits.
    pub(super) fn range(&self, t: &Term) -> (i128, i128) {
        let wide = if t.is_signed() { (i64::MIN.into(), i64::MAX.into()) } else { (0, u64::MAX.into()) };
        t.as_local().and_then(|id| *self.locals.ranges.get(id.0 as usize)?).unwrap_or(wide)
    }

    /// `n != 0`
    pub(super) fn differs_from_zero(&self, n: &Sum) -> Option<Fact> {
        match n {
            (Some(t), 0) => Some(not_zero(t)),
            (None, n) => Some(Fact::new([], if *n == 0 { -1 } else { 0 })),
            _ => None,
        }
    }

    pub(super) fn follows(&self, t: &Term) -> bool {
        match t {
            Term::Product(..) | Term::Local(_) | Term::Signed(_) | Term::IsZero(_) => t.roots().iter().all(|id| self.local(*id).is_some()),
            Term::Len(c) | Term::Field(c) => !self.locals.is_shared(c.local),
        }
    }

    pub(super) fn learn_equal(&self, x: &Sum, y: &Sum, block: usize, state: &mut State) {
        let source = Source::Assign(BasicBlockId(block as u32));
        state.learn(at_most(x, y, 0), source.clone());
        state.learn(at_most(y, x, 0), source);
    }

    /// Forgets the local. What it says about two others stays.
    pub fn forget_local(&self, id: LocalId, state: &mut State) {
        state.forget(&Change::Local(id), &self.roots);
    }

    fn forget(&self, change: &Change, state: &mut State) {
        let (Change::Local(id) | Change::Field(Container { local: id, .. }) | Change::Scalars(id)) = change;
        if self.tracked[id.0 as usize] {
            state.forget(change, &self.roots);
        }
    }

    /// Goes on to what holds after `s`, a statement of `block`.
    pub fn statement(&self, block: usize, s: &StatementKind, state: &mut State) {
        if let StatementKind::Assign(dst, rv) = s {
            for p in checked_places(rv).into_iter().chain([dst]) {
                self.passed(block, p, state);
            }
        }
        // The address is computed here, and that checks the indices.
        if let StatementKind::BindBorrow { place, .. } = s {
            self.passed(block, place, state);
        }
        for goal in range_goals(s, self).into_iter().flatten().flatten().filter(|g| !g.terms.is_empty()) {
            state.learn(goal, Source::Index(BasicBlockId(block as u32)));
            self.settle(block, state);
        }
        // A signed divisor may still be below zero, which the last goal says.
        if let Some(goal) = divisor(s).and_then(|by| divisor_goals(by, self).pop())
            && !goal.terms.is_empty()
        {
            state.learn(goal, Source::Index(BasicBlockId(block as u32)));
        }
        // What needs arithmetic, see `Cx::level`.
        let has_arithmetic = self.locals.cx.level >= 13;
        let next = if has_arithmetic { self.next_value(block, s, state) } else { Vec::new() };
        self.locals.statement_changes(s, &mut |c| self.forget(&c, state));
        for (fact, source) in next {
            state.learn(fact, source);
        }
        let (dst, rv) = match s {
            StatementKind::Assign(dst, rv) => (dst, rv),
            StatementKind::BindBorrow { local, place } => {
                let to = Container { local: *local, fields: Vec::new() };
                if let Some(from) = container(place.local, &place.projection) {
                    self.same_lengths(&to, &from, &place.ty, block, state);
                }
                return;
            }
            _ => return,
        };
        if self.locals.is_shared(dst.local) {
            return;
        }
        if let Some(to) = container(dst.local, &dst.projection) {
            self.lengths(&to, rv, block, state);
        }
        if let Some(x) = self.term(dst) {
            let same = |op: &Operand| matches!(op, Operand::Copy(p) | Operand::Move(p) if p == dst);
            let value = match rv {
                // `Source::Constant` says it wherever the local is used.
                _ if dst.projection.is_empty() && self.locals.constant(dst.local).is_some() => None,
                Rvalue::Use(op) if !same(op) => {
                    let value = self.number(op);
                    if let Some((Some(y), 0)) = &value {
                        self.copy_facts(dst, &x, y, state);
                    }
                    value
                }
                Rvalue::ContainerLen(p) => {
                    container(p.local, &p.projection).and_then(|c| self.len(c)).map(|t| (Some(t), 0))
                }
                Rvalue::Select { .. } | Rvalue::BinaryOp { .. } | Rvalue::UnaryOp { .. } | Rvalue::Cast { .. } if !has_arithmetic => None,
                // If the condition is known, it is one of the two.
                Rvalue::Select { cond, on_true, on_false } => {
                    let never = |value: bool| whole_local(cond).is_some_and(|flag| self.never(flag, value, state));
                    let value = if never(true) { Some(on_false) } else { never(false).then_some(on_true) };
                    value.filter(|op| !same(op)).and_then(|op| self.number(op))
                }
                Rvalue::BinaryOp { op, lhs, rhs, .. } if same(lhs) || same(rhs) => {
                    // `x &= 15`
                    if *op == BinOp::BitAnd
                        && let Some((None, most)) = [lhs, rhs].into_iter().filter_map(|op| self.number(op)).find(|n| n.0.is_none())
                    {
                        self.masked(&x, most, block, state);
                    }
                    None
                }
                Rvalue::BinaryOp { op, lhs, rhs, .. } => {
                    self.computed(&x, *op, lhs, rhs, block, state);
                    if dst.projection.is_empty() {
                        self.repeated(dst.local, Some(*op), lhs, Some(rhs), block, state);
                    }
                    None
                }
                Rvalue::UnaryOp { op: UnaryOp::Neg, operand, .. } if !same(operand) => {
                    let zero = Operand::Const(MirConst::Int { val: 0, ty: Ty::I64 });
                    self.computed(&x, BinOp::Sub, &zero, operand, block, state);
                    None
                }
                Rvalue::Cast { operand, .. } if same(operand) => None,
                Rvalue::Cast { operand, .. } => {
                    if self.number(operand).is_some() {
                        self.converted(&x, operand, block, state);
                    } else if let Some((0, max)) = range(operand.ty())
                        && max < self.range(&x).1
                    {
                        let source = Source::Computed(BasicBlockId(block as u32), Arc::new([]));
                        state.learn(Fact::new([(x.clone(), 1)], max), source);
                    }
                    if dst.projection.is_empty() {
                        self.repeated(dst.local, None, operand, None, block, state);
                    }
                    None
                }
                _ => None,
            };
            if let Some(y) = value {
                let is_not_zero = match &y {
                    (Some(t), 0) => state.has(&not_zero(t)),
                    // Where ways meet, others may only know this.
                    (None, n) => *n != 0 && dst.projection.is_empty() && self.varies[dst.local.0 as usize],
                    _ => false,
                };
                if x.is_signed() && is_not_zero {
                    state.learn(not_zero(&x), Source::Assign(BasicBlockId(block as u32)));
                }
                self.learn_equal(&(Some(x), 0), &y, block, state);
            }
        } else if dst.projection.is_empty() && self.flags[dst.local.0 as usize] {
            self.flag(dst.local, rv, block, state);
        }
    }

    /// The largest value that `t` can have. No list takes more than half of the address space.
    /// `None` for a product, which is above what any goal allows for.
    pub fn largest(&self, t: &Term) -> Option<i128> {
        let c = match t {
            Term::Product(..) => return None,
            Term::Len(c) => c,
            Term::IsZero(_) => return Some(1),
            Term::Signed(_) | Term::Local(_) | Term::Field(_) => return Some(self.range(t).1),
        };
        let mut p = Place::from_local(c.local, Ty::Unit);
        p.projection = c.fields.iter().map(|f| f.elem()).collect();
        if type_after(&p, p.projection.len(), &self.decls, self.locals.cx.tables) == Some(&Ty::Str) {
            return Some(i64::MAX.into());
        }
        p.projection.push(PlaceElem::Index(RETURN_PLACE));
        let size = match type_after(&p, p.projection.len(), &self.decls, self.locals.cx.tables) {
            Some(Ty::U8 | Ty::I8 | Ty::Bool) => 1,
            Some(Ty::U16 | Ty::I16) => 2,
            Some(Ty::U32 | Ty::I32 | Ty::F32 | Ty::Char) => 4,
            Some(Ty::U64 | Ty::I64 | Ty::F64 | Ty::Usize) => 8,
            Some(ty) if has_size(ty, self.locals.cx.tables) => 1,
            // It may have no size.
            _ => return Some(u64::MAX.into()),
        };
        Some(i128::from(i64::MAX) / size)
    }

    /// The program goes on after an access to `p`, so its indices were in bounds.
    pub fn passed(&self, block: usize, p: &Place, state: &mut State) {
        // Nothing is read or written, so nothing is checked.
        if p.ty == Ty::Unit {
            return;
        }
        let before = state.facts.len();
        for i in 0..p.projection.len() {
            if let Some((index, fact, _)) = goal(p, i, self, self.locals.cx) {
                let fact = match self.locals.constant(index) {
                    Some(c) => fact.plus(-1, &Fact::new([(Term::Local(index), 1)], c)),
                    None => fact,
                };
                if fact.max < 0 || fact.terms.iter().any(|(_, factor)| *factor > 0) {
                    state.learn(fact, Source::Index(BasicBlockId(block as u32)));
                }
            }
        }
        if state.facts.len() != before {
            self.settle(block, state);
        }
    }

    /// Learns what sums and differences are now that something shows that they did not wrap.
    fn settle(&self, block: usize, state: &mut State) {
        if state.open.is_empty() || self.locals.cx.level < 13 {
            return;
        }
        for (x, open) in state.open.clone() {
            let (_, unwrapped) = open.facts(&x);
            if state.has(&unwrapped) {
                continue;
            }
            let steps = if open.minus {
                self.exact(&open.a, &open.b, true, &x, state)
            } else {
                // A sum that wrapped is less than each of its parts.
                let sum = (Some(x), 0);
                [&open.a, &open.b].into_iter().find_map(|part| self.prove(&at_most(part, &sum, 0), state))
            };
            if let Some(steps) = steps {
                state.learn(unwrapped, Source::Computed(BasicBlockId(block as u32), steps.into()));
            }
        }
    }

    pub fn prove(&self, goal: &Fact, state: &State) -> Option<Vec<Step>> {
        if goal.terms.is_empty() {
            return (goal.max >= 0).then(Vec::new);
        }
        Prover { facts: self, state, extra: Vec::new() }.prove_once(goal)
    }

    /// True if `goal` can be proven, with all that the prover may try.
    pub(in crate::passes) fn prove_all(&self, goal: &Fact, state: &State) -> bool {
        Prover { facts: self, state, extra: Vec::new() }.prove(goal).is_some()
    }

    /// What holds on the way to each block after this one.
    pub(super) fn terminator(&self, block: usize, t: &TerminatorKind, mut state: State) -> Vec<(usize, Arc<State>)> {
        let at = BasicBlockId(block as u32);
        if let TerminatorKind::SwitchInt { discr, targets, otherwise, .. } = t
            && let [(value, target)] = targets.as_slice()
            && let Some(flag) = whole_local(discr)
            && *discr.ty() == Ty::Bool
            && !self.locals.is_shared(flag)
        {
            let way = |mut state: State, target: &BasicBlockId, value: bool| {
                state.decide(flag, value, Source::Branch(at));
                // Nothing reads a temporary condition twice.
                if self.unnamed[flag.0 as usize] {
                    state.when.retain(|(f, ..), _| *f != flag);
                    state.known.remove(&flag);
                }
                (target.0 as usize, Arc::new(state))
            };
            return vec![way(state.clone(), target, *value != 0), way(state, otherwise, *value == 0)];
        }
        if let TerminatorKind::Drop { .. } = t {
            self.locals.terminator_changes(t, &mut |c| self.forget(&c, &mut state));
        }
        if let TerminatorKind::Call { callee, args, destination, .. } = t {
            for a in args {
                if let (MirCallee::Fn(_), MirArg::Inout(p) | MirArg::Operand(Operand::Copy(p) | Operand::Move(p))) = (callee, a) {
                    self.passed(block, p, &mut state);
                }
            }
            let resized = self.resized(block, t, &state);
            self.locals.terminator_changes(t, &mut |c| self.forget(&c, &mut state));
            resized.into_iter().for_each(|(fact, source)| state.learn(fact, source));
            self.call_lengths(callee, args, destination.as_ref(), block, &mut state);
            if let Some(d) = destination
                && d.projection.is_empty()
                && let Some(x) = self.local(d.local)
                && let Some(len) = self.locals.len_of(callee, args).filter(|t| self.follows(t))
            {
                self.learn_equal(&(Some(x), 0), &(Some(len), 0), block, &mut state);
            }
            if let Some((d, op, lhs, rhs)) = self.bit_op(t).filter(|_| self.locals.cx.level >= 13)
                && let Some(x) = self.local(d.local)
                && [lhs, rhs].iter().all(|op| whole_local(op) != Some(d.local))
            {
                self.computed(&x, op, lhs, rhs, block, &mut state);
                self.repeated(d.local, Some(op), lhs, Some(rhs), block, &mut state);
            }
            if let Some(d) = destination
                && d.projection.is_empty()
                && self.flags[d.local.0 as usize]
                && !self.locals.is_shared(d.local)
                && let Some((len, true)) = self.locals.measured(callee, args).filter(|(t, _)| self.follows(t))
            {
                for (is_empty, fact) in [(true, Fact::new([(len.clone(), 1)], 0)), (false, Fact::new([(len, -1)], -1))] {
                    state.when.insert((d.local, is_empty, Arc::new(fact.terms)), (fact.max, Because::Flag(Vec::new())));
                }
            }
            if let (MirCallee::Builtin(Builtin::Assert), Some(MirArg::Operand(cond))) = (callee, args.first())
                && let Some(flag) = whole_local(cond).filter(|f| !self.locals.is_shared(*f))
            {
                state.decide(flag, true, Source::Assert(at));
            }
        }
        let state = Arc::new(state);
        t.successors().into_iter().map(|t| (t.0 as usize, state.clone())).collect()
    }
}
