// Follows the facts through the blocks of a function until nothing changes, and proves what they say.

use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.lower_program.Program
use mir.summaries.Summaries
use check.decl.heads.Sources
use check.body.hir.Body
use parse.tree.NONE
use prove.check_proofs.Learned
use prove.entry.condition_of
use prove.entry.is_checked_before
use prove.locals
use prove.prove_places
use prove.promises.Promises
use prove.proofs
use prove.proofs.Why
use prove.prover
use prove.prover.Goal
use prove.prover.GoalKind
use prove.prover.Proof
use prove.prover.Prover
use prove.state
use prove.terms
use prove.terms.Fact
use prove.used

// Where ways meet, only sums of so many terms are looked for.
comptime let MAX_MERGED_TERMS: usize = 3

// Every circle has a block that is entered from one that comes later, or from itself.
fn is_start(m: Lists, u: Unit, block: u32) -> bool {
    let of = m.block(u, block)
    for k in 0..of.pred_count { if m.pred(u, of, k) >= block { return true } }
    false
}

// Whether the function has anything to prove.
fn has_goals(l: locals.Locals, m: Lists, u: Unit) -> bool {
    if l.requires.iter().any(fn(body) => body != NONE) { return true }
    for i in 0..u.paths.count {
        let step = m.path(u, i).step
        if step == Step.Index || step == Step.CheckedIndex { return true }
    }
    for i in 0..u.ins.count {
        let ins = m.instruction(u, i)
        if ((ins.op == Op.Slice || ins.op == Op.Load || ins.op == Op.Store) && ins.flags & mir_types.IS_SURE == 0) || used.divisor(l, m, u, ins) != NONE { return true }
    }
    false
}

impl Prover {
    // Finds the goals of a function, and which of them hold.
    pub fn prove_unit(inout self, p: Program, src: Sources, m: Lists, units: List[Unit], number: u32, s: Summaries, all: Promises) {
        self.n.clear()
        self.prove_one(p, src, m, units, units[checked number.to_usize()], number, s, all, false)
    }

    // The same for that unit with copies of its loops, which are in `n`. What it starts is not looked at again.
    pub fn prove_copy(inout self, p: Program, src: Sources, m: Lists, units: List[Unit], u: Unit, number: u32, s: Summaries, all: Promises) {
        self.prove_one(p, src, m, units, u, number, s, all, true)
    }

    fn prove_one(inout self, p: Program, src: Sources, m: Lists, units: List[Unit], u: Unit, number: u32, s: Summaries, all: Promises, is_copy: bool) {
        self.clear()
        self.work = prover.most_work(u)
        self.find_given_constants(number)
        self.l.start(p, src, m, u, all, &self.t)
        let starts = !is_copy && self.starts_wanted(p, m, u, s)
        if !starts && !has_goals(self.l, m, u) { return }
        self.find_given(p, m, u, s, number)
        self.find_used(p, m, u)
        self.find_indices(p, m, u)
        self.find_loops(p, m, u, s)
        self.find_roots(p, m, u)
        self.find_live(m, u)
        self.find_start(p, m, u, false)
        if !self.solve(p, m, u, s) {
            // Without products it may be possible.
            self.t.clear_roots()
            self.sums.clear()
            self.work = prover.most_work(u)
            self.find_live(m, u)
            self.find_start(p, m, u, true)
            if !self.solve(p, m, u, s) {
                // Nothing is known anywhere.
                self.now.clear()
                let nothing = self.store.save(self.now)
                for b in 0..u.blocks.count.to_usize() {
                    self.at_entry[checked b] = nothing
                    self.before[checked b] = NONE
                }
            }
        }
        for b in 0..u.blocks.count { self.look_for_goals(p, m, u, s, b) }
        if starts { self.look_around(p, m, units, u, s) }
    }

    // For a block where ways meet, the numbers that got their value on these, in `merged`.
    fn find_merged(inout self, m: Lists, u: Unit, block: u32) {
        self.merged.clear()
        let of = m.block(u, block)
        if of.pred_count < 2 { return }
        self.look_at(u, block)
        for k in 0..of.pred_count {
            let before = m.block(u, m.pred(u, of, k))
            for i in before.first..before.end {
                let ins = m.instruction(u, i)
                let to = prove_places.result(ins)
                if to == NONE || mir_types.is_call(ins.op) || m.place(u, to).path != 0 { continue }
                let local = m.place(u, to).local
                if !self.l.has(local, locals.VARIES) || !self.live.has(local) { continue }
                let term = self.local_term(local)
                if term == NONE || self.merged.contains(term) { continue }
                if self.t.is_signed(term) {
                    let is_zero = self.t.term(terms.IS_ZERO, local, 0)
                    self.merged.push(is_zero)
                }
                self.merged.push(term)
            }
        }
    }

    // Where the states in `ways` meet, only what all of them say stays. If one says something about a number in `merged` that follows from
    // the facts of another, the other learns it.
    fn agree(inout self, p: Program) {
        self.said.clear()
        for k in 0..self.ways.len() {
            let facts = self.store.facts_of(self.ways[checked k])
            for of in facts {
                if self.t.parts_of(of.sum).len() > MAX_MERGED_TERMS { continue }
                var is_about = false
                for part in self.t.parts_of(of.sum) { for term in self.merged { if part.term == term { is_about = true } } }
                if !is_about { continue }
                var is_everywhere = true
                for way in self.ways {
                    if !state.find(self.t, self.store.facts_of(way), of.sum).1 {
                        is_everywhere = false
                        break
                    }
                }
                if is_everywhere { continue }
                var (low, high) = (0usize, self.said.len())
                while low < high {
                    let middle = low + (high - low) / 2
                    if self.t.compare(self.said[checked middle].sum, of.sum) < 0 { low = middle + 1 } else { high = middle }
                }
                if low < self.said.len() && self.said[checked low].sum == of.sum {
                    if of.max > self.said[checked low].max { self.said[checked low].max = of.max }
                } else {
                    self.said.insert(checked low, Fact(sum: of.sum, max: of.max))
                }
            }
        }
        if self.said.is_empty() { return }
        for k in 0..self.ways.len() {
            self.store.load(self.ways[checked k], &self.now)
            self.agreed.clear()
            // The simple ones are all looked for, so that no other fact takes the place of one.
            var others = 0usize
            for i in 0..self.said.len() {
                let of = self.said[checked i]
                if state.find(self.t, self.now.facts[..], of.sum).1 { continue }
                if !self.t.is_simple(of.sum) {
                    others += 1
                    if others > state.MAX_SUMS { continue }
                }
                self.look_weaker(p, of)
            }
            if self.agreed.is_empty() { continue }
            for i in 0..self.agreed.len() {
                let (fact, reason) = self.agreed[checked i]
                self.learn(fact, reason)
            }
            self.note_learned(k)
            self.ways[checked k] = self.store.save(self.now)
        }
    }

    // Often it is only known to be less, or not more. The weakest first: most fail there. An upper bound is mostly there to show that a sum
    // with it does not wrap. The last one that holds goes to `agreed`.
    fn look_weaker(inout self, p: Program, of: Fact) {
        let parts = self.t.parts_of(of.sum)
        let is_bound = parts.len() == 1 && parts[checked 0].factor == 1 && !self.t.is_signed(parts[checked 0].term)
        var found: Option[(Fact, u32)] = None
        for max in [9223372036854775807i128, 0, -1, of.max][..] {
            if max < of.max || (max == 9223372036854775807i128 && max != of.max && !is_bound) { continue }
            let goal = Fact(sum: of.sum, max: max)
            let first = self.why.found.len()
            if !self.prove(p, goal) { break }
            let reason = self.why.reason(Why.Sum, 0, first)
            found = Some((goal, reason))
        }
        match found {
            Some(new) => self.agreed.push(move new),
            None => {}
        }
    }

    // What holds at the start of the block, in `now`. The states at the end of the ways to it are in `outs`.
    fn enter(inout self, p: Program, m: Lists, u: Unit, block: u32, is_start: bool) {
        if block == 0 { return self.store.load(self.first, &self.now) }
        self.ways.clear()
        self.ways_in.clear()
        self.learned_at[checked block.to_usize()] = (self.learned.len().wrapping_to_u32(), 0)
        let of = m.block(u, block)
        let extra = m.extra_of(u)
        for k in 0..of.pred_count {
            let before = m.pred(u, of, k)
            let last = m.instruction(u, m.block(u, before).end - 1)
            for i in 0..mir_types.target_count(extra, last) {
                if mir_types.target(extra, last, i) != block { continue }
                let at = (self.starts[checked before.to_usize()] + i).to_usize()
                let out = self.outs[checked at]
                if out == NONE { continue }
                if self.ways.is_empty() || self.ways[checked self.ways.len() - 1] != out { self.ways.push(out) }
                self.ways_in.push((at.wrapping_to_u32(), self.ways.len().wrapping_to_u32() - 1))
            }
        }
        if is_start && !self.o.pairs.is_empty() {
            self.look_at(u, block)
            self.find_live_pairs()
            for k in 0..self.ways.len() {
                self.store.load(self.ways[checked k], &self.now)
                if !self.learn_pairs() { continue }
                self.note_learned(k)
                self.ways[checked k] = self.store.save(self.now)
            }
        }
        if self.sums.iter().any(fn(of) => of.0 == block) {
            for k in 0..self.ways.len() {
                self.store.load(self.ways[checked k], &self.now)
                if !self.learn_sums(p, block) { continue }
                self.note_learned(k)
                self.ways[checked k] = self.store.save(self.now)
            }
        }
        if self.ways.len() > 1 && !is_start {
            self.find_merged(m, u, block)
            if !self.merged.is_empty() { self.agree(p) }
        }
        if self.ways.len() == 1 { self.store.load(self.ways[checked 0], &self.now) } else { self.now.join(self.t, self.store, self.ways) }
        self.learned_at[checked block.to_usize()].1 = self.learned.len().wrapping_to_u32() - self.learned_at[checked block.to_usize()].0
    }

    // Keeps what is in `agreed` for the check of proofs.
    fn note_learned(inout self, way: usize) {
        for of in self.ways_in { if of.1.to_usize() == way { for new in self.agreed { self.learned.push(Learned(way: of.0, fact: new.0, reason: new.1)) } } }
    }

    // Which block comes after this one, or the number of blocks. All that is left of a loop comes before its start, where the ways of all arms
    // of a `match` meet: once for each arm would be the square of their number. And a loop is done before the blocks after it. No block
    // before `first` is left.
    fn next_block(self, m: Lists, u: Unit, block: u32, inout first: u32) -> u32 {
        var header = m.block(u, block).in_loop
        while header != NONE && !self.todo[checked header.to_usize()] { header = m.block(u, header).around }
        if header != NONE {
            for b in block + 1..self.o.end(header) + 1 { if self.todo[checked b.to_usize()] && self.o.is_in(m, u, b, header) { return b } }
            return header
        }
        while first < u.blocks.count && !self.todo[checked first.to_usize()] { first += 1 }
        first
    }

    // Finds `at_entry`. False if that takes too much work.
    fn solve(inout self, p: Program, m: Lists, u: Unit, s: Summaries) -> bool {
        self.starts.clear()
        self.outs.clear()
        self.todo.clear()
        self.at_entry.clear()
        self.came.clear()
        self.again.clear()
        self.before.clear()
        self.learned.clear()
        self.learned_at.clear()
        let extra = m.extra_of(u)
        for b in 0..u.blocks.count {
            self.starts.push(self.outs.len().wrapping_to_u32())
            for _ in 0..mir_types.target_count(extra, m.instruction(u, m.block(u, b).end - 1)) {
                self.outs.push(NONE)
            }
            self.learned_at.push((0, 0))
            self.todo.push(b == 0)
            self.at_entry.push(NONE)
            self.came.push(NONE)
            self.again.push(false)
            self.before.push(NONE)
        }
        var (b, first) = (0u32, 0u32)
        while b < u.blocks.count {
            if self.work == 0 { return false }
            self.todo[checked b.to_usize()] = false
            let of = m.block(u, b)
            let is_start = is_start(m, u, b)
            self.enter(p, m, u, b, is_start)
            let new = self.store.save(self.now)
            self.came[checked b.to_usize()] = new
            var entry = new
            let old = self.at_entry[checked b.to_usize()]
            if old != NONE {
                if !self.now.shrink(self.t, self.store, old, new, is_start) {
                    b = self.next_block(m, u, b, &first)
                    continue
                }
                entry = self.store.save(self.now)
            } else if is_start {
                self.find_steps(p, m, u, b)
                if self.loosen() { entry = self.store.save(self.now) }
            }
            self.at_entry[checked b.to_usize()] = entry
            self.leave(p, m, u, s, b)
            for i in 0..mir_types.target_count(extra, m.instruction(u, of.end - 1)) {
                let to = mir_types.target(extra, m.instruction(u, of.end - 1), i)
                self.todo[checked to.to_usize()] = true
                if to < first { first = to }
            }
            b = self.next_block(m, u, b, &first)
        }
        // What was dropped to get here may follow from what is left. All of that holds, so anything that it says about the next block does too.
        for b in 0..u.blocks.count {
            let old = self.at_entry[checked b.to_usize()]
            if old == NONE { continue }
            // The blocks before it mostly still say the same.
            var is_new = false
            let of = m.block(u, b)
            if b != 0 { for k in 0..of.pred_count { if self.again[checked m.pred(u, of, k).to_usize()] { is_new = true } } }
            var new = self.came[checked b.to_usize()]
            let learned = self.learned_at[checked b.to_usize()]
            if is_new {
                self.enter(p, m, u, b, is_start(m, u, b))
                new = self.store.save(self.now)
            }
            if state.implies(self.t, self.store, old, new) {
                // The steps are those to what stays.
                self.learned_at[checked b.to_usize()] = learned
                continue
            }
            // What was there stays, as the blocks behind this one may need it. And from more facts, `leave` can say less: `take_away` puts only
            // so many of them together. So the check needs both.
            self.store.load(new, &self.now)
            self.now.add(self.t, self.store, old)
            self.before[checked b.to_usize()] = old
            self.at_entry[checked b.to_usize()] = self.store.save(self.now)
            self.leave(p, m, u, s, b)
            self.again[checked b.to_usize()] = true
        }
        self.work != 0
    }

    // From `now` at the start of a block to the states on the ways out of it.
    fn leave(inout self, p: Program, m: Lists, u: Unit, s: Summaries, block: u32) {
        let of = m.block(u, block)
        for i in of.first..of.end {
            self.spend(self.now.size())
            self.step(p, m, u, s, block, m.instruction(u, i))
        }
        let extra = m.extra_of(u)
        let last = m.instruction(u, of.end - 1)
        let count = mir_types.target_count(extra, last)
        if count == 0 { return }
        let splits = (last.op == Op.Switch || last.op == Op.Check) && self.is_followed(m, u, last.a)
        // With one way, it is needed only if nothing goes away.
        var behind = if count > 1 { self.store.save(self.now) } else { NONE }
        for i in 0..count {
            let to = mir_types.target(extra, last, i)
            if i > 0 { self.store.load(behind, &self.now) }
            if splits { self.take(m, u, block, last.a, i == 0) }
            // Before states meet: each of them may know the same thing through another local.
            self.look_at(u, to)
            var out = behind
            if splits || !self.now.is_live(self.t, self.live) {
                self.now.keep_live(&self.t, &self.why, self.live)
                out = self.store.save(self.now)
            } else if behind == NONE {
                behind = self.store.save(self.now)
                out = behind
            }
            self.outs[checked (self.starts[checked block.to_usize()] + i).to_usize()] = out
        }
    }

    // Whether the condition is a local that says something.
    fn is_followed(self, m: Lists, u: Unit, operand: u32) -> bool {
        let local = prove_places.whole(m, u, operand)
        local != NONE && !self.l.has(local, locals.IS_SHARED)
    }

    fn look_for_goals(inout self, p: Program, m: Lists, u: Unit, s: Summaries, block: u32) {
        let of = m.block(u, block)
        // Nothing behind the last goal matters.
        var end = of.first
        for i in of.first..of.end { if self.has_goal(m, u, m.instruction(u, i)) { end = i + 1 } }
        if end == of.first { return }
        let entry = self.at_entry[checked block.to_usize()]
        // It never runs.
        if entry == NONE { return }
        self.store.load(entry, &self.now)
        let condition = condition_of(m, u, block)
        for i in of.first..end {
            let ins = m.instruction(u, i)
            if i == condition { self.check_goal(p, m, u, of.end - 1, ins) }
            self.goals_of(p, m, u, s, block, i, ins)
            if i + 1 < end { self.step(p, m, u, s, block, ins) }
        }
    }

    fn has_goal(inout self, m: Lists, u: Unit, ins: Ins) -> bool {
        if ((ins.op == Op.Slice || ins.op == Op.Load || ins.op == Op.Store) && ins.flags & mir_types.IS_SURE == 0) || used.divisor(self.l, m, u, ins) != NONE { return true }
        if ins.op == Op.Check || (ins.op == Op.Call && self.l.requires [checked ins.b.to_usize()] != NONE) { return true }
        prove_places.of(m, u, ins, &self.l.places)
        for place in self.l.places { if !self.indices_of(place).is_empty() { return true } }
        false
    }

    fn goals_of(inout self, p: Program, m: Lists, u: Unit, s: Summaries, block: u32, at: u32, ins: Ins) {
        let is_checked = ins.flags & mir_types.CHECKED != 0
        let is_range = ins.op == Op.Slice && !self.is_view(p, m, u, ins)
        if (is_range || ins.op == Op.Load || ins.op == Op.Store) && ins.flags & mir_types.IS_SURE == 0 {
            let (first, second) = self.range_goals(p, m, u, ins)
            let before = self.proofs.len()
            let is_proven = self.follows(p, first) && (!is_range || self.follows(p, second))
            self.add_goal(if is_range { GoalKind.Range } else { GoalKind.Lanes }, at, 0, is_proven, is_checked, before)
        }
        let by = used.divisor(self.l, m, u, ins)
        if by != NONE {
            let (above, other) = self.divisor_goals(m, u, by)
            let before = self.proofs.len()
            let is_proven = self.follows(p, above) || self.follows(p, other)
            self.add_goal(GoalKind.Divisor, at, 0, is_proven, is_checked, before)
        }
        prove_places.of(m, u, ins, &self.l.places)
        var number = 0u32
        for k in 0..self.l.places.len() {
            let place = self.l.places[checked k]
            for i in 0..self.indices_of(place).len() {
                let index = self.indices_of(place)[checked i]
                if index.step != Step.SureIndex {
                    self.learn_largest(p, m, u, s, index.local, at)
                    let before = self.proofs.len()
                    let is_proven = index.is_followed && self.follows(p, Some(index.fact))
                    self.add_goal(GoalKind.Index, at, number, is_proven, index.step == Step.CheckedIndex, before)
                }
                number += 1
            }
            // The left side is checked before the right side is read.
            if k == 0 && prove_places.is_binary(ins.op) && mir_types.kind_of(ins.b) != mir_types.CONST { self.passed(p, m, u, block, place) }
        }
        if ins.op == Op.Call && self.l.requires [checked ins.b.to_usize()] != NONE { self.call_goals(p, m, u, p.checked_program.bodies.bodies[checked self.l.requires [checked ins.b.to_usize()].to_usize()], block, at, ins) }
    }

    // What the called function requires, but for what is checked in front of the call.
    fn call_goals(inout self, p: Program, m: Lists, u: Unit, of: Body, block: u32, at: u32, ins: Ins) {
        for (i, fact) in of.facts.iter().enumerate() {
            let number = i.wrapping_to_u32()
            if is_checked_before(m, u, ins.b, block, number) { continue }
            let before = self.proofs.len()
            let goal = self.about(m, u, of, fact, prove_places.arguments(ins))
            let is_proven = self.follows(p, goal)
            self.add_goal(GoalKind.Call, at, number, is_proven, false, before)
        }
    }

    // If the condition of the check always holds, the check goes away. It is asked with one try, like all that comes up on the way.
    fn check_goal(inout self, p: Program, m: Lists, u: Unit, at: u32, condition: Ins) {
        let last = m.instruction(u, at)
        let before = self.proofs.len()
        var is_proven = false
        match self.compared_fact(m, u, condition) {
            Some(fact) => {
                let first = self.why.found.len()
                is_proven = self.prove(p, fact)
                self.keep_proof(fact, first, is_proven)
            }
            None => {}
        }
        self.add_goal(GoalKind.Check, at, m.number(u, last.c + 1), is_proven, m.number(u, last.c + 2) != 0, before)
    }

    fn add_goal(inout self, kind: GoalKind, at: u32, number: u32, is_proven: bool, is_checked: bool, before: usize) {
        if !is_proven { self.proofs.truncate(before) }
        let state = if is_proven || !self.keeps_states || (is_checked && !self.keeps_meant) { NONE } else { self.store.save(self.now) }
        self.goals.push(Goal(kind: kind, ins: at, number: number, is_proven: is_proven, is_checked: is_checked, first: before.wrapping_to_u32(), count: (self.proofs.len() - before).wrapping_to_u32(), state: state))
    }

    fn keep_proof(inout self, fact: Fact, first: usize, is_proven: bool) {
        if !is_proven { return self.why.found.truncate(first) }
        let reason = self.why.reason(Why.Sum, 0, first)
        self.proofs.push(Proof(fact: fact, reason: reason))
    }

    fn follows(inout self, p: Program, goal: Option[Fact]) -> bool {
        match goal {
            Some(fact) => {
                let first = self.why.found.len()
                let is_proven = self.prove_all(p, fact)
                self.keep_proof(fact, first, is_proven)
                is_proven
            }
            None => false,
        }
    }
}
