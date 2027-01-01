// Expressions that the program writes more than once, as `if i + 1 < xs.len() { xs[i + 1] }` does. Each time it is computed into another
// temporary value. As long as nothing in it changed, they are the same number, whether or not it wrapped.

use check.body.check_exprs
use mir.mir_types
use mir.mir_types.Lists
use mir.mir_types.Numbers
use mir.mir_types.Op
use mir.mir_types.Unit
use parse.tree.NONE
use prove.locals
use prove.locals.IS_USED
use prove.prove_places
use prove.proofs.Why
use prove.prover.Prover
use prove.state.Same
use prove.terms
use prove.terms.Number

// Expressions with more steps than this in each other are not looked for.
comptime let MAX_DEPTH: u32 = 6

// What an expression looks like in the source has a number: 0 for each other one. Only `State.same` says if two have the same value.
pub type Looks {
    // The parts of numbers and of operations, and pairs of them.
    values: Numbers,
    kinds: Numbers,
    pairs: Numbers,
    // The two highest bits say which of these it is.
    all: Numbers,
    // By look: marks, and how many locals hold it.
    marks: List[u32],
    counts: List[u32],
    // By local: the instruction that gives it its value, or one of these.
    from: List[u32],
    // By local: its look if that is an operation, or `NONE`.
    pub group: List[u32],
    // The locals with one that another one has too.
    pub members: List[u32],
    todo: List[u32],
}

comptime let NOWHERE: u32 = 0xFFFF_FFFF
comptime let MANY: u32 = 0xFFFF_FFFE

comptime let A_VALUE: u64 = 0
comptime let A_LOCAL: u64 = 1
comptime let A_LENGTH: u64 = 2
comptime let AN_OPERATION: u64 = 3

// The marks: something compares it or a larger one with it, an access needs one, and one is used.
comptime let IS_COMPARED: u32 = 1
comptime let IS_NEEDED: u32 = 2
comptime let IS_ACTIVE: u32 = 4

impl Looks {
    pub fn new() -> Looks {
        Looks(values: Numbers.new(), kinds: Numbers.new(), pairs: Numbers.new(), all: Numbers.new(), marks: List.new(), counts: List.new(), from: List.new(), group: List.new(), members: List.new(), todo: List.new())
    }

    pub fn clear(inout self) {
        self.values.clear()
        self.kinds.clear()
        self.pairs.clear()
        self.all.clear()
        self.marks.clear()
        self.counts.clear()
        self.from.clear()
        self.group.clear()
        self.members.clear()
    }

    fn look(inout self, kind: u64, number: u64) -> u32 {
        let (found, is_new) = self.all.number(kind << 62u64 | number)
        if is_new {
            self.marks.push(0)
            self.counts.push(0)
        }
        found
    }

    fn value(inout self, of: i128) -> u32 {
        let low = self.values.number(of.wrapping_to_u64()).0
        self.look(A_VALUE, low.to_u64() << 1u64 | (if of < 0 { 1u64 } else { 0 }))
    }

    fn is_operation(self, look: u32) -> bool {
        self.all.key(look) >> 62u64 == AN_OPERATION
    }

    // Marks the looks in `todo` and all operations in them.
    fn mark_parts(inout self, mark: u32) {
        while self.todo.len() > 0 {
            let look = self.todo.pop().unwrap()
            if !self.is_operation(look) || self.marks[checked look.to_usize()] & mark != 0 { continue }
            self.marks[checked look.to_usize()] |= mark
            let pair = self.pairs.key(self.all.key(look).wrapping_to_u32())
            self.todo.push((pair >> 32u64).wrapping_to_u32())
            self.todo.push(pair.wrapping_to_u32())
        }
    }
}

impl Prover {
    // The groups of locals that hold the same expression, where one is in a comparison, and one in an access, which are the locals that are
    // used so far.
    pub fn find_repeats(inout self, m: Lists, u: Unit) {
        self.r.clear()
        for i in 0..u.locals.count {
            self.r.from.push(if i > 0 && i <= u.params { MANY } else { NOWHERE })
            self.r.group.push(NONE)
        }
        for i in 0..u.ins.count {
            let to = prove_places.result(m.instruction(u, i))
            if to == NONE { continue }
            let place = m.place(u, to)
            let at = place.local.to_usize()
            self.r.from[checked at] = if self.r.from[checked at] == NOWHERE && place.path == 0 { i } else { MANY }
        }
        var count = 0usize
        for i in 0..u.locals.count {
            if self.r.from[checked i.to_usize()] >= MANY || !locals.has_range(self.l.types[checked i.to_usize()]) { continue }
            let look = self.look_of(m, u, i, 0)
            if look == NONE || !self.r.is_operation(look) { continue }
            self.r.group[checked i.to_usize()] = look
            self.r.counts[checked look.to_usize()] += 1
            count += 1
        }
        if count >= 2 {
            self.r.todo.clear()
            for i in 0..u.ins.count {
                let ins = m.instruction(u, i)
                if !prove_places.is_comparison(ins.op) { continue }
                for operand in [ins.b, ins.c][..] {
                    let local = prove_places.whole(m, u, operand)
                    if local != NONE && self.r.group[checked local.to_usize()] != NONE { self.r.todo.push(self.r.group[checked local.to_usize()]) }
                }
            }
            self.r.mark_parts(IS_COMPARED)
            for i in 0..u.locals.count { if self.l.has(i, IS_USED) && self.r.group[checked i.to_usize()] != NONE { self.r.todo.push(self.r.group[checked i.to_usize()]) } }
            self.r.mark_parts(IS_NEEDED)
        }
        for i in 0..u.locals.count {
            let look = self.r.group[checked i.to_usize()]
            if look == NONE { continue }
            if count >= 2 && self.r.counts[checked look.to_usize()] > 1 && self.r.marks[checked look.to_usize()] & (IS_COMPARED | IS_NEEDED) == IS_COMPARED | IS_NEEDED { self.r.members.push(i) } else { self.r.group[checked i.to_usize()] = NONE }
        }
    }

    // If one of a group is used, all are. True if that is new for any.
    pub fn use_groups(inout self) -> bool {
        for local in self.r.members { if self.l.has(local, IS_USED) { self.r.marks[checked self.r.group[checked local.to_usize()].to_usize()] |= IS_ACTIVE } }
        var is_new = false
        for local in self.r.members {
            if self.r.marks[checked self.r.group[checked local.to_usize()].to_usize()] & IS_ACTIVE != 0 && self.l.mark(local, IS_USED | locals.IS_REPEATED) { is_new = true }
        }
        is_new
    }

    // The value of a number in the program, or of a local that always has it.
    fn literal(self, m: Lists, u: Unit, operand: u32) -> Option[i128] {
        if mir_types.kind_of(operand) == mir_types.CONST {
            let at = mir_types.number_of(operand).to_usize()
            return if self.l.kinds[checked at] == locals.IS_NUMBER { Some(self.l.numbers[checked at]) } else { None }
        }
        let local = prove_places.whole(m, u, operand)
        if local != NONE && self.l.has(local, locals.IS_CONSTANT) { Some(self.l.constants[checked local.to_usize()]) } else { None }
    }

    fn look_at_operand(inout self, m: Lists, u: Unit, operand: u32, depth: u32) -> u32 {
        match self.literal(m, u, operand) {
            Some(value) => return self.r.value(value),
            None => {}
        }
        let local = prove_places.whole(m, u, operand)
        if local == NONE { NONE } else { self.look_of(m, u, local, depth + 1) }
    }

    fn operation(inout self, m: Lists, u: Unit, local: u32, op: Op, a: u32, b: u32, depth: u32) -> u32 {
        let first = self.look_at_operand(m, u, a, depth)
        if first == NONE { return NONE }
        let second = if b == NONE { self.r.value(0) } else { self.look_at_operand(m, u, b, depth) }
        if second == NONE { return NONE }
        let kind = self.r.kinds.number(number_of(op) << 32u64 | self.l.types[checked local.to_usize()].to_u64()).0
        let pair = self.r.pairs.number(first.to_u64() << 32u64 | second.to_u64()).0
        self.r.look(AN_OPERATION, kind.to_u64() << 32u64 | pair.to_u64())
    }

    fn look_of(inout self, m: Lists, u: Unit, local: u32, depth: u32) -> u32 {
        if depth > MAX_DEPTH { return NONE }
        var found = NONE
        let from = self.r.from[checked local.to_usize()]
        if from < MANY {
            let ins = m.instruction(u, from)
            if is_arithmetic(ins.op) { found = self.operation(m, u, local, ins.op, ins.b, ins.c, depth) }
            if ins.op == Op.Use { found = self.look_at_operand(m, u, ins.b, depth) }
            if prove_places.is_cast(ins.op) {
                let at = mir_types.number_of(ins.b)
                if check_exprs.is_int(m.ty(u, if mir_types.kind_of(ins.b) == mir_types.CONST { m.constant(u, at).ty } else { m.place(u, at).ty })) { found = self.operation(m, u, local, Op.Use, ins.b, NONE, depth) }
            }
            if ins.op == Op.Len {
                let of = m.place(u, ins.b)
                let way = self.l.ways[checked of.path.to_usize()].whole
                if way != NONE {
                    let term = self.t.term(terms.LEN, of.local, way)
                    found = self.r.look(A_LENGTH, term.to_u64())
                }
            }
            if ins.op == Op.Call || ins.op == Op.CallBuiltin {
                let all = m.list(u, prove_places.arguments(ins))
                let op = if ins.op == Op.Call && all.len() == 2 { self.l.promises[checked ins.b.to_usize()].op } else { Op.Use }
                if op != Op.Use { found = self.operation(m, u, local, op, all[checked 0], all[checked 1], depth) } else {
                    let (len, is_empty) = self.measured(m, u, ins)
                    if len != NONE && !is_empty { found = self.r.look(A_LENGTH, len.to_u64()) }
                }
            }
        }
        if found == NONE { self.r.look(A_LOCAL, local.to_u64()) } else { found }
    }

    // `local`, if it is one of a group, got the value `a op b`, or `a` as another type if the operator is `Use`. If another one of the group
    // still has it, both are the same.
    pub fn repeated(inout self, m: Lists, u: Unit, block: u32, local: u32, op: Op, a: u32, b: u32) {
        if !self.l.has(local, locals.IS_REPEATED) { return }
        let x = self.local_term(local)
        if x == NONE { return }
        let left = match self.number(m, u, a) {
            Some(of) => of,
            None => return,
        }
        var right = terms.plain(0)
        if b != NONE {
            // The number of bits may have another type.
            match self.literal(m, u, b) {
                Some(value) => { right = terms.plain(value) }
                None => match self.number(m, u, b) {
                    Some(of) => { right = of }
                    None => return,
                },
            }
        }
        let new = Same(term: x, op: op, ty: self.l.types[checked local.to_usize()], a: self.first_of(left), b: self.first_of(right))
        var same = NONE
        for of in self.now.same { if same == NONE && of.term != x && of.op == new.op && of.ty == new.ty && of.a == new.a && of.b == new.b { same = of.term } }
        if same != NONE {
            let reason = self.why.simple(Why.Assign, block)
            self.learn_equal(terms.just(x), terms.just(same), reason)
        }
        self.now.set_same(self.t, new)
    }

    // The one that stands for all numbers that are known to be equal to this one: a length, or the first local.
    fn first_of(inout self, of: Number) -> Number {
        if of.term == NONE || !self.t.is_value(of.term) || !self.l.has(self.t.local(of.term), locals.IS_UNNAMED) { return of }
        var best = of.term
        for i in 0..self.now.facts.len() {
            let fact = self.now.facts[checked i]
            if fact.max != 0 || self.t.parts_of(fact.sum).len() != 2 || self.t.factor(fact.sum, of.term) != 1 { continue }
            var other = NONE
            for part in self.t.parts_of(fact.sum) { if part.factor == -1 { other = part.term } }
            if other == NONE { continue }
            let back = self.t.at_most(terms.just(other), terms.just(of.term), 0)
            if !self.now.has(self.t, back) { continue }
            let (is_local, was_local) = (self.t.is_value(other), self.t.is_value(best))
            if (was_local && !is_local) || (was_local == is_local && self.t.compare_terms(other, best) < 0) { best = other }
        }
        terms.just(best)
    }
}

// 0 if it is none of these.
fn number_of(op: Op) -> u64 {
    match op {
        Op.Add => 1,
        Op.Sub => 2,
        Op.Mul => 3,
        Op.Div => 4,
        Op.Rem => 5,
        Op.Shl => 6,
        Op.Shr => 7,
        Op.BitAnd => 8,
        _ => 0,
    }
}

pub fn is_arithmetic(op: Op) -> bool { number_of(op) != 0 }
