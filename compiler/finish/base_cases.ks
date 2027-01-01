// The base case of a recursion, where the function calls itself.
//
//     fn f(x) { if base(x) { leaf } else { … f(y) … } }     becomes     … if base(y) { leaf } else { f(y) } …
//
// No compiler inlines a function into itself, so each leaf costs a call: more than half of all calls in a walk of a binary tree. The tests run
// once more in the call that is left, so they may only read. To inline all of the function once is not the same: a recursion by two may still
// end in a call.
//
// The gain is that the work of the leaves joins the work around the calls. So a test reads memory, or the base case writes some. Without that,
// one more branch costs more than a call: `fib` took 1.4 times as long. In a large function a call is a small part of the work.
//
// LLVM turns `1 + f(a) + f(b)` into a loop with a sum, where only `f(a)` is a call. It does not see that behind a base case: a walk of a tree
// then took 1.09 times as long. So such a function stays as it is, and the pass `base_cases.cpp` does its base case after LLVM made the loop.
//
// This comes last, when all checks are decided. What was proven for all parameters of the function also holds for those of the call.

use base.names
use check.decl.heads.Sources
use check.body.raw.Effect
use check.ty.check_types.Kind
use finish.draft.Draft
use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Local
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.known
use mir.lower_program.Program
use mir.summaries
use mir.summaries.Summaries
use parse.tree.NONE
use prove.prove_places

// How many instructions the function may have, the tests, these with the base case, and all copies in one function. A call counts as what the
// callee has, as LLVM inlines that.
comptime let MAX_FUNCTION: u32 = 120
comptime let MAX_TESTS: u32 = 24
comptime let MAX_BASE: u32 = 80
comptime let MAX_ADDED: u32 = 300

pub type BaseCases {
    // The blocks that end with a call of the function itself.
    pub calls: List[u32],
    // By block: from here it may call itself.
    recursive: List[bool],
    // The tests, and then what may run where no call follows.
    tests: List[u32],
    base: List[u32],
    // The recursion starts at the way from the last test to `rest`.
    rest: u32,
}

impl BaseCases {
    pub fn new() -> BaseCases {
        BaseCases(calls: List.new(), recursive: List.new(), tests: List.new(), base: List.new(), rest: NONE)
    }

    // Whether the unit has a base case that is worth it.
    pub fn plan(inout self, p: Program, s: Sources, m: Lists, u: Unit, units: List[Unit], number: u32, sums: Summaries) -> bool {
        self.calls.clear()
        if u.body == NONE || u.inner != NONE || u.ins.count > MAX_FUNCTION || p.kind(u.item) != Kind.FnItem { return false }
        for i in 0..u.blocks.count {
            let ins = m.instruction(u, m.block(u, i).end - 1)
            if ins.op == Op.Call && m.function(u, ins.b) == u.item { self.calls.push(i) }
        }
        if self.calls.is_empty() || sums.does(number, NONE, summaries.WAITS | summaries.STARTS) { return false }
        for i in 0..u.params {
            let local = m.local(u, i + 1)
            if local.flags & mir_types.IS_MOVE != 0 && p.has(m.ty(u, local.ty), known.DROPS) { return false }
        }
        let row = p.checked_program.bodies.bodies[checked u.body.to_usize()].row
        for name in [names.COLD, names.NOINLINE][..] { if p.checked_program.heads.has_attribute(s, row, name) { return false } }
        if self.calls.iter().any(fn(block) => adds_up(p, m, u, block)) { return false }
        self.find_recursive(m, u)
        let size = self.find_shape(p, m, u, units, sums)
        size != 0 && size * self.calls.len().wrapping_to_u32() <= MAX_ADDED
    }

    fn find_recursive(inout self, m: Lists, u: Unit) {
        self.recursive.clear()
        for _ in 0..u.blocks.count { self.recursive.push(false) }
        var todo = self.calls.clone()
        while !todo.is_empty() {
            let at = todo.pop().unwrap()
            if self.recursive[checked at.to_usize()] { continue }
            self.recursive.set(checked at.to_usize(), true)
            let block = m.block(u, at)
            for k in 0..block.pred_count { todo.push(m.pred(u, block, k)) }
        }
    }

    // Goes along the tests from the start of the function, and gives how many instructions the best end has, or 0 if there is none.
    fn find_shape(inout self, p: Program, m: Lists, u: Unit, units: List[Unit], sums: Summaries) -> u32 {
        self.tests.clear()
        self.base.clear()
        var (at, tests, size) = (0u32, 0u32, 0u32)
        var (test_count, base_count) = (0usize, 0usize)
        var (has_work, found) = (false, false)
        loop {
            if !self.recursive[checked at.to_usize()] || self.tests.contains(at) || !only_reads(p, m, u, sums, at) { break }
            tests += cost(m, u, units, sums, at)
            if tests > MAX_TESTS { break }
            self.tests.push(at)
            has_work = has_work || reads_memory(p, m, u, at)
            let end = m.instruction(u, m.block(u, at).end - 1)
            var next = NONE
            var ways = 0
            for k in 0..mir_types.target_count(m.extra_of(u), end) {
                let to = mir_types.target(m.extra_of(u), end, k)
                if self.recursive[checked to.to_usize()] {
                    if to != next { ways += 1 }
                    next = to
                } else if !self.base.contains(to) { self.base.push(to) }
            }
            if ways != 1 { break }
            // All that may run where no call follows.
            var all = tests
            var i = 0usize
            var returns = false
            while i < self.base.len() {
                let of = self.base[i]
                all += cost(m, u, units, sums, of)
                let last = m.instruction(u, m.block(u, of).end - 1)
                returns = returns || last.op == Op.Return
                // Not what stops the program.
                if last.op != Op.Stop && last.op != Op.Unreachable { has_work = has_work || writes_memory(p, m, u, sums, of) }
                for k in 0..mir_types.target_count(m.extra_of(u), last) {
                    let to = mir_types.target(m.extra_of(u), last, k)
                    if !self.base.contains(to) { self.base.push(to) }
                }
                i += 1
            }
            if all > MAX_BASE { break }
            if returns && has_work && !self.tests.contains(next) {
                found = true
                self.rest = next
                size = all
                test_count = self.tests.len()
                base_count = self.base.len()
            }
            at = next
        }
        if !found { return 0 }
        self.tests.truncate(test_count)
        self.base.truncate(base_count)
        size
    }

    // `d` has the unit.
    pub fn write(self, p: Program, u: Unit, inout d: Draft) {
        for block in self.calls { self.write_at(p, u, block, &d) }
    }

    fn write_at(self, p: Program, u: Unit, block: u32, inout d: Draft) {
        let at = d.last_of(block)
        let call = d.m.ins[checked at]
        d.node = call.node
        let behind = d.way(block, 0)
        // The call is left for the rest.
        let rest = d.new_block()
        let again = call
        d.m.ins.push(move again)
        d.m.blocks[checked rest.to_usize()].end = d.m.ins.len().wrapping_to_u32()
        for i in 0..d.inside.len() { d.inside.set(checked i, false) }
        for of in self.tests { d.inside.set(checked of.to_usize(), true) }
        for of in self.base { d.inside.set(checked of.to_usize(), true) }
        let first = d.m.blocks.len()
        let start = d.copy_blocks(0)
        let count = d.m.blocks.len()
        // By local of the function: the one that stands for it here.
        var locals = List[u32].filled(u.locals.count.to_usize(), NONE)
        for b in first..count {
            let of = b.wrapping_to_u32()
            d.rename_locals(of, &locals, fn(old, number) => taken(u, old, number))
            for k in 0..d.way_count(of) { if d.way(of, k) == self.rest { d.set_way(of, k, rest) } }
            let end = d.last_of(of)
            if d.m.ins[checked end].op != Op.Return { continue }
            // The result goes where that of the call goes.
            if call.a != NONE && locals[checked 0] != NONE {
                let ty = d.m.places[checked call.a.to_usize()].ty
                let from = d.whole_place(locals[checked 0])
                d.m.ins.set(checked end, Ins(op: Op.Goto, flags: 0, a: d.move_block(from, call.a, behind, p.has(d.m.types[checked ty.to_usize()], known.DROPS)), b: NONE, c: NONE, node: call.node))
            } else { d.m.ins.set(checked end, Ins(op: Op.Goto, flags: 0, a: behind, b: NONE, c: NONE, node: call.node)) }
        }
        // The parameters get their values in front of it.
        let enter = d.new_block()
        for i in 0..u.params {
            let to = locals[checked (i + 1).to_usize()]
            if to == NONE { continue }
            let given = d.m.extra[checked (call.c + 2 + i).to_usize()]
            // What the call passes as a pointer is another name for the same place. All else is copied: the base case may change where it comes
            // from, or the parameter.
            let of = d.m.locals[checked to.to_usize()]
            let is_large = p.has(d.m.types[checked of.ty.to_usize()], known.IS_AGGREGATE)
            if of.flags & mir_types.IS_LENT != 0 && (of.flags & mir_types.IS_VAR != 0 || is_large) && mir_types.kind_of(given) != mir_types.CONST {
                d.push(Op.Lend, to, mir_types.number_of(given), NONE)
                continue
            }
            d.m.locals[checked to.to_usize()].flags = mir_types.IS_VAR
            let place = d.whole_place(to)
            d.push(Op.Use, place, if mir_types.kind_of(given) == mir_types.CONST { given } else { mir_types.COPY | mir_types.number_of(given) }, NONE)
        }
        d.end(Op.Goto, start, NONE, NONE)
        d.m.ins.set(checked at, Ins(op: Op.Goto, flags: 0, a: enter, b: NONE, c: NONE, node: call.node))
    }
}

// What the local is that stands for one of the function. `write_at` decides whether a parameter stays another name for a place.
fn taken(u: Unit, old: Local, number: u32) -> u32 {
    if number == 0 || number > u.params { return old.flags & (mir_types.IS_LENT | mir_types.IS_VAR) }
    if old.flags & mir_types.IS_INOUT != 0 { mir_types.IS_LENT | mir_types.IS_VAR } else if old.flags & mir_types.IS_MOVE != 0 { mir_types.IS_VAR } else { mir_types.IS_LENT }
}

// Whether what the call gives is only added to something, or the like, and that is the result of the function.
fn adds_up(p: Program, m: Lists, u: Unit, block: u32) -> bool {
    var at = block
    var has_sum = false
    for _ in 0..u.blocks.count {
        let end = m.instruction(u, m.block(u, at).end - 1)
        if at != block && end.op == Op.Return { return has_sum }
        if at != block && end.op != Op.Goto { return false }
        at = mir_types.target(m.extra_of(u), end, 0)
        let next = m.block(u, at)
        for i in next.first..next.end - 1 {
            let ins = m.instruction(u, i)
            let is_sum = ins.op == Op.Add || ins.op == Op.Mul || ins.op == Op.BitAnd || ins.op == Op.BitOr || ins.op == Op.BitXor
            if !is_sum && ins.op != Op.Use || is_far(p, m, u, ins.a) { return false }
            has_sum = has_sum || is_sum
        }
    }
    false
}

fn callee_of(m: Lists, u: Unit, sums: Summaries, ins: Ins) -> u32 {
    if ins.op == Op.Call { sums.unit_of(m.function(u, ins.b)) } else { NONE }
}

fn cost(m: Lists, u: Unit, units: List[Unit], sums: Summaries, number: u32) -> u32 {
    let block = m.block(u, number)
    var all = 0u32
    for i in block.first..block.end {
        let ins = m.instruction(u, i)
        if ins.op == Op.Goto { continue }
        let callee = callee_of(m, u, sums, ins)
        all += 1 + (if callee == NONE { 0 } else { units[checked callee.to_usize()].ins.count })
    }
    all
}

// Whether to run the block twice is the same as to run it once, and it ends with a test or goes on to one.
fn only_reads(p: Program, m: Lists, u: Unit, sums: Summaries, number: u32) -> bool {
    let block = m.block(u, number)
    for i in block.first..block.end {
        let ins = m.instruction(u, i)
        match ins.op {
            Op.Goto => {}
            Op.Switch => {}
            Op.Choose => {}
            Op.Lend => {}
            Op.Drop => return false,
            Op.DropIf => return false,
            Op.Store => return false,
            Op.Box => return false,
            Op.Call => {
                let callee = callee_of(m, u, sums, ins)
                if callee == NONE || sums.does(callee, NONE, summaries.ACTS | summaries.WAITS | summaries.STARTS) || m.function(u, ins.b) == u.item { return false }
                if m.list(u, ins.c + 1).iter().any(fn(of) => mir_types.kind_of(of) == mir_types.INOUT) { return false }
            }
            Op.CallBuiltin => { if summaries.effect_of(p, ins.b) != Effect.Reads || m.list(u, ins.c + 3).iter().any(fn(of) => mir_types.kind_of(of) == mir_types.INOUT) { return false } }
            _ => { if mir_types.is_end(ins.op) { return false } }
        }
        let to = prove_places.result(ins)
        if to != NONE && is_far(p, m, u, to) { return false }
    }
    true
}

// Whether the place is in memory that others see, or behind a pointer.
fn is_far(p: Program, m: Lists, u: Unit, place: u32) -> bool {
    let of = m.place(u, place)
    let local = m.local(u, of.local)
    if local.flags & (mir_types.IS_LENT | mir_types.IS_INOUT) != 0 || (local.flags & mir_types.IS_PARAM != 0 && p.has(m.ty(u, local.ty), known.IS_AGGREGATE)) { return true }
    var at = of.path
    while m.path(u, at).step != Step.Start {
        let step = m.path(u, at).step
        if mir_types.is_index(step) || step == Step.Deref { return true }
        at = m.path(u, at).before
    }
    false
}

fn reads_memory(p: Program, m: Lists, u: Unit, number: u32) -> bool {
    let block = m.block(u, number)
    var all = List[u32].new()
    for i in block.first..block.end {
        let ins = m.instruction(u, i)
        // It only passes a pointer on, but whoever gets one reads there.
        prove_places.of(m, u, ins, &all)
        if ins.op != Op.Lend && ins.op != Op.Address && all.iter().any(fn(place) => is_far(p, m, u, place)) { return true }
    }
    false
}

fn writes_memory(p: Program, m: Lists, u: Unit, sums: Summaries, number: u32) -> bool {
    let block = m.block(u, number)
    for i in block.first..block.end {
        let ins = m.instruction(u, i)
        if ins.op == Op.Drop || ins.op == Op.DropIf || ins.op == Op.Store || ins.op == Op.Box || ins.op == Op.CallBoxed || ins.op == Op.Inside { return true }
        if ins.op == Op.CallBuiltin && summaries.effect_of(p, ins.b) != Effect.Reads { return true }
        if ins.op == Op.Call {
            let callee = callee_of(m, u, sums, ins)
            if callee == NONE || sums.does(callee, NONE, summaries.ACTS) || m.list(u, ins.c + 1).iter().any(fn(of) => mir_types.kind_of(of) == mir_types.INOUT) { return true }
        }
        let to = prove_places.result(ins)
        if to != NONE && is_far(p, m, u, to) { return true }
    }
    false
}
