// What a call does to lengths, and what its result says about them.

use base.names
use mir.form
use mir.form.Ins
use mir.form.Lists
use mir.form.Op
use mir.form.Unit
use mir.program.Program
use mir.summaries.Summaries
use parse.tree.NONE
use prove.locals
use prove.places
use prove.promises
use prove.promises.Effect
use prove.promises.Measure
use prove.proofs
use prove.proofs.Why
use prove.prover.Prover
use prove.state
use prove.terms
use prove.terms.Fact
use prove.terms.Number

impl Prover {
    // The length that a call looks at, or `NONE`, and whether it only says if that is zero.
    pub fn measured(inout self, m: Lists, u: Unit, ins: Ins) -> (u32, bool) {
        let all = m.list(u, places.arguments(ins))
        if ins.op == Op.CallBoxed || all.len() != 1 || form.kind_of(all[0]) == form.CONST { return (NONE, false) }
        let place = m.place(u, form.number_of(all[0]))
        let way = self.l.ways[checked place.path.to_usize()].whole
        if way == NONE { return (NONE, false) }
        if ins.op == Op.CallBuiltin { return (if ins.b == names.SLICE_LEN || ins.b == names.SLICE_MUT_LEN { self.len_term(place.local, way) } else { NONE }, false) }
        let promise = self.l.promises[checked ins.b.to_usize()]
        let term = match promise.measure {
            Measure.No => NONE,
            Measure.Whole => self.len_term(place.local, way),
            Measure.Inner => {
                let inner = self.t.step(way, 0)
                self.len_term(place.local, inner)
            }
            Measure.Count => {
                let count = self.t.step(way, promises.DEQUE_LEN)
                self.field_term(place.local, count)
            }
        }
        (term, promise.is_empty)
    }

    pub fn call(inout self, p: Program, m: Lists, u: Unit, s: Summaries, block: u32, ins: Ins) {
        let has_arguments = ins.op == Op.Call || ins.op == Op.CallBuiltin
        let (len, is_empty) = if has_arguments { self.measured(m, u, ins) } else { (NONE, false) }
        self.l.find_changes(p, m, u, s, ins, &self.t)
        let effect = if ins.op == Op.Call { self.l.promises[checked ins.b.to_usize()].effect } else { Effect.Unknown }
        self.next.clear()
        if effect == Effect.Push || effect == Effect.Remove || effect == Effect.Pop { self.resized(p, m, u, block, ins, effect) }
        self.forget_changes()
        self.learn_next()
        if effect != Effect.Unknown { self.set_lengths(p, m, u, block, ins, effect) }
        if ins.op == Op.CallBuiltin && (ins.b == names.SLICE_FROM_PARTS || ins.b == names.SLICE_MUT_FROM_PARTS) && ins.a != NONE {
            let count = self.number(m, u, m.list(u, places.arguments(ins))[checked 1])
            let made = self.place_len(p, m, u, ins.a)
            self.learn_both(made, count, block)
        }
        if ins.op == Op.CallBuiltin && ins.b == names.ASSERT {
            let flag = places.whole(m, u, m.list(u, places.arguments(ins))[checked 0])
            if flag != NONE && !self.l.has(flag, locals.IS_SHARED) {
                let reason = self.why.simple(Why.Assert, block)
                self.now.decide(&self.t, &self.why, state.flag_of(flag, true), reason)
            }
        }
        if ins.a == NONE || m.place(u, ins.a).path != 0 { return }
        let to = m.place(u, ins.a).local
        let op = if ins.op == Op.Call { self.l.promises[checked ins.b.to_usize()].op } else { Op.Use }
        if op != Op.Use {
            let all = m.list(u, places.arguments(ins))
            let x = self.local_term(to)
            if x == NONE || all.len() != 2 || places.whole(m, u, all[checked 0]) == to || places.whole(m, u, all[checked 1]) == to { return }
            self.computed(p, m, u, block, x, op, all[checked 0], all[checked 1])
            return self.repeated(m, u, block, to, op, all[checked 0], all[checked 1])
        }
        if len == NONE { return }
        if !is_empty {
            let x = self.local_term(to)
            if x == NONE { return }
            let reason = self.why.simple(Why.Assign, block)
            return self.learn_equal(terms.just(x), terms.just(len), reason)
        }
        if !self.l.has(to, locals.IS_FLAG) || self.l.has(to, locals.IS_SHARED) { return }
        let (empty, filled) = (self.t.bound(len, 1, 0), self.t.bound(len, -1, -1))
        self.now.say(self.t, state.flag_of(to, true), empty, proofs.SAYS)
        self.now.say(self.t, state.flag_of(to, false), filled, proofs.SAYS)
    }

    fn learn_both(inout self, a: Option[Number], b: Option[Number], block: u32) {
        match (a, b) {
            (Some(a), Some(b)) => {
                let reason = self.why.simple(Why.Assign, block)
                self.learn_equal(a, b, reason)
            }
            _ => {}
        }
    }

    // The lengths that a function of std leaves.
    fn set_lengths(inout self, p: Program, m: Lists, u: Unit, block: u32, ins: Ins, effect: Effect) {
        let all = m.list(u, places.arguments(ins))
        let result = if ins.a == NONE { Option[Number].None } else { self.place_len(p, m, u, ins.a) }
        match effect {
            Effect.View => {
                let first = self.operand_len(p, m, u, all[checked 0])
                self.learn_both(result, first, block)
            }
            Effect.Empty => self.learn_both(result, Some(terms.plain(0)), block),
            Effect.Filled => {
                let count = self.number(m, u, all[checked 0])
                self.learn_both(result, count, block)
            }
            Effect.Clear => {
                let first = self.operand_len(p, m, u, all[checked 0])
                self.learn_both(first, Some(terms.plain(0)), block)
            }
            _ => {}
        }
    }

    // What holds after a list got one element more or less, in `next`. No list has as many elements as there are numbers, and what gets
    // removed was there.
    fn resized(inout self, p: Program, m: Lists, u: Unit, block: u32, ins: Ins, effect: Effect) {
        let first = m.list(u, places.arguments(ins))[checked 0]
        if form.kind_of(first) != form.INOUT { return }
        let len = match self.place_len(p, m, u, form.number_of(first)) {
            Some(len) => len.term,
            None => return,
        }
        if len == NONE { return }
        var is_exact = true
        var reason = 0u32
        let steps = self.why.found.len()
        if effect == Effect.Pop {
            let filled = self.t.bound(len, -1, -1)
            is_exact = self.prove(p, filled)
        }
        if effect == Effect.Pop && is_exact { reason = self.why.reason(Why.Computed, block, steps) } else { reason = self.why.simple(Why.Assign, block) }
        self.moved(len, terms.plain(1), effect != Effect.Push, is_exact, reason)
        // An empty list stays empty, and none gets longer.
        if !is_exact { for of in self.now.facts { if self.t.factor(of.sum, len) > 0 { self.next.push((Fact(sum: of.sum, max: of.max), reason)) } } }
        self.keep_unchanged(len)
    }

    // Leaves out what is about anything else that changes.
    pub fn keep_unchanged(inout self, term: u32) {
        var kept = 0usize
        for i in 0..self.next.len() {
            let of = self.next[checked i]
            var is_changed = false
            for change in self.l.changes { for part in self.t.parts_of(of.0.sum) { if part.term != term && change.affects(self.t, part.term) { is_changed = true } } }
            if is_changed { continue }
            self.next[checked kept] = of
            kept += 1
        }
        self.next.truncate(kept)
    }

    // The term got the value that it had plus `by`, or minus that, and nothing else changed: puts what holds now behind `next`. If it is not
    // exact the result may have wrapped, and is then smaller, or larger for a minus.
    pub fn moved(inout self, term: u32, by: Number, minus: bool, is_exact: bool, reason: u32) {
        let sign = if minus { -1i64 } else { 1 }
        for i in 0..self.now.facts.len() + 1 {
            var of = Fact(sum: 0, max: 0)
            if i < self.now.facts.len() {
                let known = self.now.facts[checked i]
                of = Fact(sum: known.sum, max: known.max)
            } else {
                // It was not below zero.
                if self.t.is_signed(term) { break }
                of = self.t.bound(term, -1, 0)
            }
            let factor = self.t.factor(of.sum, term)
            if factor == 0 || (!is_exact && (factor > 0) == minus) { continue }
            self.t.start()
            self.t.add_sum(of.sum, 1)
            if by.term != NONE { self.t.add(by.term, -factor * sign) }
            self.next.push((Fact(sum: self.t.end(), max: of.max + (factor * sign).to_i128() * by.value), reason))
        }
    }
}
