// What a loop does to numbers: the steps that it takes, the main loop of a `vector for`, and what may stay smaller than something else in
// every round.

use check.ty.check_types
use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.lower_program.Program
use mir.summaries.Summaries
use parse.tree.NONE
use prove.locals
use prove.locals.VARIES
use prove.prove_places
use prove.promises
use prove.proofs
use prove.proofs.Why
use prove.prover.Prover
use prove.state
use prove.terms
use prove.terms.Fact

// The main loop of a `vector for`, which goes from `start` to `split` in steps of `width`, where `split - start` is a multiple of that, and
// is not after `end`. So in a round `counter + width <= end`, and behind the loop `start <= split`.
@derive(Copy)
pub type Stride {
    pub header: u32,
    pub counter: u32,
    pub split: u32,
    // Operands.
    pub start: u32,
    pub end: u32,
    pub width: u32,
}

// The terms that a number without a name of its own is made of.
@derive(Copy)
type Origin {
    // `NONE` if nothing is known.
    count: u32,
    first: u32,
    second: u32,
}

pub type Loops {
    // By block: the last one that is in the loop which starts there, or `NONE`.
    ends: List[u32],
    pub strides: List[Stride],
    // Terms that the loop steps up (`true`) or down, and of those the ones that it also sets to a constant.
    steps: List[(u32, bool)],
    rings: List[u32],
    // `x - y` may stay below what it is in front of a loop.
    pub pairs: List[(u32, u32)],
    // Those where both are live at the start of the loop that comes now.
    live_pairs: List[(u32, u32)],
    seen: mir_types.Numbers,
    origins: List[Origin],
    compared: List[(u32, u32)],
    counters: List[u32],
    grown: List[u32],
    left: List[u32],
    right: List[u32],
}

// Origins are not followed further than this.
comptime let MAX_ORIGINS: u32 = 4
comptime let MAX_WIDTH: u32 = 1048576

impl Loops {
    pub fn new() -> Loops {
        Loops(ends: List.new(), strides: List.new(), steps: List.new(), rings: List.new(), pairs: List.new(), live_pairs: List.new(), seen: mir_types.Numbers.new(), origins: List.new(), compared: List.new(), counters: List.new(), grown: List.new(), left: List.new(), right: List.new())
    }

    // Whether the block is in the loop that starts at `header`.
    pub fn is_in(self, m: Lists, u: Unit, block: u32, header: u32) -> bool {
        var at = m.block(u, block).in_loop
        while at != NONE && at != header { at = m.block(u, at).around }
        at != NONE
    }

    pub fn end(self, header: u32) -> u32 {
        self.ends[checked header.to_usize()]
    }
}

impl Prover {
    pub fn find_loops(inout self, p: Program, m: Lists, u: Unit, s: Summaries) {
        self.o.ends.clear()
        self.o.strides.clear()
        self.o.pairs.clear()
        for _ in 0..u.blocks.count { self.o.ends.push(NONE) }
        var has_loops = false
        for b in 0..u.blocks.count {
            var at = m.block(u, b).in_loop
            while at != NONE {
                self.o.ends[checked at.to_usize()] = b
                has_loops = true
                at = m.block(u, at).around
            }
        }
        if !has_loops { return }
        self.find_pairs(p, m, u)
        for i in 0..u.ins.count { if m.instruction(u, i).op == Op.Lanes { self.find_stride(p, m, u, s, i) } }
    }

    // Whether the operand keeps its value while the loop is set up.
    fn is_apart(self, m: Lists, u: Unit, operand: u32, counter: u32, split: u32) -> bool {
        if mir_types.kind_of(operand) == mir_types.CONST { return true }
        let local = prove_places.whole(m, u, operand)
        local != NONE && local != counter && local != split && !self.l.has(local, locals.IS_SHARED)
    }

    fn find_stride(inout self, p: Program, m: Lists, u: Unit, s: Summaries, at: u32) {
        let ins = m.instruction(u, at)
        if at + 2 >= u.ins.count { return }
        let (copy, jump) = (m.instruction(u, at + 1), m.instruction(u, at + 2))
        if copy.op != Op.Use || jump.op != Op.Goto || copy.b & !mir_types.KIND != ins.b & !mir_types.KIND || (mir_types.kind_of(copy.b) == mir_types.CONST) != (mir_types.kind_of(ins.b) == mir_types.CONST) { return }
        let (split, counter, header) = (prove_places.whole(m, u, mir_types.COPY | ins.a), prove_places.whole(m, u, mir_types.COPY | copy.a), jump.a)
        if split == NONE || counter == NONE || split == counter || self.l.has(split, locals.IS_SHARED) || self.l.has(counter, locals.IS_SHARED) { return }
        let (end, width) = (m.number(u, ins.c), m.number(u, ins.c + 1))
        let ty = self.l.types[checked split.to_usize()]
        if (ty != check_types.USIZE && ty != check_types.I64) || width == 0 || width > MAX_WIDTH || width & (width - 1) != 0 { return }
        if !self.is_apart(m, u, ins.b, counter, split) || !self.is_apart(m, u, end, counter, split) { return }
        if self.o.end(header) == NONE { return }
        // Nothing else leads into the loop.
        let of = m.block(u, header)
        var outside = 0u32
        for k in 0..of.pred_count { if !self.o.is_in(m, u, m.pred(u, of, k), header) { outside += 1 } }
        if outside != 1 { return }
        // In the loop only the counter changes, by one step in one place.
        let fixed = [split, counter, prove_places.whole(m, u, ins.b), prove_places.whole(m, u, end)]
        for lent in self.l.lent { if fixed[..].iter().any(fn(x) => x != NONE && (x == lent.0 || x == m.place(u, lent.1).local)) { return } }
        var steps = 0u32
        for b in header..self.o.end(header) + 1 {
            if !self.o.is_in(m, u, b, header) { continue }
            for i in m.block(u, b).first..m.block(u, b).end {
                let now = m.instruction(u, i)
                if now.op == Op.Add && prove_places.whole(m, u, mir_types.COPY | now.a) == counter && prove_places.whole(m, u, now.b) == counter && self.is_number(m, u, now.c, width) {
                    steps += 1
                    continue
                }
                self.l.find_changes(p, m, u, s, now, &self.t)
                for change in self.l.changes { for x in fixed[..] { if change.how == state.How.Whole && change.local == x { return } } }
            }
        }
        if steps == 1 { self.o.strides.push(Stride(header: header, counter: counter, split: split, start: ins.b, end: end, width: width)) }
    }

    pub fn is_number(inout self, m: Lists, u: Unit, operand: u32, value: u32) -> bool {
        match self.number(m, u, operand) {
            Some(of) => of.term == NONE && of.value == value.to_i128(),
            None => false,
        }
    }

    // The length of the list that a call makes longer or shorter, or `NONE`, and whether it gets longer.
    pub fn resizes(inout self, p: Program, m: Lists, u: Unit, ins: Ins) -> (u32, bool) {
        if ins.op != Op.Call { return (NONE, false) }
        let (resizes, is_longer) = promises.resizes(self.l.promises[checked ins.b.to_usize()].effect)
        if !resizes { return (NONE, false) }
        let all = m.list(u, prove_places.arguments(ins))
        if all.is_empty() || mir_types.kind_of(all[checked 0]) != mir_types.INOUT { return (NONE, false) }
        match self.place_len(p, m, u, mir_types.number_of(all[checked 0])) {
            Some(len) => (len.term, is_longer),
            None => (NONE, false),
        }
    }

    // What the loop that starts at the block steps up or down, in `steps` and `rings`.
    pub fn find_steps(inout self, p: Program, m: Lists, u: Unit, header: u32) {
        self.o.steps.clear()
        self.o.rings.clear()
        if self.o.end(header) == NONE { return }
        for is_ring in [false, true][..] {
            for b in header..self.o.end(header) + 1 {
                if !self.o.is_in(m, u, b, header) { continue }
                for i in m.block(u, b).first..m.block(u, b).end {
                    let ins = m.instruction(u, i)
                    if is_ring {
                        if ins.op != Op.Use || mir_types.kind_of(ins.b) != mir_types.CONST { continue }
                        let term = self.place_term(m, u, ins.a)
                        if term != NONE && self.o.steps.iter().any(fn(of) => of.0 == term && of.1) { self.o.rings.push(term) }
                    } else if ins.op == Op.Add || ins.op == Op.Sub {
                        if mir_types.kind_of(ins.b) == mir_types.CONST || mir_types.number_of(ins.b) != ins.a { continue }
                        let term = self.place_term(m, u, ins.a)
                        if term != NONE { self.o.steps.push((term, ins.op == Op.Add)) }
                    } else {
                        let (len, is_longer) = self.resizes(p, m, u, ins)
                        if len != NONE { self.o.steps.push((len, is_longer)) }
                    }
                }
            }
            if self.o.steps.is_empty() { return }
        }
    }

    // Weakens what a loop with these steps cannot keep: it would only get weaker round by round. What still holds then comes back in the second
    // walk. A fact with a number that steps the other way can hold in every round, as `i < len` does when each round pushes. True if anything
    // changed.
    pub fn loosen(inout self) -> bool {
        if self.o.steps.is_empty() { return false }
        var has_changed = false
        var kept = 0usize
        for i in 0..self.now.facts.len() {
            var of = self.now.facts[checked i]
            var (raises, lowers, is_ring) = (false, false, false)
            for part in self.t.parts_of(of.sum) {
                for step in self.o.steps { if self.t.is_in(part.term, step.0) { if (part.factor > 0) == step.1 { raises = true } else { lowers = true } } }
                for ring in self.o.rings { if ring == part.term { is_ring = true } }
            }
            if raises && !lowers {
                let parts = self.t.parts_of(of.sum)
                if parts.len() > 1 {
                    // A number that goes back to the start may stay below the end, as in a ring.
                    let least = if is_ring { -1i128 } else { 0 }
                    if of.max < least {
                        of.max = least
                        has_changed = true
                    }
                } else if parts[checked 0].factor > 0 || of.max < 0 {
                    has_changed = true
                    continue
                }
            }
            self.now.facts[checked kept] = of
            kept += 1
        }
        self.now.facts.truncate(kept)
        if has_changed { self.now.count(self.t) }
        has_changed
    }

    // The terms of an operand, but not of one that always has the same value.
    fn term_of(inout self, m: Lists, u: Unit, operand: u32) -> u32 {
        match self.number(m, u, operand) {
            Some(of) => of.term,
            None => NONE,
        }
    }

    fn set_origin(inout self, local: u32, first: u32, second: u32) {
        let (a, b) = if first == NONE { (second, NONE) } else { (first, second) }
        self.o.origins[checked local.to_usize()] = Origin(count: if a == NONE { 0 } else if b == NONE { 1 } else { 2 }, first: a, second: b)
    }

    // The first round of a loop often knows that `x < y` from two facts, `i = 0` and `len >= 0`, and the others only as one. A value that a
    // loop changes is paired with those that it is compared with, and the length of a list that grows with the counters.
    fn find_pairs(inout self, p: Program, m: Lists, u: Unit) {
        self.o.origins.clear()
        self.o.compared.clear()
        self.o.counters.clear()
        self.o.grown.clear()
        self.o.seen.clear()
        for _ in 0..u.locals.count { self.o.origins.push(Origin(count: NONE, first: NONE, second: NONE)) }
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            if mir_types.is_call(ins.op) {
                self.look_at_call(p, m, u, ins)
                continue
            }
            let to = prove_places.result(ins)
            if to == NONE || m.place(u, to).path != 0 { continue }
            let local = m.place(u, to).local
            if prove_places.is_comparison(ins.op) {
                // One in front of a call may be proven, and the call still needs what it says.
                if self.l.has(local, locals.IS_FLAG | locals.IS_CHECK) { self.compare(m, u, ins.b, ins.c) }
                continue
            }
            if self.local_term(local) == NONE { continue }
            if ins.op == Op.Add || ins.op == Op.Sub {
                let (a, b) = (self.term_of(m, u, ins.b), self.term_of(m, u, ins.c))
                for term in [a, b][..] {
                    if term == NONE || !self.t.is_value(term) || self.t.local(term) != local { continue }
                    self.o.counters.push(term)
                    break
                }
                self.set_origin(local, a, b)
            } else if ins.op == Op.Use {
                let from = self.term_of(m, u, ins.b)
                self.set_origin(local, from, NONE)
            } else if ins.op == Op.Len {
                let of = m.place(u, ins.b)
                let len = self.len_term(of.local, self.l.ways[checked of.path.to_usize()].whole)
                self.set_origin(local, len, NONE)
            } else if ins.op == Op.Lanes {
                self.compare(m, u, ins.b, m.number(u, ins.c))
                let from = self.term_of(m, u, ins.b)
                self.set_origin(local, from, NONE)
            }
        }
        for i in 0..self.o.compared.len() {
            let (a, b) = self.o.compared[checked i]
            self.find_origins(u, a, true)
            self.find_origins(u, b, false)
            for j in 0..self.o.left.len() {
                for k in 0..self.o.right.len() {
                    let (x, y) = (self.o.left[checked j], self.o.right[checked k])
                    if self.varies(x) { self.add_pair(x, y) }
                    if self.varies(y) { self.add_pair(y, x) }
                }
            }
        }
        for i in 0..self.o.grown.len() {
            for k in 0..self.o.counters.len() {
                let (len, counter) = (self.o.grown[checked i], self.o.counters[checked k])
                self.add_pair(len, counter)
                self.add_pair(counter, len)
            }
        }
        // Counters that grow together in a loop (e.g. `n <= i` when `n += 1` runs at most once per iteration).
        if self.o.counters.len() <= 16 {
            for i in 0..self.o.counters.len() {
                for k in 0..self.o.counters.len() {
                    if i == k { continue }
                    self.add_pair(self.o.counters[checked i], self.o.counters[checked k])
                }
            }
        }
    }

    fn look_at_call(inout self, p: Program, m: Lists, u: Unit, ins: Ins) {
        if ins.op == Op.Call || ins.op == Op.CallBuiltin {
            let (len, is_empty) = self.measured(m, u, ins)
            if ins.a != NONE && len != NONE && !is_empty { self.set_origin(m.place(u, ins.a).local, len, NONE) }
        }
        let (len, is_longer) = self.resizes(p, m, u, ins)
        if len != NONE && is_longer { self.o.grown.push(len) }
    }

    fn compare(inout self, m: Lists, u: Unit, a: u32, b: u32) {
        let (x, y) = (self.term_of(m, u, a), self.term_of(m, u, b))
        if x != NONE && y != NONE { self.o.compared.push((x, y)) }
    }

    // Both what the term stands for, and the term itself: a loop may know either.
    fn find_origins(inout self, u: Unit, term: u32, is_left: bool) {
        var (now, next) = (List[u32].new(), List[u32].new())
        if is_left { swap(&now, &self.o.left) } else { swap(&now, &self.o.right) }
        swap(&next, &self.t.few)
        now.clear()
        now.push(term)
        for _ in 0..MAX_ORIGINS {
            next.clear()
            for of in now {
                let local = if self.t.is_value(of) { self.t.local(of) } else { NONE }
                if local == NONE || self.l.has(local, VARIES) || local <= u.params || self.o.origins[checked local.to_usize()].count == NONE {
                    next.push(of)
                    continue
                }
                let from = self.o.origins[checked local.to_usize()]
                if from.first != NONE { next.push(from.first) }
                if from.second != NONE { next.push(from.second) }
            }
            swap(&now, &next)
        }
        now.push(term)
        swap(&next, &self.t.few)
        if is_left { swap(&now, &self.o.left) } else { swap(&now, &self.o.right) }
    }

    fn varies(self, term: u32) -> bool {
        self.t.is_value(term) && self.l.has(self.t.local(term), VARIES)
    }

    fn add_pair(inout self, x: u32, y: u32) {
        if x != y && self.o.seen.number(x.to_u64() << 32u64 | y.to_u64()).1 { self.o.pairs.push((x, y)) }
    }

    // The pairs for `learn_pairs`. `live` is about the block that comes now. A large function has many ways to a loop, and pairs that end in it.
    pub fn find_live_pairs(inout self) {
        self.spend(self.o.pairs.len())
        self.o.live_pairs.clear()
        for (x, y) in self.o.pairs[..] { if self.live.has(self.t.local(x)) && self.live.has(self.t.local(y)) { self.o.live_pairs.push((x, y)) } }
    }

    // Learns what the facts about one value say about the pairs. True if anything is new.
    pub fn learn_pairs(inout self) -> bool {
        self.spend(self.o.live_pairs.len())
        self.agreed.clear()
        for i in 0..self.o.live_pairs.len() {
            let (x, y) = self.o.live_pairs[checked i]
            let above = self.t.bound(x, 1, 0).sum
            let upper = match self.now.get(self.t, above) {
                Some(of) => of,
                None => continue,
            }
            let first = self.why.found.len()
            self.why.found.push(proofs.step(Fact(sum: above, max: upper.max), upper.reason))
            var sum = Fact(sum: above, max: upper.max)
            let below = self.t.bound(y, -1, 0)
            match self.now.get(self.t, below.sum) {
                Some(of) => { sum = self.add_step(sum, Fact(sum: below.sum, max: of.max), of.reason) }
                None => {
                    if self.t.is_signed(y) {
                        self.why.found.truncate(first)
                        continue
                    }
                    let (a, b) = self.through(y)
                    if a == NONE { sum = self.add_step(sum, below, proofs.NON_NEGATIVE) } else {
                        for at in [a, b][..] {
                            let of = self.now.facts[checked at.to_usize()]
                            sum = self.add_step(sum, Fact(sum: of.sum, max: of.max), of.reason)
                        }
                    }
                }
            }
            if self.now.wants(self.t, sum) {
                let reason = self.why.reason(Why.Sum, 0, first)
                self.agreed.push((sum, reason))
            } else { self.why.found.truncate(first) }
        }
        for i in 0..self.agreed.len() {
            let (fact, reason) = self.agreed[checked i]
            self.learn(fact, reason)
        }
        !self.agreed.is_empty()
    }

    fn add_step(inout self, sum: Fact, more: Fact, reason: u32) -> Fact {
        self.why.found.push(proofs.step(more, reason))
        self.t.plus(sum, 1, more)
    }

    // `y` is a copy of something with a bound, often a length: where the facts are that say that it is above zero together, or `NONE`.
    fn through(inout self, y: u32) -> (u32, u32) {
        var best = (NONE, NONE)
        var least = 0i128
        for i in 0..self.now.facts.len() {
            let of = self.now.facts[checked i]
            if self.t.locals_of(of.sum) & terms.bit_of(self.t.local(y)) == 0 || self.t.parts_of(of.sum).len() != 2 || self.t.factor(of.sum, y) != -1 { continue }
            var z = NONE
            for part in self.t.parts_of(of.sum) { if part.term != y && part.factor == 1 { z = part.term } }
            if z == NONE { continue }
            let lower = self.t.bound(z, -1, 0).sum
            let (at, is_there) = state.find(self.t, self.now.facts[..], lower)
            if !is_there || self.now.facts[checked at].max >= 0 || of.max + self.now.facts[checked at].max >= least { continue }
            least = of.max + self.now.facts[checked at].max
            best = (i.wrapping_to_u32(), at.wrapping_to_u32())
        }
        best
    }
}
