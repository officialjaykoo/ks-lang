// What a function that waits needs for it: where it may wait, and what has to be in its frame then.
//
//     frames.find(p, m, u, summaries)
//     for point in frames.points { … }
//
// A local is in the frame while the function waits if it is read behind the wait before it is written. One that something may point to is
// *pinned*: it lies in the frame all the time. Whoever calls it with the unit as code generation gets it has the numbers of that unit.
//
// While a function waits, other tasks run, and it may go on on another thread. That changes nothing that is known about its locals: a task only
// gets captures that are `Sendable` or `Sync`, and the owner of what it borrows cannot touch it before the group ends.

use base.names
use check.body.raw.Effect
use check.ty.check_types.Kind
use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.known
use mir.lower_program.Program
use mir.summaries
use mir.summaries.Summaries
use parse.tree.NONE
use prove.prove_places

@derive(Copy)
pub type Point {
    pub ins: u32,
    // The unit that waits, or `NONE` for the wait itself and for the end of a group.
    pub callee: u32,
    pub ends_group: bool,
    // In `Frames.live`: the locals that are read later, also those that are pinned.
    pub first: u32,
    pub count: u32,
}

pub type Frames {
    pub points: List[Point],
    pub live: List[u32],
    // By local.
    pub pinned: List[bool],
    // The locals that are read later, one bit each: at the start of each block, and where the walk is.
    starts: List[u64],
    now: List[u64],
    words: usize,
    places: List[u32],
}

impl Frames {
    pub fn new() -> Frames {
        Frames(points: List.new(), live: List.new(), pinned: List.new(), starts: List.new(), now: List.new(), words: 0, places: List.new())
    }

    // Nothing if the unit does not wait.
    pub fn find(inout self, p: Program, m: Lists, u: Unit, s: Summaries) {
        self.points.clear()
        self.live.clear()
        self.pinned.clear()
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            let callee = if ins.op == Op.Call { s.unit_of(m.function(u, ins.b)) } else { NONE }
            let waits = match ins.op {
                Op.Call => callee != NONE && s.does(callee, NONE, summaries.WAITS),
                Op.CallBuiltin => summaries.effect_of(p, ins.b) == Effect.Waits,
                Op.Drop => summaries.is_group(p, m.ty(u, m.place(u, ins.a).ty)),
                Op.DropIf => summaries.is_group(p, m.ty(u, m.place(u, ins.a).ty)),
                _ => false,
            }
            if waits { self.points.push(Point(ins: i, callee: callee, ends_group: ins.op == Op.Drop || ins.op == Op.DropIf, first: 0, count: 0)) }
        }
        // The end of a group whose tasks never wait does not make a function wait.
        if self.points.is_empty() || u.body == NONE || !s.does(s.unit_of(u.item), NONE, summaries.WAITS) { return self.points.clear() }
        self.find_pinned(p, m, u)
        self.words = u.locals.count.to_usize() / 64 + 1
        self.starts.clear()
        for _ in 0..self.words * u.blocks.count.to_usize() { self.starts.push(0) }
        var goes_on = true
        while goes_on {
            goes_on = false
            for i in 0..u.blocks.count {
                let number = u.blocks.count - 1 - i
                self.enter(m, u, number)
                let block = m.block(u, number)
                for k in 0..block.end - block.first { self.before(p, m, u, m.instruction(u, block.end - 1 - k)) }
                for w in 0..self.words {
                    let at = number.to_usize() * self.words + w
                    if self.starts[checked at] == self.now[checked w] { continue }
                    self.starts.set(checked at, self.now[checked w])
                    goes_on = true
                }
            }
        }
        // The points are in the order of the blocks.
        for i in 0..u.blocks.count {
            let block = m.block(u, i)
            self.enter(m, u, i)
            for k in 0..block.end - block.first {
                let at = block.end - 1 - k
                for n in 0..self.points.len() { if self.points[checked n].ins == at { self.note(p, m, u, n) } }
                self.before(p, m, u, m.instruction(u, at))
            }
        }
    }

    // What is read behind the block.
    fn enter(inout self, m: Lists, u: Unit, block: u32) {
        self.now.clear()
        for _ in 0..self.words { self.now.push(0) }
        let end = m.instruction(u, m.block(u, block).end - 1)
        for k in 0..mir_types.target_count(m.extra_of(u), end) {
            let to = mir_types.target(m.extra_of(u), end, k).to_usize() * self.words
            for w in 0..self.words { self.now.set(checked w, self.now[checked w] | self.starts[checked to + w]) }
        }
    }

    // What is read behind the point. The callee writes the result into the frame, and the group is there until all its tasks are done.
    fn note(inout self, p: Program, m: Lists, u: Unit, number: usize) {
        let kept = self.now.clone()
        let ins = m.instruction(u, self.points[checked number].ins)
        if self.points[checked number].ends_group { self.read(m, u, ins.a) } else if ins.a != NONE { self.written(p, m, u, ins.a) }
        let first = self.live.len().wrapping_to_u32()
        for local in 0..u.locals.count { if self.now[checked (local / 64).to_usize()] >> (local % 64).to_u64() & 1 != 0 { self.live.push(local) } }
        self.points[checked number].first = first
        self.points[checked number].count = self.live.len().wrapping_to_u32() - first
        self.now = move kept
    }

    fn set(inout self, local: u32, is_read: bool) {
        let (at, bit) = ((local / 64).to_usize(), 1u64 << (local % 64).to_u64())
        self.now.set(checked at, if is_read { self.now[checked at] | bit } else { self.now[checked at] & !bit })
    }

    // The local, and those of the indices.
    fn read(inout self, m: Lists, u: Unit, place: u32) {
        let of = m.place(u, place)
        self.set(of.local, true)
        var at = of.path
        while m.path(u, at).step != Step.Start {
            let step = m.path(u, at)
            if mir_types.is_index(step.step) { self.set(step.number, true) }
            at = step.before
        }
    }

    fn written(inout self, p: Program, m: Lists, u: Unit, place: u32) {
        let of = m.place(u, place)
        if of.path == 0 && !is_pointer(p, m, u, of.local) { self.set(of.local, false) } else { self.read(m, u, place) }
    }

    // From what is read behind the instruction to what is read in front of it.
    fn before(inout self, p: Program, m: Lists, u: Unit, ins: Ins) {
        if ins.op == Op.Return { return self.set(mir_types.RESULT, true) }
        if ins.op == Op.Lend { self.set(ins.a, false) }
        let to = prove_places.result(ins)
        if to != NONE { self.written(p, m, u, to) }
        var all = List[u32].new()
        swap(&all, &self.places)
        prove_places.of(m, u, ins, &all)
        // The place of the result comes last. It is not read, but what it goes through is.
        let count = if to == NONE { all.len() } else { all.len() - 1 }
        for place in all[checked ..count] { self.read(m, u, place) }
        swap(&all, &self.places)
    }

    fn find_pinned(inout self, p: Program, m: Lists, u: Unit) {
        for _ in 0..u.locals.count { self.pinned.push(false) }
        // The caller reads the result out of the frame.
        self.pinned.set(checked 0, true)
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            match ins.op {
                Op.Lend => self.pin(p, m, u, ins.b),
                Op.Address => self.pin(p, m, u, ins.b),
                Op.Slice => { if mir_types.kind_of(ins.b) != mir_types.CONST && p.kind(m.ty(u, m.place(u, mir_types.number_of(ins.b)).ty)) != Kind.Slice && p.kind(m.ty(u, m.place(u, mir_types.number_of(ins.b)).ty)) != Kind.SliceMut { self.pin(p, m, u, mir_types.number_of(ins.b)) } }
                Op.Call => self.pin_all(p, m, u, ins.c + 1, false),
                // A pointer to a number leaves these.
                Op.CallBuiltin => self.pin_all(p, m, u, ins.c + 3, ins.b == names.PTR_OF || ins.b == names.SYNC_ADDR_OF),
                Op.CallBoxed => self.pin_all(p, m, u, ins.c + 1, false),
                Op.Inside => { if mir_types.kind_of(ins.b) == mir_types.INOUT { self.pin(p, m, u, mir_types.number_of(ins.b)) } }
                Op.Spawn => { if ins.b != NONE && mir_types.kind_of(ins.b) == mir_types.INOUT { self.pin(p, m, u, mir_types.number_of(ins.b)) } }
                _ => {}
            }
        }
    }

    // A view that the call gives may point into an argument.
    fn pin_all(inout self, p: Program, m: Lists, u: Unit, list: u32, keeps_numbers: bool) {
        for value in m.list(u, list) {
            if mir_types.kind_of(value) == mir_types.CONST { continue }
            let place = mir_types.number_of(value)
            if mir_types.kind_of(value) == mir_types.INOUT || keeps_numbers || p.has(m.ty(u, m.place(u, place).ty), known.IS_AGGREGATE) { self.pin(p, m, u, place) }
        }
    }

    fn pin(inout self, p: Program, m: Lists, u: Unit, place: u32) {
        let of = m.place(u, place)
        if is_pointer(p, m, u, of.local) { return }
        var at = of.path
        while m.path(u, at).step != Step.Start {
            if m.path(u, at).step == Step.Deref { return }
            at = m.path(u, at).before
        }
        self.pinned.set(checked of.local.to_usize(), true)
    }
}

// Whether what is in the frame is a pointer to the value.
fn is_pointer(p: Program, m: Lists, u: Unit, local: u32) -> bool {
    let of = m.local(u, local)
    of.flags & mir_types.IS_LENT != 0 || (of.flags & mir_types.IS_PARAM != 0 && (of.flags & mir_types.IS_INOUT != 0 || p.has(m.ty(u, of.ty), known.IS_AGGREGATE)))
}
