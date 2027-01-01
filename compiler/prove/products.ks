// Facts about products: what stands for a local in one, and which are worth following.
//
// `i < n` also says `i * m + m <= n * m`, and a row of a table needs that. A product is a term with two locals. Only locals that hold the same
// all the time may stand for each other in it: `Terms.roots` has them, and is empty if there are no products to follow.

use check.body.check_exprs
use check.ty.check_types
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.lower_program.Program
use parse.tree.NONE
use prove.locals
use prove.prove_places
use prove.proofs
use prove.proofs.Proofs
use prove.proofs.Why
use prove.prover.Prover
use prove.state
use prove.state.State
use prove.terms
use prove.terms.Fact
use prove.terms.Terms

// Steps of a counter that are followed.
pub comptime let MAX_STEP: i128 = 1048576

// The local is not below zero.
fn is_natural(inout t: Terms, now: State, local: u32) -> bool {
    if !t.is_signed_local(local) { return true }
    for of in [local, t.root(local)][..] {
        let lower = t.bound(t.value(of), -1, 0)
        if now.has(t, lower) { return true }
    }
    false
}

// The fact multiplied with a local that is not below zero. Only for facts about locals.
pub fn times(inout t: Terms, now: State, fact: Fact, by: u32) -> Option[Fact] {
    let most: i64 = terms.MAX_FACTOR
    if fact.max > most.to_i128() || fact.max < -most.to_i128() || !is_natural(&t, now, by) { return None }
    for i in 0..t.parts_of(fact.sum).len() {
        let term = t.parts_of(fact.sum)[checked i].term
        if !t.is_value(term) || !is_natural(&t, now, t.local(term)) { return None }
    }
    var made = List[terms.Part].new()
    swap(&made, &t.few_parts)
    made.clear()
    for i in 0..t.parts_of(fact.sum).len() {
        let part = t.parts_of(fact.sum)[checked i]
        made.push(terms.Part(term: t.product(t.local(part.term), by), factor: part.factor))
    }
    let own = t.value(by)
    t.start()
    for part in made { t.add(part.term, part.factor) }
    swap(&made, &t.few_parts)
    if fact.max != 0 { t.add(own, -fact.max.wrapping_to_i64()) }
    Some(Fact(sum: t.end(), max: 0))
}

impl State {
    // Learns what the facts about the local say about its products, before it is forgotten.
    pub fn learn_products(inout self, inout t: Terms, inout why: Proofs, local: u32) {
        if !t.has_products() { return }
        var (others, about, maybe) = (List[u32].new(), List[state.Known].new(), List[state.When].new())
        swap(&others, &self.factors)
        swap(&about, &self.about)
        swap(&maybe, &self.maybe)
        others.clear()
        about.clear()
        maybe.clear()
        self.learn_about(&t, &why, local, &others, &about, &maybe)
        swap(&others, &self.factors)
        swap(&about, &self.about)
        swap(&maybe, &self.maybe)
    }

    fn learn_about(inout self, inout t: Terms, inout why: Proofs, local: u32, inout others: List[u32], inout about: List[state.Known], inout maybe: List[state.When]) {
        for of in self.facts { add_other(t, of.sum, local, &others) }
        for of in self.when { add_other(t, of.sum, local, &others) }
        if others.is_empty() { return }
        let value = t.value(local)
        for of in self.facts {
            if about.len() == state.MAX_SUMS { break }
            if t.parts_of(of.sum).len() <= 2 && t.factor(of.sum, value) != 0 { about.push(move of) }
        }
        for by in others {
            for of in about {
                let first = why.found.len()
                match times(&t, self, Fact(sum: of.sum, max: of.max), by) {
                    Some(product) => {
                        if !self.wants(t, product) { continue }
                        why.found.push(proofs.step(Fact(sum: of.sum, max: of.max), of.reason))
                        let multiplied = why.reason(Why.Times, by, first)
                        why.found.push(proofs.step(product, multiplied))
                        let reason = why.reason(Why.Sum, 0, first)
                        self.learn(t, product, reason)
                    }
                    None => {}
                }
            }
        }
        for of in self.when {
            if maybe.len() == state.MAX_SUMS { break }
            if t.parts_of(of.sum).len() <= 2 && t.factor(of.sum, value) != 0 { maybe.push(move of) }
        }
        for by in others {
            for of in maybe {
                let first = why.found.len()
                match times(&t, self, Fact(sum: of.sum, max: of.max), by) {
                    Some(product) => {
                        if product.sum == terms.NOTHING || !self.wants_when(t, of.flag, product) { continue }
                        why.found.push(proofs.step(Fact(sum: of.sum, max: of.max), of.reason))
                        let multiplied = why.reason(Why.Times, by, first)
                        why.found.push(proofs.step(product, multiplied))
                        let reason = why.reason(Why.Sum, 0, first)
                        self.say(t, of.flag, product, reason)
                    }
                    None => {}
                }
            }
        }
    }
}

// Adds what the local is multiplied with in the sum, but not itself.
fn add_other(t: Terms, sum: u32, local: u32, inout all: List[u32]) {
    if t.locals_of(sum) & terms.bit_of(local) == 0 { return }
    for part in t.parts_of(sum) {
        if t.kind(part.term) != terms.PRODUCT { continue }
        let other = t.other_factor(part.term, local)
        if other == NONE || other == local { continue }
        var at = 0usize
        while at < all.len() && all[at] < other { at += 1 }
        if at == all.len() || all[checked at] != other { all.insert(checked at, other) }
    }
}

impl Prover {
    // The local that an operand is, if it has an unsigned number that varies, or `NONE`.
    fn factor_of(inout self, m: Lists, u: Unit, operand: u32) -> u32 {
        match self.number(m, u, operand) {
            Some(of) => if of.term != NONE && of.value == 0 && self.t.kind(of.term) == terms.VALUE { self.t.local(of.term) } else { NONE },
            None => NONE,
        }
    }

    // If the function multiplies two numbers, finds what stands for each local in a product: the one that it is a copy of, as long as that one
    // gets its value once and outside of all loops. Then both always hold the same.
    pub fn find_roots(inout self, p: Program, m: Lists, u: Unit) {
        self.t.clear_roots()
        self.sums.clear()
        var multiplies = false
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            if (ins.op != Op.Mul && ins.op != Op.Div) || multiplies || self.place_term(m, u, ins.a) == NONE { continue }
            if self.factor_of(m, u, ins.c) != NONE && self.number(m, u, ins.b).is_some() { multiplies = true }
        }
        let is_given = self.gives_products()
        if !multiplies && !is_given { return }
        // The ones that get their value once, and not in a loop.
        var once = List[bool].with_capacity(u.locals.count.to_usize())
        for i in 0..u.locals.count { once.push(i > 0 && i <= u.params && self.l.writes[checked i.to_usize()] == 1) }
        if self.has_only_loops(m, u) {
            for b in 0..u.blocks.count {
                let block = m.block(u, b)
                if block.in_loop != NONE { continue }
                for i in block.first..block.end {
                    let to = prove_places.result(m.instruction(u, i))
                    if to == NONE || m.place(u, to).path != 0 { continue }
                    let local = m.place(u, to).local.to_usize()
                    once[checked local] = self.l.writes[checked local] == 1
                }
            }
        }
        for i in 0..u.locals.count {
            var at = i
            let ty = self.l.types[checked i.to_usize()]
            for _ in 0..if locals.has_range(ty) { u.locals.count } else { 0u32 } {
                let value = self.l.values[checked at.to_usize()]
                if value == NONE || self.l.writes[checked at.to_usize()] != 1 { break }
                let from = prove_places.whole(m, u, value)
                if from == NONE || !once[checked from.to_usize()] || self.local_term(from) == NONE || self.l.types[checked from.to_usize()] != ty { break }
                at = from
            }
            self.t.push_root(at, check_types.is_signed(ty))
        }
        self.find_sums(p, m, u)
        if !is_given && !self.needs_products(m, u) { self.t.clear_roots() }
    }

    // Whether all blocks that run again are in a loop with one start.
    fn has_only_loops(self, m: Lists, u: Unit) -> bool {
        for b in 0..u.blocks.count {
            let of = m.block(u, b)
            for k in 0..of.pred_count { if m.pred(u, of, k) >= b && !self.o.is_in(m, u, m.pred(u, of, k), b) { return false } }
        }
        true
    }

    // Whether something here may say that a product is not too large. If all there is is one row times the width, no fact leads from it to a
    // length, and following it only takes time.
    fn needs_products(inout self, m: Lists, u: Unit) -> bool {
        if !self.sums.is_empty() { return true }
        var found = List[u32].new()
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            if (ins.op != Op.Mul && ins.op != Op.Div) || self.place_term(m, u, ins.a) == NONE { continue }
            let (a, b) = (self.factor_of(m, u, ins.b), self.factor_of(m, u, ins.c))
            if b == NONE { continue }
            // `a / b * b <= a`
            if ins.op == Op.Div { return true }
            if a != NONE {
                let product = self.t.product(a, b)
                found.push(product)
            }
        }
        for i in 0..found.len() {
            for k in 0..i {
                let (x, y) = (found[i], found[checked k])
                let (a, b) = (self.t.local(x), self.t.second(x))
                if x != y && (self.t.is_factor(y, a) || self.t.is_factor(y, b)) { return true }
            }
        }
        false
    }

    // The unsigned locals that the loop counts up by one, in `inside`.
    fn find_counters(inout self, m: Lists, u: Unit, header: u32, end: u32) {
        self.inside.clear()
        for k in 0..end - header + 1 {
            // The last blocks, which mostly have them, come right behind the first one.
            let b = if k == 0 { header } else { end + 1 - k }
            if !self.o.is_in(m, u, b, header) { continue }
            for i in m.block(u, b).first..m.block(u, b).end {
                let ins = m.instruction(u, i)
                if ins.op != Op.Add || m.place(u, ins.a).path != 0 { continue }
                let local = m.place(u, ins.a).local
                if prove_places.whole(m, u, ins.b) != local || !self.is_number(m, u, ins.c, 1) { continue }
                let term = self.local_term(local)
                if term == NONE || self.t.is_signed(term) || self.inside.contains(local) { continue }
                self.inside.push(local)
            }
        }
    }

    fn end_of_loop(self, m: Lists, u: Unit, header: u32) -> u32 {
        var end = header
        for b in header..u.blocks.count { if self.o.is_in(m, u, b, header) { end = b } }
        end
    }

    // A list that gets an element in each round of two loops is as long as the rounds of the outer one times those of the inner one. `solve`
    // asks if that holds.
    fn find_sums(inout self, p: Program, m: Lists, u: Unit) {
        for b in 0..u.blocks.count {
            let block = m.block(u, b)
            let inner = block.in_loop
            if inner == NONE || m.block(u, inner).around == NONE { continue }
            let outer = m.block(u, inner).around
            let (len, is_longer) = self.resizes(p, m, u, m.instruction(u, block.end - 1))
            if len == NONE || !is_longer { continue }
            let end_of_outer = self.end_of_loop(m, u, outer)
            self.find_counters(m, u, outer, end_of_outer)
            let outside = self.inside.clone()
            let end_of_inner = self.end_of_loop(m, u, inner)
            self.find_counters(m, u, inner, end_of_inner)
            let inside = self.inside.clone()
            for j in inside {
                // How often the inner loop runs.
                for i in m.block(u, inner).first..m.block(u, inner).end {
                    let ins = m.instruction(u, i)
                    if ins.op != Op.Less || prove_places.whole(m, u, ins.b) != j { continue }
                    let end = prove_places.whole(m, u, ins.c)
                    if end == NONE || self.local_term(end) == NONE { continue }
                    var count = 0u32
                    for of in outside {
                        if of == j || count == 2 { continue }
                        count += 1
                        self.add_sums(outer, inner, len, of, end, j)
                    }
                }
            }
        }
    }

    // `len` is `i * end` where a round of the outer loop starts, and `j` more in one of the inner loop.
    fn add_sums(inout self, outer: u32, inner: u32, len: u32, i: u32, end: u32, j: u32) {
        let rows = self.t.product(i, end)
        let at_outer = self.t.at_most(terms.just(len), terms.just(rows), 0)
        let step = self.t.term(terms.VALUE, j, 0)
        let more = self.t.bound(step, 1, 0)
        let at_inner = self.t.plus(at_outer, -1, more)
        for (at, fact) in [(outer, at_outer), (inner, at_inner)][..] {
            var (count, is_there) = (0usize, false)
            for of in self.sums {
                if of.0 != at { continue }
                count += 1
                if of.1.sum == fact.sum { is_there = true }
            }
            if count >= state.MAX_SUMS || is_there { continue }
            let other = self.t.plus(Fact(sum: terms.NOTHING, max: 0), -1, fact)
            self.sums.push((at, fact))
            self.sums.push((at, other))
        }
    }

    // Learns those of `find_sums` that hold on the way to the block. True if there are any.
    pub fn learn_sums(inout self, p: Program, block: u32) -> bool {
        self.agreed.clear()
        for i in 0..self.sums.len() {
            let (at, fact) = self.sums[checked i]
            if at != block || self.now.has(self.t, fact) { continue }
            let first = self.why.found.len()
            if !self.prove(p, fact) { continue }
            let reason = self.why.reason(Why.Sum, 0, first)
            self.learn(fact, reason)
            self.agreed.push((fact, reason))
        }
        !self.agreed.is_empty()
    }

    // Puts behind `next` what is left of the facts about products with `x` after it stepped up by `by`, without overflow, and nothing else
    // changed.
    pub fn move_products(inout self, x: u32, by: i64, reason: u32) {
        let local = self.t.local(x)
        for i in 0..self.now.facts.len() {
            let of = self.now.facts[checked i]
            if self.t.locals_of(of.sum) & terms.bit_of(local) == 0 { continue }
            var (has_product, has_square) = (false, false)
            for part in self.t.parts_of(of.sum) {
                if self.t.kind(part.term) != terms.PRODUCT { continue }
                let other = self.t.other_factor(part.term, local)
                if other == local { has_square = true } else if other != NONE { has_product = true }
            }
            if !has_product || has_square { continue }
            // `x * y` was `x * y - by * y`, and `x` was `x - by`.
            var now = Fact(sum: of.sum, max: of.max)
            for k in 0..self.t.parts_of(of.sum).len() {
                let part = self.t.parts_of(of.sum)[checked k]
                let other = if self.t.kind(part.term) == terms.PRODUCT { self.t.other_factor(part.term, local) } else { NONE }
                if other != NONE {
                    let value = self.t.value(other)
                    let one = self.t.bound(value, 1, 0)
                    now = self.t.plus(now, -part.factor * by, one)
                } else if part.term == x { now.max += part.factor.to_i128() * by.to_i128() }
            }
            if self.t.parts_of(now.sum).iter().any(fn(part) => part.factor > terms.MAX_FACTOR || part.factor < -terms.MAX_FACTOR) { continue }
            self.next.push((now, reason))
        }
    }
}
