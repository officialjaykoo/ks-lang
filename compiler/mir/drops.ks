// Which of the drops in a function have something to do.
//
// Lowering writes a drop for each value at each way out of where it lives. This walk follows over all ways which values are still there.
// So a drop goes away, stays, is split into the parts that are left, or, if the value is there only on some of the ways, asks a `bool`
// that is kept for this value. A part gets one of its own if it may be gone alone, which the check of moves allows only behind a `break`
// of a `for` or `while`. It is false if the whole value is gone. (rustc does the same, and calls it drop elaboration.)

use check.ty.check_types
use check.ty.check_types.Kind
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.known
use mir.lower.Lowering
use mir.lower_program.Program
use parse.tree.NONE

// A variable with something to drop, or a part of one that moves out by itself.
@derive(Copy)
pub type Tracked {
    // The one that it is a part of, or `NONE`, and the number of the field.
    before: u32,
    field: u32,
    // The first of its own parts, and the next one of the same.
    parts: u32,
    next: u32,
    place: u32,
    // The local that says if it is there, or `NONE`.
    flag: u32,
}

@derive(Copy, Eq)
enum Happens {
    // It moves away.
    Goes,
    // It gets a value.
    Comes,
    Ends,
}

@derive(Copy)
pub type Event {
    ins: u32,
    of: u32,
    what: Happens,
}

pub type Drops {
    all: List[Tracked],
    // The one of a local, or `NONE`.
    of_local: List[u32],
    events: List[Event],
    // Where the events of each block start, in the order of the blocks.
    starts: List[u32],
    // For each block, at its start, and for the one that is looked at: first a bit for each one that may be there, then for each that may
    // be gone. If a value is gone, its parts have neither.
    states: List[u64],
    now: List[u64],
    ins: List[Ins],
    words: usize,
}

impl Drops {
    pub fn new() -> Drops {
        Drops(all: List.new(), of_local: List.new(), events: List.new(), starts: List.new(), states: List.new(), now: List.new(), ins: List.new(), words: 0)
    }

    fn is_here(self, of: u32) -> bool {
        self.now[checked (of / 64).to_usize()] >> (of % 64).to_u64() & 1 != 0
    }

    fn is_gone(self, of: u32) -> bool {
        self.now[checked self.words + (of / 64).to_usize()] >> (of % 64).to_u64() & 1 != 0
    }

    fn set(inout self, of: u32, is_here: bool, is_gone: bool) {
        let (at, bit) = ((of / 64).to_usize(), 1u64 << (of % 64).to_u64())
        self.now[checked at] = if is_here { self.now[checked at] | bit } else { self.now[checked at] & !bit }
        self.now[checked self.words + at] = if is_gone { self.now[checked self.words + at] | bit } else { self.now[checked self.words + at] & !bit }
        var part = self.all[checked of.to_usize()].parts
        while part != NONE {
            self.set(part, is_here, false)
            part = self.all[checked part.to_usize()].next
        }
    }

    fn part(self, of: u32, field: u32) -> u32 {
        var part = self.all[checked of.to_usize()].parts
        while part != NONE && self.all[checked part.to_usize()].field != field { part = self.all[checked part.to_usize()].next }
        part
    }

    // Whether a part of it is gone.
    fn is_open(self, of: u32) -> bool {
        var part = self.all[checked of.to_usize()].parts
        while part != NONE {
            if self.is_gone(part) || self.is_open(part) { return true }
            part = self.all[checked part.to_usize()].next
        }
        false
    }

    fn start_block(inout self, block: usize) {
        self.now.clear()
        for i in 0..2 * self.words { self.now.push(self.states[checked block * 2 * self.words + i]) }
    }

    fn follow(inout self, e: Event) {
        self.set(e.of, e.what == Happens.Comes, e.what != Happens.Comes)
    }
}

// Whether there is a function that drops a value of the type. A closure in a box says itself what drops it.
pub fn has_function(kind: Kind) -> bool {
    kind == Kind.Declared || kind == Kind.Tuple || kind == Kind.Array || kind == Kind.Closure
}

impl Lowering {
    // The function that drops a value of type `ty`: it gets the place.
    pub fn lower_drop(inout self, p: Program, ty: u32, inout to: Lists) -> Unit {
        self.clear()
        self.gives_result = false
        self.is_relaxed = false
        let _ = self.local(p, check_types.UNIT, mir_types.IS_VAR, NONE)
        let value = self.whole(self.local(p, ty, mir_types.IS_PARAM | mir_types.IS_INOUT | mir_types.IS_VAR, NONE))
        self.first_temp = 2
        let start = self.new_block()
        self.begin(start)
        if p.has(ty, known.OWN_DROP) {
            let of = self.function_number(p.known.own_drops[checked ty.to_usize()])
            let behind = self.new_block()
            let at = self.made.extra.len().wrapping_to_u32()
            for number in [behind, 1, mir_types.INOUT | value][..] { self.made.extra.push(number) }
            self.end(Op.Call, 0, NONE, of, at, NONE)
            self.begin(behind)
        }
        if p.kind(ty) == Kind.Array { self.drop_elements(p, ty, value) } else if p.known.variants_of(ty).is_empty() { self.drop_fields(p, value, p.known.fields(ty)) } else { self.drop_variants(p, ty, value) }
        self.set_result(self.unit(p), NONE)
        self.end(Op.Return, 0, NONE, NONE, NONE, NONE)
        self.sealer.order_blocks(self.made)
        self.sealer.seal(self.made, ty, NONE, NONE, 1, &to)
    }

    fn drop_fields(inout self, p: Program, of: u32, fields: Slice[u32]) {
        for (i, field) in fields.iter().enumerate() {
            if !p.has(field, known.DROPS) { continue }
            let part = self.part_of(p, of, Step.Field, i.wrapping_to_u32(), field)
            self.push(Op.Drop, 0, part, NONE, NONE, NONE)
        }
    }

    fn drop_variants(inout self, p: Program, ty: u32, value: u32) {
        let variants = p.known.variants_of(ty)
        let fields = p.known.fields(ty)
        let behind = self.new_block()
        self.values.clear()
        for (i, variant) in variants.iter().enumerate() {
            let of = fields[checked variant.0.to_usize()..(variant.0 + variant.1).to_usize()]
            if of.iter().any(fn(field) => p.has(field, known.DROPS)) { let _ = self.values.number(i.to_u64()) }
        }
        let count = self.values.len()
        // The value has a `drop` of its own, but no part does.
        if count == 0 { return self.jump_on(behind) }
        let first = self.made.blocks.len().wrapping_to_u32()
        for _ in 0..count { let _ = self.new_block() }
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(count + 1)
        for i in 0..count { self.made.extra.push(first + i) }
        self.made.extra.push(behind)
        for _ in 0..count + 1 { self.made.extra.push(0) }
        for i in 0..count {
            self.made.extra.push(self.values.key(i).wrapping_to_u32())
            self.made.extra.push(0)
        }
        self.end(Op.Choose, 0, value, NONE, at, NONE)
        for i in 0..count {
            self.begin(first + i)
            let number = self.values.key(i).wrapping_to_u32()
            let variant = variants[checked number.to_usize()]
            let of = self.part_of(p, value, Step.Variant, number, ty)
            self.drop_fields(p, of, fields[checked variant.0.to_usize()..(variant.0 + variant.1).to_usize()])
            self.jump(behind, NONE)
        }
        self.begin(behind)
    }

    fn jump_on(inout self, block: u32) {
        self.jump(block, NONE)
        self.begin(block)
    }

    fn drop_elements(inout self, p: Program, ty: u32, value: u32) {
        let (count, len, goes_on) = (self.temp(p, check_types.USIZE), self.temp(p, check_types.USIZE), self.temp(p, check_types.BOOL))
        let (zero, one) = (self.number(p, 0, check_types.USIZE), self.number(p, 1, check_types.USIZE))
        self.push(Op.Use, 0, count, zero, NONE, NONE)
        self.push(Op.Len, 0, len, value, NONE, NONE)
        let (test, inside, behind) = (self.new_block(), self.new_block(), self.new_block())
        self.jump_on(test)
        self.push(Op.Less, 0, goes_on, mir_types.COPY | count, mir_types.COPY | len, NONE)
        self.end(Op.Switch, 0, mir_types.COPY | goes_on, inside, behind, NONE)
        self.begin(inside)
        let element = self.part_of(p, value, Step.Index, self.place(count).local, p.checked_program.heads.pool.item(ty).a)
        self.push(Op.Drop, 0, element, NONE, NONE, NONE)
        self.push(Op.Add, 0, count, mir_types.COPY | count, one, NONE)
        self.jump(test, NONE)
        self.begin(behind)
    }

    // Decides all drops of the function that was just made. The blocks have to have their order already.
    pub fn decide_drops(inout self, p: Program) {
        self.drops.all.clear()
        self.drops.of_local.clear()
        for _ in 0..self.made.locals.len() { self.drops.of_local.push(NONE) }
        let count = self.sealer.count()
        // First the whole values, then the parts that move.
        for i in 0..count {
            let block = self.made.blocks[checked self.sealer.at(i).to_usize()]
            for k in block.first..block.end {
                let ins = self.made.ins[checked k.to_usize()]
                if ins.op != Op.Drop || self.place(ins.a).path != 0 { continue }
                let local = self.place(ins.a).local.to_usize()
                if self.drops.of_local[checked local] != NONE || self.made.locals[checked local].flags & (mir_types.IS_LENT | mir_types.IS_INOUT) != 0 { continue }
                self.drops.of_local[checked local] = self.drops.all.len().wrapping_to_u32()
                self.drops.all.push(Tracked(before: NONE, field: NONE, parts: NONE, next: NONE, place: ins.a, flag: NONE))
            }
        }
        self.drops.events.clear()
        self.drops.starts.clear()
        for i in 0..count {
            self.drops.starts.push(self.drops.events.len().wrapping_to_u32())
            let block = self.made.blocks[checked self.sealer.at(i).to_usize()]
            for k in block.first..block.end { self.find_events(p, k) }
        }
        self.drops.starts.push(self.drops.events.len().wrapping_to_u32())
        self.follow_all(count)
        let flags = self.need_flags(p, count)
        self.write_drops(p, count, flags)
    }

    // The tracked value that a place is or is a part of, and whether it is all of it. With `adds`, it is one of its own then.
    fn tracked(inout self, place: u32, path: u32, adds: bool) -> (u32, bool) {
        let step = self.made.paths[checked path.to_usize()]
        if step.step == Step.Start { return (self.drops.of_local[checked self.place(place).local.to_usize()], true) }
        let (before, is_all) = self.tracked(place, step.before, adds)
        if before == NONE || !is_all || step.step != Step.Field { return (before, false) }
        let known = self.drops.part(before, step.number)
        if known != NONE { return (known, true) }
        if !adds { return (before, false) }
        let part = self.drops.all.len().wrapping_to_u32()
        self.drops.all.push(Tracked(before: before, field: step.number, parts: NONE, next: self.drops.all[checked before.to_usize()].parts, place: place, flag: NONE))
        self.drops.all[checked before.to_usize()].parts = part
        (part, true)
    }

    fn find_events(inout self, p: Program, number: u32) {
        let ins = self.made.ins[checked number.to_usize()]
        match ins.op {
            Op.Drop => return self.note(number, ins.a, Happens.Ends),
            Op.Gone => return self.note(number, ins.a, Happens.Goes),
            // It changes elements, and the list is there before.
            Op.Store => return,
            Op.Use => self.note_move(p, number, ins.b),
            Op.Filled => self.note_move(p, number, ins.b),
            Op.Box => self.note_move(p, number, ins.b),
            Op.Make => self.note_moves(p, number, ins.b),
            Op.Array => self.note_moves(p, number, ins.b),
            Op.Tuple => self.note_moves(p, number, ins.b),
            Op.Variant => self.note_moves(p, number, ins.b),
            Op.Call => self.note_moves(p, number, ins.c + 1),
            Op.CallBuiltin => self.note_moves(p, number, ins.c + 3),
            Op.CallBoxed => self.note_moves(p, number, ins.c + 1),
            Op.Inside => self.note_move(p, number, self.made.extra[checked (ins.c + 4).to_usize()]),
            Op.Spawn => self.note_move(p, number, self.made.extra[checked (ins.c + 2).to_usize()]),
            // Only what can be copied goes there.
            Op.ParFor => {}
            _ => return,
        }
        if ins.a != NONE && p.has(self.type_of(ins.a), known.DROPS) { self.note(number, ins.a, Happens.Comes) }
    }

    fn note_moves(inout self, p: Program, number: u32, list: u32) {
        for i in 0..self.made.extra[checked list.to_usize()] { self.note_move(p, number, self.made.extra[checked (list + 1 + i).to_usize()]) }
    }

    fn note_move(inout self, p: Program, number: u32, value: u32) {
        if mir_types.kind_of(value) != mir_types.MOVE { return }
        let place = mir_types.number_of(value)
        if !p.has(self.type_of(place), known.DROPS) { return }
        let (of, is_all) = self.tracked(place, self.place(place).path, true)
        if of != NONE && is_all { self.drops.events.push(Event(ins: number, of: of, what: Happens.Goes)) }
    }

    fn note(inout self, number: u32, place: u32, what: Happens) {
        let (of, is_all) = self.tracked(place, self.place(place).path, what == Happens.Goes)
        if of != NONE && is_all { self.drops.events.push(Event(ins: number, of: of, what: what)) }
    }

    // Goes over the blocks until nothing changes: once for each loop in a loop, and once more.
    fn follow_all(inout self, count: usize) {
        self.drops.words = self.drops.all.len() / 64 + 1
        self.drops.states.clear()
        for _ in 0..2 * self.drops.words * count { self.drops.states.push(0) }
        self.drops.start_block(0)
        for i in 0..self.drops.all.len() {
            let of = self.drops.all[i]
            if of.before != NONE { continue }
            let is_here = self.made.locals[checked self.place(of.place).local.to_usize()].flags & mir_types.IS_PARAM != 0
            self.drops.set(i.wrapping_to_u32(), is_here, !is_here)
        }
        for i in 0..2 * self.drops.words { self.drops.states[checked i] = self.drops.now[checked i] }
        var changes = true
        while changes {
            changes = false
            for i in 0..count {
                self.drops.start_block(i)
                for k in self.drops.starts[checked i]..self.drops.starts[checked i + 1] {
                    let e = self.drops.events[checked k.to_usize()]
                    self.drops.follow(e)
                }
                let end = self.made.ins[checked self.made.blocks[checked self.sealer.at(i).to_usize()].end.to_usize() - 1]
                for k in 0..mir_types.target_count(self.made.extra[..], end) {
                    let to = self.sealer.new_number(mir_types.target(self.made.extra[..], end, k)).to_usize()
                    for w in 0..2 * self.drops.words {
                        let at = to * 2 * self.drops.words + w
                        let state = self.drops.states[checked at] | self.drops.now[checked w]
                        if state == self.drops.states[checked at] { continue }
                        self.drops.states[checked at] = state
                        if to <= i { changes = true }
                    }
                }
            }
        }
    }

    // Makes a `bool` for each value that is there on some of the ways to one of its drops.
    fn need_flags(inout self, p: Program, count: usize) -> bool {
        var any = false
        for i in 0..count {
            self.drops.start_block(i)
            for k in self.drops.starts[checked i]..self.drops.starts[checked i + 1] {
                let e = self.drops.events[checked k.to_usize()]
                if e.what == Happens.Ends && self.drops.is_here(e.of) && self.flag_parts(p, e.of) { any = true }
                self.drops.follow(e)
            }
        }
        any
    }

    // For a value that may be there where it is dropped, and for its parts.
    fn flag_parts(inout self, p: Program, of: u32) -> bool {
        var any = false
        if self.drops.is_gone(of) && self.drops.all[checked of.to_usize()].flag == NONE {
            // It stands behind all locals that Rust has too.
            let flag = self.new_flag(p)
            self.drops.all[checked of.to_usize()].flag = flag
            any = true
        }
        var part = self.drops.all[checked of.to_usize()].parts
        while part != NONE {
            if self.drops.is_here(part) && self.flag_parts(p, part) { any = true }
            part = self.drops.all[checked part.to_usize()].next
        }
        any
    }

    // The value came, or is gone, and its parts with it.
    fn set_flags(inout self, of: u32, value: u32, node: u32) {
        let flag = self.drops.all[checked of.to_usize()].flag
        if flag != NONE { self.drops.ins.push(Ins(op: Op.Use, flags: 0, a: flag, b: value, c: NONE, node: node)) }
        var part = self.drops.all[checked of.to_usize()].parts
        while part != NONE {
            self.set_flags(part, value, node)
            part = self.drops.all[checked part.to_usize()].next
        }
    }

    // The instructions again, block for block, with what is decided.
    fn write_drops(inout self, p: Program, count: usize, has_flags: bool) {
        self.drops.ins.clear()
        let (no, yes) = if has_flags { (self.constant(p, ConstKind.Bool, check_types.BOOL, 0, 0), self.constant(p, ConstKind.Bool, check_types.BOOL, 1, 0)) } else { (NONE, NONE) }
        for i in 0..self.made.blocks.len() {
            if self.sealer.has(i) { continue }
            // One that only jumps is still named by the others. The rest is gone.
            let block = self.made.blocks[checked i]
            let first = self.drops.ins.len().wrapping_to_u32()
            // The first one may only jump, to a loop.
            if i == 0 && has_flags { self.start_flags(no, yes) }
            if self.sealer.end_of(i.wrapping_to_u32()) != i.wrapping_to_u32() { self.drops.ins.push(move self.made.ins[checked block.first.to_usize()]) }
            self.made.blocks[checked i].first = first
            self.made.blocks[checked i].end = self.drops.ins.len().wrapping_to_u32()
        }
        for i in 0..count {
            let number = self.sealer.at(i).to_usize()
            let first = self.drops.ins.len().wrapping_to_u32()
            if number == 0 && has_flags { self.start_flags(no, yes) }
            self.drops.start_block(i)
            var next = self.drops.starts[checked i].to_usize()
            let last = self.drops.starts[checked i + 1].to_usize()
            let block = self.made.blocks[checked number]
            for k in block.first..block.end {
                let ins = self.made.ins[checked k.to_usize()]
                let is_end = mir_types.is_end(ins.op)
                let is_drop = ins.op == Op.Drop && next < last && self.drops.events[checked next].ins == k
                if !is_end && !is_drop && ins.op != Op.Gone { self.drops.ins.push(ins.clone()) }
                while next < last && self.drops.events[checked next].ins == k {
                    let e = self.drops.events[checked next]
                    next += 1
                    if is_drop && self.drops.is_here(e.of) {
                        let of = self.drops.all[checked e.of.to_usize()]
                        self.write_drop(p, ins, e.of, ins.a, if self.drops.is_gone(e.of) { of.flag } else { NONE })
                    }
                    // Nothing can come between a call and what it says here in front of it.
                    if has_flags { self.set_flags(e.of, if e.what == Happens.Comes { yes } else { no }, ins.node) }
                    self.drops.follow(e)
                }
                if is_end { self.drops.ins.push(move ins) }
            }
            self.made.blocks[checked number].first = first
            self.made.blocks[checked number].end = self.drops.ins.len().wrapping_to_u32()
        }
        swap(&self.made.ins, &self.drops.ins)
    }

    fn start_flags(inout self, no: u32, yes: u32) {
        let node = self.made.ins[checked 0].node
        for i in 0..self.drops.all.len() {
            let of = self.drops.all[i]
            if of.flag == NONE { continue }
            let is_here = self.made.locals[checked self.place(of.place).local.to_usize()].flags & mir_types.IS_PARAM != 0
            self.drops.ins.push(Ins(op: Op.Use, flags: 0, a: of.flag, b: if is_here { yes } else { no }, c: NONE, node: node))
        }
    }

    // Drops what is left of a value. `place` is that of `of`.
    fn write_drop(inout self, p: Program, ins: Ins, of: u32, place: u32, flag: u32) {
        if !self.drops.is_open(of) { return self.write_one(ins, place, flag) }
        for i in 0..p.known.fields(self.type_of(place)).len().wrapping_to_u32() {
            let ty = p.known.fields(self.type_of(place))[checked i.to_usize()]
            if !p.has(ty, known.DROPS) { continue }
            let part = self.drops.part(of, i)
            if part != NONE && !self.drops.is_here(part) { continue }
            let at = self.part_of(p, place, Step.Field, i, ty)
            if part == NONE {
                self.write_one(ins, at, flag)
                continue
            }
            // Its own flag says too whether the whole value is there.
            let own = if self.drops.is_gone(part) { self.drops.all[checked part.to_usize()].flag } else { flag }
            self.write_drop(p, ins, part, at, own)
        }
    }

    fn write_one(inout self, ins: Ins, place: u32, flag: u32) {
        self.drops.ins.push(Ins(op: if flag == NONE { Op.Drop } else { Op.DropIf }, flags: ins.flags, a: place, b: flag, c: NONE, node: ins.node))
    }
}
