// What holds at one point of a function, how that follows a change, and what is left of it where ways meet.
//
// `State` is the point that the walk is at. All others lie behind each other in the lists of `Store`, where one is a few ranges; they are never
// changed, and all are gone at the end of the function.

use mir.mir_types
use mir.mir_types.Op
use mir.mir_types.Range
use parse.tree.NONE
use prove.proofs
use prove.proofs.Proofs
use prove.proofs.Step
use prove.proofs.Why
use prove.terms
use prove.terms.Fact
use prove.terms.Number
use prove.terms.Terms

// How many facts are kept at one point, and how many of them may be about something else than two numbers.
pub comptime let MAX_FACTS: usize = 512
comptime let MAX_OTHERS: usize = 128
// How many depend on a `bool`, but for those that the condition says itself.
comptime let MAX_WHEN: usize = 256
// More sums than this are not worth it when a variable changes.
pub comptime let MAX_SUMS: usize = 16

@derive(Copy)
pub type Known {
    pub sum: u32,
    pub reason: u32,
    pub max: i128,
}

// A fact that holds if a `bool` has a value.
@derive(Copy)
pub type When {
    // See `flag_of`.
    pub flag: u32,
    pub sum: u32,
    pub reason: u32,
    pub max: i128,
}

// The term is `a + b`, or `a - b`, which may have wrapped.
@derive(Copy)
pub type Open {
    pub term: u32,
    pub minus: bool,
    pub a: Number,
    pub b: Number,
}

// The term was computed as `a op b`: see `repeats.ks`.
@derive(Copy)
pub type Same {
    pub term: u32,
    pub op: Op,
    pub ty: u32,
    pub a: Number,
    pub b: Number,
}

// Twice the number of the local, and 1 more for `true`.
pub fn flag_of(local: u32, value: bool) -> u32 {
    2 * local + (if value { 1 } else { 0 })
}

@derive(Copy, Eq)
pub enum How {
    // The local got a new value, and so did everything in it.
    Whole,
    // A field, which may be a list or have one in it.
    Field,
    // A number somewhere in the local. No length changed.
    Numbers,
}

@derive(Copy)
pub type Change {
    pub how: How,
    pub local: u32,
    // Of a field: the way to it.
    pub way: u32,
}

impl Change {
    pub fn affects(self, t: Terms, term: u32) -> bool {
        if self.how == How.Whole { return t.is_about(term, self.local) }
        if t.local(term) != self.local { return false }
        let kind = t.kind(term)
        if kind != terms.LEN && kind != terms.FIELD { return false }
        if self.how == How.Numbers { return kind == terms.FIELD }
        t.starts_with(t.way(term), self.way) || t.starts_with(self.way, t.way(term))
    }

    pub fn affects_sum(self, t: Terms, sum: u32) -> bool {
        if t.locals_of(sum) & terms.bit_of(self.local) == 0 { return false }
        for part in t.parts_of(sum) { if self.affects(t, part.term) { return true } }
        false
    }

    pub fn affects_number(self, t: Terms, of: Number) -> bool {
        of.term != NONE && self.affects(t, of.term)
    }

    fn is_flag(self, flag: u32) -> bool {
        self.how == How.Whole && flag / 2 == self.local
    }
}

// Sets of locals: which bit each one has, or `NONE`, and the bits. The set that is asked starts at the word `at`.
pub type Live {
    pub slots: List[u32],
    pub bits: List[u64],
    pub at: usize,
}

impl Live {
    pub fn has(self, local: u32) -> bool {
        let slot = self.slots[checked local.to_usize()]
        slot != NONE && self.bits[checked self.at + slot.to_usize() / 64] >> (slot & 63).to_u64() & 1u64 != 0
    }

    fn has_sum(self, t: Terms, sum: u32) -> bool {
        for part in t.parts_of(sum) { if !self.has(t.local(part.term)) || (t.kind(part.term) == terms.PRODUCT && !self.has(t.second(part.term))) { return false } }
        true
    }

    fn has_number(self, t: Terms, of: Number) -> bool {
        of.term == NONE || self.has(t.local(of.term))
    }
}

// The sum of two facts, `times` and `of_times` times, in which a term went away.
@derive(Copy)
type Between {
    flag: u32,
    fact: Fact,
    times: i64,
    this: Known,
    // `this` is what the flag says.
    says: bool,
    of_times: i64,
    of: Known,
}

pub type State {
    // All in the order of their terms.
    pub facts: List[Known],
    pub when: List[When],
    // Flags with their value.
    pub known: List[u32],
    pub open: List[Open],
    pub same: List[Same],
    // How many facts are not simple.
    pub others: usize,
    // The bits of all locals in it, and maybe of more.
    locals: u64,
    // For `forget` and `join`.
    gone: List[u32],
    above: List[Known],
    below: List[Known],
    between: List[Between],
    places: List[usize],
    keys: List[(u32, u32)],
    // For `learn_products`.
    pub factors: List[u32],
    pub about: List[Known],
    pub maybe: List[When],
}

@derive(Copy)
pub type Saved {
    facts: Range,
    when: Range,
    known: Range,
    open: Range,
    same: Range,
    others: usize,
    locals: u64,
}

pub type Store {
    pub saved: List[Saved],
    facts: List[Known],
    when: List[When],
    known: List[u32],
    open: List[Open],
    same: List[Same],
}

impl Store {
    pub fn new() -> Store {
        Store(saved: List.new(), facts: List.new(), when: List.new(), known: List.new(), open: List.new(), same: List.new())
    }

    pub fn clear(inout self) {
        self.saved.clear()
        self.facts.clear()
        self.when.clear()
        self.known.clear()
        self.open.clear()
        self.same.clear()
    }

    pub fn save(inout self, of: State) -> u32 {
        let facts = put(&self.facts, of.facts)
        let when = put(&self.when, of.when)
        let known = put(&self.known, of.known)
        let open = put(&self.open, of.open)
        let same = put(&self.same, of.same)
        self.saved.push(Saved(facts: facts, when: when, known: known, open: open, same: same, others: of.others, locals: of.locals))
        self.saved.len().wrapping_to_u32() - 1
    }

    pub fn load(self, number: u32, inout to: State) {
        let of = self.saved[checked number.to_usize()]
        get(self.facts, of.facts, &to.facts)
        get(self.when, of.when, &to.when)
        get(self.known, of.known, &to.known)
        get(self.open, of.open, &to.open)
        get(self.same, of.same, &to.same)
        to.others = of.others
        to.locals = of.locals
    }

    pub fn facts_of(self, number: u32) -> Slice[Known] {
        let of = self.saved[checked number.to_usize()].facts
        self.facts[checked of.first.to_usize()..of.first.to_usize() + of.count.to_usize()]
    }

    pub fn when_of(self, number: u32) -> Slice[When] {
        let of = self.saved[checked number.to_usize()].when
        self.when[checked of.first.to_usize()..of.first.to_usize() + of.count.to_usize()]
    }

    pub fn known_of(self, number: u32) -> Slice[u32] {
        let of = self.saved[checked number.to_usize()].known
        self.known[checked of.first.to_usize()..of.first.to_usize() + of.count.to_usize()]
    }

    pub fn open_of(self, number: u32) -> Slice[Open] {
        let of = self.saved[checked number.to_usize()].open
        self.open[checked of.first.to_usize()..of.first.to_usize() + of.count.to_usize()]
    }

    pub fn same_of(self, number: u32) -> Slice[Same] {
        let of = self.saved[checked number.to_usize()].same
        self.same[checked of.first.to_usize()..of.first.to_usize() + of.count.to_usize()]
    }

    // Whether the state has no fact, no flag, and nothing else.
    pub fn is_empty(self, number: u32) -> bool {
        self.saved[checked number.to_usize()].locals == 0 && self.saved[checked number.to_usize()].facts.count == 0
    }
}

fn put[T: Copy](inout to: List[T], of: List[T]) -> Range {
    let first = to.len()
    to.extend_from_slice(of[..])
    mir_types.range_of(first, to.len())
}

fn get[T: Copy](from: List[T], of: Range, inout to: List[T]) {
    to.clear()
    to.extend_from_slice(from[checked of.first.to_usize()..of.first.to_usize() + of.count.to_usize()])
}

// Where a fact about the sum is, or where it would stand.
pub fn find(t: Terms, facts: Slice[Known], sum: u32) -> (usize, bool) {
    var (low, high) = (0usize, facts.len())
    while low < high {
        let middle = low + (high - low) / 2
        let order = t.compare(facts[checked middle].sum, sum)
        if order == 0 { return (middle, true) }
        if order < 0 { low = middle + 1 } else { high = middle }
    }
    (low, false)
}

pub fn find_when(t: Terms, when: Slice[When], flag: u32, sum: u32) -> (usize, bool) {
    var (low, high) = (0usize, when.len())
    while low < high {
        let middle = low + (high - low) / 2
        let of = when[checked middle]
        let order = if of.flag == flag { t.compare(of.sum, sum) } else if of.flag < flag { -1 } else { 1 }
        if order == 0 { return (middle, true) }
        if order < 0 { low = middle + 1 } else { high = middle }
    }
    (low, false)
}

pub fn has_flag(known: Slice[u32], flag: u32) -> bool {
    known.contains(flag)
}

pub fn is_same_open(a: Open, b: Open) -> bool {
    a.term == b.term && a.minus == b.minus && a.a == b.a && a.b == b.b
}

pub fn is_same(a: Same, b: Same) -> bool {
    a.term == b.term && a.op == b.op && a.ty == b.ty && a.a == b.a && a.b == b.b
}

// The sum of `a` and `b`, each as often as it takes for the term with these factors to go away. One factor is above zero and the other one
// below. Gives the sum, and how often each one is in it.
fn cancel(inout t: Terms, a: Known, factor_a: i64, b: Known, factor_b: i64) -> Option[(Fact, i64, i64)] {
    let (of_a, of_b) = (if factor_a < 0 { -factor_a } else { factor_a }, if factor_b < 0 { -factor_b } else { factor_b })
    var (gcd, rest) = (of_a, of_b)
    while rest != 0 {
        let next = gcd % rest
        gcd = rest
        rest = next
    }
    let (times_a, times_b) = (of_b / checked gcd, of_a / checked gcd)
    t.start()
    t.add_sum(a.sum, times_a)
    t.add_sum(b.sum, times_b)
    if t.has_large_factor() { return None }
    Some((Fact(sum: t.end(), max: times_a.to_i128() * a.max + times_b.to_i128() * b.max), times_a, times_b))
}

impl State {
    pub fn new() -> State {
        State(facts: List.new(), when: List.new(), known: List.new(), open: List.new(), same: List.new(), others: 0, locals: 0, gone: List.new(), above: List.new(), below: List.new(), between: List.new(), places: List.new(), keys: List.new(), factors: List.new(), about: List.new(), maybe: List.new())
    }

    pub fn clear(inout self) {
        self.facts.clear()
        self.when.clear()
        self.known.clear()
        self.open.clear()
        self.same.clear()
        self.others = 0
        self.locals = 0
    }

    pub fn size(self) -> usize {
        1 + self.facts.len() + self.when.len()
    }

    // What is known about the sum.
    pub fn get(self, t: Terms, sum: u32) -> Option[Known] {
        if t.locals_of(sum) & !self.locals != 0 { return None }
        let (at, is_there) = find(t, self.facts[..], sum)
        if is_there { Some(self.facts[checked at]) } else { None }
    }

    // Whether the fact, or a stronger one, is known.
    pub fn has(self, t: Terms, fact: Fact) -> bool {
        match self.get(t, fact.sum) {
            Some(known) => known.max <= fact.max,
            None => false,
        }
    }

    pub fn has_open(self, of: Open) -> bool {
        self.open.iter().any(fn(x) => is_same_open(x, of))
    }

    pub fn has_same(self, of: Same) -> bool {
        self.same.iter().any(fn(x) => is_same(x, of))
    }

    // Whether the flag has the other value, or the fact holds anyway, or under the flag.
    pub fn has_when(self, t: Terms, of: When) -> bool {
        if has_flag(self.known[..], of.flag ^ 1) || self.has(t, Fact(sum: of.sum, max: of.max)) { return true }
        let (at, is_there) = find_when(t, self.when[..], of.flag, of.sum)
        is_there && self.when[checked at].max <= of.max
    }

    // Learns all that the state `other` says.
    pub fn add(inout self, t: Terms, from: Store, other: u32) {
        for of in from.facts_of(other) { self.learn(t, Fact(sum: of.sum, max: of.max), of.reason) }
        for flag in from.known_of(other) { self.know(flag) }
        for of in from.open_of(other) { if !self.has_open(of) { self.set_open(t, of) } }
        for of in from.same_of(other) { if !self.has_same(of) { self.set_same(t, of) } }
        for of in from.when_of(other) { if !self.has_when(t, of) { self.say(t, of.flag, Fact(sum: of.sum, max: of.max), of.reason) } }
    }

    // Drops all that the state `other` does not say too.
    pub fn keep_known(inout self, t: Terms, from: Store, other: u32) {
        var now = State.new()
        from.load(other, &now)
        self.facts.retain(fn(of) => now.has(t, Fact(sum: of.sum, max: of.max)))
        self.known.retain(fn(of) => has_flag(now.known[..], of))
        self.open.retain(fn(of) => now.has_open(of))
        self.same.retain(fn(of) => now.has_same(of))
        self.when.retain(fn(of) => now.has_when(t, of))
        self.count(t)
    }

    // Whether the fact is new. The others never take the place of the simple ones.
    pub fn wants(self, t: Terms, fact: Fact) -> bool {
        if fact.max >= 0 && t.is_low(fact.sum) { return false }
        match self.get(t, fact.sum) {
            Some(known) => fact.max < known.max,
            None => self.facts.len() < MAX_FACTS && (t.is_simple(fact.sum) || self.others < MAX_OTHERS),
        }
    }

    pub fn learn(inout self, t: Terms, fact: Fact, reason: u32) {
        if fact.max >= 0 && t.is_low(fact.sum) { return }
        let (at, is_there) = find(t, self.facts[..], fact.sum)
        let new = Known(sum: fact.sum, reason: reason, max: fact.max)
        if is_there {
            if fact.max < self.facts[checked at].max { self.facts[checked at] = new }
            return
        }
        let is_simple = t.is_simple(fact.sum)
        if self.facts.len() >= MAX_FACTS || (!is_simple && self.others >= MAX_OTHERS) { return }
        if !is_simple { self.others += 1 }
        self.locals |= t.locals_of(fact.sum)
        self.facts.insert(checked at, move new)
    }

    // The fact holds if the flag has its value, whatever was known before.
    pub fn say(inout self, t: Terms, flag: u32, fact: Fact, reason: u32) {
        let new = When(flag: flag, sum: fact.sum, reason: reason, max: fact.max)
        let (at, is_there) = find_when(t, self.when[..], flag, fact.sum)
        self.note_flag(flag)
        self.locals |= t.locals_of(fact.sum)
        if is_there { self.when[checked at] = new } else { self.when.insert(checked at, move new) }
    }

    // The same as `wants` for a fact under a flag.
    pub fn wants_when(self, t: Terms, flag: u32, fact: Fact) -> bool {
        let (at, is_there) = find_when(t, self.when[..], flag, fact.sum)
        if is_there { fact.max < self.when[checked at].max } else { self.when.len() < MAX_WHEN }
    }

    fn note_flag(inout self, flag: u32) {
        self.locals |= terms.bit_of(flag / 2)
    }

    // The bits of the locals and the number of facts that are not simple, after something went away.
    pub fn count(inout self, t: Terms) {
        self.locals = 0
        self.others = 0
        for of in self.facts {
            self.locals |= t.locals_of(of.sum)
            if !t.is_simple(of.sum) { self.others += 1 }
        }
        for of in self.when { self.locals |= t.locals_of(of.sum) | terms.bit_of(of.flag / 2) }
        for flag in self.known { self.locals |= terms.bit_of(flag / 2) }
        for of in self.open { self.locals |= terms.bit_of(t.local(of.term)) | bits_of(t, of.a) | bits_of(t, of.b) }
        for of in self.same { self.locals |= terms.bit_of(t.local(of.term)) | bits_of(t, of.a) | bits_of(t, of.b) }
    }

    pub fn know(inout self, flag: u32) {
        self.note_flag(flag)
        var at = 0usize
        while at < self.known.len() && self.known[at] / 2 < flag / 2 { at += 1 }
        if at < self.known.len() && self.known[at] / 2 == flag / 2 { self.known[at] = flag } else { self.known.insert(checked at, flag) }
    }

    // Nothing reads the flag any more.
    pub fn end_flag(inout self, local: u32) {
        self.when.retain(fn(of) => of.flag / 2 != local)
        self.known.retain(fn(of) => of / 2 != local)
    }

    pub fn set_open(inout self, t: Terms, new: Open) {
        self.locals |= terms.bit_of(t.local(new.term)) | bits_of(t, new.a) | bits_of(t, new.b)
        var at = 0usize
        while at < self.open.len() && t.compare_terms(self.open[at].term, new.term) < 0 { at += 1 }
        if at < self.open.len() && self.open[at].term == new.term { self.open[at] = new } else { self.open.insert(checked at, move new) }
    }

    pub fn set_same(inout self, t: Terms, new: Same) {
        self.locals |= terms.bit_of(t.local(new.term)) | bits_of(t, new.a) | bits_of(t, new.b)
        var at = 0usize
        while at < self.same.len() && t.compare_terms(self.same[at].term, new.term) < 0 { at += 1 }
        if at < self.same.len() && self.same[at].term == new.term { self.same[at] = new } else { self.same.insert(checked at, move new) }
    }

    // What the facts about something say without it stays: `a <= x` and `x <= b` still say `a <= b`.
    pub fn forget(inout self, inout t: Terms, inout why: Proofs, change: Change) {
        // Most locals are in no fact.
        if self.locals & terms.bit_of(change.local) == 0 { return }
        self.forget_one(&t, &why, change)
        self.count(t)
    }

    // The same, but `locals` may have more in it than is there.
    fn forget_one(inout self, inout t: Terms, inout why: Proofs, change: Change) {
        let bit = terms.bit_of(change.local)
        self.same.retain(fn(of) => !change.affects(t, of.term) && !change.affects_number(t, of.a) && !change.affects_number(t, of.b))
        self.open.retain(fn(of) => !change.affects(t, of.term) && !change.affects_number(t, of.a) && !change.affects_number(t, of.b))
        self.when.retain(fn(of) => !change.is_flag(of.flag))
        self.known.retain(fn(of) => !change.is_flag(of))
        if change.how == How.Whole { self.learn_products(&t, &why, change.local) }
        self.gone.clear()
        for of in self.facts {
            if t.locals_of(of.sum) & bit == 0 { continue }
            for part in t.parts_of(of.sum) { if change.affects(t, part.term) { add_term(t, part.term, &self.gone) } }
        }
        for i in 0..self.gone.len() { self.take_away(&t, &why, self.gone[checked i], bit) }
        self.when.retain(fn(of) => t.locals_of(of.sum) & bit == 0 || !change.affects_sum(t, of.sum))
    }

    // `bit` is that of a local in the term: most facts are not about it.
    fn take_away(inout self, inout t: Terms, inout why: Proofs, term: u32, bit: u64) {
        self.above.clear()
        self.below.clear()
        var kept = 0usize
        for i in 0..self.facts.len() {
            let of = self.facts[checked i]
            let factor = if t.locals_of(of.sum) & bit == 0 { 0i64 } else { t.factor(of.sum, term) }
            if factor == 0 {
                if kept != i { self.facts[checked kept] = of }
                kept += 1
                continue
            }
            if !t.is_simple(of.sum) { self.others -= 1 }
            if factor > 0 { self.above.push(move of) } else { self.below.push(move of) }
        }
        self.facts.truncate(kept)
        if !t.is_signed(term) { self.below.push(Known(sum: t.bound(term, -1, 0).sum, reason: proofs.NON_NEGATIVE, max: 0)) }
        self.between.clear()
        for of in self.when {
            if t.locals_of(of.sum) & bit == 0 { continue }
            let factor = t.factor(of.sum, term)
            if factor == 0 { continue }
            let says = why.of(of.reason).why == Why.Says
            for other in if factor > 0 { self.below[..] } else { self.above[..] } {
                if (if factor > 0 { self.below.len() } else { self.above.len() }) > MAX_SUMS / 2 { break }
                let this = Known(sum: of.sum, reason: of.reason, max: of.max)
                match cancel(&t, this, factor, other, t.factor(other.sum, term)) {
                    // What the flag says is in the sum once.
                    Some(found) => { if found.0.sum != terms.NOTHING && !(says && found.1 != 1) { self.between.push(Between(flag: of.flag, fact: found.0, times: found.1, this: this, says: says, of_times: found.2, of: other)) } }
                    None => {}
                }
            }
        }
        for i in 0..self.between.len() {
            let new = self.between[checked i]
            self.keep_between(t, &why, new)
        }
        // With many facts, only sums about two others. What says how long a list is after two loops has three terms, so there are more of
        // those with products.
        let pairs = self.above.len() * self.below.len()
        let is_few = pairs <= MAX_SUMS
        for i in 0..self.above.len() {
            for k in 0..self.below.len() {
                let (a, b) = (self.above[checked i], self.below[checked k])
                let most = if pairs <= 8 * MAX_SUMS && (starts_with_product(t, a.sum) || starts_with_product(t, b.sum)) { 6usize } else { 4 }
                if !is_few && t.parts_of(a.sum).len() + t.parts_of(b.sum).len() > most { continue }
                match cancel(&t, a, t.factor(a.sum, term), b, t.factor(b.sum, term)) {
                    Some(found) => {
                        if !self.wants(t, found.0) { continue }
                        let first = why.found.len()
                        why.found.push(Step(times: found.1, sum: a.sum, reason: a.reason, max: a.max))
                        why.found.push(Step(times: found.2, sum: b.sum, reason: b.reason, max: b.max))
                        let reason = why.reason(Why.Sum, 0, first)
                        self.learn(t, found.0, reason)
                    }
                    None => {}
                }
            }
        }
    }

    fn keep_between(inout self, t: Terms, inout why: Proofs, new: Between) {
        let (at, is_there) = find_when(t, self.when[..], new.flag, new.fact.sum)
        if if is_there { new.fact.max >= self.when[checked at].max } else { self.when.len() >= MAX_WHEN } { return }
        let first = why.found.len()
        if new.says {
            let before = why.of(new.this.reason)
            for i in before.first..before.first + before.count { why.found.push(move why.steps[checked i.to_usize()]) }
        } else {
            why.found.push(Step(times: new.times, sum: new.this.sum, reason: new.this.reason, max: new.this.max))
        }
        why.found.push(Step(times: new.of_times, sum: new.of.sum, reason: new.of.reason, max: new.of.max))
        let reason = why.reason(if new.says { Why.Says } else { Why.Sum }, 0, first)
        self.say(t, new.flag, new.fact, reason)
    }

    // The flag turned out to have this value.
    pub fn decide(inout self, inout t: Terms, inout why: Proofs, flag: u32, reason: u32) {
        for i in 0..self.when.len() {
            let of = self.when[checked i]
            if of.flag != flag { continue }
            let fact = Fact(sum: of.sum, max: of.max)
            if !self.wants(t, fact) { continue }
            let says = why.of(of.reason)
            if says.why != Why.Says {
                self.learn(t, fact, of.reason)
                continue
            }
            if says.count == 0 {
                self.learn(t, fact, reason)
                continue
            }
            // What the condition says itself, and then the steps from there.
            var said = fact
            let first = why.found.len()
            why.found.push(proofs.step(said, reason))
            for k in says.first..says.first + says.count {
                let step = why.steps[checked k.to_usize()]
                said = t.plus(said, -step.times, Fact(sum: step.sum, max: step.max))
                why.found.push(move step)
            }
            why.found[checked first] = proofs.step(said, reason)
            let sum = why.reason(Why.Sum, 0, first)
            self.learn(t, fact, sum)
        }
        self.know(flag)
    }

    // Forgets the locals that are not live. What two others have to do with one of them stays.
    pub fn keep_live(inout self, inout t: Terms, inout why: Proofs, live: Live) {
        self.known.retain(fn(of) => live.has(of / 2))
        self.when.retain(fn(of) => live.has(of.flag / 2))
        self.open.retain(fn(of) => live.has(t.local(of.term)) && live.has_number(t, of.a) && live.has_number(t, of.b))
        self.same.retain(fn(of) => live.has(t.local(of.term)) && live.has_number(t, of.a) && live.has_number(t, of.b))
        var dead = List[u32].new()
        swap(&dead, &t.few)
        dead.clear()
        for of in self.facts { add_dead(t, live, of.sum, &dead) }
        for of in self.when { add_dead(t, live, of.sum, &dead) }
        for local in dead { self.forget_one(&t, &why, Change(how: How.Whole, local: local, way: 0)) }
        swap(&dead, &t.few)
        self.count(t)
    }

    // Whether `keep_live` would do nothing.
    pub fn is_live(self, t: Terms, live: Live) -> bool {
        self.known.iter().all(fn(of) => live.has(of / 2)) && self.facts.iter().all(fn(of) => live.has_sum(t, of.sum)) && self.when.iter().all(fn(of) => live.has(of.flag / 2) && live.has_sum(t, of.sum)) &&
            self.open.iter().all(fn(of) => live.has(t.local(of.term)) && live.has_number(t, of.a) && live.has_number(t, of.b)) && self.same.iter().all(fn(of) => live.has(t.local(of.term)) && live.has_number(t, of.a) && live.has_number(t, of.b))
    }

    // What holds after any one of these states, of which there are at least two.
    pub fn join(inout self, t: Terms, from: Store, states: List[u32]) {
        self.clear()
        self.places.clear()
        for _ in 0..states.len() { self.places.push(0) }
        let first = states[checked 0]
        for of in from.facts_of(first) {
            var weakest = of
            var is_known = true
            for k in 1..states.len() {
                let facts = from.facts_of(states[k])
                var at = self.places[checked k]
                while at < facts.len() && t.compare(facts[at].sum, of.sum) < 0 { at += 1 }
                self.places[checked k] = at
                if at == facts.len() || facts[checked at].sum != of.sum {
                    is_known = false
                    break
                }
                if facts[checked at].max > weakest.max { weakest = facts[checked at] }
            }
            if is_known { self.facts.push(move weakest) }
        }
        for flag in from.known_of(first) { if states.iter().all(fn(k) => has_flag(from.known_of(k), flag)) { self.known.push(flag) } }
        for of in from.open_of(first) { if states.iter().all(fn(k) => from.open_of(k).iter().any(fn(x) => is_same_open(x, of))) { self.open.push(move of) } }
        for of in from.same_of(first) { if states.iter().all(fn(k) => from.same_of(k).iter().any(fn(x) => is_same(x, of))) { self.same.push(move of) } }
        self.join_when(t, from, states)
        self.count(t)
    }

    // Where a flag has the other value, everything holds "if it has this one".
    fn join_when(inout self, t: Terms, from: Store, states: List[u32]) {
        self.keys.clear()
        for k in states {
            for of in from.when_of(k) { add_key(t, of.flag, of.sum, &self.keys) }
            for flag in from.known_of(k) {
                for other in states {
                    if has_flag(from.known_of(other), flag) { continue }
                    for of in from.facts_of(other) { add_key(t, flag ^ 1, of.sum, &self.keys) }
                    break
                }
            }
        }
        for i in 0..self.keys.len() {
            if self.when.len() >= MAX_WHEN { break }
            let (flag, sum) = self.keys[checked i]
            var weakest: Option[When] = None
            var holds = true
            for k in states {
                if has_flag(from.known_of(k), flag ^ 1) { continue }
                let (facts, when) = (from.facts_of(k), from.when_of(k))
                let (at, is_there) = find(t, facts, sum)
                let (at_when, is_said) = find_when(t, when, flag, sum)
                if !is_there && !is_said {
                    holds = false
                    break
                }
                var of = if is_said { when[checked at_when] } else { When(flag: flag, sum: sum, reason: 0, max: 0) }
                if is_there && (!is_said || facts[checked at].max <= of.max) { of = When(flag: flag, sum: sum, reason: facts[checked at].reason, max: facts[checked at].max) }
                match weakest {
                    Some(known) => { if of.max > known.max { weakest = Some(of) } }
                    None => { weakest = Some(of) }
                }
            }
            if !holds { continue }
            match weakest {
                Some(of) => {
                    let (at, is_there) = find(t, self.facts[..], sum)
                    if !is_there || of.max < self.facts[checked at].max { self.when.push(move of) }
                }
                None => {}
            }
        }
    }

    // `old` without what `new` does not say. True if that is less than before. With `strict`, a fact that gets weaker goes, unless it still
    // says that something is at most something else.
    pub fn shrink(inout self, t: Terms, from: Store, old: u32, new: u32, strict: bool) -> bool {
        self.clear()
        var is_weaker = false
        let facts = from.facts_of(new)
        var at = 0usize
        for of in from.facts_of(old) {
            while at < facts.len() && t.compare(facts[at].sum, of.sum) < 0 { at += 1 }
            if at == facts.len() { break }
            if facts[checked at].sum != of.sum { continue }
            match weakened(of.max, facts[checked at].max, strict) {
                Some(max) => {
                    if max != of.max { is_weaker = true }
                    self.facts.push(Known(sum: of.sum, reason: of.reason, max: max))
                }
                None => {}
            }
        }
        for of in from.when_of(old) {
            let (in_facts, is_there) = find(t, facts, of.sum)
            let (in_when, is_said) = find_when(t, from.when_of(new), of.flag, of.sum)
            if !is_there && !is_said { continue }
            var now = if is_there { facts[checked in_facts].max } else { from.when_of(new)[checked in_when].max }
            if is_there && is_said && from.when_of(new)[checked in_when].max < now { now = from.when_of(new)[checked in_when].max }
            match weakened(of.max, now, strict) {
                Some(max) => {
                    if max != of.max { is_weaker = true }
                    self.when.push(When(flag: of.flag, sum: of.sum, reason: of.reason, max: max))
                }
                None => {}
            }
        }
        for flag in from.known_of(old) { if has_flag(from.known_of(new), flag) { self.known.push(flag) } }
        for of in from.open_of(old) { if from.open_of(new).iter().any(fn(x) => is_same_open(x, of)) { self.open.push(move of) } }
        for of in from.same_of(old) { if from.same_of(new).iter().any(fn(x) => is_same(x, of)) { self.same.push(move of) } }
        self.count(t)
        is_weaker || self.facts.len() != from.facts_of(old).len() || self.when.len() != from.when_of(old).len() || self.known.len() != from.known_of(old).len() || self.open.len() != from.open_of(old).len() || self.same.len() != from.same_of(old).len()
    }
}

// Whether the state `a` says everything that `b` does.
pub fn implies(t: Terms, from: Store, a: u32, b: u32) -> bool {
    if a == b { return true }
    let facts = from.facts_of(a)
    var at = 0usize
    for of in from.facts_of(b) {
        while at < facts.len() && t.compare(facts[at].sum, of.sum) < 0 { at += 1 }
        if at == facts.len() || facts[checked at].sum != of.sum || facts[checked at].max > of.max { return false }
    }
    let known = from.known_of(a)
    if !from.known_of(b).iter().all(fn(flag) => has_flag(known, flag)) { return false }
    if !from.open_of(b).iter().all(fn(of) => from.open_of(a).iter().any(fn(x) => is_same_open(x, of))) { return false }
    if !from.same_of(b).iter().all(fn(of) => from.same_of(a).iter().any(fn(x) => is_same(x, of))) { return false }
    for of in from.when_of(b) {
        if has_flag(known, of.flag ^ 1) { continue }
        let (in_when, is_said) = find_when(t, from.when_of(a), of.flag, of.sum)
        if is_said && from.when_of(a)[checked in_when].max <= of.max { continue }
        let (in_facts, is_there) = find(t, facts, of.sum)
        if !is_there || facts[checked in_facts].max > of.max { return false }
    }
    true
}

// What is left of the bound `max` if only `now` holds.
fn weakened(max: i128, now: i128, strict: bool) -> Option[i128] {
    if now <= max { return Some(max) }
    if !strict { return Some(now) }
    if now <= -1 { Some(-1) } else if now <= 0 { Some(0) } else { None }
}

fn bits_of(t: Terms, of: Number) -> u64 {
    if of.term == NONE { 0 } else { terms.bit_of(t.local(of.term)) }
}

pub fn add_term(t: Terms, term: u32, inout all: List[u32]) {
    var at = 0usize
    while at < all.len() && t.compare_terms(all[at], term) < 0 { at += 1 }
    if at == all.len() || all[checked at] != term { all.insert(checked at, term) }
}

fn add_dead(t: Terms, live: Live, sum: u32, inout all: List[u32]) {
    for part in t.parts_of(sum) {
        add_local(live, t.local(part.term), &all)
        if t.kind(part.term) == terms.PRODUCT { add_local(live, t.second(part.term), &all) }
    }
}

fn add_local(live: Live, local: u32, inout all: List[u32]) {
    if live.has(local) { return }
    var at = 0usize
    while at < all.len() && all[at] < local { at += 1 }
    if at == all.len() || all[checked at] != local { all.insert(checked at, local) }
}

fn starts_with_product(t: Terms, sum: u32) -> bool {
    let parts = t.parts_of(sum)
    !parts.is_empty() && t.kind(parts[checked 0].term) == terms.PRODUCT
}

fn add_key(t: Terms, flag: u32, sum: u32, inout all: List[(u32, u32)]) {
    var (low, high) = (0usize, all.len())
    while low < high {
        let middle = low + (high - low) / 2
        let of = all[checked middle]
        let order = if of.0 == flag { t.compare(of.1, sum) } else if of.0 < flag { -1 } else { 1 }
        if order == 0 { return }
        if order < 0 { low = middle + 1 } else { high = middle }
    }
    all.insert(checked low, (flag, sum))
}
