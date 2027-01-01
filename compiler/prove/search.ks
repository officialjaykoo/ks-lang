// The search for facts that add up to a goal of any kind. `Prover.chain` finds all that follows from simple ones; this is for sums of more
// numbers, factors and products, and gives up when its fuel is gone.
//
// It takes one term of the goal after the other, and a fact that has it: what is left of the goal without that is the next goal. Goals are not
// kept as sums, as most lead nowhere: they stand behind each other in `Search.parts`.

use mir.lower_program.Program
use parse.tree.NONE
use prove.locals
use prove.products
use prove.proofs
use prove.proofs.Step
use prove.proofs.Why
use prove.prover.Prover
use prove.terms
use prove.terms.Fact
use prove.terms.Part
use prove.terms.Terms

// A goal with larger factors is given up, long before they overflow.
comptime let MAX_GOAL_FACTOR: i64 = 1099511627776

// A fact of now that has a term, and the next one that has it plus 1.
@derive(Copy)
type About {
    fact: u32,
    next: u32,
    factor: i64,
}

// A fact about a factor of a product, multiplied so that it is about the product: `i < n` is `i * m + m <= n * m`.
@derive(Copy)
type Multiplied {
    product: Fact,
    // That of the product in it.
    factor: i64,
    from: Fact,
    reason: u32,
    by: u32,
    // In `Search.others`: groups with a `NONE` behind each. It is only of use for a goal that has a term of each group.
    first: u32,
    end: u32,
}

// Steps that led to a goal at some point.
@derive(Copy)
type Found {
    max: i128,
    first: u32,
    count: u32,
    // The one before it with the same sum plus 1.
    before: u32,
}

pub type Search {
    parts: List[Part],
    // The terms that are being replaced, and whether they were above zero.
    seen: List[(u32, bool)],
    fuel: usize,
    is_latest: bool,
    about: List[About],
    // By term: its first one in `about` plus 1, which counts if the stamp is the one of now.
    heads: List[(u32, u32)],
    stamp: u32,
    multiplied: List[Multiplied],
    others: List[u32],
    // Products with their range in `multiplied`.
    made: List[(u32, u32, u32)],
    found: List[Found],
    // By sum: the last one in `found` plus 1.
    last_found: List[u32],
    steps: List[Step],
}

impl Search {
    pub fn new() -> Search {
        Search(parts: List.new(), seen: List.new(), fuel: 0, is_latest: false, about: List.new(), heads: List.new(), stamp: 0, multiplied: List.new(), others: List.new(), made: List.new(), found: List.new(), last_found: List.new(), steps: List.new())
    }

    // For another function.
    pub fn clear(inout self) {
        self.heads.clear()
        self.stamp = 0
        self.found.clear()
        self.last_found.clear()
        self.steps.clear()
    }

    // The first fact about the term plus 1, or 0.
    fn head(self, term: u32) -> u32 {
        if term.to_usize() >= self.heads.len() { return 0 }
        let of = self.heads[term.to_usize()]
        if of.0 == self.stamp { of.1 } else { 0 }
    }
}

// How often a fact with this factor takes away a term with the factor `of`, or 0.
fn times_of(factor: i64, of: i64) -> i64 {
    if factor == 0 || (factor > 0) != (of > 0) || of % factor != 0 { 0 } else { of / factor }
}

// Puts the goal in `parts` from `first` to `end` minus `times` the sum behind all others.
fn less(t: Terms, inout parts: List[Part], first: usize, end: usize, times: i64, sum: u32) {
    let of = t.parts_of(sum)
    var (i, k) = (first, 0usize)
    while i < end || k < of.len() {
        let order = if k >= of.len() { -1i32 } else if i >= end { 1 } else { t.compare_terms(parts[checked i].term, of[k].term) }
        var part = if order <= 0 { parts[checked i] } else { Part(term: of[checked k].term, factor: 0) }
        if order >= 0 {
            part.factor -= times * of[checked k].factor
            k += 1
        }
        if order <= 0 { i += 1 }
        if part.factor != 0 { parts.push(move part) }
    }
}

impl Prover {
    // Whether the facts of now add up to the goal, with the steps in `why.found`. With `latest`, products go first, and then the locals from the
    // last to the first.
    pub fn search(inout self, p: Program, goal: Fact, latest: bool, fuel: usize) -> bool {
        // The same sums are asked for again and again.
        if self.find_again(p, goal) { return true }
        self.q.stamp += 1
        self.q.about.clear()
        while self.q.heads.len() < self.t.count() { self.q.heads.push((0, 0)) }
        var i = self.now.facts.len()
        while i > 0 {
            i -= 1
            for part in self.t.parts_of(self.now.facts[i].sum) {
                let next = self.q.head(part.term)
                self.q.about.push(About(fact: i.wrapping_to_u32(), next: next, factor: part.factor))
                self.q.heads[checked part.term.to_usize()] = (self.q.stamp, self.q.about.len().wrapping_to_u32())
            }
        }
        self.q.parts.clear()
        for part in self.t.parts_of(goal.sum) { self.q.parts.push(move part) }
        self.q.seen.clear()
        self.q.multiplied.clear()
        self.q.others.clear()
        self.q.made.clear()
        self.q.fuel = fuel
        self.q.is_latest = latest
        let first = self.why.found.len()
        let count = self.q.parts.len()
        if !self.steps_to(p, 0, count, goal.max) { return false }
        self.note(goal, first)
        true
    }

    // The steps that led to the goal before, if all of them hold now.
    fn find_again(inout self, p: Program, goal: Fact) -> bool {
        if goal.sum.to_usize() >= self.q.last_found.len() { return false }
        var at = self.q.last_found[checked goal.sum.to_usize()]
        while at != 0 {
            let of = self.q.found[checked at.to_usize() - 1]
            at = of.before
            if of.max != goal.max { continue }
            for i in of.first..of.first + of.count {
                let step = self.q.steps[checked i.to_usize()]
                if !self.is_true(p, step) { return false }
            }
            self.spend(of.count.to_usize())
            for i in of.first..of.first + of.count { self.why.found.push(move self.q.steps[checked i.to_usize()]) }
            return true
        }
        false
    }

    fn note(inout self, goal: Fact, first: usize) {
        let start = self.q.steps.len().wrapping_to_u32()
        for i in first..self.why.found.len() { self.q.steps.push(move self.why.found[i]) }
        while self.q.last_found.len() <= goal.sum.to_usize() { self.q.last_found.push(0) }
        let before = self.q.last_found[checked goal.sum.to_usize()]
        self.q.found.push(Found(max: goal.max, first: start, count: (self.why.found.len() - first).wrapping_to_u32(), before: before))
        self.q.last_found[checked goal.sum.to_usize()] = self.q.found.len().wrapping_to_u32()
    }

    // Whether a step of a proof holds now.
    fn is_true(inout self, p: Program, step: Step) -> bool {
        let of = self.why.of(step.reason)
        if of.why == Why.NonNegative || of.why == Why.Constant || of.why == Why.Largest { return true }
        if of.why == Why.Sign {
            for i in of.first..of.first + of.count {
                let inner = self.why.steps[checked i.to_usize()]
                if !self.is_true(p, inner) { return false }
            }
            return true
        }
        if of.why != Why.Times { return self.now.has(self.t, Fact(sum: step.sum, max: step.max)) }
        let from = self.why.steps[checked of.first.to_usize()]
        let fact = Fact(sum: from.sum, max: from.max)
        if !self.now.has(self.t, fact) { return false }
        match products.times(&self.t, self.now, fact, of.block) {
            Some(product) => product.sum == step.sum && product.max == step.max,
            None => false,
        }
    }

    // Finds steps to the goal in `parts` from `first` to `end`, which is at most `max`.
    fn steps_to(inout self, p: Program, first: usize, end: usize, max: i128) -> bool {
        // The term that goes next: the first or the last one above zero, or else one that may be below zero, or any.
        var (above, signed) = (end, end)
        let is_last = self.q.is_latest && !(first < end && self.t.kind(self.q.parts[checked first].term) == terms.PRODUCT && self.q.parts[checked first].factor > 0)
        var is_large = false
        for i in first..end {
            let part = self.q.parts[checked i]
            if part.factor > 0 && (above == end || is_last) { above = i }
            if signed == end && self.t.is_signed(part.term) { signed = i }
            if part.factor > MAX_GOAL_FACTOR || part.factor < -MAX_GOAL_FACTOR { is_large = true }
        }
        if max >= 0 && above == end && signed == end {
            for i in first..end {
                let part = self.q.parts[checked i]
                let bound = self.t.bound(part.term, -1, 0)
                self.why.found.push(Step(times: -part.factor, sum: bound.sum, reason: proofs.NON_NEGATIVE, max: 0))
            }
            return true
        }
        if first == end || is_large || self.q.fuel == 0 || self.work == 0 { return false }
        let at = if above != end { above } else if signed != end { signed } else { first }
        let part = self.q.parts[checked at]
        let is_up = part.factor > 0
        if self.q.seen.iter().any(fn(of) => of.0 == part.term && of.1 == is_up) { return false }
        self.q.fuel -= 1
        self.spend(self.now.size())
        self.q.seen.push((part.term, is_up))
        let is_found = self.without(p, first, end, max, part)
        let _ = self.q.seen.pop()
        self.q.parts.truncate(end)
        is_found
    }

    // Goes on with the goal without this part of it.
    fn drop_part(inout self, p: Program, first: usize, end: usize, max: i128, part: Part, bound: i128, reason: u32) -> bool {
        for i in first..end {
            let of = self.q.parts[checked i]
            if of.term != part.term { self.q.parts.push(move of) }
        }
        let new_end = self.q.parts.len()
        // `factor * term <= factor * bound`
        if !self.steps_to(p, end, new_end, max - part.factor.to_i128() * bound) {
            self.q.parts.truncate(end)
            return false
        }
        let sign = if part.factor > 0 { 1i64 } else { -1 }
        let fact = self.t.bound(part.term, sign, sign.to_i128() * bound)
        self.why.found.push(Step(times: part.factor * sign, sum: fact.sum, reason: reason, max: fact.max))
        true
    }

    // Goes on with the goal minus `times` the fact.
    fn take_fact(inout self, p: Program, first: usize, end: usize, max: i128, times: i64, fact: Fact) -> bool {
        less(self.t, &self.q.parts, first, end, times, fact.sum)
        let new_end = self.q.parts.len()
        if self.steps_to(p, end, new_end, max - times.to_i128() * fact.max) { return true }
        self.q.parts.truncate(end)
        false
    }

    // The same as `steps_to`, where the first step takes the part away.
    fn without(inout self, p: Program, first: usize, end: usize, max: i128, part: Part) -> bool {
        let term = part.term
        if self.t.is_value(term) && self.l.has(self.t.local(term), locals.IS_CONSTANT) {
            let value = self.l.constants[checked self.t.local(term).to_usize()]
            if self.drop_part(p, first, end, max, part, value, proofs.CONSTANT) { return true }
        }
        let is_product = self.t.kind(term) == terms.PRODUCT
        // What is left of the goal is no use unless it allows for the largest number.
        if part.factor > 0 && !is_product {
            let most = self.largest_of(p, term)
            if max >= part.factor.to_i128() * most && self.drop_part(p, first, end, max, part, most, proofs.LARGEST) { return true }
        }
        var at = self.q.head(term)
        while at != 0 {
            let about = self.q.about[checked at.to_usize() - 1]
            at = about.next
            let times = times_of(about.factor, part.factor)
            if times == 0 { continue }
            let of = self.now.facts[checked about.fact.to_usize()]
            if self.take_fact(p, first, end, max, times, Fact(sum: of.sum, max: of.max)) {
                self.why.found.push(Step(times: times, sum: of.sum, reason: of.reason, max: of.max))
                return true
            }
        }
        if !is_product { return false }
        let (start, stop) = self.multiplied_for(term)
        for i in start..stop {
            let of = self.q.multiplied[checked i.to_usize()]
            let times = times_of(of.factor, part.factor)
            if times == 0 || !self.has_others(first, end, of) { continue }
            if self.take_fact(p, first, end, max, times, of.product) {
                let steps = self.why.found.len()
                self.why.found.push(Step(times: 1, sum: of.from.sum, reason: of.reason, max: of.from.max))
                let reason = self.why.reason(Why.Times, of.by, steps)
                self.why.found.push(Step(times: times, sum: of.product.sum, reason: reason, max: of.product.max))
                return true
            }
        }
        false
    }

    // Whether the goal has a term of each group.
    fn has_others(self, first: usize, end: usize, of: Multiplied) -> bool {
        var has_one = false
        for i in of.first..of.end {
            let term = self.q.others[checked i.to_usize()]
            if term == NONE {
                if !has_one { return false }
                has_one = false
                continue
            }
            for k in first..end { if self.q.parts[checked k].term == term { has_one = true } }
        }
        true
    }

    // Where the facts about factors of the product are in `multiplied`.
    fn multiplied_for(inout self, term: u32) -> (u32, u32) {
        for of in self.q.made { if of.0 == term { return (of.1, of.2) } }
        let first = self.q.multiplied.len().wrapping_to_u32()
        let (a, b) = (self.t.local(term), self.t.second(term))
        self.multiply(term, a, b)
        if a != b { self.multiply(term, b, a) }
        let end = self.q.multiplied.len().wrapping_to_u32()
        self.q.made.push((term, first, end))
        (first, end)
    }

    // The facts about `x`, multiplied with `by`.
    fn multiply(inout self, term: u32, x: u32, by: u32) {
        let value = self.t.value(x)
        var at = self.q.head(value)
        while at != 0 {
            let about = self.q.about[checked at.to_usize() - 1]
            at = about.next
            let of = self.now.facts[checked about.fact.to_usize()]
            let from = Fact(sum: of.sum, max: of.max)
            match products.times(&self.t, self.now, from, by) {
                Some(product) => {
                    let factor = self.t.factor(product.sum, term)
                    if factor == 0 { continue }
                    let first = self.q.others.len().wrapping_to_u32()
                    self.find_others(term, product.sum, by)
                    self.q.multiplied.push(Multiplied(product: product, factor: factor, from: from, reason: of.reason, by: by, first: first, end: self.q.others.len().wrapping_to_u32()))
                }
                None => {}
            }
        }
    }

    // The other products in the sum have to go away too, or lead to one that does, as `rows <= len / width` does for `rows * width`.
    fn find_others(inout self, term: u32, sum: u32, by: u32) {
        for i in 0..self.t.parts_of(sum).len() {
            let other = self.t.parts_of(sum)[checked i].term
            if other == term || self.t.kind(other) != terms.PRODUCT || self.q.head(other) != 0 { continue }
            let first = self.q.others.len()
            self.q.others.push(other)
            if self.q.is_latest {
                let x = if self.t.local(other) == by { self.t.second(other) } else { self.t.local(other) }
                let value = self.t.value(x)
                var at = self.q.head(value)
                while at != 0 {
                    let about = self.q.about[checked at.to_usize() - 1]
                    at = about.next
                    let of = self.now.facts[checked about.fact.to_usize()]
                    match products.times(&self.t, self.now, Fact(sum: of.sum, max: of.max), by) {
                        Some(product) => {
                            for part in self.t.parts_of(product.sum) { if part.term != other && self.t.kind(part.term) == terms.PRODUCT { self.q.others.push(part.term) } }
                        }
                        None => {}
                    }
                }
            }
            var is_known = false
            for k in first..self.q.others.len() { if self.q.head(self.q.others[k]) != 0 { is_known = true } }
            if is_known { self.q.others.truncate(first) } else { self.q.others.push(NONE) }
        }
    }
}
