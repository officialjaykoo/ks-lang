// What an instruction does to the facts.

use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.lower_program.Program
use mir.summaries.Summaries
use parse.tree.NONE
use prove.locals
use prove.prove_places
use prove.proofs.Why
use prove.prover.Prover
use prove.state
use prove.terms
use prove.terms.Fact
use prove.terms.Number
use prove.used

impl Prover {
    fn assigned(inout self, block: u32) -> u32 {
        self.why.simple(Why.Assign, block)
    }

    // Goes on to what holds behind an instruction of the block. If it is a `Switch`, `take` says the rest.
    pub fn step(inout self, p: Program, m: Lists, u: Unit, s: Summaries, block: u32, ins: Ins) {
        if prove_places.is_unary(ins.op) || prove_places.is_binary(ins.op) {
            self.passed_operand(p, m, u, block, ins.b)
            if prove_places.is_binary(ins.op) { self.passed_operand(p, m, u, block, ins.c) }
        }
        if ins.op == Op.Address || ins.op == Op.Lend { self.passed(p, m, u, block, ins.b) }
        if mir_types.is_call(ins.op) {
            // Those of a function are read before it runs.
            if ins.op == Op.Call && s.unit_of(m.function(u, ins.b)) != NONE { for operand in m.list(u, prove_places.arguments(ins)) { self.passed_operand(p, m, u, block, operand) } }
            return self.call(p, m, u, s, block, ins)
        }
        let to = prove_places.result(ins)
        if to != NONE { self.passed(p, m, u, block, to) }
        self.learn_range(p, m, u, block, ins)
        self.learn_divisor(m, u, block, ins)
        self.l.find_changes(p, m, u, s, ins, &self.t)
        self.next_value(p, m, u, block, ins)
        self.forget_changes()
        self.learn_next()
        if ins.op == Op.Lend {
            let place = m.place(u, ins.b)
            let way = self.l.ways[checked place.path.to_usize()].whole
            if way != NONE { self.same_lengths(p, ins.a, 0, place.local, way, m.ty(u, place.ty), block) }
            return
        }
        if to == NONE { return }
        let place = m.place(u, to)
        if self.l.has(place.local, locals.IS_SHARED) { return }
        let way = self.l.ways[checked place.path.to_usize()].whole
        if way != NONE { self.lengths(p, m, u, place.local, way, block, ins) }
        let x = self.place_term(m, u, to)
        if x == NONE {
            if place.path == 0 && self.l.has(place.local, locals.IS_FLAG) { self.set_flag(p, m, u, block, place.local, ins) }
            return
        }
        // `Why.Constant` says it wherever the local is used.
        if place.path == 0 && self.l.has(place.local, locals.IS_CONSTANT) { return }
        if ins.op == Op.Len {
            let of = m.place(u, ins.b)
            let len = self.len_term(of.local, self.l.ways[checked of.path.to_usize()].whole)
            if len != NONE { self.set_number(x, place.path == 0 && self.l.has(place.local, locals.VARIES), terms.just(len), block) }
            return
        }
        if ins.op != Op.Use && ins.op != Op.Select { return self.calculated(p, m, u, block, ins, x) }
        // If the condition is known, it is one of the two.
        let from = if ins.op == Op.Use { ins.b } else { self.selected(p, m, u, ins) }
        if from == NONE || is_place(from, to) { return }
        match self.number(m, u, from) {
            Some(value) => {
                let varies = place.path == 0 && self.l.has(place.local, locals.VARIES)
                if ins.op == Op.Use && varies && value.term != NONE && value.value == 0 { self.copy_facts(x, value.term) }
                self.set_number(x, varies, value, block)
            }
            None => {}
        }
    }

    // `x` has this value now.
    pub fn set_number(inout self, x: u32, varies: bool, value: Number, block: u32) {
        let reason = self.assigned(block)
        if self.t.is_signed(x) {
            // Where ways meet, others may only know this.
            var is_not_zero = value.value != 0 && varies
            if value.term != NONE {
                let fact = self.t.not_zero(value.term)
                is_not_zero = value.value == 0 && self.now.has(self.t, fact)
            }
            if is_not_zero {
                let fact = self.t.not_zero(x)
                self.learn(fact, reason)
            }
        }
        self.learn_equal(terms.just(x), value, reason)
    }

    // The program goes on behind an access to the place, so its indices were in bounds.
    pub fn passed(inout self, p: Program, m: Lists, u: Unit, block: u32, place: u32) {
        let count = self.indices_of(place).len()
        // Nothing is read or written, so nothing is checked.
        if count == 0 || m.ty(u, m.place(u, place).ty) == check_types.UNIT { return }
        let before = self.now.facts.len()
        for i in 0..count {
            let index = self.indices_of(place)[checked i]
            if !index.is_followed { continue }
            var fact = index.fact
            if self.l.has(index.local, locals.IS_CONSTANT) {
                let value = self.l.constants[checked index.local.to_usize()]
                let term = self.t.term(terms.VALUE, index.local, 0)
                let bound = self.t.bound(term, 1, value)
                fact = self.t.plus(fact, -1, bound)
            }
            if fact.max >= 0 && self.t.is_low(fact.sum) { continue }
            let reason = self.why.simple(Why.Index, block)
            self.learn(fact, reason)
        }
        if self.now.facts.len() != before { self.settle(p, block) }
    }

    pub fn passed_operand(inout self, p: Program, m: Lists, u: Unit, block: u32, operand: u32) {
        if mir_types.kind_of(operand) != mir_types.CONST { self.passed(p, m, u, block, mir_types.number_of(operand)) }
    }

    // What has to hold for the range of a `Slice`, or the lanes of a `Load` or `Store`, to be in bounds: up to two facts. Without one for a part
    // that cannot be followed.
    pub fn range_goals(inout self, p: Program, m: Lists, u: Unit, ins: Ins) -> (Option[Fact], Option[Fact]) {
        if ins.op == Op.Load || ins.op == Op.Store {
            let len = if ins.op == Op.Load { self.operand_len(p, m, u, ins.b) } else { self.place_len(p, m, u, ins.a) }
            let lanes = if ins.op == Op.Load || mir_types.kind_of(ins.b) == mir_types.CONST { m.ty(u, if ins.op == Op.Load { m.place(u, ins.a).ty } else { m.constant(u, mir_types.number_of(ins.b)).ty }) } else { m.ty(u, m.place(u, mir_types.number_of(ins.b)).ty) }
            return (self.within(self.number(m, u, ins.c), len, -locals.array_len(p, lanes)), None)
        }
        let (first, last) = (m.number(u, ins.c), m.number(u, ins.c + 1))
        let len = self.operand_len(p, m, u, ins.b)
        let start = if first == NONE { Some(terms.plain(0)) } else { self.number(m, u, first) }
        let end = if last == NONE { len } else { self.number(m, u, last) }
        let below = self.within(start, end, 0)
        (below, self.within(end, len, 0))
    }

    fn within(inout self, a: Option[Number], b: Option[Number], by: i128) -> Option[Fact] {
        Some(self.t.at_most(a?, b?, by))
    }

    fn learn_range(inout self, p: Program, m: Lists, u: Unit, block: u32, ins: Ins) {
        if ins.op != Op.Load && ins.op != Op.Store && ins.op != Op.Slice { return }
        // A view of a whole list has no range.
        if ins.op == Op.Slice && self.is_view(p, m, u, ins) { return }
        let (first, second) = self.range_goals(p, m, u, ins)
        for goal in [first, second][..] {
            match goal {
                Some(fact) => {
                    if fact.sum == terms.NOTHING { continue }
                    let reason = self.why.simple(Why.Index, block)
                    self.learn(fact, reason)
                    self.settle(p, block)
                }
                None => {}
            }
        }
    }

    // Whether a `Slice` only makes a view of all elements of a `List`.
    pub fn is_view(self, p: Program, m: Lists, u: Unit, ins: Ins) -> bool {
        m.number(u, ins.c) == NONE && m.number(u, ins.c + 1) == NONE && mir_types.kind_of(ins.b) != mir_types.CONST && p.kind(m.ty(u, m.place(u, mir_types.number_of(ins.b)).ty)) == Kind.Declared
    }

    // What a divisor has to be, where one of these is enough: above zero, which makes the division simpler, or not zero.
    pub fn divisor_goals(inout self, m: Lists, u: Unit, divisor: u32) -> (Option[Fact], Option[Fact]) {
        match self.number(m, u, divisor) {
            Some(by) => {
                if by.term == NONE { return (Some(if by.value < 0 { Fact(sum: terms.NOTHING, max: 0) } else { self.t.at_most(terms.plain(0), by, -1) }), None) }
                (Some(self.t.at_most(terms.plain(0), by, -1)), if self.t.is_signed(by.term) { Some(self.t.not_zero(by.term)) } else { None })
            }
            None => (None, None),
        }
    }

    fn learn_divisor(inout self, m: Lists, u: Unit, block: u32, ins: Ins) {
        let by = used.divisor(self.l, m, u, ins)
        if by == NONE { return }
        let (above, other) = self.divisor_goals(m, u, by)
        // A signed one may still be below zero.
        match if other.is_some() { other } else { above } {
            Some(fact) => {
                if fact.sum == terms.NOTHING { return }
                let reason = self.why.simple(Why.Index, block)
                self.learn(fact, reason)
            }
            None => {}
        }
    }

    // Forgets what the instruction changes.
    pub fn forget_changes(inout self) {
        for i in 0..self.l.changes.len() {
            let change = self.l.changes[checked i]
            if self.l.has(change.local, locals.IS_TRACKED) { self.now.forget(&self.t, &self.why, change) }
        }
    }

    // Says about `x`, which is `y` now, what is known about `y`. Only if `x` may be something else on another way: where they meet, both
    // have to say the same.
    fn copy_facts(inout self, x: u32, y: u32) {
        let swap = self.t.at_most(terms.just(y), terms.just(x), 0)
        self.next.clear()
        for i in 0..self.now.facts.len() {
            let of = self.now.facts[checked i]
            let factor = self.t.factor(of.sum, y)
            if factor == 0 { continue }
            if self.next.len() == state.MAX_SUMS { return }
            let fact = self.t.plus(Fact(sum: of.sum, max: of.max), -factor, swap)
            self.next.push((fact, of.reason))
        }
        self.learn_next()
    }

    pub fn learn_next(inout self) {
        for i in 0..self.next.len() {
            let (fact, reason) = self.next[checked i]
            self.learn(fact, reason)
        }
        self.next.clear()
    }

    // The lengths and `usize` fields in one value, which has the type `ty`, are those in another one.
    fn same_lengths(inout self, p: Program, to: u32, to_way: u32, from: u32, from_way: u32, ty: u32, block: u32) {
        if to != from && !self.l.has(to, locals.IS_SHARED) && !self.l.has(from, locals.IS_SHARED) { self.copy_lengths(p, to, to_way, from, from_way, ty, block) }
    }

    pub fn copy_lengths(inout self, p: Program, to: u32, to_way: u32, from: u32, from_way: u32, ty: u32, block: u32) {
        self.copy_parts(p, to, to_way, from, from_way, ty, block, false)
    }

    pub fn copy_parts(inout self, p: Program, to: u32, to_way: u32, from: u32, from_way: u32, ty: u32, block: u32, only_lens: bool) {
        if ty == check_types.STR || locals.has_len(p, ty) {
            let (x, y) = (self.t.term(terms.LEN, to, to_way), self.t.term(terms.LEN, from, from_way))
            let reason = self.assigned(block)
            return self.learn_equal(terms.just(x), terms.just(y), reason)
        }
        if p.kind(ty) != Kind.Tuple && (p.kind(ty) != Kind.Declared || !p.known.variants_of(ty).is_empty()) { return }
        self.inside.clear()
        for i in 0..self.now.facts.len() {
            let of = self.now.facts[checked i].sum
            if self.t.locals_of(of) & terms.bit_of(from) == 0 { continue }
            for part in self.t.parts_of(of) {
                let kind = self.t.kind(part.term)
                if (kind == terms.LEN || (!only_lens && kind == terms.FIELD)) && self.t.local(part.term) == from && self.t.starts_with(self.t.way(part.term), from_way) { state.add_term(self.t, part.term, &self.inside) }
            }
        }
        for i in 0..self.inside.len() {
            let y = self.inside[checked i]
            let way = self.t.moved(self.t.way(y), from_way, to_way)
            let x = self.t.term(self.t.kind(y), to, way)
            let reason = self.assigned(block)
            self.learn_equal(terms.just(x), terms.just(y), reason)
        }
    }

    // A number from before the local had a new value. If it was in that, it is gone.
    fn is_other(self, of: Number, local: u32) -> bool {
        of.term == NONE || self.t.local(of.term) != local
    }

    // The lengths in a place behind its new value.
    fn lengths(inout self, p: Program, m: Lists, u: Unit, to: u32, way: u32, block: u32, ins: Ins) {
        if ins.op == Op.Use {
            if mir_types.kind_of(ins.b) == mir_types.CONST { return self.constant_lengths(p, m, u, to, way, block, mir_types.number_of(ins.b)) }
            let from = m.place(u, mir_types.number_of(ins.b))
            let from_way = self.l.ways[checked from.path.to_usize()].whole
            if from_way != NONE { self.same_lengths(p, to, way, from.local, from_way, m.ty(u, from.ty), block) }
        }
        if ins.op == Op.Tuple || (ins.op == Op.Make && p.kind(m.ty(u, m.place(u, ins.a).ty)) == Kind.Declared) {
            if ins.op == Op.Make {
                let made_ty = m.ty(u, m.place(u, ins.a).ty)
                if p.checked_program.heads.pool.item(made_ty).row() == p.checked_program.heads.decls.std_item(names.ENUMERATE_ADAPTER) {
                    let args = m.list(u, ins.b)
                    if !args.is_empty() {
                        self.learn_both(self.place_len(p, m, u, ins.a), self.operand_len(p, m, u, args[checked 0]), block)
                    }
                }
            }
            for (i, operand) in m.list(u, ins.b).iter().enumerate() {
                if mir_types.kind_of(operand) == mir_types.CONST {
                    let number = mir_types.number_of(operand)
                    if m.ty(u, m.constant(u, number).ty) != check_types.USIZE { continue }
                    let field = self.t.step(way, i.wrapping_to_u32())
                    self.set_field(to, field, terms.plain(self.l.numbers[checked number.to_usize()]), block)
                    continue
                }
                let field = self.t.step(way, i.wrapping_to_u32())
                let from = m.place(u, mir_types.number_of(operand))
                let ty = m.ty(u, from.ty)
                if ty == check_types.USIZE {
                    match self.number(m, u, operand) {
                        Some(value) => { if self.is_other(value, to) { self.set_field(to, field, value, block) } }
                        None => {}
                    }
                    continue
                }
                let from_way = self.l.ways[checked from.path.to_usize()].whole
                if from_way != NONE { self.same_lengths(p, to, field, from.local, from_way, ty, block) }
            }
        }
        if ins.op != Op.Slice { return }
        if self.is_view(p, m, u, ins) {
            match self.operand_len(p, m, u, ins.b) {
                Some(len) => {
                    let reason = self.assigned(block)
                    let term = self.t.term(terms.LEN, to, way)
                    self.learn_equal(terms.just(term), len, reason)
                }
                None => {}
            }
            return
        }
        // The range is in the container, so nothing here wraps.
        let (first, last) = (m.number(u, ins.c), m.number(u, ins.c + 1))
        let start = if first == NONE { Some(terms.plain(0)) } else { self.number(m, u, first) }
        let end = if last == NONE { self.operand_len(p, m, u, ins.b) } else { self.number(m, u, last) }
        match (start, end) {
            (Some(start), Some(end)) => {
                if !self.is_other(start, to) || !self.is_other(end, to) { return }
                // `len + start - end` is zero.
                let term = self.t.term(terms.LEN, to, way)
                let len = self.t.at_most(terms.just(term), end, 0)
                let more = self.t.at_most(start, terms.plain(0), 0)
                let sum = self.t.plus(len, 1, more)
                let back = self.t.plus(Fact(sum: terms.NOTHING, max: 0), -1, sum)
                let reason = self.assigned(block)
                self.learn(back, reason)
                self.learn(sum, reason)
            }
            _ => {}
        }
    }

    fn set_field(inout self, to: u32, way: u32, value: Number, block: u32) {
        let reason = self.assigned(block)
        let term = self.t.term(terms.FIELD, to, way)
        self.learn_equal(terms.just(term), value, reason)
    }

    fn constant_lengths(inout self, p: Program, m: Lists, u: Unit, to: u32, way: u32, block: u32, number: u32) {
        let of = m.constant(u, number)
        if self.l.kinds[checked number.to_usize()] == locals.IS_TEXT {
            let reason = self.assigned(block)
            let term = self.t.term(terms.LEN, to, way)
            return self.learn_equal(terms.just(term), terms.plain(self.l.numbers[checked number.to_usize()]), reason)
        }
        let kind = p.kind(m.ty(u, of.ty))
        if kind != Kind.Tuple && (kind != Kind.Declared || !p.known.variants_of(m.ty(u, of.ty)).is_empty()) { return }
        if of.kind == ConstKind.Make {
            for (i, part) in m.list(u, of.low.wrapping_to_u32()).iter().enumerate() {
                let at = mir_types.number_of(part)
                if m.ty(u, m.constant(u, at).ty) != check_types.USIZE { continue }
                let field = self.t.step(way, i.wrapping_to_u32())
                self.set_field(to, field, terms.plain(self.l.numbers[checked at.to_usize()]), block)
            }
        }
        if of.kind != ConstKind.Value { return }
        let id = of.low.wrapping_to_u32()
        let item = p.checked_program.heads.pool.item(id)
        if item.kind != Kind.TupleValue && item.kind != Kind.TypeValue { return }
        for (i, part) in p.checked_program.heads.pool.list(item).iter().enumerate() {
            let value = p.checked_program.heads.pool.item(part)
            if (value.kind != Kind.SmallInt && value.kind != Kind.BigInt) || value.a != check_types.USIZE { continue }
            let field = self.t.step(way, i.wrapping_to_u32())
            self.set_field(to, field, terms.plain(locals.pool_value(p, part).1), block)
        }
    }
}

// Whether the operand is the place.
fn is_place(operand: u32, place: u32) -> bool {
    mir_types.kind_of(operand) != mir_types.CONST && mir_types.number_of(operand) == place
}
