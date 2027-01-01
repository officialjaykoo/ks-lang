// What a call does to lengths, and what its result says about them.

use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.lower_program.Program
use mir.summaries.Summaries
use parse.tree.NONE
use prove.locals
use prove.prove_places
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
        let all = m.list(u, prove_places.arguments(ins))
        if ins.op == Op.CallBoxed || all.len() != 1 || mir_types.kind_of(all[0]) == mir_types.CONST { return (NONE, false) }
        let place = m.place(u, mir_types.number_of(all[0]))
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
        let promise = if ins.op == Op.Call { self.l.promises[checked ins.b.to_usize()] } else { promises.NO_PROMISE }
        let effect = promise.effect
        self.next.clear()
        if promises.resizes(effect).0 { self.resized(p, m, u, block, ins, effect) }
        self.forget_changes()
        self.learn_next()
        if effect != Effect.Unknown { self.set_lengths(p, m, u, block, ins, effect) }
        if promise.bound != promises.Bound.None { self.set_bound(p, m, u, block, ins, promise) }
        if ins.op == Op.CallBuiltin && (ins.b == names.SLICE_FROM_PARTS || ins.b == names.SLICE_MUT_FROM_PARTS) && ins.a != NONE {
            let count = self.number(m, u, m.list(u, prove_places.arguments(ins))[checked 1])
            let made = self.place_len(p, m, u, ins.a)
            self.learn_both(made, count, block)
        }
        if ins.op == Op.CallBuiltin && ins.b == names.ASSERT {
            let flag = prove_places.whole(m, u, m.list(u, prove_places.arguments(ins))[checked 0])
            if flag != NONE && !self.l.has(flag, locals.IS_SHARED) {
                let reason = self.why.simple(Why.Assert, block)
                self.now.decide(&self.t, &self.why, state.flag_of(flag, true), reason)
            }
        }
        if ins.a == NONE || m.place(u, ins.a).path != 0 { return }
        let to = m.place(u, ins.a).local
        let op = if ins.op == Op.Call { self.l.promises[checked ins.b.to_usize()].op } else { Op.Use }
        if op != Op.Use {
            let all = m.list(u, prove_places.arguments(ins))
            let x = self.local_term(to)
            if x == NONE || all.len() != 2 || prove_places.whole(m, u, all[checked 0]) == to || prove_places.whole(m, u, all[checked 1]) == to { return }
            self.computed(p, m, u, block, x, op, all[checked 0], all[checked 1])
            return self.repeated(m, u, block, to, op, all[checked 0], all[checked 1])
        }
        if effect == Effect.Smaller || effect == Effect.Larger { return self.limited(m, u, to, m.list(u, prove_places.arguments(ins)), effect == Effect.Smaller, block) }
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

    // `to = a.min(b)` or `to = a.max(b)`. What `to` was before is not known any more.
    fn limited(inout self, m: Lists, u: Unit, to: u32, all: Slice[u32], is_smaller: bool, block: u32) {
        let x = self.local_term(to)
        if x == NONE { return }
        let reason = self.why.simple(Why.Assign, block)
        for operand in all {
            if prove_places.whole(m, u, operand) == to { continue }
            match self.number(m, u, operand) {
                Some(of) => {
                    let fact = if is_smaller { self.t.at_most(terms.just(x), of, 0) } else { self.t.at_most(of, terms.just(x), 0) }
                    self.learn(fact, reason)
                }
                None => {}
            }
        }
    }

    pub fn learn_both(inout self, a: Option[Number], b: Option[Number], block: u32) {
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
        let all = m.list(u, prove_places.arguments(ins))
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
            Effect.Split => {
                if ins.a == NONE || all.len() < 2 { return }
                let to = m.place(u, ins.a)
                let way = self.l.ways[checked to.path.to_usize()].whole
                if way == NONE || self.l.has(to.local, locals.IS_SHARED) { return }
                let len = self.operand_len(p, m, u, all[checked 0])
                let mid = self.number(m, u, all[checked 1])
                let left = self.t.term(terms.LEN, to.local, self.t.step(way, 0))
                self.learn_both(Some(terms.just(left)), mid, block)
                match (len, mid) {
                    (Some(len), Some(mid)) => {
                        let right = self.t.term(terms.LEN, to.local, self.t.step(way, 1))
                        let rlen = self.t.at_most(terms.just(right), len, 0)
                        let more = self.t.at_most(mid, terms.plain(0), 0)
                        let sum = self.t.plus(rlen, 1, more)
                        let back = self.t.plus(Fact(sum: terms.NOTHING, max: 0), -1, sum)
                        let reason = self.why.simple(Why.Assign, block)
                        self.learn(back, reason)
                        self.learn(sum, reason)
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // Learns `v + extra <= self.len()` for the `Some` payload of a std function that states a bound via `__some_within`.
    fn set_bound(inout self, p: Program, m: Lists, u: Unit, block: u32, ins: Ins, promise: promises.Promise) {
        if ins.a == NONE { return }
        let all = m.list(u, prove_places.arguments(ins))
        if all.is_empty() { return }
        let len = match self.operand_len(p, m, u, all[checked 0]) {
            Some(len) => len,
            None => return,
        }
        let extra = if promise.bound == promises.Bound.Const {
            terms.plain(promise.bound_arg.to_i128())
        } else {
            if promise.bound_arg.to_usize() >= all.len() { return }
            match self.operand_len(p, m, u, all[checked promise.bound_arg.to_usize()]) {
                Some(e) => e,
                None => return,
            }
        }
        let to = m.place(u, ins.a)
        let base_way = self.l.ways[checked to.path.to_usize()].whole
        if base_way == NONE || self.l.has(to.local, locals.IS_SHARED | locals.IS_FAR) { return }
        let to_ty = m.ty(u, to.ty)
        let item = p.checked_program.heads.pool.item(to_ty)
        if item.kind != Kind.Declared || item.row() != p.checked_program.heads.decls.std_item(names.OPTION) { return }
        let inner = p.checked_program.heads.pool.list(item)[checked 0]
        var way = self.t.step(self.t.step(base_way, 0), 0)
        if inner != check_types.USIZE {
            let inner_kind = p.kind(inner)
            if inner_kind != Kind.Tuple && (inner_kind != Kind.Declared || !p.known.variants_of(inner).is_empty()) { return }
            way = self.t.step(way, 0)
        }
        let v = self.field_term(to.local, way)
        if v == NONE { return }
        let reason = self.why.simple(Why.Assign, block)
        var bound = self.t.at_most(terms.just(v), len, -extra.value)
        if extra.term != NONE {
            bound = self.t.plus(bound, 1, self.t.bound(extra.term, 1, 0))
            // Also `v <= len` directly, since `extra >= 0`.
            let direct = self.t.at_most(terms.just(v), len, 0)
            self.learn(direct, reason)
        }
        self.learn(bound, reason)
    }

    // What holds after a list got longer or shorter, in `next`. No list has as many elements as there are numbers, and what gets removed was
    // there.
    fn resized(inout self, p: Program, m: Lists, u: Unit, block: u32, ins: Ins, effect: Effect) {
        let first = m.list(u, prove_places.arguments(ins))[checked 0]
        if mir_types.kind_of(first) != mir_types.INOUT { return }
        let len = match self.place_len(p, m, u, mir_types.number_of(first)) {
            Some(len) => len.term,
            None => return,
        }
        if len == NONE { return }
        if effect == Effect.PushChar || effect == Effect.PushText || effect == Effect.Truncate {
            self.resized_text(p, m, u, block, ins, effect, len)
            return self.keep_unchanged(len)
        }
        var is_exact = true
        var reason = 0u32
        let steps = self.why.found.len()
        if effect == Effect.Pop {
            let filled = self.t.bound(len, -1, -1)
            is_exact = self.prove(p, filled)
        }
        if effect == Effect.Pop && is_exact { reason = self.why.reason(Why.Computed, block, steps) } else { reason = self.why.simple(Why.Assign, block) }
        self.moved(len, terms.plain(1), 0, effect != Effect.Push, is_exact, reason)
        // An empty list stays empty, and none gets longer.
        if !is_exact { for of in self.now.facts { if self.t.factor(of.sum, len) > 0 { self.next.push((Fact(sum: of.sum, max: of.max), reason)) } } }
        self.keep_unchanged(len)
    }

    // The same for the bytes of a `String`.
    fn resized_text(inout self, p: Program, m: Lists, u: Unit, block: u32, ins: Ins, effect: Effect, len: u32) {
        let reason = self.why.simple(Why.Assign, block)
        if effect == Effect.PushChar { return self.moved(len, terms.plain(1), 3, false, true, reason) }
        let second = m.list(u, prove_places.arguments(ins))[checked 1]
        if effect == Effect.PushText {
            var is_known = false
            match self.operand_len(p, m, u, second) {
                Some(more) => {
                    self.moved(len, more, 0, false, true, reason)
                    is_known = more.term == NONE
                }
                None => {}
            }
            // It is at least as long as before, which a loop can keep.
            if !is_known { self.moved(len, terms.plain(0), 0, true, false, reason) }
            return
        }
        let most = self.number(m, u, second)
        match most {
            Some(most) => {
                let first = self.why.found.len()
                // Nothing is cut off.
                let fits = self.t.at_most(terms.just(len), most, 0)
                if self.prove(p, fits) {
                    let known = self.why.reason(Why.Computed, block, first)
                    return self.moved(len, terms.plain(0), 0, false, true, known)
                }
                self.why.found.truncate(first)
                let cuts = self.t.at_most(most, terms.just(len), 0)
                if self.prove(p, cuts) {
                    let known = self.why.reason(Why.Computed, block, first)
                    self.next.push((cuts, known))
                } else {
                    self.why.found.truncate(first)
                }
                self.next.push((fits, reason))
            }
            None => {}
        }
        // It is at most as long as before.
        self.moved(len, terms.plain(0), 0, false, false, reason)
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

    // The term got the value that it had plus `by` and up to `more`, or minus `by`, and nothing else changed: puts what holds now behind `next`. If it is not
    // exact the result may have wrapped, and is then smaller, or larger for a minus.
    pub fn moved(inout self, term: u32, by: Number, more: i128, minus: bool, is_exact: bool, reason: u32) {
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
            self.next.push((Fact(sum: self.t.end(), max: of.max + (factor * sign).to_i128() * by.value + (if factor > 0 { factor.to_i128() * more } else { 0 })), reason))
        }
    }
}
