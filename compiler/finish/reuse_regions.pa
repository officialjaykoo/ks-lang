// Keeps the memory of a `region` that a loop opens again and again.
//
//     loop { r = Region.__new(); …; drop r }     becomes     r = Region.__new(); loop { …; Region.__reset(r) }; drop r
//
// The round ends exactly where the region was freed before, so nothing sees the memory of another round. A loop here is a part of the function
// in which each block reaches all others, the outermost one, so `break`, `return` and `?` are ways out of it. The region stays as it is if the
// loop, while the region is closed, calls something that can come back to this function: each level of the recursion would hold memory.

use base.ids.NO_ROW
use base.names
use check.ty.check_types.Kind
use finish.draft.Draft
use mir.drops
use mir.mir_types
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.known
use mir.lower_program.Program
use mir.summaries
use mir.summaries.Summaries
use parse.tree.NONE

// What a region can be at the start of a block. 0 if it never runs.
comptime let CLOSED: u8 = 1
comptime let OPEN: u8 = 2

pub type Regions {
    // `Region.__new` and `Region.__reset`, or `NONE` if the program has no region.
    new: u32,
    reset: u32,
    // How many were moved out of a loop in the last unit.
    pub kept: usize,
    // By block: the loop that it is in, or `NONE`, and what the region is at its start.
    loops: List[u32],
    states: List[u8],
    // Blocks where a region is made in a loop that stays as it is.
    skipped: List[u32],
    // Block and way.
    entries: List[(u32, u32)],
    exits: List[(u32, u32)],
    // For `find_loops`.
    met: List[u32],
    low: List[u32],
    stack: List[u32],
    open: List[(u32, u32)],
    todo: List[u32],
}

// The functions that make a region and empty one, or `NONE`.
pub fn region_calls(p: Program) -> (u32, u32) {
    let ty = p.checked_program.heads.decls.std_item(names.REGION)
    if ty == NO_ROW { return (NONE, NONE) }
    let (make, reset) = (p.checked_program.heads.method_of(ty, names.REGION_NEW), p.checked_program.heads.method_of(ty, names.REGION_RESET))
    var found = (NONE, NONE)
    for work in p.works {
        if work.inner != NONE { continue }
        let row = p.checked_program.heads.pool.item(work.item).row()
        if row == make { found.0 = work.item }
        if row == reset { found.1 = work.item }
    }
    found
}

impl Regions {
    pub fn new() -> Regions {
        Regions(new: NONE, reset: NONE, kept: 0, loops: List.new(), states: List.new(), skipped: List.new(), entries: List.new(), exits: List.new(), met: List.new(), low: List.new(), stack: List.new(), open: List.new(), todo: List.new())
    }

    // For another program. `calls` is what `region_calls` says of it.
    pub fn start_program(inout self, calls: (u32, u32)) {
        self.new = calls.0
        self.reset = calls.1
    }

    // Whether the unit makes a region.
    pub fn is_needed(self, m: Lists, u: Unit) -> bool {
        if self.new == NONE || self.reset == NONE { return false }
        for i in 0..u.functions.count { if m.function(u, i) == self.new { return true } }
        false
    }

    // `unit` is the number of the unit in `d`. True if anything changed.
    pub fn write(inout self, p: Program, s: Summaries, unit: u32, inout d: Draft) -> bool {
        self.kept = 0
        let new = d.function(self.new)
        var all = List[u32].new()
        for b in 0..d.m.blocks.len().wrapping_to_u32() {
            for i in 0..d.m.blocks[checked b.to_usize()].end - d.m.blocks[checked b.to_usize()].first {
                let place = made_at(p, d, (d.m.blocks[checked b.to_usize()].first + i).to_usize())
                if place != NONE && !all.contains(place) { all.push(place) }
            }
        }
        for place in all {
            self.skipped.clear()
            // One loop at a time: the ways between two of them change.
            loop {
                self.find_loops(d)
                let first = self.next_made(p, d, place)
                if first == NONE { break }
                if self.plan(p, s, unit, d, place, first) { self.move_out(p, &d, place, first, new) } else { self.skipped.push(first) }
            }
        }
        self.kept != 0
    }

    // The first block in a loop that makes the region, but for those in `skipped` and all in the same loop as one of these.
    fn next_made(self, p: Program, d: Draft, place: u32) -> u32 {
        for b in 0..d.m.blocks.len() {
            let of = self.loops[checked b]
            if of == NONE || self.skipped.iter().any(fn(at) => self.loops[checked at.to_usize()] == of) { continue }
            for i in d.m.blocks[checked b].first.to_usize()..d.m.blocks[checked b].end.to_usize() { if made_at(p, d, i) == place { return b.wrapping_to_u32() } }
        }
        NONE
    }

    // Finds the ways into the loop of the block and out of it. False if the region cannot be kept there.
    fn plan(inout self, p: Program, s: Summaries, unit: u32, d: Draft, place: u32, first: u32) -> bool {
        self.entries.clear()
        self.exits.clear()
        self.find_states(p, d, place)
        let of = self.loops[checked first.to_usize()]
        if self.loops[checked 0] == of { return false }
        for b in 0..d.m.blocks.len().wrapping_to_u32() {
            var state = self.states[checked b.to_usize()]
            if state == 0 { continue }
            let is_in = self.loops[checked b.to_usize()] == of
            for i in d.m.blocks[checked b.to_usize()].first.to_usize()..d.m.blocks[checked b.to_usize()].end.to_usize() {
                let ins = d.m.ins[checked i]
                if is_in {
                    if ins.op == Op.DropIf && ins.a == place { return false }
                    if made_at(p, d, i) == place && state != CLOSED { return false }
                    if ins.op == Op.Drop && ins.a == place { if state != OPEN { return false } } else if state != OPEN && may_come_back(p, s, d, unit, i) { return false }
                }
                state = after(p, d, i, place, state)
            }
            for k in 0..d.way_count(b) {
                let to = d.way(b, k)
                if is_in == (self.loops[checked to.to_usize()] == of) { continue }
                if !is_in {
                    if state != CLOSED { return false }
                    self.entries.push((b, k))
                } else if state == CLOSED { self.exits.push((b, k)) } else if state != OPEN { return false }
            }
        }
        true
    }

    fn find_states(inout self, p: Program, d: Draft, place: u32) {
        self.states.clear()
        for _ in 0..d.m.blocks.len() { self.states.push(0) }
        self.states[checked 0] = CLOSED
        self.todo.clear()
        self.todo.push(0)
        while !self.todo.is_empty() {
            let b = self.todo.pop().unwrap()
            var state = self.states[checked b.to_usize()]
            for i in d.m.blocks[checked b.to_usize()].first.to_usize()..d.m.blocks[checked b.to_usize()].end.to_usize() { state = after(p, d, i, place, state) }
            for k in 0..d.way_count(b) {
                let to = d.way(b, k)
                let before = self.states[checked to.to_usize()]
                if before | state == before { continue }
                self.states[checked to.to_usize()] = before | state
                self.todo.push(to)
            }
        }
    }

    fn move_out(inout self, p: Program, inout d: Draft, place: u32, first: u32, new: u32) {
        self.kept += 1
        let count = d.m.blocks.len()
        let of = self.loops[checked first.to_usize()]
        let end = d.last_of(first)
        d.node = d.m.ins[checked end].node
        let reset = d.function(self.reset)
        for i in 0..self.entries.len() {
            let (from, k) = self.entries[checked i]
            let to = d.way(from, k)
            let at = d.m.extra.len().wrapping_to_u32()
            for number in [to, 0u32][..] { d.m.extra.push(number) }
            let block = d.new_block()
            d.end(Op.Call, place, new, at)
            d.set_way(from, k, block)
        }
        for i in 0..self.exits.len() {
            let (from, k) = self.exits[checked i]
            let to = d.way(from, k)
            let block = d.new_block()
            d.push(Op.Drop, place, NONE, NONE)
            d.end(Op.Goto, to, NONE, NONE)
            d.set_way(from, k, block)
        }
        // The new region that the block makes has nothing to free, so it is not made at all.
        for b in 0..count.wrapping_to_u32() {
            if self.loops[checked b.to_usize()] != of { continue }
            for i in 0..d.m.blocks[checked b.to_usize()].end - d.m.blocks[checked b.to_usize()].first {
                let at = (d.m.blocks[checked b.to_usize()].end - 1 - i).to_usize()
                let ins = d.m.ins[checked at]
                if made_at(p, d, at) == place {
                    self.unmake(&d, of, new, mir_types.number_of(ins.b))
                    d.remove(b, at)
                    // What is behind it has moved to its place.
                    if at == d.m.blocks[checked b.to_usize()].first.to_usize() { break }
                    continue
                }
                if ins.op != Op.Drop || ins.a != place { continue }
                let next = d.split(b, at)
                let extra = d.m.extra.len().wrapping_to_u32()
                for number in [next, 1u32, mir_types.INOUT | place][..] { d.m.extra.push(number) }
                d.m.ins[checked at].op = Op.Call
                d.m.ins[checked at].a = NONE
                d.m.ins[checked at].b = reset
                d.m.ins[checked at].c = extra
            }
        }
    }

    // Goes on without a new region where one is made in this place.
    fn unmake(self, inout d: Draft, of: u32, new: u32, place: u32) {
        for b in 0..self.loops.len() {
            if self.loops[checked b] != of { continue }
            let at = d.last_of(b.wrapping_to_u32())
            let ins = d.m.ins[checked at]
            if ins.op != Op.Call || ins.b != new || ins.a != place { continue }
            let to = d.way(b.wrapping_to_u32(), 0)
            d.m.ins[checked at].op = Op.Goto
            d.m.ins[checked at].a = to
            d.m.ins[checked at].b = NONE
            d.m.ins[checked at].c = NONE
        }
    }

    // Tarjan, without recursion.
    fn find_loops(inout self, d: Draft) {
        let count = d.m.blocks.len()
        self.loops.clear()
        self.met.clear()
        self.low.clear()
        self.stack.clear()
        self.open.clear()
        for _ in 0..count {
            self.loops.push(NONE)
            self.met.push(0)
            self.low.push(0)
        }
        var is_done = List[bool].filled(count, false)
        var time = 0u32
        self.open.push((0, 0))
        while !self.open.is_empty() {
            let last = self.open.len() - 1
            let (b, next) = self.open[checked last]
            let at = b.to_usize()
            if self.met[checked at] == 0 {
                time += 1
                self.met[checked at] = time
                self.low[checked at] = time
                self.stack.push(b)
            }
            if next < d.way_count(b) {
                self.open[checked last].1 = next + 1
                let to = d.way(b, next).to_usize()
                if self.met[checked to] == 0 { self.open.push((to.wrapping_to_u32(), 0)) } else if !is_done[checked to] && self.met[checked to] < self.low[checked at] { self.low[checked at] = self.met[checked to] }
                continue
            }
            self.open.truncate(last)
            if last > 0 {
                let before = self.open[checked last - 1].0.to_usize()
                if self.low[checked at] < self.low[checked before] { self.low[checked before] = self.low[checked at] }
            }
            if self.low[checked at] != self.met[checked at] { continue }
            // A block alone is a loop if it goes on to itself.
            var is_loop = self.stack[checked self.stack.len() - 1] != b
            for k in 0..d.way_count(b) { if d.way(b, k) == b { is_loop = true } }
            loop {
                let of = self.stack.pop().unwrap()
                is_done[checked of.to_usize()] = true
                if is_loop { self.loops[checked of.to_usize()] = b }
                if of == b { break }
            }
        }
    }
}

// The place of the region if the instruction opens one, or `NONE`. Only the start of a `region` block gives a variable a whole region.
fn made_at(p: Program, d: Draft, at: usize) -> u32 {
    let ins = d.m.ins[checked at]
    if ins.op != Op.Use || mir_types.kind_of(ins.b) != mir_types.MOVE { return NONE }
    let place = d.m.places[checked ins.a.to_usize()]
    let ty = d.m.types[checked place.ty.to_usize()]
    if place.path != 0 || place.local == mir_types.RESULT || p.kind(ty) != Kind.Declared || p.checked_program.heads.pool.item(ty).row() != p.checked_program.heads.decls.std_item(names.REGION) { return NONE }
    ins.a
}

fn after(p: Program, d: Draft, at: usize, place: u32, state: u8) -> u8 {
    let ins = d.m.ins[checked at]
    if (ins.op == Op.Drop || ins.op == Op.DropIf) && ins.a == place { return CLOSED }
    if made_at(p, d, at) == place { OPEN } else { state }
}

// Whether what the instruction calls can come back to the unit.
fn may_come_back(p: Program, s: Summaries, d: Draft, unit: u32, at: usize) -> bool {
    let ins = d.m.ins[checked at]
    let base = s.all.len().wrapping_to_u32() - 3
    let is_back = fn(callee: u32) -> bool { callee != NONE && s.comes_back(unit, callee) }
    let number = fn(i: u32) -> u32 { d.m.extra[checked (ins.c + i).to_usize()] }
    let function = fn(i: u32) -> u32 { if i == NONE { NONE } else { s.unit_of(d.m.functions[checked i.to_usize()]) } }
    match ins.op {
        Op.Drop => may_drop_back(p, s, unit, d.m.types[checked d.m.places[checked ins.a.to_usize()].ty.to_usize()]),
        Op.DropIf => may_drop_back(p, s, unit, d.m.types[checked d.m.places[checked ins.a.to_usize()].ty.to_usize()]),
        Op.Call => {
            let callee = function(ins.b)
            is_back(if callee == NONE { base + summaries.OUTSIDE } else { callee })
        }
        Op.CallBuiltin => {
            for i in 1..3u32 { if number(i) != NONE && may_drop_back(p, s, unit, d.m.types[checked number(i).to_usize()]) { return true } }
            is_back(base + summaries.STARTED)
        }
        Op.CallBoxed => is_back(base + summaries.BOXED),
        Op.Inside => is_back(function(number(2))) || is_back(function(number(3))),
        Op.Spawn => is_back(function(number(1))),
        Op.ParFor => is_back(function(ins.b)) || is_back(function(number(1))),
        _ => false,
    }
}

fn may_drop_back(p: Program, s: Summaries, unit: u32, ty: u32) -> bool {
    if !p.has(ty, known.DROPS) { return false }
    if !drops.has_function(p.kind(ty)) { return s.comes_back(unit, s.all.len().wrapping_to_u32() - 3 + summaries.BOXED) }
    let callee = s.drop_of(ty)
    callee == NONE || s.comes_back(unit, callee)
}
