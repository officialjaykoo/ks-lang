// What a `bool` says about other values, and what holds behind a branch.

use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.lower_program.Program
use check.ty.check_types
use parse.tree.NONE
use prove.locals
use prove.prove_places
use prove.proofs
use prove.proofs.Why
use prove.prover.Prover
use prove.state
use prove.terms
use prove.terms.Fact
use prove.terms.Number

impl Prover {
    // The local has the value only if the fact holds.
    fn say(inout self, local: u32, value: bool, fact: Fact) {
        if fact.sum != terms.NOTHING { self.now.say(self.t, state.flag_of(local, value), fact, proofs.SAYS) }
    }

    // The local is `now` only if the operand is `value`.
    fn say_as(inout self, m: Lists, u: Unit, local: u32, now: bool, operand: u32, value: bool) {
        let from = prove_places.whole(m, u, operand)
        if from == NONE || from == local { return }
        let flag = state.flag_of(from, value)
        self.next.clear()
        for of in self.now.when { if of.flag == flag { self.next.push((Fact(sum: of.sum, max: of.max), of.reason)) } }
        for i in 0..self.next.len() {
            let (fact, reason) = self.next[checked i]
            self.now.say(self.t, state.flag_of(local, now), fact, reason)
        }
        self.next.clear()
    }

    // The local, a `bool` that decides something, got its value.
    pub fn set_flag(inout self, p: Program, m: Lists, u: Unit, block: u32, local: u32, ins: Ins) {
        if ins.op == Op.Use {
            if mir_types.kind_of(ins.b) == mir_types.CONST {
                let of = m.constant(u, mir_types.number_of(ins.b))
                if of.kind == ConstKind.Bool { self.now.know(state.flag_of(local, of.low != 0)) }
                if of.kind == ConstKind.Value { self.now.know(state.flag_of(local, of.low.wrapping_to_u32() == check_types.TRUE)) }
                return
            }
            self.say_as(m, u, local, true, ins.b, true)
            return self.say_as(m, u, local, false, ins.b, false)
        }
        if ins.op == Op.Not {
            self.say_as(m, u, local, true, ins.b, false)
            return self.say_as(m, u, local, false, ins.b, true)
        }
        if ins.op == Op.BitAnd || ins.op == Op.BitOr {
            let value = ins.op == Op.BitAnd
            self.say_as(m, u, local, value, ins.b, value)
            return self.say_as(m, u, local, value, ins.c, value)
        }
        if ins.op == Op.AtMost {
            match self.sum_at_most(m, u, ins) {
                Some(yes) => {
                    let no = self.t.opposite(yes)
                    self.say(local, true, yes)
                    self.say(local, false, no)
                }
                None => {}
            }
            return
        }
        if !prove_places.is_comparison(ins.op) { return }
        match (self.number(m, u, ins.b), self.number(m, u, ins.c)) {
            (Some(a), Some(b)) => {
                self.compared(p, local, ins.op, a, b)
                if ins.op == Op.Less && !self.o.strides.is_empty() { self.in_stride(m, u, block, local, ins, a, b) }
            }
            _ => {}
        }
    }

    fn compared(inout self, p: Program, local: u32, op: Op, a: Number, b: Number) {
        let (less, not_greater) = (self.t.at_most(a, b, -1), self.t.at_most(a, b, 0))
        let (greater, not_less) = (self.t.at_most(b, a, -1), self.t.at_most(b, a, 0))
        match op {
            Op.Less => {
                self.say(local, true, less)
                self.say(local, false, not_less)
            }
            Op.LessEq => {
                self.say(local, true, not_greater)
                self.say(local, false, greater)
            }
            Op.Greater => {
                self.say(local, true, greater)
                self.say(local, false, not_greater)
            }
            Op.GreaterEq => {
                self.say(local, true, not_less)
                self.say(local, false, less)
            }
            _ => {
                let is_same = op == Op.EqualTo
                self.say(local, is_same, not_greater)
                self.say(local, is_same, not_less)
                // If one is known not to be more than the other, and they differ, it is less.
                let (is_not_greater, is_not_less) = (self.holds(p, not_greater), self.holds(p, not_less))
                if is_not_greater { self.say(local, !is_same, less) }
                if is_not_less { self.say(local, !is_same, greater) }
                // A signed number may be on either side of zero.
                let (term, other) = if a.term == NONE { (b.term, a) } else { (a.term, b) }
                if term == NONE || other.term != NONE || a.value != 0 || b.value != 0 || !self.t.is_signed(term) { return }
                let fact = self.t.not_zero(term)
                self.say(local, !is_same, fact)
            }
        }
    }

    // The condition of the main loop of a `vector for` says more.
    fn in_stride(inout self, m: Lists, u: Unit, block: u32, local: u32, ins: Ins, a: Number, b: Number) {
        for i in 0..self.o.strides.len() {
            let of = self.o.strides[checked i]
            if of.header != block || prove_places.whole(m, u, ins.b) != of.counter || prove_places.whole(m, u, ins.c) != of.split { continue }
            match self.number(m, u, of.end) {
                Some(end) => {
                    let inside = self.t.at_most(a, end, -of.width.to_i128())
                    self.say(local, true, inside)
                }
                None => {}
            }
            match self.number(m, u, of.start) {
                Some(start) => {
                    let behind = self.t.at_most(start, b, 0)
                    self.say(local, false, behind)
                }
                None => {}
            }
            return
        }
    }

    // Whether a fact follows, without a proof of that.
    pub fn holds(inout self, p: Program, fact: Fact) -> bool {
        let first = self.why.found.len()
        let found = self.prove(p, fact)
        self.why.found.truncate(first)
        found
    }

    // Goes on on the way of a `Switch` or `Check` on which its `bool` has this value.
    pub fn take(inout self, m: Lists, u: Unit, block: u32, operand: u32, value: bool) {
        let local = prove_places.whole(m, u, operand)
        if local == NONE || self.l.has(local, locals.IS_SHARED) { return }
        let reason = self.why.simple(Why.Branch, block)
        self.now.decide(&self.t, &self.why, state.flag_of(local, value), reason)
        // Nothing reads a temporary condition twice.
        if self.l.has(local, locals.IS_UNNAMED) { self.now.end_flag(local) }
    }
}
