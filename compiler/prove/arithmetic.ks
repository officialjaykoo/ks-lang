// What arithmetic and conversions say about their result. Operators wrap, so most of it holds only if something shows that this one did not.

use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.lower_program.Program
use parse.tree.NONE
use prove.locals
use prove.prove_places
use prove.proofs.Why
use prove.prover.Prover
use prove.products.MAX_STEP
use prove.state
use prove.state.Open
use prove.terms
use prove.terms.Fact
use prove.terms.Number

// What the operator multiplies with, or divides by, if facts can have it as a factor, or 0.
fn factor(op: Op, by: i128) -> i64 {
    let most: i64 = terms.MAX_FACTOR
    var times = by
    if op == Op.Shl || op == Op.Shr { times = if by >= 0 && by <= 20 { 1i128 << by } else { 0 } }
    if times >= 1 && times <= most.to_i128() { times.wrapping_to_i64() } else { 0 }
}

// What holds about the sum or difference: always, and only if it did not wrap.
fn facts_of(inout t: terms.Terms, of: Open) -> (Fact, Fact) {
    // `x <= a + b` or `x <= a - b`
    let first = t.at_most(terms.just(of.term), of.a, if of.minus { -of.b.value } else { of.b.value })
    var upper = first
    if of.b.term != NONE {
        let more = t.bound(of.b.term, if of.minus { 1 } else { -1 }, 0)
        upper = t.plus(first, 1, more)
    }
    let lower = t.plus(Fact(sum: terms.NOTHING, max: 0), -1, upper)
    if of.minus { (lower, upper) } else { (upper, lower) }
}

impl Prover {
    // The smallest and the largest number that the term can be by its type.
    fn range_of(self, term: u32) -> (i128, i128) {
        if self.t.is_value(term) { locals.range(self.l.types[checked self.t.local(term).to_usize()]) } else { (0, 18446744073709551615i128) }
    }

    // Shows that `a + b`, or `a - b`, does not wrap. The result `x` has the same type. The steps are in `why.found` like those of `prove`.
    fn exact(inout self, p: Program, a: Number, b: Number, minus: bool, x: u32) -> bool {
        let (smallest, largest) = self.range_of(x)
        if !self.t.is_signed(x) {
            if minus {
                let goal = self.t.at_most(b, a, 0)
                return self.prove(p, goal)
            }
            self.t.start()
            if a.term != NONE { self.t.add(a.term, 1) }
            if b.term != NONE { self.t.add(b.term, 1) }
            let goal = Fact(sum: self.t.end(), max: largest - a.value - b.value)
            // The start of a row is a product, and may take both searches to see that the row fits.
            return if self.t.parts_of(goal.sum).len() < 2 { self.prove(p, goal) } else { self.prove_fits(p, goal) }
        }
        // `a + b <= 0`, without what is in both.
        let (left, right) = (self.t.at_most(a, terms.plain(0), 0), self.t.at_most(b, terms.plain(0), 0))
        let value = self.t.plus(left, if minus { -1 } else { 1 }, right)
        let change = if minus { -b.value } else { b.value }
        let below = self.t.plus(Fact(sum: terms.NOTHING, max: 0), -1, value)
        // A step up cannot get too small, nor one down too large.
        let first = self.why.found.len()
        if (b.term != NONE || change > 0) && !self.prove(p, Fact(sum: value.sum, max: value.max + largest)) { return false }
        if (b.term != NONE || change < 0) && !self.prove(p, Fact(sum: below.sum, max: below.max - smallest)) {
            self.why.found.truncate(first)
            return false
        }
        true
    }

    // Puts into `next` what holds after `x = x + y` or `x = x - y`. `l.changes` is what the instruction changes.
    pub fn next_value(inout self, p: Program, m: Lists, u: Unit, block: u32, ins: Ins) {
        self.next.clear()
        if ins.op != Op.Add && ins.op != Op.Sub { return }
        let x = self.place_term(m, u, ins.a)
        if x == NONE { return }
        let minus = ins.op == Op.Sub
        let by = match (self.number(m, u, ins.b), self.number(m, u, ins.c)) {
            (Some(a), Some(b)) => if a.term == x { b } else if b.term == x && !minus { a } else { return },
            _ => return,
        }
        if by.term == x { return }
        let first = self.why.found.len()
        let is_exact = self.exact(p, terms.just(x), by, minus, x)
        // It may be anything, and not only smaller or larger.
        if self.t.is_signed(x) && !is_exact { return }
        let reason = self.why.reason(Why.Computed, block, first)
        self.moved(x, by, 0, minus, is_exact, reason)
        // Another name of `x` has a new value too.
        self.keep_unchanged(x)
        if !is_exact || minus || !self.t.has_products() || self.t.is_signed(x) || !self.t.is_value(x) || by.term != NONE || by.value < 1 || by.value > MAX_STEP { return }
        let local = self.t.local(x)
        if self.l.changes.iter().all(fn(change) => change.how == state.How.Whole && change.local == local) { self.move_products(x, by.value.wrapping_to_i64(), reason) }
    }

    // The instruction, which makes a number, gave `x` its value.
    pub fn calculated(inout self, p: Program, m: Lists, u: Unit, block: u32, ins: Ins, x: u32) {
        let to = m.place(u, ins.a)
        let whole = if to.path == 0 { to.local } else { NONE }
        if prove_places.is_binary(ins.op) {
            if is_same_place(m, u, ins.b, ins.a) || is_same_place(m, u, ins.c, ins.a) {
                // `x &= 15`
                if ins.op != Op.BitAnd { return }
                for operand in [ins.b, ins.c][..] {
                    match self.number(m, u, operand) {
                        Some(of) => { if of.term == NONE { return self.masked(x, of.value, block) } }
                        None => {}
                    }
                }
                return
            }
            self.computed(p, m, u, block, x, ins.op, ins.b, ins.c)
            if whole != NONE { self.repeated(m, u, block, whole, ins.op, ins.b, ins.c) }
            return
        }
        if ins.op == Op.Lanes {
            match (self.number(m, u, ins.b), self.number(m, u, m.number(u, ins.c))) {
                (Some(start), Some(end)) => self.last_lanes(p, x, start, end, m.number(u, ins.c + 1), block),
                _ => {}
            }
            return
        }
        // Others have something else in `b`.
        if (ins.op != Op.Neg && !prove_places.is_cast(ins.op)) || is_same_place(m, u, ins.b, ins.a) { return }
        if ins.op == Op.Neg {
            match self.number(m, u, ins.b) {
                Some(of) => self.added(p, x, terms.plain(0), of, true, block),
                None => {}
            }
            return
        }
        let at = mir_types.number_of(ins.b)
        let from = m.ty(u, if mir_types.kind_of(ins.b) == mir_types.CONST { m.constant(u, at).ty } else { m.place(u, at).ty })
        match self.number(m, u, ins.b) {
            Some(of) => self.converted(p, x, of, from, block),
            None => {
                if locals.has_range(from) && locals.range(from).0 == 0 && locals.range(from).1 < self.range_of(x).1 {
                    let fact = self.t.bound(x, 1, locals.range(from).1)
                    let reason = self.why.simple(Why.Computed, block)
                    self.learn(fact, reason)
                }
            }
        }
        if whole != NONE { self.repeated(m, u, block, whole, Op.Use, ins.b, NONE) }
    }

    // What `x = y as T` says, where `y` has the type `from`.
    fn converted(inout self, p: Program, x: u32, y: Number, from: u32, block: u32) {
        if !locals.has_range(from) { return }
        let (from_low, from_high) = locals.range(from)
        let (low, high) = self.range_of(x)
        let first = self.why.found.len()
        var is_exact = true
        if from_low < low {
            let fits = self.t.at_most(terms.plain(0), y, -low)
            is_exact = self.prove(p, fits)
        }
        if is_exact && from_high > high {
            let fits = self.t.at_most(y, terms.plain(0), high)
            is_exact = self.prove(p, fits)
        }
        if !is_exact { self.why.found.truncate(first) }
        let reason = self.why.reason(Why.Computed, block, first)
        // Bits that are cut off, or that become the sign, only make a number smaller. One below zero gets larger if its type loses the sign
        // and no bits.
        let is_wide = high - low >= from_high - from_low
        if from_low == 0 || is_exact {
            let fact = self.t.at_most(terms.just(x), y, 0)
            self.learn(fact, reason)
        }
        if (from_low < 0 && low == 0 && is_wide) || is_exact {
            let fact = self.t.at_most(y, terms.just(x), 0)
            self.learn(fact, reason)
        }
        // It is a factor only if this is known about it alone.
        let is_natural = is_exact && from_low == 0 && self.t.is_signed(x) && self.t.has_products()
        // No other number has the same bits.
        if y.term != NONE && y.value == 0 && is_wide {
            let goal = self.t.not_zero(y.term)
            if self.prove(p, goal) {
                let shown = self.why.reason(Why.Computed, block, first)
                let fact = self.t.not_zero(x)
                self.learn(fact, shown)
            }
        }
        if is_natural {
            let fact = self.t.bound(x, -1, 0)
            self.learn(fact, reason)
        }
    }

    // `x` is `start` plus a multiple of `n`, which is not below zero, and `x` is not after `end` unless `start` is.
    fn last_lanes(inout self, p: Program, x: u32, start: Number, end: Number, n: u32, block: u32) {
        // Only for a start that is a number. In front of a loop with another one, nobody needs it.
        if start.term != NONE { return }
        let first = self.why.found.len()
        let (runs, is_over) = (self.t.at_most(start, end, -1), self.t.at_most(end, start, 0))
        let this = terms.just(x)
        let lower = self.t.at_most(start, this, 0)
        if self.prove(p, runs) {
            let reason = self.why.reason(Why.Computed, block, first)
            let upper = self.t.at_most(this, end, 0)
            self.learn(upper, reason)
            return self.learn(lower, reason)
        }
        if self.prove(p, is_over) {
            let reason = self.why.reason(Why.Computed, block, first)
            return self.learn_equal(this, start, reason)
        }
        // A small one cannot wrap, whatever the rest is.
        if !self.t.is_signed(x) && start.value < n.to_i128() { self.learn_computed(lower, block) }
    }

    fn learn_computed(inout self, fact: Fact, block: u32) {
        let reason = self.why.simple(Why.Computed, block)
        self.learn(fact, reason)
    }

    // What `x = lhs op rhs` says about `x`, which is none of the operands.
    pub fn computed(inout self, p: Program, m: Lists, u: Unit, block: u32, x: u32, op: Op, lhs: u32, rhs: u32) {
        let (a, b) = (self.number(m, u, lhs), self.number(m, u, rhs))
        let (zero, this) = (terms.plain(0), terms.just(x))
        if op == Op.Add || op == Op.Sub {
            match (a, b) {
                (Some(a), Some(b)) => self.added(p, x, a, b, op == Op.Sub, block),
                _ => {}
            }
            return
        }
        if op == Op.BitAnd {
            for side in [a, b][..] {
                match side {
                    Some(of) => {
                        if !self.t.is_signed(x) {
                            let fact = self.t.at_most(this, of, 0)
                            self.learn_computed(fact, block)
                        } else if of.term == NONE { self.masked(x, of.value, block) } else {
                            // A side that is not below zero has no sign bit, so the result has none, nor a bit that this side has not.
                            let goal = self.t.at_most(zero, of, 0)
                            let first = self.why.found.len()
                            if !self.prove(p, goal) { continue }
                            let reason = self.why.reason(Why.Computed, block, first)
                            let upper = self.t.at_most(this, of, 0)
                            self.learn(upper, reason)
                            let lower = self.t.at_most(zero, this, 0)
                            self.learn(lower, reason)
                        }
                    }
                    None => {}
                }
            }
            return
        }
        if self.t.is_signed(x) { return }
        let largest = self.range_of(x).1
        if op == Op.Rem {
            match a {
                Some(a) => {
                    let fact = self.t.at_most(this, a, 0)
                    self.learn_computed(fact, block)
                }
                None => {}
            }
            match b {
                // Zero as the divisor stops the program.
                Some(b) => {
                    let fact = self.t.at_most(this, b, -1)
                    self.learn_computed(fact, block)
                }
                None => {}
            }
            return
        }
        // Only the lower bits of a number of bits count, so with more than there are it is another one.
        var by: Option[i128] = None
        match b {
            Some(b) => { if b.term == NONE && !((op == Op.Shl || op == Op.Shr) && (b.value < 0 || b.value >= 64 || largest >> b.value == 0)) { by = Some(b.value) } }
            None => {}
        }
        if op == Op.Mul || op == Op.Shl {
            match (a, by) {
                (Some(a), Some(by)) => self.multiplied(p, x, a, factor(op, by), largest, block),
                _ => match (a, b) {
                    (Some(a), Some(b)) => {
                        if op == Op.Mul && a.term == NONE { self.multiplied(p, x, b, factor(op, a.value), largest, block) } else if op == Op.Mul { self.product_of(p, x, a, b, largest, block) }
                    }
                    _ => {}
                },
            }
            return
        }
        if op != Op.Div && op != Op.Shr { return }
        match a {
            Some(a) => {
                let times = factor(op, by.unwrap_or(0))
                if by.is_some() && times != 0 {
                    // `times * x <= a <= times * x + times - 1`
                    let (over, that) = (self.t.at_most(zero, a, 0), self.t.at_most(this, zero, 0))
                    let lower = self.t.plus(over, times, that)
                    let upper = self.t.plus(Fact(sum: terms.NOTHING, max: times.to_i128() - 1), -1, lower)
                    self.learn_computed(upper, block)
                    self.learn_computed(lower, block)
                    if times >= 2 {
                        let first = self.why.found.len()
                        if self.prove(p, self.t.at_most(terms.plain(1), a, 0)) {
                            let reason = self.why.reason(Why.Computed, block, first)
                            let strictly = self.t.at_most(this, a, -1)
                            self.learn(strictly, reason)
                        } else {
                            self.why.found.truncate(first)
                        }
                    }
                }
                if op == Op.Div && self.t.has_products() && self.t.is_value(x) {
                    match b {
                        Some(b) => {
                            if b.term != NONE && b.value == 0 && self.t.kind(b.term) == terms.VALUE {
                                let product = self.t.product(self.t.local(x), self.t.local(b.term))
                                let fact = self.t.at_most(terms.just(product), a, 0)
                                self.learn_computed(fact, block)
                            }
                        }
                        None => {}
                    }
                }
                let fact = self.t.at_most(this, a, 0)
                self.learn_computed(fact, block)
            }
            None => {}
        }
        // The upper bits of any number.
        match by {
            Some(by) => {
                if op == Op.Shr {
                    let fact = self.t.bound(x, 1, largest >> by)
                    self.learn_computed(fact, block)
                }
            }
            None => {}
        }
    }

    // `x = a * b`. The product is never less than what is left of it.
    fn product_of(inout self, p: Program, x: u32, a: Number, b: Number, largest: i128, block: u32) {
        if !self.t.has_products() || largest != 18446744073709551615 || a.value != 0 || b.value != 0 || self.t.kind(a.term) != terms.VALUE || self.t.kind(b.term) != terms.VALUE { return }
        let product = self.t.product(self.t.local(a.term), self.t.local(b.term))
        let upper = self.t.at_most(terms.just(x), terms.just(product), 0)
        self.learn_computed(upper, block)
        let fits = self.t.bound(product, 1, largest)
        let first = self.why.found.len()
        if !self.prove_fits(p, fits) { return }
        let reason = self.why.reason(Why.Computed, block, first)
        let lower = self.t.at_most(terms.just(product), terms.just(x), 0)
        self.learn(lower, reason)
    }

    // `x = a * times`
    fn multiplied(inout self, p: Program, x: u32, a: Number, times: i64, largest: i128, block: u32) {
        if times == 0 { return }
        let zero = terms.plain(0)
        // `times * a <= 0`, and then `times * a <= largest`.
        let one = self.t.at_most(a, zero, 0)
        let all = self.t.plus(Fact(sum: terms.NOTHING, max: 0), times, one)
        let first = self.why.found.len()
        if !self.prove(p, Fact(sum: all.sum, max: all.max + largest)) { return }
        let reason = self.why.reason(Why.Computed, block, first)
        let this = self.t.at_most(terms.just(x), zero, 0)
        let upper = self.t.plus(this, -1, all)
        self.learn(upper, reason)
        let lower = self.t.plus(Fact(sum: terms.NOTHING, max: 0), -1, upper)
        self.learn(lower, reason)
    }

    // `x = a + b` or `x = a - b`
    fn added(inout self, p: Program, x: u32, a: Number, b: Number, minus: bool, block: u32) {
        let open = Open(term: x, minus: minus, a: a, b: b)
        let (always, unwrapped) = facts_of(&self.t, open)
        let signed = self.t.is_signed(x)
        let first = self.why.found.len()
        let is_exact = self.exact(p, a, b, minus, x)
        let shown = self.why.reason(Why.Computed, block, first)
        if !signed || is_exact {
            let plain = if signed { shown } else { self.why.simple(Why.Computed, block) }
            self.learn(always, plain)
        }
        if is_exact { self.learn(unwrapped, shown) }
        if signed { return }
        // Also if it did not wrap: on another way to the next block, or before more was known here, that may not be shown.
        if is_exact { return self.now.set_open(self.t, open) }
        // The same sum has the same value.
        var same = NONE
        for of in self.now.open { if same == NONE && of.minus == minus && of.a == a && of.b == b { same = of.term } }
        if same != NONE {
            let reason = self.why.simple(Why.Assign, block)
            self.learn_equal(terms.just(x), terms.just(same), reason)
        }
        self.now.set_open(self.t, open)
    }

    // Learns what sums and differences are now that something shows that they did not wrap.
    pub fn settle(inout self, p: Program, block: u32) {
        for i in 0..self.now.open.len() {
            let of = self.now.open[checked i]
            let (_, unwrapped) = facts_of(&self.t, of)
            if self.now.has(self.t, unwrapped) { continue }
            let first = self.why.found.len()
            var is_shown = false
            if of.minus { is_shown = self.exact(p, of.a, of.b, true, of.term) } else {
                // A sum that wrapped is less than each of its parts.
                for part in [of.a, of.b][..] {
                    if is_shown { break }
                    let goal = self.t.at_most(part, terms.just(of.term), 0)
                    is_shown = self.prove(p, goal)
                }
            }
            if !is_shown { continue }
            let reason = self.why.reason(Why.Computed, block, first)
            self.learn(unwrapped, reason)
        }
    }

    // `x` has only bits that the mask has. One below zero has the sign bit.
    fn masked(inout self, x: u32, mask: i128, block: u32) {
        if mask < 0 { return }
        let reason = self.why.simple(Why.Computed, block)
        let upper = self.t.bound(x, 1, mask)
        self.learn(upper, reason)
        let lower = self.t.bound(x, -1, 0)
        self.learn(lower, reason)
    }

    // Whether the flag cannot have the value: that would say something that is known to be wrong.
    fn never(inout self, p: Program, local: u32, value: bool) -> bool {
        if local == NONE { return false }
        for i in 0..self.now.when.len() {
            let of = self.now.when[checked i]
            if of.flag != state.flag_of(local, value) { continue }
            let goal = self.t.opposite(Fact(sum: of.sum, max: of.max))
            if self.holds(p, goal) { return true }
        }
        false
    }

    // The operand that a `Select` gives, if its condition is known, or `NONE`.
    pub fn selected(inout self, p: Program, m: Lists, u: Unit, ins: Ins) -> u32 {
        let flag = prove_places.whole(m, u, ins.b)
        if self.never(p, flag, true) { return m.number(u, ins.c + 1) }
        if self.never(p, flag, false) { m.number(u, ins.c) } else { NONE }
    }

    // What an `AtMost` says if it holds.
    pub fn sum_at_most(inout self, m: Lists, u: Unit, ins: Ins) -> Option[Fact] {
        var sum = Fact(sum: terms.NOTHING, max: large(m, u, ins.c))
        for (i, operand) in m.list(u, ins.b).iter().enumerate() {
            let of = self.number(m, u, operand)?
            let one = self.t.at_most(of, terms.plain(0), 0)
            sum = self.t.plus(sum, large(m, u, ins.c + 4 + 4 * i.wrapping_to_u32()).wrapping_to_i64(), one)
        }
        Some(sum)
    }
}

// A number in 4 parts.
pub fn large(m: Lists, u: Unit, at: u32) -> i128 {
    var found = 0u128
    for i in 0..4u32 { found |= m.number(u, at + i).to_u128() << (32 * i).to_u128() }
    found.wrapping_to_i128()
}

fn is_same_place(m: Lists, u: Unit, operand: u32, place: u32) -> bool {
    if mir_types.kind_of(operand) == mir_types.CONST { return false }
    if mir_types.number_of(operand) == place { return true }
    let (a, b) = (m.place(u, mir_types.number_of(operand)), m.place(u, place))
    a.local == b.local && a.path == b.path
}
