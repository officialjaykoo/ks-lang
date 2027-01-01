// The numbers that facts are about, and sums of them. Each one is there once in a function, so two are the same if their numbers are.
//
//     t.start()
//     t.add(i, 1)
//     t.add(len, -1)
//     let sum = t.end() // `i - len`
//
// A term is 8 bytes: its kind, a local, and the way to a field of that. The order of terms is the one of Rust: by kind, then by local, then by
// the numbers of the fields. A search takes one after the other until its fuel is gone, so the order decides what it finds. Sums are ordered by
// their terms, and facts by their sums.

use mir.mir_types.Numbers
use parse.tree.NONE

// The kinds, in their order.
// Two locals multiplied, without overflow: the smaller one, and the other one in place of a way.
pub comptime let PRODUCT: u64 = 0
// The value of a local with an unsigned type of up to 64 bits.
pub comptime let VALUE: u64 = 1
// How long a list or view is that is in a local, or in a field of one.
pub comptime let LEN: u64 = 2
// The value of a `usize` field.
pub comptime let FIELD: u64 = 3
// The value of a local with a signed type: the only one that may be below zero.
pub comptime let SIGNED: u64 = 4
// 1 if this local, which is a `SIGNED` one, is zero, and 0 if not.
pub comptime let IS_ZERO: u64 = 5

// Facts with larger factors are not kept: nothing indexes with them.
pub comptime let MAX_FACTOR: i64 = 1048576

// A term plus a number, or only a number if `term` is `NONE`.
@derive(Copy, Eq)
pub type Number {
    pub term: u32,
    pub value: i128,
}

// The sum is at most `max`.
@derive(Copy)
pub type Fact {
    pub sum: u32,
    pub max: i128,
}

@derive(Copy)
pub type Part {
    pub term: u32,
    // Never 0.
    pub factor: i64,
}

// `a - b`, `a` or `-b`, of which `Prover.chain` finds all that follows.
comptime let IS_SIMPLE: u32 = 1
// Never above zero.
comptime let IS_LOW: u32 = 2

@derive(Copy)
type Sum {
    first: u32,
    count: u32,
    marks: u32,
    hash: u64,
    // A bit for each local that it is about: see `bit_of`.
    locals: u64,
}

// The sum without terms.
pub comptime let NOTHING: u32 = 0

pub type Terms {
    keys: Numbers,
    // A way to a field: the way without the last step, and the number of that. Way 0 has no step.
    ways: Numbers,
    depths: List[u32],
    sums: List[Sum],
    parts: List[Part],
    // The number of a sum plus 1; a power of two, at most half of them full.
    slots: List[u32],
    // The sum that is made now.
    now: List[Part],
    // For each local, the one that stands for it in a product, and whether its type is signed. Empty if there are no products to follow.
    roots: List[u32],
    signed: List[bool],
    // For whoever needs a few numbers or parts for a moment: swap it out, clear it, and swap it back.
    pub few: List[u32],
    pub few_parts: List[Part],
}

// Many locals share a bit. So if it is not there, the local is not, and else one has to look.
pub fn bit_of(local: u32) -> u64 {
    1u64 << (local & 63).to_u64()
}

pub fn plain(value: i128) -> Number {
    Number(term: NONE, value: value)
}

pub fn just(term: u32) -> Number {
    Number(term: term, value: 0)
}

impl Terms {
    pub fn new() -> Terms {
        var t = Terms(keys: Numbers.new(), ways: Numbers.new(), depths: List.new(), sums: List.new(), parts: List.new(), slots: List[u32].filled(256, 0), now: List.new(), roots: List.new(), signed: List.new(), few: List.new(), few_parts: List.new())
        t.clear()
        t
    }

    // For another function. The memory stays.
    pub fn clear(inout self) {
        self.clear_roots()
        self.keys.clear()
        self.ways.clear()
        self.depths.clear()
        self.depths.push(0)
        for i in 0..self.sums.len() {
            var at = self.slot(self.sums[i].hash)
            while self.slots[checked at] != 0 {
                self.slots[checked at] = 0
                at = self.behind(at)
            }
        }
        self.sums.clear()
        self.parts.clear()
        self.start()
        let _ = self.end()
    }

    pub fn count(self) -> usize {
        self.keys.len().to_usize()
    }

    pub fn term(inout self, kind: u64, local: u32, way: u32) -> u32 {
        self.keys.number(kind << 61u64 | local.to_u64() << 32u64 | way.to_u64()).0
    }

    pub fn clear_roots(inout self) {
        self.roots.clear()
        self.signed.clear()
    }

    pub fn push_root(inout self, local: u32, is_signed: bool) {
        self.roots.push(local)
        self.signed.push(is_signed)
    }

    pub fn truncate_roots(inout self, count: u32) {
        self.roots.truncate(count.to_usize())
        self.signed.truncate(count.to_usize())
    }

    pub fn has_products(self) -> bool {
        !self.roots.is_empty()
    }

    pub fn root(self, local: u32) -> u32 {
        if local.to_usize() < self.roots.len() { self.roots[local.to_usize()] } else { local }
    }

    pub fn is_signed_local(self, local: u32) -> bool {
        local.to_usize() < self.signed.len() && self.signed[local.to_usize()]
    }

    // The value of a factor.
    pub fn value(inout self, local: u32) -> u32 {
        let kind = if self.is_signed_local(local) { SIGNED } else { VALUE }
        self.term(kind, local, 0)
    }

    pub fn product(inout self, a: u32, b: u32) -> u32 {
        let (x, y) = (self.root(a), self.root(b))
        self.term(PRODUCT, if x < y { x } else { y }, if x < y { y } else { x })
    }

    // The larger local of a product.
    pub fn second(self, term: u32) -> u32 {
        self.way(term)
    }

    // What a product multiplies the local with, or `NONE` if it does not.
    pub fn other_factor(self, term: u32, local: u32) -> u32 {
        if self.local(term) == local { self.second(term) } else if self.second(term) == local { self.local(term) } else { NONE }
    }

    pub fn is_factor(self, term: u32, local: u32) -> bool {
        self.local(term) == local || self.second(term) == local
    }

    // Whether the term says something about the local.
    pub fn is_about(self, term: u32, local: u32) -> bool {
        self.local(term) == local || (self.kind(term) == PRODUCT && self.second(term) == local)
    }

    pub fn kind(self, term: u32) -> u64 {
        self.keys.key(term) >> 61u64
    }

    // The local that it is the value of, or in which it is.
    pub fn local(self, term: u32) -> u32 {
        (self.keys.key(term) >> 32u64).wrapping_to_u32() & 0x1FFF_FFFF
    }

    pub fn way(self, term: u32) -> u32 {
        self.keys.key(term).wrapping_to_u32()
    }

    pub fn is_signed(self, term: u32) -> bool {
        self.kind(term) == SIGNED
    }

    // Whether it is the value of a local.
    pub fn is_value(self, term: u32) -> bool {
        self.kind(term) == VALUE || self.kind(term) == SIGNED
    }

    pub fn step(inout self, way: u32, number: u32) -> u32 {
        let (found, is_new) = self.ways.number(way.to_u64() << 32u64 | number.to_u64())
        if is_new {
            let depth = self.depths[checked way.to_usize()] + 1
            self.depths.push(depth)
        }
        found + 1
    }

    fn before(self, way: u32) -> u32 {
        (self.ways.key(way - 1) >> 32u64).wrapping_to_u32()
    }

    pub fn last(self, way: u32) -> u32 {
        self.ways.key(way - 1).wrapping_to_u32()
    }

    pub fn without_last(self, way: u32) -> u32 {
        self.before(way)
    }

    // Whether `way` is `start`, or goes on from there.
    pub fn starts_with(self, way: u32, start: u32) -> bool {
        var at = way
        while self.depths[checked at.to_usize()] > self.depths[checked start.to_usize()] { at = self.before(at) }
        at == start
    }

    // `way`, which starts with `from`, as one that starts with `to`.
    pub fn moved(inout self, way: u32, from: u32, to: u32) -> u32 {
        if way == from { return to }
        let (before, number) = (self.before(way), self.last(way))
        let start = self.moved(before, from, to)
        self.step(start, number)
    }

    // Below 0 if `a` comes first, and above if `b` does.
    pub fn compare_terms(self, a: u32, b: u32) -> i32 {
        if a == b { return 0 }
        let (x, y) = (self.keys.key(a), self.keys.key(b))
        if x >> 32u64 != y >> 32u64 || x >> 61u64 == PRODUCT { return if x < y { -1 } else { 1 } }
        self.compare_ways(x.wrapping_to_u32(), y.wrapping_to_u32())
    }

    fn compare_ways(self, a: u32, b: u32) -> i32 {
        let (depth_a, depth_b) = (self.depths[checked a.to_usize()], self.depths[checked b.to_usize()])
        var (x, y) = (a, b)
        while self.depths[checked x.to_usize()] > depth_b { x = self.before(x) }
        while self.depths[checked y.to_usize()] > depth_a { y = self.before(y) }
        if x == y { return if depth_a < depth_b { -1 } else { 1 } }
        while self.before(x) != self.before(y) {
            x = self.before(x)
            y = self.before(y)
        }
        if self.last(x) < self.last(y) { -1 } else { 1 }
    }

    pub fn compare(self, a: u32, b: u32) -> i32 {
        if a == b { return 0 }
        let (x, y) = (self.sums[checked a.to_usize()], self.sums[checked b.to_usize()])
        for i in 0..if x.count < y.count { x.count } else { y.count } {
            let (p, q) = (self.parts[checked (x.first + i).to_usize()], self.parts[checked (y.first + i).to_usize()])
            let order = self.compare_terms(p.term, q.term)
            if order != 0 { return order }
            if p.factor != q.factor { return if p.factor < q.factor { -1 } else { 1 } }
        }
        if x.count < y.count { -1 } else { 1 }
    }

    pub fn start(inout self) {
        self.now.clear()
    }

    pub fn add(inout self, term: u32, factor: i64) {
        var at = self.now.len()
        while at > 0 {
            let part = self.now[checked at - 1]
            let order = self.compare_terms(part.term, term)
            if order < 0 { break }
            at -= 1
            if order > 0 { continue }
            if part.factor + factor == 0 { let _ = self.now.remove(checked at) } else { self.now[checked at].factor = part.factor + factor }
            return
        }
        self.now.insert(checked at, Part(term: term, factor: factor))
    }

    pub fn add_sum(inout self, sum: u32, times: i64) {
        let of = self.sums[checked sum.to_usize()]
        for i in of.first..of.first + of.count {
            let part = self.parts[checked i.to_usize()]
            self.add(part.term, part.factor * times)
        }
    }

    pub fn has_large_factor(self) -> bool {
        self.now.iter().any(fn(part) => part.factor > MAX_FACTOR || part.factor < -MAX_FACTOR)
    }

    pub fn end(inout self) -> u32 {
        var hash = 0u64
        for part in self.now {
            hash = (hash ^ part.term.to_u64() ^ part.factor.wrapping_to_u64() << 32u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            hash ^= hash >> 32u64
        }
        var at = self.slot(hash)
        while self.slots[checked at] != 0 {
            let known = self.slots[checked at] - 1
            if self.is_now(known, hash) { return known }
            at = self.behind(at)
        }
        let sum = Sum(first: self.parts.len().wrapping_to_u32(), count: self.now.len().wrapping_to_u32(), marks: self.marks_of_now(), hash: hash, locals: self.locals_of_now())
        for i in 0..self.now.len() { self.parts.push(move self.now[i]) }
        self.sums.push(move sum)
        self.slots[checked at] = self.sums.len().wrapping_to_u32()
        if self.sums.len() * 2 > self.slots.len() { self.grow() }
        self.sums.len().wrapping_to_u32() - 1
    }

    fn is_now(self, sum: u32, hash: u64) -> bool {
        let of = self.sums[checked sum.to_usize()]
        if of.hash != hash || of.count.to_usize() != self.now.len() { return false }
        for i in 0..self.now.len() {
            let part = self.parts[checked of.first.to_usize() + i]
            if part.term != self.now[i].term || part.factor != self.now[i].factor { return false }
        }
        true
    }

    fn marks_of_now(self) -> u32 {
        var marks = IS_LOW
        for part in self.now { if part.factor > 0 || self.is_signed(part.term) { marks = 0 } }
        let count = self.now.len()
        if count == 0 || count > 2 { return marks }
        let first = self.now[checked 0].factor
        let is_simple = (first == 1 || first == -1) && !self.now.iter().any(fn(part) => self.kind(part.term) == PRODUCT) && (count == 1 || first + self.now[checked 1].factor == 0)
        if is_simple { marks | IS_SIMPLE } else { marks }
    }

    fn locals_of_now(self) -> u64 {
        var bits = 0u64
        for part in self.now { bits |= bit_of(self.local(part.term)) | (if self.kind(part.term) == PRODUCT { bit_of(self.second(part.term)) } else { 0 }) }
        bits
    }

    @cold
    fn grow(inout self) {
        self.slots = List[u32].filled(self.slots.len() * 2, 0)
        for i in 0..self.sums.len() {
            var at = self.slot(self.sums[i].hash)
            while self.slots[checked at] != 0 { at = self.behind(at) }
            self.slots[checked at] = i.wrapping_to_u32() + 1
        }
    }

    fn slot(self, hash: u64) -> usize {
        (hash & (self.slots.len() - 1).to_u64()).to_usize()
    }

    fn behind(self, at: usize) -> usize {
        if at + 1 < self.slots.len() { at + 1 } else { 0 }
    }

    pub fn parts_of(self, sum: u32) -> Slice[Part] {
        let of = self.sums[checked sum.to_usize()]
        self.parts[checked of.first.to_usize()..of.first.to_usize() + of.count.to_usize()]
    }

    pub fn is_simple(self, sum: u32) -> bool {
        self.sums[checked sum.to_usize()].marks & IS_SIMPLE != 0
    }

    pub fn is_low(self, sum: u32) -> bool {
        self.sums[checked sum.to_usize()].marks & IS_LOW != 0
    }

    pub fn locals_of(self, sum: u32) -> u64 {
        self.sums[checked sum.to_usize()].locals
    }

    // Whether the first term is the other one, or a product with that as a factor.
    pub fn is_in(self, term: u32, of: u32) -> bool {
        term == of || (self.kind(term) == PRODUCT && self.kind(of) == VALUE && self.is_factor(term, self.local(of)))
    }

    // 0 if the term is not in it.
    pub fn factor(self, sum: u32, term: u32) -> i64 {
        for part in self.parts_of(sum) { if part.term == term { return part.factor } }
        0
    }

    // `a - b <= by`
    pub fn at_most(inout self, a: Number, b: Number, by: i128) -> Fact {
        self.start()
        if a.term != NONE { self.add(a.term, 1) }
        if b.term != NONE { self.add(b.term, -1) }
        Fact(sum: self.end(), max: by + b.value - a.value)
    }

    // `factor * term <= max`
    pub fn bound(inout self, term: u32, factor: i64, max: i128) -> Fact {
        self.start()
        self.add(term, factor)
        Fact(sum: self.end(), max: max)
    }

    // `a + times * b`
    pub fn plus(inout self, a: Fact, times: i64, b: Fact) -> Fact {
        self.start()
        self.add_sum(a.sum, 1)
        self.add_sum(b.sum, times)
        Fact(sum: self.end(), max: a.max + times.to_i128() * b.max)
    }

    // What holds if the fact does not.
    pub fn opposite(inout self, of: Fact) -> Fact {
        self.start()
        self.add_sum(of.sum, -1)
        Fact(sum: self.end(), max: -of.max - 1)
    }

    // That the term is not zero.
    pub fn not_zero(inout self, term: u32) -> Fact {
        if !self.is_signed(term) { return self.bound(term, -1, -1) }
        let is_zero = self.term(IS_ZERO, self.local(term), 0)
        self.bound(is_zero, 1, 0)
    }
}
