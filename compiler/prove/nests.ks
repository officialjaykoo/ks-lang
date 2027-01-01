// How large an index can get in a nest of loops.
//
//     for i in 0..n { for j in 0..m { sum += xs[checked i * m + j] } }
//
// No fact leads from `i * m + j` to the length, but it is largest in the last round of each loop. `finish.copies` puts a copy of such a nest
// behind one check of the largest indices. In that copy, an index is at most the number that was computed in front of the loop, and this is
// the fact that `learn_largest` adds. The search and the check of proofs both read it off the instructions of the nest that they look at, so a
// copy that is not what it should be proves nothing.

use check.ty.check_types
use mir.mir_types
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
use prove.state.Change
use prove.state.How
use prove.terms

@derive(Copy, Eq)
pub enum Kind {
    Number, // its bits
    // A local that does not change in the nest.
    Fixed, // local
    // The variable of a loop of the nest.
    Counter, // local
    // Of two expressions. No factor or summand is below zero, so the result grows with each of them.
    Sum, // left, right
    Product, // left, right
}

// Each one is there once, so two are the same if their numbers are.
@derive(Copy)
pub type Expr {
    pub kind: Kind,
    pub a: u64,
    pub b: u32,
}

// `for local in _..end`: only at its end does a round change the local, by 1, so it is below `end` in all blocks behind `body`, and
// `end - 1` in the last round.
@derive(Copy)
pub type Counter {
    pub local: u32,
    // The expression, and the operand.
    pub most: u32,
    pub end: u32,
    pub header: u32,
    pub body: u32,
}

// The nest is all that `entry` dominates.
@derive(Copy)
pub type Nest {
    pub entry: u32,
    pub largest: mir_types.Range,
}

pub type Nests {
    pub exprs: List[Expr],
    // Of the unit that is proven: its nests, and which local has the largest value of an expression.
    pub all: List[Nest],
    pub largest: List[(u32, u32)],
    // By block, the closest one that all ways to it go through.
    parents: List[u32],
    // The nest that is looked at: its blocks, the loops that can be followed, and what it changes. By local, the instruction that sets it,
    // `NONE`, or `OFTEN`. Then all of these.
    pub blocks: List[bool],
    pub loops: List[Counter],
    pub changes: List[Change],
    writes: List[u32],
    sets: List[(u32, u32)],
    // Which one of `all` that is.
    now: u32,
}

comptime let OFTEN: u32 = NONE - 1
comptime let MAX_DEPTH: usize = 12

impl Nests {
    pub fn new() -> Nests {
        Nests(exprs: List.new(), all: List.new(), largest: List.new(), parents: List.new(), blocks: List.new(), loops: List.new(), changes: List.new(), writes: List.new(), sets: List.new(), now: NONE)
    }

    pub fn clear(inout self) {
        self.exprs.clear()
        self.all.clear()
        self.largest.clear()
        self.now = NONE
    }

    fn expr(inout self, kind: Kind, a: u64, b: u32) -> u32 {
        for (i, of) in self.exprs.iter().enumerate() { if of.kind == kind && of.a == a && of.b == b { return i.wrapping_to_u32() } }
        self.exprs.push(Expr(kind: kind, a: a, b: b))
        self.exprs.len().wrapping_to_u32() - 1
    }

    // Cooper, Harvey, Kennedy: "A Simple, Fast Dominance Algorithm".
    pub fn find_parents(inout self, m: Lists, u: Unit) {
        self.parents.clear()
        for _ in 0..u.blocks.count { self.parents.push(NONE) }
        self.parents[checked 0] = 0
        var goes_on = true
        while goes_on {
            goes_on = false
            for b in 1..u.blocks.count {
                let of = m.block(u, b)
                var meet = NONE
                for k in 0..of.pred_count {
                    var at = m.pred(u, of, k)
                    if self.parents[checked at.to_usize()] == NONE { continue }
                    if meet == NONE {
                        meet = at
                        continue
                    }
                    while at != meet { if at > meet { at = self.parents[checked at.to_usize()] } else { meet = self.parents[checked meet.to_usize()] } }
                }
                if self.parents[checked b.to_usize()] == meet { continue }
                self.parents[checked b.to_usize()] = meet
                goes_on = true
            }
        }
    }

    // Whether all ways to `b` go through `a`.
    pub fn dominates(self, a: u32, b: u32) -> bool {
        var at = b
        while at > a { at = self.parents[checked at.to_usize()] }
        at == a
    }
}

pub fn block_of(m: Lists, u: Unit, at: u32) -> u32 {
    var (low, high) = (0u32, u.blocks.count)
    while low + 1 < high {
        let middle = low + (high - low) / 2
        if m.block(u, middle).first <= at { low = middle } else { high = middle }
    }
    low
}

impl Prover {
    // What the blocks in `n.blocks` change, and their loops.
    pub fn look_at_nest(inout self, p: Program, m: Lists, u: Unit, s: Summaries) {
        self.n.changes.clear()
        self.n.writes.clear()
        self.n.sets.clear()
        for _ in 0..u.locals.count { self.n.writes.push(NONE) }
        for b in 0..u.blocks.count {
            if !self.n.blocks[checked b.to_usize()] { continue }
            for i in m.block(u, b).first..m.block(u, b).end {
                self.l.find_changes(p, m, u, s, m.instruction(u, i), &self.t)
                for k in 0..self.l.changes.len() {
                    let change = self.l.changes[k]
                    self.n.changes.push(change.clone())
                    if change.how != How.Whole { continue }
                    let at = change.local.to_usize()
                    self.n.writes[checked at] = if self.n.writes[checked at] == NONE { i } else { OFTEN }
                    self.n.sets.push((change.local, i))
                }
            }
        }
        self.n.loops.clear()
        for b in 0..u.blocks.count {
            if self.n.blocks[checked b.to_usize()] && m.block(u, b).in_loop == b { self.find_counter(m, u, b) }
        }
    }

    // Adds the loop to `n.loops` if it and all around it can be followed.
    fn find_counter(inout self, m: Lists, u: Unit, header: u32) {
        let block = m.block(u, header)
        if block.around != NONE && self.n.blocks[checked block.around.to_usize()] && !self.n.loops.iter().any(fn(of) => of.header == block.around) { return }
        if block.end != block.first + 2 { return }
        let (test, last) = (m.instruction(u, block.first), m.instruction(u, block.first + 1))
        if test.op != Op.Less || last.op != Op.Switch || mir_types.number_of(last.a) != test.a || !self.o.is_in(m, u, last.b, header) || self.o.is_in(m, u, last.c, header) { return }
        let local = prove_places.whole(m, u, test.b)
        if local == NONE || self.l.types[checked local.to_usize()] != check_types.USIZE || self.l.has(local, locals.IS_SHARED) || m.local(u, local).flags & mir_types.IS_LENT != 0 { return }
        var step = NONE
        for i in 0..self.n.sets.len() {
            let (of, at) = self.n.sets[i]
            if of != local || !self.o.is_in(m, u, block_of(m, u, at), header) { continue }
            if step != NONE { return }
            step = at
        }
        if step == NONE { return }
        let (sum, end) = (m.instruction(u, step), m.instruction(u, step + 1))
        if sum.op != Op.Add || prove_places.whole(m, u, sum.b) != local || !self.is_one(sum.c) || end.op != Op.Goto || end.a != header { return }
        let most = self.operand_expr(m, u, test.c, block.first, 0)
        if most != NONE { self.n.loops.push(Counter(local: local, most: most, end: test.c, header: header, body: last.b)) }
    }

    fn is_one(self, operand: u32) -> bool {
        let number = mir_types.number_of(operand).to_usize()
        mir_types.kind_of(operand) == mir_types.CONST && self.l.kinds[checked number] == locals.IS_NUMBER && self.l.numbers[checked number] == 1
    }

    // The value that a local has in front of the instruction, from the variables of the loops and what does not change in the nest, or `NONE`.
    // The one instruction that sets a local is in front of all that read it, in the loops whose variables it reads, so it runs again in each
    // round of these.
    pub fn index_expr(inout self, m: Lists, u: Unit, local: u32, at: u32, depth: usize) -> u32 {
        if depth > MAX_DEPTH || self.l.types[checked local.to_usize()] != check_types.USIZE || self.l.has(local, locals.IS_SHARED) || m.local(u, local).flags & mir_types.IS_LENT != 0 { return NONE }
        if self.l.has(local, locals.IS_CONSTANT) { return self.n.expr(Kind.Number, self.l.constants[checked local.to_usize()].wrapping_to_u64(), 0) }
        let block = block_of(m, u, at)
        for i in 0..self.n.loops.len() { if self.n.loops[checked i].local == local && self.n.dominates(self.n.loops[checked i].body, block) { return self.n.expr(Kind.Counter, local.to_u64(), 0) } }
        let write = self.n.writes[checked local.to_usize()]
        if write == NONE { return self.n.expr(Kind.Fixed, local.to_u64(), 0) }
        if write == OFTEN { return NONE }
        let of = block_of(m, u, write)
        if !(if of == block { write < at } else { self.n.dominates(of, block) }) { return NONE }
        let ins = m.instruction(u, write)
        if prove_places.whole(m, u, mir_types.COPY | ins.a) != local { return NONE }
        if ins.op == Op.Use { return self.operand_expr(m, u, ins.b, write, depth + 1) }
        if ins.op != Op.Add && ins.op != Op.Mul { return NONE }
        let left = self.operand_expr(m, u, ins.b, write, depth + 1)
        if left == NONE { return NONE }
        let right = self.operand_expr(m, u, ins.c, write, depth + 1)
        if right == NONE { NONE } else { self.n.expr(if ins.op == Op.Add { Kind.Sum } else { Kind.Product }, left.to_u64(), right) }
    }

    pub fn operand_expr(inout self, m: Lists, u: Unit, operand: u32, at: u32, depth: usize) -> u32 {
        if mir_types.kind_of(operand) == mir_types.CONST {
            let number = mir_types.number_of(operand).to_usize()
            return if self.l.kinds[checked number] == locals.IS_NUMBER && self.l.numbers[checked number] >= 0 { self.n.expr(Kind.Number, self.l.numbers[checked number].wrapping_to_u64(), 0) } else { NONE }
        }
        let local = prove_places.whole(m, u, operand)
        if local == NONE { NONE } else { self.index_expr(m, u, local, at, depth) }
    }

    // In a nest, the index is not above the largest value that was computed for the same expression.
    pub fn learn_largest(inout self, p: Program, m: Lists, u: Unit, s: Summaries, index: u32, at: u32) {
        if self.n.all.is_empty() { return }
        let block = block_of(m, u, at)
        for i in 0..self.n.all.len() {
            let nest = self.n.all[checked i]
            if !self.n.dominates(nest.entry, block) { continue }
            if self.n.now != i.wrapping_to_u32() {
                self.n.now = i.wrapping_to_u32()
                self.n.blocks.clear()
                for b in 0..u.blocks.count { self.n.blocks.push(self.n.dominates(nest.entry, b)) }
                self.look_at_nest(p, m, u, s)
            }
            let expr = self.index_expr(m, u, index, at, 0)
            for k in nest.largest.first..nest.largest.first + nest.largest.count {
                let (of, most) = self.n.largest[checked k.to_usize()]
                if of != expr || expr == NONE { continue }
                let (x, y) = (self.t.term(terms.VALUE, index, 0), self.t.term(terms.VALUE, most, 0))
                let fact = self.t.at_most(terms.just(x), terms.just(y), 0)
                let reason = self.why.simple(Why.Nest, block)
                self.learn(fact, reason)
            }
            return
        }
    }
}
