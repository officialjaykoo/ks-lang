// The check of proofs: whether what `solve.ks` says about the start of each block is true, and whether the steps of each proof hold where they
// are used and add up to what has to hold.
//
//     prover.prove_unit(…)
//     prover.check_unit(p, m, u, summaries)
//     for wrong in prover.wrongs { … }
//
// It does not search, but for one case in `look_for_steps`. From the start of each block it goes on through the instructions, and at each way
// out it looks at every fact that the next block starts with: it has to be known there, or be one of those that `enter` found with steps. If
// that is true for all blocks, it is true whenever the program runs. Only blocks that lead to a proof are looked at. Some are walked twice,
// the second time from a part of what they start with (`walk_from_before`): what either walk ends with is true.
//
// It shares with the search the terms, what one instruction does to the facts, and what an access needs. A mistake in those is not found here.
// What an instruction says may depend on whether a sum wraps. The search finds that out, and `is_shown` looks at these steps too.

use mir.mir_types
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.lower_program.Program
use mir.summaries.Summaries
use parse.tree.NONE
use prove.entry.condition_of
use prove.locals
use prove.prove_places
use prove.products
use prove.proofs
use prove.proofs.Why
use prove.prover.Goal
use prove.prover.GoalKind
use prove.prover.Prover
use prove.state
use prove.state.State
use prove.state.Store
use prove.terms
use prove.terms.Fact
use prove.terms.Part
use prove.terms.Terms
use prove.used

@derive(Copy, Eq, Show)
pub enum Wrong {
    // Something that a block starts with is not known on a way to it.
    Start,
    // The steps of a proof do not add up, or one of them does not hold there.
    Steps,
    // The proof is about something else than what has to hold.
    Goal,
    // The search said that something follows which does not.
    Inside,
}

// Something that `enter` learned on a way to a block, which is the place of that in `outs`.
@derive(Copy)
pub type Learned {
    pub way: u32,
    pub fact: Fact,
    pub reason: u32,
}

impl Prover {
    // Checks everything that `prove_unit` found in this unit. What is wrong is in `wrongs`, with the block.
    pub fn check_unit(inout self, p: Program, m: Lists, u: Unit, s: Summaries) {
        self.wrongs.clear()
        if self.at_entry.is_empty() || (self.goals.iter().all(fn(goal) => !goal.is_proven) && !self.starts_wanted(p, m, u, s)) { return }
        self.is_checking = true
        // `prove` counts what it does, but here nothing may end because of that.
        self.find_needed(p, m, u, s)
        for b in 0..u.blocks.count {
            if self.is_needed[checked b.to_usize()] && self.at_entry[checked b.to_usize()] != NONE { self.check_block(p, m, u, s, b) }
        }
        self.is_checking = false
    }

    fn note_wrong(inout self, what: Wrong) {
        let block = self.checked_block
        if !self.wrongs.iter().any(fn(of) => of.0 == what && of.1 == block) { self.wrongs.push((what, block)) }
    }

    // The blocks with a proof or a start of something else, and all that lead to one.
    fn find_needed(inout self, p: Program, m: Lists, u: Unit, s: Summaries) {
        self.is_needed.clear()
        var goal = 0usize
        for b in 0..u.blocks.count {
            let of = m.block(u, b)
            var is_needed = false
            for i in of.first..of.end { if self.wanted_start(p, m, u, s, m.instruction(u, i)) != NONE { is_needed = true } }
            // They are in the order of the blocks.
            while goal < self.goals.len() && self.goals[goal].ins < of.end {
                if self.goals[goal].is_proven { is_needed = true }
                goal += 1
            }
            self.is_needed.push(is_needed)
        }
        var goes_on = true
        while goes_on {
            goes_on = false
            for i in 0..u.blocks.count {
                let b = u.blocks.count - 1 - i
                if !self.is_needed[checked b.to_usize()] { continue }
                let of = m.block(u, b)
                for k in 0..of.pred_count {
                    let before = m.pred(u, of, k)
                    if self.is_needed[checked before.to_usize()] { continue }
                    self.is_needed[checked before.to_usize()] = true
                    if before >= b { goes_on = true }
                }
            }
        }
    }

    fn check_block(inout self, p: Program, m: Lists, u: Unit, s: Summaries, block: u32) {
        self.checked_block = block
        let entry = self.at_entry[checked block.to_usize()]
        if block == 0 {
            self.store.load(self.first, &self.now)
            if !says(self.t, self.now, self.now, self.store, entry) { self.note_wrong(Wrong.Start) }
        }
        self.store.load(entry, &self.now)
        let of = m.block(u, block)
        // Its goals are behind each other.
        var (goal, high) = (0usize, self.goals.len())
        while goal < high {
            let middle = goal + (high - goal) / 2
            if self.goals[checked middle].ins < of.first { goal = middle + 1 } else { high = middle }
        }
        let condition = condition_of(m, u, block)
        for i in of.first..of.end {
            let ins = m.instruction(u, i)
            if i == condition && goal < self.goals.len() && self.goals[goal].kind == GoalKind.Check {
                if self.goals[goal].is_proven {
                    let needed = self.compared_fact(m, u, ins)
                    self.check_goal_of(p, goal, 0, needed)
                }
                goal += 1
            }
            var has_passed = false
            while goal < self.goals.len() && self.goals[goal].ins == i && self.goals[goal].kind != GoalKind.Check {
                let of_now = self.goals[goal]
                if of_now.is_proven || (of_now.kind == GoalKind.Index && !self.n.all.is_empty()) { self.check_one(p, m, u, s, block, i, goal, &has_passed) }
                goal += 1
            }
            if i + 1 < of.end { self.step(p, m, u, s, block, ins) }
        }
        self.check_ways(p, m, u, s, block)
    }

    // Goes from the end of the block to those behind it.
    fn check_ways(inout self, p: Program, m: Lists, u: Unit, s: Summaries, block: u32) {
        let last = m.instruction(u, m.block(u, block).end - 1)
        let extra = m.extra_of(u)
        let count = mir_types.target_count(extra, last)
        if count == 0 { return }
        self.step(p, m, u, s, block, last)
        let behind = self.store.save(self.now)
        for i in 0..count {
            let to = mir_types.target(extra, last, i)
            if !self.is_needed[checked to.to_usize()] { continue }
            if i > 0 { self.store.load(behind, &self.now) }
            if last.op == Op.Switch || last.op == Op.Check { self.take(m, u, block, last.a, i == 0) }
            self.look_at(u, to)
            if !self.now.is_live(self.t, self.live) { self.now.keep_live(&self.t, &self.why, self.live) }
            let claimed = self.at_entry[checked to.to_usize()]
            if claimed == NONE {
                self.note_wrong(Wrong.Start)
                continue
            }
            if says(self.t, self.now, self.now, self.store, claimed) { continue }
            self.also.clear()
            self.look_for_steps(p, block, i, to, claimed)
            if says(self.t, self.now, self.now, self.store, claimed) { continue }
            // The last walk of `solve` gave this block a start with more facts, and the next one was there before that. More facts can say less at
            // the end, so what the old start says counts too, as far as it follows from the one of now.
            swap(&self.now, &self.also)
            if !self.walk_from_before(p, m, u, s, block, i, to, claimed) || !says(self.t, self.now, self.also, self.store, claimed) { self.note_wrong(Wrong.Start) }
        }
    }

    // Goes once more through the block to the end of the way `i`, from what its old start says and the one of now too. False if there is none.
    fn walk_from_before(inout self, p: Program, m: Lists, u: Unit, s: Summaries, block: u32, i: u32, to: u32, claimed: u32) -> bool {
        let old = self.before[checked block.to_usize()]
        if old == NONE { return false }
        self.store.load(old, &self.now)
        self.now.keep_known(self.t, self.store, self.at_entry[checked block.to_usize()])
        let of = m.block(u, block)
        for k in of.first..of.end { self.step(p, m, u, s, block, m.instruction(u, k)) }
        let last = m.instruction(u, of.end - 1)
        if last.op == Op.Switch || last.op == Op.Check { self.take(m, u, block, last.a, i == 0) }
        self.look_at(u, to)
        if !self.now.is_live(self.t, self.live) { self.now.keep_live(&self.t, &self.why, self.live) }
        self.look_for_steps(p, block, i, to, claimed)
        true
    }

    // Learns what `claimed` says and neither `now` nor `also` does, where there are steps for it.
    fn look_for_steps(inout self, p: Program, block: u32, i: u32, to: u32, claimed: u32) {
        // What came in there with steps that hold here.
        let way = self.starts[checked block.to_usize()] + i
        let range = self.learned_at[checked to.to_usize()]
        for k in range.0..range.0 + range.1 {
            let of = self.learned[checked k.to_usize()]
            if of.way != way { continue }
            if self.is_shown(p, of.fact, of.reason) { self.learn(of.fact, of.reason) }
        }
        if says(self.t, self.now, self.now, self.store, claimed) { return }
        // The last walk of `solve` may have made the state of a block before this one better, so that the steps are about something that is
        // gone. The search is asked for others, which `check_found` looks at like all of them.
        for k in 0..self.store.facts_of(claimed).len() {
            let of = self.store.facts_of(claimed)[checked k]
            let fact = Fact(sum: of.sum, max: of.max)
            if self.now.has(self.t, fact) || self.also.has(self.t, fact) { continue }
            let first = self.why.found.len()
            if !self.prove(p, fact) { continue }
            self.asked += 1
            let reason = self.why.reason(Why.Sum, 0, first)
            self.learn(fact, reason)
        }
    }

    // Compares the proof of a goal with what has to hold, and looks at its steps.
    fn check_goal_of(inout self, p: Program, goal: usize, part: u32, needed: Option[Fact]) {
        let of = self.goals[checked goal]
        if part >= of.count { return self.note_wrong(Wrong.Goal) }
        let proof = self.proofs[checked (of.first + part).to_usize()]
        match needed {
            Some(fact) => { if fact.sum != proof.fact.sum || fact.max != proof.fact.max { return self.note_wrong(Wrong.Goal) } }
            None => return self.note_wrong(Wrong.Goal),
        }
        if !self.is_shown(p, proof.fact, proof.reason) { self.note_wrong(Wrong.Steps) }
    }

    fn check_one(inout self, p: Program, m: Lists, u: Unit, s: Summaries, block: u32, at: u32, goal: usize, inout has_passed: bool) {
        let ins = m.instruction(u, at)
        let of = self.goals[checked goal]
        match of.kind {
            GoalKind.Range => {
                let (first, second) = self.range_goals(p, m, u, ins)
                self.check_goal_of(p, goal, 0, first)
                self.check_goal_of(p, goal, 1, second)
            }
            GoalKind.Lanes => {
                let (first, _) = self.range_goals(p, m, u, ins)
                self.check_goal_of(p, goal, 0, first)
            }
            GoalKind.Divisor => {
                // One of the two is enough.
                let (above, other) = self.divisor_goals(m, u, used.divisor(self.l, m, u, ins))
                let sum = if of.count > 0 { self.proofs[checked of.first.to_usize()].fact.sum } else { NONE }
                let is_other = match other { Some(fact) => fact.sum == sum, None => false }
                self.check_goal_of(p, goal, 0, if is_other { other } else { above })
            }
            GoalKind.Call => {
                let body = self.l.requires [checked ins.b.to_usize()]
                if body == NONE || of.number.to_usize() >= p.checked_program.bodies.bodies[checked body.to_usize()].facts.len() { return self.note_wrong(Wrong.Goal) }
                let fact = p.checked_program.bodies.bodies[checked body.to_usize()].facts[checked of.number.to_usize()]
                let needed = self.about(m, u, p.checked_program.bodies.bodies[checked body.to_usize()], fact, prove_places.arguments(ins))
                self.check_goal_of(p, goal, 0, needed)
            }
            GoalKind.Check => {}
            GoalKind.Index => {
                prove_places.of(m, u, ins, &self.l.places)
                var number = 0u32
                for k in 0..self.l.places.len() {
                    let place = self.l.places[checked k]
                    let count = self.indices_of(place).len().wrapping_to_u32()
                    if of.number < number + count {
                        let index = self.indices_of(place)[checked (of.number - number).to_usize()]
                        self.learn_largest(p, m, u, s, index.local, at)
                        return if of.is_proven { self.check_goal_of(p, goal, 0, if index.is_followed && index.step != Step.SureIndex { Some(index.fact) } else { None }) }
                    }
                    number += count
                    // The left side is checked before the right side is read.
                    if k == 0 && !has_passed && prove_places.is_binary(ins.op) && mir_types.kind_of(ins.b) != mir_types.CONST {
                        self.passed(p, m, u, block, place)
                        has_passed = true
                    }
                }
                self.note_wrong(Wrong.Goal)
            }
        }
    }

    // Whether the steps of the reason hold now and add up to the fact.
    fn is_shown(inout self, p: Program, fact: Fact, reason: u32) -> bool {
        let of = self.why.of(reason)
        of.why == Why.Sum && self.adds_up(p, false, of.first.to_usize(), of.count.to_usize(), fact)
    }

    // The same for the steps that the search has just found, from `first` on.
    pub fn check_found(inout self, p: Program, goal: Fact, first: usize) {
        if !self.adds_up(p, true, first, self.why.found.len() - first, goal) { self.note_wrong(Wrong.Inside) }
    }

    // The steps are in `why.found` or `why.steps`.
    fn adds_up(inout self, p: Program, is_found: bool, first: usize, count: usize, goal: Fact) -> bool {
        var parts = List[Part].new()
        swap(&parts, &self.t.few_parts)
        parts.clear()
        let is_right = self.adds_up_in(p, is_found, first, count, goal, &parts)
        swap(&parts, &self.t.few_parts)
        is_right
    }

    fn adds_up_in(inout self, p: Program, is_found: bool, first: usize, count: usize, goal: Fact, inout parts: List[Part]) -> bool {
        var max = 0i128
        for i in first..first + count {
            let step = if is_found { self.why.found[checked i] } else { self.why.steps[checked i] }
            if step.times < 1 || !self.is_true_now(p, step) { return false }
            max += step.times.to_i128() * step.max
            for part in self.t.parts_of(step.sum) { add_part(&parts, part.term, part.factor * step.times) }
        }
        for part in self.t.parts_of(goal.sum) { add_part(&parts, part.term, -part.factor) }
        parts.iter().all(fn(part) => part.factor == 0) && max <= goal.max
    }

    // Whether a step holds here. Its reason says only which rule it is: one that is known has to be in the facts of now, whatever it says.
    fn is_true_now(inout self, p: Program, step: proofs.Step) -> bool {
        let of = self.why.of(step.reason)
        let count = self.t.parts_of(step.sum).len()
        let part = if count == 1 { self.t.parts_of(step.sum)[checked 0] } else { Part(term: 0, factor: 0) }
        match of.why {
            Why.NonNegative => count == 1 && part.factor < 0 && step.max >= 0 && !self.t.is_signed(part.term),
            Why.Largest => count == 1 && part.factor > 0 && step.max >= part.factor.to_i128() * self.largest_of(p, part.term) && self.t.kind(part.term) != terms.PRODUCT,
            Why.Constant => count == 1 && self.t.is_value(part.term) && self.l.has(self.t.local(part.term), locals.IS_CONSTANT) && part.factor.to_i128() * self.l.constants[checked self.t.local(part.term).to_usize()] <= step.max,
            Why.Sign => {
                if count != 1 || self.t.kind(part.term) != terms.IS_ZERO || part.factor != 1 || step.max < 0 { return false }
                let number = self.t.term(terms.SIGNED, self.t.local(part.term), 0)
                let (above, below) = (self.t.bound(number, -1, -1), self.t.bound(number, 1, -1))
                self.adds_up(p, false, of.first.to_usize(), of.count.to_usize(), above) || self.adds_up(p, false, of.first.to_usize(), of.count.to_usize(), below)
            }
            Why.Times => {
                if of.count != 1 { return false }
                let from = self.why.steps[checked of.first.to_usize()]
                let fact = Fact(sum: from.sum, max: from.max)
                if !self.now.has(self.t, fact) { return false }
                match products.times(&self.t, self.now, fact, of.block) {
                    Some(product) => product.sum == step.sum && product.max <= step.max,
                    None => false,
                }
            }
            _ => self.now.has(self.t, Fact(sum: step.sum, max: step.max)),
        }
    }
}

fn add_part(inout parts: List[Part], term: u32, factor: i64) {
    for i in 0..parts.len() {
        if parts[i].term != term { continue }
        parts[i].factor += factor
        return
    }
    parts.push(Part(term: term, factor: factor))
}

// Whether everything in the state `claimed` is in one of the two that hold now.
fn says(t: Terms, now: State, also: State, from: Store, claimed: u32) -> bool {
    // The program never gets there, as with `if n < n`: then all of it holds.
    let never = Fact(sum: terms.NOTHING, max: -1)
    if now.has(t, never) || also.has(t, never) { return true }
    for of in from.facts_of(claimed) {
        let fact = Fact(sum: of.sum, max: of.max)
        if !now.has(t, fact) && !also.has(t, fact) { return false }
    }
    for flag in from.known_of(claimed) { if !state.has_flag(now.known[..], flag) && !state.has_flag(also.known[..], flag) { return false } }
    for of in from.open_of(claimed) { if !now.has_open(of) && !also.has_open(of) { return false } }
    for of in from.same_of(claimed) { if !now.has_same(of) && !also.has_same(of) { return false } }
    for of in from.when_of(claimed) { if !now.has_when(t, of) && !also.has_when(t, of) { return false } }
    true
}
