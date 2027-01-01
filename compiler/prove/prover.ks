// The prover: what is known at each point of a function, and which accesses that shows to be in bounds.
//
//     var f = Prover.new()
//     f.start_units(p, m, units, first, count, summaries)
//     f.prove_unit(p, s, m, units, i, summaries, promises) // in the order of the units
//     for goal in f.goals { … }
//
// A fact is a sum of terms that is at most a number (`terms.ks`). Facts come from conditions, copies, lengths, arithmetic and accesses that
// passed, follow the program until something in them changes (`state.ks`), and meet where ways meet (`solve.ks`). What a goal says follows
// if facts add up to it.
//
// What is always proven, and locked by `tests/proven_set.rs`: `a - b <= c`, where `a` and `b` are numbers, lengths or zero, if it follows by
// adding up facts of this same kind that hold at the access. They come from conditions, `assert`, `requires`, copies, `+` and `-` of a
// constant, lengths, ranges and counters of loops, and accesses that have passed. So this has `i < len`, the ends of a slice, and chains such
// as `i < a`, `a <= b`, `b <= len`. Neither the order of the facts nor unrelated code matters for these. The limits of facts and work are far
// away from code that people write. Everything else, such as products and sums of several numbers, is looked for with a limited search and may
// be lost when other code changes.

use base.ids.RowId
use base.names
use check.decl.decls
use check.body.check_exprs
use check.ty.check_types
use check.ty.check_types.Kind
use mir.mir_types
use mir.mir_types.Lists
use mir.mir_types.Unit
use mir.lower_program.Program
use mir.share_units
use mir.mir_types.Step
use parse.tree.NONE
use prove.arithmetic
use prove.prove_calls
use prove.conditions
use prove.check_proofs
use prove.check_proofs.Learned
use prove.check_proofs.Wrong
use prove.entry
use prove.entry.Passed
use prove.locals
use prove.locals.Locals
use prove.prove_loops
use prove.prove_loops.Loops
use prove.nests
use prove.nests.Nests
use prove.products
use prove.proofs
use prove.proofs.Proofs
use prove.promises.DEQUE_LEN
use prove.repeats
use prove.repeats.Looks
use prove.search
use prove.search.Search
use prove.solve
use prove.state.Live
use prove.state.State
use prove.state.Store
use prove.steps
use prove.terms
use prove.terms.Fact
use prove.terms.Number
use prove.terms.Terms
use prove.proofs.Why
use prove.used

// What one function may cost, about one for each fact that is looked at. With more, nothing is known.
comptime let MAX_WORK: usize = 4000000
// And this for each block: the `match` of an interpreter has thousands of them, and what they need grows with their number.
comptime let WORK_PER_BLOCK: usize = 1000
// How many facts are tried for one goal, and where products have to be followed: a row starts at one, and ends at another.
comptime let FUEL: usize = 200
comptime let PRODUCT_FUEL: usize = 2000

@derive(Copy, Eq, Show)
pub enum GoalKind {
    Index,
    // The start, the end and the length of a range.
    Range,
    // All lanes are in the list.
    Lanes,
    Divisor,
    // What a call `requires`: a check in front of it, which goes away if it is proven, or without one.
    Check,
    Call,
}

@derive(Copy)
pub type Goal {
    pub kind: GoalKind,
    // The instruction, and which index of it, or which fact of what a function requires.
    pub ins: u32,
    pub number: u32,
    pub is_proven: bool,
    // The program checks it when it runs.
    pub is_checked: bool,
    // In `Prover.proofs`.
    pub first: u32,
    pub count: u32,
    // What was known there, in `Prover.store`, if nothing proves it and `keeps_states`. Otherwise `NONE`.
    pub state: u32,
}

// A fact that a goal needs, and the reason with the steps that add up to it.
@derive(Copy)
pub type Proof {
    pub fact: Fact,
    pub reason: u32,
}

// An index in a place, and what holds if it is in bounds.
@derive(Copy)
pub type Index {
    pub step: Step,
    pub local: u32,
    // `fact` stands for nothing if this is false: the index or the length cannot be followed.
    pub is_followed: bool,
    pub fact: Fact,
}

// `a - b <= max`, with the reason, where `a` and `b` are numbers of `Prover.numbers`.
@derive(Copy)
type Edge {
    a: u32,
    b: u32,
    max: i128,
    reason: u32,
}

// The least that is known about how much more a number is than the first one, and the last edge on the way.
@derive(Copy)
type Least {
    sum: i128,
    edge: u32,
}

pub type Prover {
    pub t: Terms,
    pub why: Proofs,
    pub l: Locals,
    pub r: Looks,
    pub o: Loops,
    pub n: Nests,
    pub now: State,
    pub store: Store,
    pub live: Live,
    pub goals: List[Goal],
    pub proofs: List[Proof],
    // What holds at the start of the function, in `store`, and for `entry.ks` what the units around it say about its parameters.
    pub first: u32,
    pub given: List[Fact],
    pub passed: Passed,
    // What is left of `most_work`.
    pub work: usize,
    // By place: the term of its value plus 2, 1 if it has none, and 0 if nobody asked.
    values: List[u32],
    // By place, where its indices are in `indices` and how many.
    spots: List[(u32, u32)],
    pub indices: List[Index],
    // By term: the largest value, and whether it is known yet.
    largest: List[i128],
    has_largest: List[bool],
    // For `chain`: the terms on the way, and for each term its number there, which counts if the stamp is the one of now.
    numbers: List[u32],
    number_of: List[(u32, u32)],
    stamp: u32,
    edges: List[Edge],
    least: List[Least],
    // For `solve.ks`: see there.
    pub starts: List[u32],
    pub outs: List[u32],
    pub todo: List[bool],
    pub at_entry: List[u32],
    // What `enter` found the last time, and whether the second walk left the block again.
    pub came: List[u32],
    pub again: List[bool],
    // The start of each block that the last walk of `solve` replaced, as it was before that, or `NONE`.
    pub before: List[u32],
    pub ways: List[u32],
    pub said: List[Fact],
    pub agreed: List[(Fact, u32)],
    pub merged: List[u32],
    // The locals that a block sets, as bits, and for `find_used` the instructions that lead from one local to another.
    pub sets: List[u64],
    pub links: List[u32],
    pub inside: List[u32],
    pub next: List[(Fact, u32)],
    // For `products.ks`: what may hold about products at the start of a loop.
    pub sums: List[(u32, Fact)],
    pub q: Search,
    // What `enter` learned on the ways to each block, where that is, and for each way of now its place in `outs` and in `ways`.
    pub learned: List[Learned],
    pub learned_at: List[(u32, u32)],
    pub ways_in: List[(u32, u32)],
    // For `check_proofs.ks`.
    pub is_checking: bool,
    pub checked_block: u32,
    // How often the check had to ask the search for new steps.
    pub asked: usize,
    // What holds at the end of a way too, from a second walk through the block.
    pub also: State,
    pub is_needed: List[bool],
    pub wrongs: List[(Wrong, u32)],
    // For `unproven.ks`: goals without a proof have their state, and those that the program checks only with the second one.
    pub keeps_states: bool,
    pub keeps_meant: bool,
}

pub fn most_work(u: Unit) -> usize {
    MAX_WORK + u.blocks.count.to_usize() * WORK_PER_BLOCK
}

impl Prover {
    pub fn new() -> Prover {
        Prover(
            t: Terms.new(), why: Proofs.new(), l: Locals.new(), r: Looks.new(), o: Loops.new(), n: Nests.new(), now: State.new(), store: Store.new(), live: Live(slots: List.new(), bits: List.new(), at: 0), goals: List.new(), proofs: List.new(), first: 0, given: List.new(), passed: Passed.new(), work: 0, values: List.new(), spots: List.new(), indices: List.new(), largest: List.new(), has_largest: List.new(),
            numbers: List.new(), number_of: List.new(), stamp: 0, edges: List.new(), least: List.new(), starts: List.new(), outs: List.new(), todo: List.new(), at_entry: List.new(), came: List.new(), again: List.new(), before: List.new(), ways: List.new(), said: List.new(), agreed: List.new(), merged: List.new(), sets: List.new(), links: List.new(), inside: List.new(), next: List.new(), sums: List.new(), q: Search.new(), learned: List.new(), learned_at: List.new(), ways_in: List.new(), is_checking: false, checked_block: 0, asked: 0, also: State.new(), is_needed: List.new(), wrongs: List.new(), keeps_states: false, keeps_meant: false,
        )
    }

    pub fn clear(inout self) {
        self.t.clear()
        self.why.clear()
        self.now.clear()
        self.store.clear()
        self.goals.clear()
        self.at_entry.clear()
        self.is_checking = false
        self.proofs.clear()
        self.given.clear()
        self.q.clear()
        self.values.clear()
        self.spots.clear()
        self.indices.clear()
        self.largest.clear()
        self.has_largest.clear()
        self.number_of.clear()
        self.stamp = 0
        self.work = 0
    }

    pub fn spend(inout self, work: usize) {
        self.work = if self.work > work { self.work - work } else { 0 }
    }

    pub fn learn(inout self, fact: Fact, reason: u32) {
        self.now.learn(self.t, fact, reason)
    }

    // `x = y`
    pub fn learn_equal(inout self, x: Number, y: Number, reason: u32) {
        let below = self.t.at_most(x, y, 0)
        self.learn(below, reason)
        let above = self.t.at_most(y, x, 0)
        self.learn(above, reason)
    }

    // The term of the value of a local, or `NONE`.
    pub fn local_term(inout self, local: u32) -> u32 {
        if !self.l.has(local, locals.IS_USED) || self.l.has(local, locals.IS_SHARED) { return NONE }
        let ty = self.l.types[checked local.to_usize()]
        if !locals.has_range(ty) { return NONE }
        self.t.term(if check_exprs.is_signed(ty) { terms.SIGNED } else { terms.VALUE }, local, 0)
    }

    // That of a length, if nothing can change it unseen.
    pub fn len_term(inout self, local: u32, way: u32) -> u32 {
        if way == NONE || self.l.has(local, locals.IS_SHARED) { NONE } else { self.t.term(terms.LEN, local, way) }
    }

    // That of a `usize` field.
    pub fn field_term(inout self, local: u32, way: u32) -> u32 {
        if way == NONE || self.l.has(local, locals.IS_SHARED | locals.IS_FAR) { NONE } else { self.t.term(terms.FIELD, local, way) }
    }

    // That of the value in a place. Only after `find_used`.
    pub fn place_term(inout self, m: Lists, u: Unit, number: u32) -> u32 {
        let known = self.values[checked number.to_usize()]
        if known != 0 { return if known == 1 { NONE } else { known - 2 } }
        let place = m.place(u, number)
        var found = NONE
        if place.path == 0 {
            found = self.local_term(place.local)
        } else {
            let fty = m.ty(u, place.ty)
            if locals.has_range(fty) && locals.range(fty).0 == 0 {
                let way = self.l.ways[checked place.path.to_usize()].whole
                found = self.field_term(place.local, way)
            }
        }
        self.values[checked number.to_usize()] = if found == NONE { 1 } else { found + 2 }
        found
    }

    // The number that an operand is.
    pub fn number(inout self, m: Lists, u: Unit, operand: u32) -> Option[Number] {
        let at = mir_types.number_of(operand)
        if mir_types.kind_of(operand) == mir_types.CONST { return if self.l.kinds[checked at.to_usize()] == locals.IS_NUMBER { Some(terms.plain(self.l.numbers[checked at.to_usize()])) } else { None } }
        let term = self.place_term(m, u, at)
        if term == NONE { return None }
        if self.t.is_value(term) && self.l.has(self.t.local(term), locals.IS_CONSTANT) { return Some(terms.plain(self.l.constants[checked self.t.local(term).to_usize()])) }
        Some(terms.just(term))
    }

    // How many elements there are in the value of a place, or bytes in a text.
    pub fn place_len(inout self, p: Program, m: Lists, u: Unit, number: u32) -> Option[Number] {
        let place = m.place(u, number)
        let ty = m.ty(u, place.ty)
        if p.kind(ty) == Kind.Array { return Some(terms.plain(locals.array_len(p, ty))) }
        var way = self.l.ways[checked place.path.to_usize()].whole
        if way == NONE { return None }
        var term = NONE
        if ty == check_types.STR || locals.has_len(p, ty) {
            term = self.len_term(place.local, way)
        } else if p.kind(ty) == Kind.Declared {
            let of = p.checked_program.heads.pool.item(ty).row()
            if of == p.checked_program.heads.decls.std_item(names.BYTES) || of == p.checked_program.heads.decls.std_item(names.TABLE) || of == p.checked_program.heads.decls.std_item(names.STRING) {
                // The list in it.
                way = self.t.step(way, 0)
                term = self.len_term(place.local, way)
            } else if of == p.checked_program.heads.decls.std_item(names.DEQUE) {
                way = self.t.step(way, DEQUE_LEN)
                term = self.field_term(place.local, way)
            } else if self.is_iter_len(p, of) {
                term = self.len_term(place.local, way)
            }
        }
        if term == NONE { None } else { Some(terms.just(term)) }
    }

    fn is_iter_len(self, p: Program, of: RowId) -> bool {
        let row = p.checked_program.heads.decls.rows[checked of]
        if p.checked_program.heads.decls.module(row) != decls.STD { return false }
        let name = p.checked_program.heads.tables.names.name(row.name)
        name == "SliceIter" || name == "SliceMutIter" || name == "EnumerateAdapter" || name == "TableIds"
    }

    pub fn operand_len(inout self, p: Program, m: Lists, u: Unit, operand: u32) -> Option[Number] {
        if mir_types.kind_of(operand) != mir_types.CONST { return self.place_len(p, m, u, mir_types.number_of(operand)) }
        self.text_len(operand)
    }

    // The largest value that a term can have. No list takes more than half of the address space.
    pub fn largest_of(inout self, p: Program, term: u32) -> i128 {
        while self.largest.len() < self.t.count() {
            self.largest.push(0)
            self.has_largest.push(false)
        }
        if self.has_largest[checked term.to_usize()] { return self.largest[checked term.to_usize()] }
        let kind = self.t.kind(term)
        let ty = self.l.types[checked self.t.local(term).to_usize()]
        let most = if kind == terms.IS_ZERO { 1i128 } else if self.t.is_value(term) { locals.range(ty).1 } else if kind == terms.FIELD { 18446744073709551615i128 } else { longest(p, type_in(p, self.t, self.t.way(term), ty)) }
        self.largest[checked term.to_usize()] = most
        self.has_largest[checked term.to_usize()] = true
        most
    }

    // What has to hold for the indices of each place.
    pub fn find_indices(inout self, p: Program, m: Lists, u: Unit) {
        for i in 0..u.places.count {
            self.values.push(0)
            let place = m.place(u, i)
            let first = self.indices.len().wrapping_to_u32()
            if self.l.ways[checked place.path.to_usize()].has_index { self.add_indices(p, m, u, place.local, place.path) }
            self.spots.push((first, self.indices.len().wrapping_to_u32() - first))
        }
    }

    fn add_indices(inout self, p: Program, m: Lists, u: Unit, local: u32, path: u32) {
        let of = m.path(u, path)
        if of.step == Step.Start { return }
        self.add_indices(p, m, u, local, of.before)
        if !mir_types.is_index(of.step) { return }
        var made = Index(step: of.step, local: of.number, is_followed: false, fact: Fact(sum: terms.NOTHING, max: 0))
        if !self.l.has(of.number, locals.IS_SHARED) {
            let ty = locals.type_behind(p, m, u, of.before, self.l.types[checked local.to_usize()])
            let index = terms.just(self.t.term(terms.VALUE, of.number, 0))
            if p.kind(ty) == Kind.Array {
                made.is_followed = true
                made.fact = self.t.at_most(index, terms.plain(locals.array_len(p, ty)), -1)
            } else {
                let way = self.l.ways[checked of.before.to_usize()].whole
                let len = self.len_term(local, way)
                if len != NONE {
                    made.is_followed = true
                    made.fact = self.t.at_most(index, terms.just(len), -1)
                }
            }
        }
        self.indices.push(move made)
    }

    pub fn indices_of(self, place: u32) -> Slice[Index] {
        let of = self.spots[checked place.to_usize()]
        self.indices[checked of.0.to_usize()..(of.0 + of.1).to_usize()]
    }

    // Whether the facts of now add up to the goal. The steps are behind each other in `why.found`, which is as before if they do not.
    pub fn prove(inout self, p: Program, goal: Fact) -> bool {
        let first = self.why.found.len()
        let found = self.try_once(p, goal)
        if found && self.is_checking { self.check_found(p, goal, first) }
        found
    }

    fn try_once(inout self, p: Program, goal: Fact) -> bool {
        if goal.sum == terms.NOTHING { return goal.max >= 0 }
        if self.t.is_simple(goal.sum) {
            if self.chain(p, goal) || self.sign(p, goal) { return true }
            // Nothing else can lead there.
            if !self.t.has_products() && self.now.others == 0 { return false }
        }
        self.search(p, goal, false, FUEL)
    }

    // The same with all that the prover may try.
    pub fn prove_all(inout self, p: Program, goal: Fact) -> bool {
        self.prove_with(p, goal, PRODUCT_FUEL)
    }

    // For whether a sum wraps, which is asked for every sum.
    pub fn prove_fits(inout self, p: Program, goal: Fact) -> bool {
        self.prove_with(p, goal, FUEL)
    }

    fn prove_with(inout self, p: Program, goal: Fact, fuel: usize) -> bool {
        let first = self.why.found.len()
        let found = self.try_twice(p, goal, fuel)
        if found && self.is_checking { self.check_found(p, goal, first) }
        found
    }

    fn try_twice(inout self, p: Program, goal: Fact, fuel: usize) -> bool {
        if goal.sum == terms.NOTHING { return goal.max >= 0 }
        if self.try_once(p, goal) { return true }
        // Temporary values come late, and lead to a product that the others are compared with.
        if self.t.has_products() { return self.search(p, goal, true, fuel) }
        if self.now.others == 0 { return false }
        // `h + i` with `i < h` is below `2 * h`, which `h` alone does not lead to: `i` has to go first.
        for i in 0..self.now.facts.len() {
            for part in self.t.parts_of(self.now.facts[checked i].sum) { if part.factor > 1 || part.factor < -1 { return self.search(p, goal, true, FUEL) } }
        }
        false
    }

    // That a signed number is not zero, by its sign.
    fn sign(inout self, p: Program, goal: Fact) -> bool {
        let part = self.t.parts_of(goal.sum)[checked 0]
        if self.t.kind(part.term) != terms.IS_ZERO || part.factor != 1 || self.t.parts_of(goal.sum).len() != 1 || goal.max < 0 { return false }
        let number = self.t.term(terms.SIGNED, self.t.local(part.term), 0)
        for factor in [-1i64, 1][..] {
            let side = self.t.bound(number, factor, -1)
            let first = self.why.found.len()
            if !self.chain(p, side) { continue }
            let reason = self.why.reason(Why.Sign, 0, first)
            self.why.found.push(proofs.step(self.t.not_zero(number), reason))
            return true
        }
        false
    }

    // The number of a term on the way.
    fn number_on_way(inout self, term: u32) -> u32 {
        if term == NONE { return 0 }
        while self.number_of.len() < self.t.count() { self.number_of.push((0, 0)) }
        let known = self.number_of[checked term.to_usize()]
        if known.0 == self.stamp { return known.1 }
        self.numbers.push(term)
        let number = self.numbers.len().wrapping_to_u32() - 1
        self.number_of[checked term.to_usize()] = (self.stamp, number)
        number
    }

    fn add_edge(inout self, of: Fact, reason: u32) {
        let (from, to) = ends(self.t, of.sum)
        let a = self.number_on_way(from)
        let b = self.number_on_way(to)
        self.edges.push(Edge(a: a, b: b, max: of.max, reason: reason))
    }

    // The shortest way from one number to the other through facts of the kind `a - b <= c`, where `a` or `b` may be zero (Bellman and Ford).
    // The goal has to be of this kind too. This misses nothing that follows from such facts alone.
    fn chain(inout self, p: Program, goal: Fact) -> bool {
        match self.now.get(self.t, goal.sum) {
            Some(known) => {
                if known.max <= goal.max {
                    self.why.found.push(proofs.step(Fact(sum: goal.sum, max: known.max), known.reason))
                    return true
                }
            }
            None => {}
        }
        self.stamp += 1
        self.numbers.clear()
        self.numbers.push(NONE)
        self.edges.clear()
        let (first, last) = ends(self.t, goal.sum)
        let from = self.number_on_way(first)
        let to = self.number_on_way(last)
        for i in 0..self.now.facts.len() {
            let of = self.now.facts[checked i]
            if self.t.is_simple(of.sum) { self.add_edge(Fact(sum: of.sum, max: of.max), of.reason) }
        }
        for i in 1..self.numbers.len().wrapping_to_u32() {
            let term = self.numbers[checked i.to_usize()]
            let local = self.t.local(term)
            if self.t.is_value(term) && self.l.has(local, locals.IS_CONSTANT) {
                let value = self.l.constants[checked local.to_usize()]
                self.edges.push(Edge(a: i, b: 0, max: value, reason: proofs.CONSTANT))
                self.edges.push(Edge(a: 0, b: i, max: -value, reason: proofs.CONSTANT))
            }
            if !self.t.is_signed(term) { self.edges.push(Edge(a: 0, b: i, max: 0, reason: proofs.NON_NEGATIVE)) }
            let most = self.largest_of(p, term)
            self.edges.push(Edge(a: i, b: 0, max: most, reason: proofs.LARGEST))
        }
        self.least.clear()
        for _ in 0..self.numbers.len() { self.least.push(Least(sum: 0, edge: UNKNOWN)) }
        self.least[checked from.to_usize()].edge = NONE
        for _ in 0..self.numbers.len() {
            self.spend(self.edges.len())
            var has_changed = false
            for i in 0..self.edges.len() {
                let edge = self.edges[i]
                let (so_far, old) = (self.least[checked edge.a.to_usize()], self.least[checked edge.b.to_usize()])
                if so_far.edge == UNKNOWN || edge.b == from { continue }
                if old.edge != UNKNOWN && (so_far.sum + edge.max >= old.sum || self.is_circle(edge, from)) { continue }
                self.least[checked edge.b.to_usize()] = Least(sum: so_far.sum + edge.max, edge: i.wrapping_to_u32())
                has_changed = true
            }
            let end = self.least[checked to.to_usize()]
            if !has_changed || (end.edge != UNKNOWN && end.sum <= goal.max) { break }
        }
        let end = self.least[checked to.to_usize()]
        if end.edge == UNKNOWN || end.sum > goal.max { return false }
        var at = to
        while at != from {
            let edge = self.edges[checked self.least[checked at.to_usize()].edge.to_usize()]
            let fact = self.t.at_most(self.end_of(edge.a), self.end_of(edge.b), edge.max)
            self.why.found.push(proofs.step(fact, edge.reason))
            at = edge.a
        }
        true
    }

    fn end_of(self, number: u32) -> Number {
        if number == 0 { terms.plain(0) } else { terms.just(self.numbers[checked number.to_usize()]) }
    }

    // Facts that cannot all be true, as on a way that never runs, lead in a circle.
    fn is_circle(self, edge: Edge, from: u32) -> bool {
        var at = edge.a
        while at != from && at != edge.b { at = self.edges[checked self.least[checked at.to_usize()].edge.to_usize()].a }
        at == edge.b
    }
}

// In `Least.edge`: nothing leads there. The first number has `NONE`.
comptime let UNKNOWN: u32 = 0xFFFF_FFFE

// The term with the factor 1 and the one with -1, or `NONE`.
fn ends(t: Terms, sum: u32) -> (u32, u32) {
    var found = (NONE, NONE)
    for part in t.parts_of(sum) { if part.factor == 1 { found.0 = part.term } else { found.1 = part.term } }
    found
}

// The type of the field that a way leads to.
fn type_in(p: Program, t: Terms, way: u32, ty: u32) -> u32 {
    if way == 0 { return ty }
    let before = type_in(p, t, t.without_last(way), ty)
    if before == check_types.ERROR { return before }
    share_units.part(p, before, Step.Field, NONE, t.last(way)).unwrap_or(check_types.ERROR)
}

// How many elements a list or text of the type can have.
fn longest(p: Program, ty: u32) -> i128 {
    let half = 9223372036854775807i128
    if ty == check_types.STR { return half }
    if ty == check_types.ERROR || !locals.has_len(p, ty) { return 18446744073709551615i128 }
    let of = share_units.part(p, ty, Step.Index, NONE, 0).unwrap()
    if of == check_types.BOOL { return half }
    if of == check_types.CHAR || of == check_types.F32 { return half / 4 }
    if of == check_types.F64 { return half / 8 }
    if check_exprs.is_int(of) { return if check_exprs.int_width(of) == 128 || of == check_types.ISIZE { half } else { half / checked (check_exprs.int_width(of) / 8).to_i128() } }
    // It may have no size.
    if has_size(p, of) { half } else { 18446744073709551615i128 }
}

// Whether a value of the type surely takes memory.
fn has_size(p: Program, ty: u32) -> bool {
    if locals.is_plain(ty) || ty == check_types.STR { return true }
    let kind = p.kind(ty)
    if kind == Kind.Slice || kind == Kind.SliceMut || kind == Kind.Ptr { return true }
    kind == Kind.Declared && p.known.variants_of(ty).is_empty() && p.known.fields(ty).iter().any(fn(field) => has_size(p, field))
}
