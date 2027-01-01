// Copies of nests of loops without checks of indices.
//
//     if !(n == 0 || m == 0) && (n - 1) * m + (m - 1) < xs.len() { the nest, where no index is checked } else { the nest as it was }
//
// The nest as it was stops at the very element that is not there. A copy is made of an outermost loop with a counter only, and behind the errors: an
// index that is left has `checked`, or is in std. Nothing is taken away here: the unit with the copies is
// proven and checked again, and `marks` takes away what that shows. What it has to believe is that `guard` computes the largest values.

use check.ty.check_types
use finish.draft.Draft
use mir.mir_types
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.lower_program.Program
use mir.summaries.Summaries
use parse.tree.NONE
use prove.locals
use prove.nests.block_of
use prove.nests.Counter
use prove.nests.Kind
use prove.prove_places
use prove.prover.GoalKind
use prove.prover.Prover

// The largest value of the expression has to be below the length of the list.
@derive(Copy)
type Guard {
    local: u32,
    path: u32,
    ty: u32,
    index: u32,
}

@derive(Copy)
type Plan {
    header: u32,
    loops: mir_types.Range,
    guards: mir_types.Range,
}

pub type Copies {
    plans: List[Plan],
    // The first blocks of loops with a counter that are in no other one of these.
    counted: List[u32],
    loops: List[Counter],
    guards: List[Guard],
    // For the unit that has them: the first block of each copy without checks, and where its largest values are.
    pub made: List[(u32, mir_types.Range)],
    pub largest: List[(u32, u32)],
    // While code is written: the value of each variable in the last round, and whether all is right so far.
    last: List[(u32, u32)],
    holds: u32,
    needed: List[u32],
}

// A nest with more instructions is not copied, which limits the size of the code.
comptime let MAX_SIZE: u32 = 384

impl Copies {
    pub fn new() -> Copies {
        Copies(plans: List.new(), counted: List.new(), loops: List.new(), guards: List.new(), made: List.new(), largest: List.new(), last: List.new(), holds: NONE, needed: List.new())
    }

    // Which nests of the unit get a copy. `prover` has just proven it.
    pub fn plan(inout self, p: Program, m: Lists, u: Unit, s: Summaries, inout prover: Prover) -> bool {
        self.plans.clear()
        self.counted.clear()
        self.loops.clear()
        self.guards.clear()
        self.made.clear()
        self.largest.clear()
        var has_parents = false
        for header in 0..u.blocks.count {
            let block = m.block(u, header)
            if block.in_loop != header || self.counted.iter().any(fn(outer) => prover.o.is_in(m, u, header, outer)) || !has_checks(m, u, prover, header) { continue }
            if !has_parents { prover.n.find_parents(m, u) }
            has_parents = true
            self.plan_nest(p, m, u, s, &prover, header)
        }
        !self.plans.is_empty()
    }

    fn plan_nest(inout self, p: Program, m: Lists, u: Unit, s: Summaries, inout prover: Prover, header: u32) {
        prover.n.blocks.clear()
        var size = 0u32
        for b in 0..u.blocks.count {
            let is_in = prover.o.is_in(m, u, b, header)
            prover.n.blocks.push(is_in)
            if is_in { size += m.block(u, b).end - m.block(u, b).first }
        }
        prover.look_at_nest(p, m, u, s)
        // The first one is the outermost, if it can be followed.
        if prover.n.loops.is_empty() || prover.n.loops[0].header != header { return }
        self.counted.push(header)
        if size > MAX_SIZE || is_rest(m, u, prover.n.loops[0].local) { return }
        let first = self.guards.len()
        for i in 0..prover.goals.len() {
            let goal = prover.goals[checked i]
            if goal.kind != GoalKind.Index || goal.is_proven { continue }
            let block = block_of(m, u, goal.ins)
            if !prover.n.blocks[checked block.to_usize()] || !is_followed(m, u, prover, block) { continue }
            let (local, path) = prove_places.with_index(m, u, goal.ins, goal.number)
            let step = m.path(u, path)
            // An array has no length that something has to look at.
            let ty = locals.type_behind(p, m, u, step.before, prover.l.types[checked local.to_usize()])
            let len = prover.len_term(local, prover.l.ways[checked step.before.to_usize()].whole)
            if len == NONE || !locals.has_len(p, ty) || prover.n.changes.iter().any(fn(of) => of.affects(prover.t, len)) { continue }
            let index = prover.index_expr(m, u, step.number, goal.ins, 0)
            if index == NONE || self.guards[checked first..].iter().any(fn(of) => of.local == local && of.path == step.before && of.index == index) { continue }
            self.guards.push(Guard(local: local, path: step.before, ty: ty, index: index))
        }
        if self.guards.len() == first { return }
        // Only the last rounds of loops that an index depends on have to be known.
        self.needed.clear()
        self.needed.push(prover.n.loops[checked 0].local)
        for i in first..self.guards.len() { self.need(prover, self.guards[checked i].index) }
        for i in 0..prover.n.loops.len() {
            let of = prover.n.loops[checked prover.n.loops.len() - 1 - i]
            if self.needed.iter().any(fn(local) => local == of.local) { self.need(prover, of.most) }
        }
        let loops = self.loops.len()
        for of in prover.n.loops { if self.needed.iter().any(fn(local) => local == of.local) { self.loops.push(move of) } }
        self.plans.push(Plan(header: header, loops: mir_types.range_of(loops, self.loops.len()), guards: mir_types.range_of(first, self.guards.len())))
    }

    // The variables in the expression.
    fn need(inout self, prover: Prover, expr: u32) {
        let of = prover.n.exprs[checked expr.to_usize()]
        if of.kind == Kind.Counter { self.needed.push(of.a.wrapping_to_u32()) }
        if of.kind != Kind.Sum && of.kind != Kind.Product { return }
        self.need(prover, of.a.wrapping_to_u32())
        self.need(prover, of.b)
    }

    // Writes the copies. `d` has the unit.
    pub fn write(inout self, m: Lists, u: Unit, prover: Prover, inout d: Draft) {
        for plan in self.plans.clone().into_iter() {
            for b in 0..u.blocks.count.to_usize() { d.inside[checked b] = prover.o.is_in(m, u, b.wrapping_to_u32(), plan.header) }
            let slow = d.copy_blocks(plan.header)
            // All that led to the nest leads to the question now.
            d.node = m.instruction(u, m.block(u, plan.header).first).node
            let guard = d.new_block()
            d.lead_to(plan.header, guard)
            self.guard(prover, plan, &d, slow)
        }
    }

    // Whether each loop has a round and no index is too large. An expression is computed in 128 bits, where no step of it can wrap around as
    // long as both sides have 64.
    fn guard(inout self, prover: Prover, plan: Plan, inout d: Draft, slow: u32) {
        self.last.clear()
        self.holds = NONE
        for i in plan.loops.first..plan.loops.first + plan.loops.count {
            let of = self.loops[checked i.to_usize()]
            let (end, _) = self.most(prover, of.most, &d)
            let one = d.number(check_types.U128, 1)
            let has_round = d.make(Op.LessEq, check_types.BOOL, one, end)
            self.also(has_round, &d)
            let last = d.make(Op.Sub, check_types.U128, end, one)
            self.last.push((of.local, last))
        }
        let first = self.largest.len()
        for i in plan.guards.first..plan.guards.first + plan.guards.count {
            let of = self.guards[checked i.to_usize()]
            let (wide, _) = self.most(prover, of.index, &d)
            let limit = d.number(check_types.U128, 0xFFFF_FFFF_FFFF_FFFF)
            let fits = d.make(Op.LessEq, check_types.BOOL, wide, limit)
            self.also(fits, &d)
            // In a local of its own, for the proofs to name.
            let most = d.make(Op.WrappingCast, check_types.USIZE, wide, NONE)
            let list = d.place(of.local, of.path, of.ty)
            let len = d.make(Op.Len, check_types.USIZE, list, NONE)
            let is_below = d.make(Op.Less, check_types.BOOL, most, len)
            self.also(is_below, &d)
            self.largest.push((of.index, d.local_of(most)))
        }
        d.end(Op.Switch, self.holds, plan.header, slow)
        self.made.push((plan.header, mir_types.range_of(first, self.largest.len())))
    }

    fn also(inout self, holds: u32, inout d: Draft) {
        self.holds = if self.holds == NONE { holds } else { d.make(Op.BitAnd, check_types.BOOL, self.holds, holds) }
    }

    // The largest value of the expression, and how many bits it can have.
    fn most(inout self, prover: Prover, expr: u32, inout d: Draft) -> (u32, u32) {
        let of = prover.n.exprs[checked expr.to_usize()]
        match of.kind {
            Kind.Number => (d.number(check_types.U128, of.a), 64u32),
            Kind.Fixed => {
                let local = d.place(of.a.wrapping_to_u32(), 0, check_types.USIZE)
                (d.make(Op.Cast, check_types.U128, local, NONE), 64u32)
            }
            Kind.Counter => {
                var last = NONE
                for known in self.last { if known.0.to_u64() == of.a { last = known.1 } }
                assert(last != NONE)
                (last, 64u32)
            }
            _ => {
                let is_sum = of.kind == Kind.Sum
                var (left, right) = (self.most(prover, of.a.wrapping_to_u32(), &d), self.most(prover, of.b, &d))
                let bits = if is_sum { (if left.1 > right.1 { left.1 } else { right.1 }) + 1 } else { left.1 + right.1 }
                if bits <= 128 { return (d.make(if is_sum { Op.Add } else { Op.Mul }, check_types.U128, left.0, right.0), bits) }
                self.narrow(&left, &d)
                self.narrow(&right, &d)
                (d.make(if is_sum { Op.Add } else { Op.Mul }, check_types.U128, left.0, right.0), if is_sum { 65u32 } else { 128u32 })
            }
        }
    }

    // Otherwise it is too large for any index, and the nest runs as it was.
    fn narrow(inout self, inout value: (u32, u32), inout d: Draft) {
        if value.1 <= 64 { return }
        let limit = d.number(check_types.U128, 0xFFFF_FFFF_FFFF_FFFF)
        let fits = d.make(Op.LessEq, check_types.BOOL, value.0, limit)
        self.also(fits, &d)
        value.1 = 64
    }
}

// Whether an index in the loop is checked when the program runs.
fn has_checks(m: Lists, u: Unit, prover: Prover, header: u32) -> bool {
    for goal in prover.goals { if goal.kind == GoalKind.Index && !goal.is_proven && prover.o.is_in(m, u, block_of(m, u, goal.ins), header) { return true } }
    false
}

// Whether the loop over the variable is the rest of a `vector for`. That has fewer rounds than there are lanes.
fn is_rest(m: Lists, u: Unit, counter: u32) -> bool {
    for i in 0..u.ins.count {
        let lanes = m.instruction(u, i)
        if lanes.op != Op.Lanes { continue }
        for k in 0..u.ins.count {
            let start = m.instruction(u, k)
            if start.op == Op.Use && m.place(u, start.a).path == 0 && m.place(u, start.a).local == counter && prove_places.whole(m, u, start.b) == m.place(u, lanes.a).local { return true }
        }
    }
    false
}

// Whether all loops around the block can be followed.
fn is_followed(m: Lists, u: Unit, prover: Prover, block: u32) -> bool {
    let header = m.block(u, block).in_loop
    prover.n.loops.iter().any(fn(of) => of.header == header)
}
