// Large values that are made where they end up, so that nothing copies them there.
//
// `x = move y`, `x = (move y).field` and `x = Some(move y)` need no copy if `y` and that part of `x` are the same memory. They can be if no write
// to one of them happens while the other one is still needed. This finds such pairs and gives one of the two its place inside of the other. It is
// what rustc does in `DestinationPropagation` and `RenameReturnPlace`, and also for parts of values. The MIR stays as it is.
//
// In the same way, an argument that the caller does not need after the call is passed where it is.

use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.whole.Whole
use code.writer
use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Op
use mir.mir_types.Place
use mir.mir_types.RESULT
use mir.mir_types.Step
use mir.known
use parse.tree.NONE

// Up to this size, a value without a `drop` may be better off in registers.
comptime let PLAIN_BYTES: u32 = 64
// Values up to this size are returned in registers.
comptime let SMALL_BYTES: u32 = 16

// The way to a part of a local. Each one is there once, so two are the same if their numbers are; 0 is all of it.
@derive(Copy)
type Way {
    before: u32,
    // Twice the number of a field, or of a variant and 1 more.
    step: u32,
}

@derive(Copy)
pub type Host {
    // `NONE` for a local with memory of its own.
    pub local: u32,
    pub way: u32,
}

@derive(Copy, Eq)
enum What {
    Reads,
    // It reads the value, which is gone then.
    Moves,
    Writes,
    // Reads and writes it, or only a part.
    Changes,
    // The value is dropped.
    Ends,
    // A pointer to it stays.
    Pins,
}

// What an instruction does with a place.
@derive(Copy)
type Event {
    what: What,
    place: u32,
}

// Two parts of locals with the same value after an instruction, of which one could be the other.
@derive(Copy)
type Pair {
    a: Host,
    b: Host,
    is_cold: bool,
}

// An argument that is a value of its own for the function: the block and the number of the call, and its place.
@derive(Copy)
type Given {
    block: u32,
    argument: u32,
    place: u32,
}

pub type InPlace {
    // By local.
    pub hosts: List[Host],
    // The calls that get the memory of a value itself: the block, and the number of the argument.
    given: Set[(u32, u32)],
    ways: List[Way],
    numbers: Map[(u32, u32), u32],
    // By type: whether a value can have the address of a local in it.
    points: Map[u32, bool],
}

impl InPlace {
    pub fn new() -> InPlace {
        InPlace(hosts: List.new(), given: Set.new(), ways: List.filled(1, Way(before: 0, step: 0)), numbers: Map.new(), points: Map.new())
    }

    // Each one has memory of its own.
    pub fn clear(inout self, count: u32) {
        self.hosts.clear()
        self.given.clear()
        for _ in 0..count { self.hosts.push(Host(local: NONE, way: 0)) }
    }

    pub fn is_given(self, block: u32, argument: u32) -> bool {
        self.given.contains((block, argument))
    }

    // Whether two places are the same memory. With `field` above 0, it is that field of the first one, less one, and of its variant if that is not `NONE`.
    pub fn same(inout self, w: Whole, unit: u32, a: Place, b: Place, variant: u32, field: u32) -> bool {
        if self.hosts[checked a.local.to_usize()].local == NONE && self.hosts[checked b.local.to_usize()].local == NONE { return false }
        if self.root(a.local) != self.root(b.local) { return false }
        let (of_a, of_b) = (self.way_of(w, unit, a.path), self.way_of(w, unit, b.path))
        if of_a == NONE || of_b == NONE { return false }
        let with_field = if field == 0 { of_a } else { self.field(of_a, variant, field - 1) }
        let x = self.joined(self.hosts[checked a.local.to_usize()].way, with_field)
        let y = self.joined(self.hosts[checked b.local.to_usize()].way, of_b)
        x == y
    }

    // Whether two places can have memory in common.
    pub fn share(self, a: Place, b: Place) -> bool {
        self.root(a.local) == self.root(b.local)
    }

    fn root(self, local: u32) -> u32 {
        let host = self.hosts[checked local.to_usize()].local
        if host == NONE { local } else { host }
    }

    // The steps to a part, as in `Way.step`.
    pub fn steps(self, way: u32) -> List[u32] {
        var all = List[u32].new()
        var at = way
        while at != 0 {
            all.push(self.ways[checked at.to_usize()].step)
            at = self.ways[checked at.to_usize()].before
        }
        let last = all.len()
        for i in 0..last / 2 { all.swap(checked i, checked last - 1 - i) }
        all
    }

    fn step(inout self, before: u32, step: u32) -> u32 {
        match self.numbers.get((before, step)) {
            Some(number) => return number,
            None => {}
        }
        let number = self.ways.len().wrapping_to_u32()
        self.ways.push(Way(before: before, step: step))
        let _ = self.numbers.insert((before, step), number)
        number
    }

    fn field(inout self, way: u32, variant: u32, number: u32) -> u32 {
        let of = if variant == NONE { way } else { self.step(way, variant * 2 + 1) }
        self.step(of, number * 2)
    }

    fn joined(inout self, first: u32, way: u32) -> u32 {
        if way == 0 { return first }
        if first == 0 { return way }
        var made = first
        for step in self.steps(way).into_iter() { made = self.step(made, step) }
        made
    }

    // The way of a path that is a fixed part of its local, or `NONE`.
    fn way_of(inout self, w: Whole, unit: u32, path: u32) -> u32 {
        if path == 0 { return 0 }
        let of = w.lists(unit).path(w.unit(unit), path)
        if of.step != Step.Field && of.step != Step.Variant { return NONE }
        let before = self.way_of(w, unit, of.before)
        if before == NONE { NONE } else { self.step(before, of.number * 2 + (if of.step == Step.Variant { 1 } else { 0 })) }
    }

    // Whether two parts of one value have no byte in common.
    fn are_apart(self, a: u32, b: u32) -> bool {
        let (x, y) = (self.steps(a), self.steps(b))
        for (p, q) in x.iter().zip(y.iter()) {
            // Different variants are in the same bytes.
            if p != q { return p & 1 == 0 && q & 1 == 0 }
        }
        false
    }

    // The type of a part, or `NONE`.
    fn part_type(self, w: Whole, whole: u32, way: u32) -> u32 {
        var (ty, variant) = (whole, NONE)
        for step in self.steps(way).into_iter() {
            if step & 1 == 1 {
                variant = step >> 1
                continue
            }
            ty = writer.field_of(w, ty, variant, step >> 1)
            variant = NONE
        }
        if variant == NONE { ty } else { NONE }
    }

    fn may_point(inout self, w: Whole, ty: u32) -> bool {
        match self.points.get(ty) {
            Some(known) => return known,
            None => {}
        }
        var seen = List[u32].new()
        let made = points_in(w, ty, &seen)
        let _ = self.points.insert(ty, made)
        made
    }

    pub fn find(inout self, w: Whole, unit: u32) {
        let u = w.unit(unit)
        self.clear(u.locals.count)
        if w.options.copies { return }
        var big = List[bool].with_capacity(u.locals.count.to_usize())
        var has_big = false
        for local in 0..u.locals.count {
            let of = w.lists(unit).local(u, local)
            let ty = w.lists(unit).ty(u, of.ty)
            let size = if of.flags & (mir_types.IS_PARAM | mir_types.IS_LENT) == 0 && w.p.has(ty, known.IS_AGGREGATE) { w.layouts.size(ty) } else { 0 }
            let is_big = size > PLAIN_BYTES || (size > SMALL_BYTES && w.p.has(ty, known.DROPS))
            big.push(is_big)
            if is_big { has_big = true }
        }
        if !has_big { return }
        var f = Finder(unit: unit, events: List.new(), ends: List.new(), locals: List.new(), numbers: List.new(), pinned: List.new(), clash: List.new(), words: 0, hosts: List.new(), members: List.new())
        for number in 0..u.ins.count {
            f.note(w, w.lists(unit).instruction(u, number), &self)
            f.ends.push(f.events.len().wrapping_to_u32())
        }
        self.find_places(w, &f, big[..])
    }

    fn find_places(inout self, w: Whole, inout f: Finder, big: Slice[bool]) {
        let unit = f.unit
        let u = w.unit(unit)
        // What is only ever made and moved as a whole, or is in memory for a call, loses nothing by being in memory. The parts of others may be in registers.
        var in_calls = List[bool].filled(big.len(), false)
        var in_parts = List[bool].filled(big.len(), false)
        in_calls.set(checked 0, true)
        for number in 0..u.ins.count {
            let op = w.lists(unit).instruction(u, number).op
            let is_end = mir_types.is_end(op) || op == Op.Drop || op == Op.DropIf
            for event in f.events_of(number) {
                let of = w.lists(unit).place(u, event.place)
                if is_end { in_calls.set(checked of.local.to_usize(), true) } else if of.path != 0 && !w.p.has(w.lists(unit).ty(u, of.ty), known.IS_AGGREGATE) { in_parts.set(checked of.local.to_usize(), true) }
            }
        }
        var fits = List[bool].with_capacity(big.len())
        for local in 0..big.len() { fits.push(big[local] && (in_calls[checked local] || !in_parts[checked local])) }

        var is_cold = List[bool].filled(u.blocks.count.to_usize(), false)
        for block in 0..u.blocks.count {
            let last = w.lists(unit).instruction(u, w.lists(unit).block(u, block).end - 1)
            if last.op == Op.Switch {
                if last.flags & mir_types.COLD_TRUE != 0 { is_cold.set(checked last.b.to_usize(), true) }
                if last.flags & mir_types.COLD_FALSE != 0 { is_cold.set(checked last.c.to_usize(), true) }
            } else if last.op == Op.Choose {
                let count = w.lists(unit).number(u, last.c)
                for i in 0..count {
                    if w.lists(unit).number(u, last.c + 1 + count + i) != 0 { is_cold.set(checked w.lists(unit).number(u, last.c + 1 + i).to_usize(), true) }
                }
            }
        }

        f.numbers = List[u32].filled(big.len(), NONE)
        var pairs = List[Pair].new()
        var args = List[Given].new()
        for block in 0..u.blocks.count {
            let of = w.lists(unit).block(u, block)
            for number in of.first..of.end {
                let ins = w.lists(unit).instruction(u, number)
                if ins.op == Op.Use {
                    self.pair(w, &f, fits[..], ins.a, NONE, 0, ins.b, is_cold[checked block.to_usize()], &pairs)
                } else if ins.op == Op.Make || ins.op == Op.Tuple || ins.op == Op.Variant {
                    for i in 0..w.lists(unit).number(u, ins.b) {
                        self.pair(w, &f, fits[..], ins.a, if ins.op == Op.Variant { ins.c } else { NONE }, i + 1, w.lists(unit).number(u, ins.b + 1 + i), is_cold[checked block.to_usize()], &pairs)
                    }
                } else if ins.op == Op.Call {
                    let callee = w.middle.summaries.unit_of(w.lists(unit).function(u, ins.b))
                    if callee == NONE { continue }
                    for i in 0..w.lists(unit).number(u, ins.c + 1) {
                        let operand = w.lists(unit).number(u, ins.c + 2 + i)
                        let kind = mir_types.kind_of(operand)
                        if kind == mir_types.CONST || kind == mir_types.INOUT { continue }
                        let (ty, flags) = w.param(callee, i)
                        if flags & (mir_types.IS_MOVE | mir_types.IS_VAR) == 0 || flags & mir_types.IS_INOUT != 0 || !w.p.has(ty, known.IS_AGGREGATE) { continue }
                        let place = w.lists(unit).place(u, mir_types.number_of(operand))
                        if !fits[checked place.local.to_usize()] || self.way_of(w, unit, place.path) == NONE { continue }
                        let _ = f.enter(place.local)
                        args.push(Given(block: block, argument: i, place: mir_types.number_of(operand)))
                    }
                }
            }
        }
        if pairs.is_empty() && args.is_empty() { return }
        let after = f.find_clashes(w, args[..])
        for turn in 0..2 { for pair in pairs { if pair.is_cold == (turn == 1) { self.merge(w, &f, pair) } } }
        for (i, host) in f.hosts.iter().enumerate() {
            if host.local.to_usize() != i { self.hosts[checked f.locals[checked i].to_usize()] = Host(local: f.locals[checked host.local.to_usize()], way: host.way) }
        }
        for (i, arg) in args.iter().enumerate() {
            let needed = after[checked i * f.words..(i + 1) * f.words]
            let place = w.lists(unit).place(u, arg.place)
            let host = f.hosts[checked f.numbers[checked place.local.to_usize()].to_usize()]
            let own = self.way_of(w, unit, place.path)
            let at = self.joined(host.way, own)
            var is_needed = false
            for member in f.members[checked host.local.to_usize()].iter() {
                if has(needed, member) && !self.are_apart(at, f.hosts[checked member.to_usize()].way) { is_needed = true }
            }
            // Nothing else in the call may be there.
            var others = 0u32
            for event in f.events_of(w.lists(unit).block(u, arg.block).end - 1) {
                if event.what != What.Pins && self.share(place, w.lists(unit).place(u, event.place)) { others += 1 }
            }
            if !is_needed && others == 1 { let _ = self.given.insert((arg.block, arg.argument)) }
        }
    }

    // `field` is as in `same`.
    fn pair(inout self, w: Whole, inout f: Finder, fits: Slice[bool], to: u32, variant: u32, field: u32, operand: u32, is_cold: bool, inout pairs: List[Pair]) {
        if mir_types.kind_of(operand) == mir_types.CONST { return }
        let u = w.unit(f.unit)
        let (a, b) = (w.lists(f.unit).place(u, to), w.lists(f.unit).place(u, mir_types.number_of(operand)))
        if !fits[checked a.local.to_usize()] || !fits[checked b.local.to_usize()] { return }
        let (way, from) = (self.way_of(w, f.unit, a.path), self.way_of(w, f.unit, b.path))
        if way == NONE || from == NONE { return }
        let into = if field == 0 { way } else { self.field(way, variant, field - 1) }
        let (x, y) = (f.enter(a.local), f.enter(b.local))
        pairs.push(Pair(a: Host(local: x, way: into), b: Host(local: y, way: from), is_cold: is_cold))
    }

    // Puts one of the two into the other, with all that lies in it, if nothing is in the way.
    fn merge(inout self, w: Whole, inout f: Finder, pair: Pair) {
        let (of_a, of_b) = (f.hosts[checked pair.a.local.to_usize()], f.hosts[checked pair.b.local.to_usize()])
        var (a, b) = (of_a.local, of_b.local)
        if a == b { return }
        var (at_a, at_b) = (self.joined(of_a.way, pair.a.way), self.joined(of_b.way, pair.b.way))
        // The part of an `enum` is where it is in another value of the same type.
        while at_a != 0 && at_b != 0 && self.ways[checked at_a.to_usize()].step == self.ways[checked at_b.to_usize()].step {
            at_a = self.ways[checked at_a.to_usize()].before
            at_b = self.ways[checked at_b.to_usize()].before
        }
        if at_a != 0 || (at_b == 0 && f.locals[checked a.to_usize()] == RESULT) {
            swap(&a, &b)
            swap(&at_a, &at_b)
        }
        if at_a != 0 || f.locals[checked a.to_usize()] == RESULT || self.part_type(w, f.type_of(w, b), at_b) != f.type_of(w, a) { return }
        for x in f.members[checked a.to_usize()].iter() {
            let at_x = self.joined(at_b, f.hosts[checked x.to_usize()].way)
            for y in f.members[checked b.to_usize()].iter() {
                if (has(f.clashes(x), y) || has(f.clashes(y), x)) && !self.are_apart(at_x, f.hosts[checked y.to_usize()].way) { return }
            }
        }
        var moved = List[u32].new()
        swap(&moved, &f.members[checked a.to_usize()])
        for x in moved {
            let way = self.joined(at_b, f.hosts[checked x.to_usize()].way)
            f.hosts[checked x.to_usize()] = Host(local: b, way: way)
            f.members[checked b.to_usize()].push(x)
        }
    }
}

fn points_in(w: Whole, ty: u32, inout seen: List[u32]) -> bool {
    if seen.contains(ty) { return false }
    seen.push(ty)
    let of = w.item(ty)
    match of.kind {
        Kind.Slice => true,
        Kind.SliceMut => true,
        Kind.Ptr => true,
        Kind.LetPlace => true,
        Kind.InoutPlace => true,
        Kind.BoxedFn => true,
        Kind.Array => points_in(w, of.a, &seen),
        _ => {
            if ty == check_types.STR { return true }
            let owns = w.is_std(ty, names.LIST) || w.is_std(ty, names.BOX) || w.is_std(ty, names.STRING) || w.is_std(ty, names.BYTES)
            for field in w.p.known.fields(ty) {
                let is_own = owns && w.item(field).kind == Kind.Ptr
                if points_in(w, if is_own { w.item(field).a } else { field }, &seen) { return true }
            }
            false
        }
    }
}

fn has(bits: Slice[u64], number: u32) -> bool {
    bits[checked number.to_usize() / 64] >> (number % 64).to_u64() & 1 == 1
}

fn put(inout bits: List[u64], number: u32) {
    bits[checked number.to_usize() / 64] |= 1u64 << (number % 64).to_u64()
}

fn take(inout bits: List[u64], number: u32) {
    bits[checked number.to_usize() / 64] &= !(1u64 << (number % 64).to_u64())
}

type Finder {
    unit: u32,
    // Of all instructions, and where those of each one end.
    events: List[Event],
    ends: List[u32],
    // The locals that matter, and the number of each local among them, or `NONE`.
    locals: List[u32],
    numbers: List[u32],
    // The rest goes by these numbers. What something may point to.
    pinned: List[u64],
    // For each one, `words` with a bit for each that has to keep its value while it is written.
    clash: List[u64],
    words: usize,
    // The one that each one lies in, and where: at first, itself.
    hosts: List[Host],
    members: List[List[u32]],
}

impl Finder {
    fn enter(inout self, local: u32) -> u32 {
        let known = self.numbers[checked local.to_usize()]
        if known != NONE { return known }
        let number = self.locals.len().wrapping_to_u32()
        self.numbers.set(checked local.to_usize(), number)
        self.locals.push(local)
        self.hosts.push(Host(local: number, way: 0))
        self.members.push(List.filled(1, number))
        number
    }

    fn type_of(self, w: Whole, number: u32) -> u32 {
        let u = w.unit(self.unit)
        w.lists(self.unit).ty(u, w.lists(self.unit).local(u, self.locals[checked number.to_usize()]).ty)
    }

    fn clashes(self, number: u32) -> Slice[u64] {
        self.clash[checked number.to_usize() * self.words..(number.to_usize() + 1) * self.words]
    }

    fn events_of(self, number: u32) -> Slice[Event] {
        let first = if number == 0 { 0usize } else { self.ends[checked number.to_usize() - 1].to_usize() }
        self.events[checked first..self.ends[checked number.to_usize()].to_usize()]
    }

    fn add(inout self, what: What, place: u32) {
        self.events.push(Event(what: what, place: place))
    }

    fn operand(inout self, operand: u32) {
        let kind = mir_types.kind_of(operand)
        if kind == mir_types.CONST || operand == NONE { return }
        self.add(if kind == mir_types.MOVE { What.Moves } else if kind == mir_types.INOUT { What.Changes } else { What.Reads }, mir_types.number_of(operand))
    }

    // An operand of which a call does not take the value: the caller drops it.
    fn lent(inout self, operand: u32) {
        if operand == NONE || mir_types.kind_of(operand) == mir_types.CONST { return }
        self.add(if mir_types.kind_of(operand) == mir_types.INOUT { What.Changes } else { What.Reads }, mir_types.number_of(operand))
    }

    fn list(inout self, w: Whole, at: u32) {
        let u = w.unit(self.unit)
        for i in 0..w.lists(self.unit).number(u, at) { self.operand(w.lists(self.unit).number(u, at + 1 + i)) }
    }

    fn pin(inout self, operand: u32) {
        if operand != NONE && mir_types.kind_of(operand) != mir_types.CONST { self.add(What.Pins, mir_types.number_of(operand)) }
    }

    fn note(inout self, w: Whole, ins: Ins, inout all: InPlace) {
        let u = w.unit(self.unit)
        let m = self.unit
        // What the call may keep a pointer to, if its result or something it changes can have one.
        var (args_from, args) = (0u32, 0u32)
        match ins.op {
            Op.Goto => return,
            Op.Stop => return,
            Op.Unreachable => return,
            Op.Gone => return,
            Op.Return => return,
            Op.Switch => return self.operand(ins.a),
            Op.Check => return self.operand(ins.a),
            Op.Choose => return self.add(What.Reads, ins.a),
            Op.Drop => return self.add(What.Ends, ins.a),
            Op.DropIf => return self.add(What.Ends, ins.a),
            Op.Lend => {
                self.add(What.Reads, ins.b)
                return self.add(What.Pins, ins.b)
            }
            Op.Make => self.list(w, ins.b),
            Op.Array => self.list(w, ins.b),
            Op.Tuple => self.list(w, ins.b),
            Op.Variant => self.list(w, ins.b),
            Op.AtMost => self.list(w, ins.b),
            Op.Simd => self.list(w, ins.c),
            Op.Len => self.add(What.Reads, ins.b),
            Op.Tag => self.add(What.Reads, ins.b),
            Op.Address => {
                self.add(What.Reads, ins.b)
                self.add(What.Pins, ins.b)
            }
            Op.ExternGlobal => {}
            Op.Slice => {
                self.operand(ins.b)
                self.pin(ins.b)
            }
            Op.Load => self.lent(ins.b),
            Op.Store => {
                self.operand(ins.b)
                return self.add(What.Changes, mir_types.number_of(ins.a))
            }
            Op.Call => {
                let callee = w.middle.summaries.unit_of(w.lists(self.unit).function(u, ins.b))
                args_from = ins.c + 2
                args = w.lists(m).number(u, ins.c + 1)
                for i in 0..args {
                    let takes = callee != NONE && w.param(callee, i).1 & (mir_types.IS_MOVE | mir_types.IS_VAR) != 0
                    let operand = w.lists(m).number(u, args_from + i)
                    if takes { self.operand(operand) } else { self.lent(operand) }
                }
            }
            Op.CallBuiltin => {
                args_from = ins.c + 4
                args = w.lists(m).number(u, ins.c + 3)
                for i in 0..args { self.lent(w.lists(m).number(u, args_from + i)) }
            }
            Op.CallBoxed => {
                self.lent(ins.b)
                args_from = ins.c + 2
                args = w.lists(m).number(u, ins.c + 1)
                for i in 0..args { self.lent(w.lists(m).number(u, args_from + i)) }
            }
            Op.Inside => {
                if mir_types.kind_of(ins.b) != mir_types.CONST {
                    self.add(What.Changes, mir_types.number_of(ins.b))
                    self.pin(ins.b)
                }
                self.lent(w.lists(m).number(u, ins.c + 4))
                self.pin(w.lists(m).number(u, ins.c + 4))
            }
            Op.Spawn => {
                if ins.b != NONE && mir_types.kind_of(ins.b) != mir_types.CONST {
                    self.add(What.Changes, mir_types.number_of(ins.b))
                    self.pin(ins.b)
                }
                self.lent(w.lists(m).number(u, ins.c + 2))
                self.pin(w.lists(m).number(u, ins.c + 2))
            }
            Op.ParFor => {
                for i in 2u32..6 { self.lent(w.lists(m).number(u, ins.c + i)) }
                args_from = ins.c + 7
                args = w.lists(m).number(u, ins.c + 6)
                for i in 0..args { self.lent(w.lists(m).number(u, args_from + i)) }
            }
            Op.Select => {
                self.operand(ins.b)
                self.operand(w.lists(m).number(u, ins.c))
                self.operand(w.lists(m).number(u, ins.c + 1))
            }
            _ => self.operand(ins.b),
        }
        if args > 0 {
            var keeps = ins.a != NONE && all.may_point(w, self.type_at(w, ins.a))
            for i in 0..args {
                let operand = w.lists(m).number(u, args_from + i)
                if mir_types.kind_of(operand) == mir_types.INOUT && all.may_point(w, self.type_at(w, mir_types.number_of(operand))) { keeps = true }
            }
            if keeps { for i in 0..args { self.pin(w.lists(m).number(u, args_from + i)) } }
        }
        if ins.a != NONE { self.add(What.Writes, ins.a) }
    }

    fn type_at(self, w: Whole, place: u32) -> u32 {
        let u = w.unit(self.unit)
        w.lists(self.unit).ty(u, w.lists(self.unit).place(u, place).ty)
    }

    // The number of the local of an event, whether the event is about all of it, and whether where it is only depends on fixed parts.
    fn of_event(self, w: Whole, event: Event) -> (u32, bool, bool) {
        let u = w.unit(self.unit)
        let place = w.lists(self.unit).place(u, event.place)
        var (is_fixed, path) = (true, place.path)
        while path != 0 {
            let of = w.lists(self.unit).path(u, path)
            if of.step != Step.Field && of.step != Step.Variant { is_fixed = false }
            path = of.before
        }
        (self.numbers[checked place.local.to_usize()], place.path == 0, is_fixed)
    }

    // What has a value behind an instruction.
    fn run(self, w: Whole, number: u32, inout now: List[u64]) {
        for event in self.events_of(number) {
            let (of, is_whole, _) = self.of_event(w, event)
            if of != NONE && is_whole && (event.what == What.Moves || event.what == What.Ends) { take(&now, of) }
        }
        for event in self.events_of(number) {
            let of = self.of_event(w, event).0
            if of != NONE && (event.what == What.Writes || event.what == What.Changes) { put(&now, of) }
        }
    }

    // What is read later, in front of an instruction.
    fn back(self, w: Whole, number: u32, inout now: List[u64]) {
        for event in self.events_of(number) {
            let (of, is_whole, _) = self.of_event(w, event)
            if of != NONE && is_whole && event.what == What.Writes { take(&now, of) }
        }
        for event in self.events_of(number) {
            let (of, _, is_fixed) = self.of_event(w, event)
            if of != NONE && event.what != What.Pins && (event.what != What.Writes || !is_fixed) { put(&now, of) }
        }
    }

    // Finds `clash`, and gives what is needed behind the call of each argument.
    fn find_clashes(inout self, w: Whole, args: Slice[Given]) -> List[u64] {
        let u = w.unit(self.unit)
        let words = (self.locals.len() + 63) / 64
        self.words = words
        let blocks = u.blocks.count.to_usize()
        self.pinned = List[u64].filled(words, 0)
        self.clash = List[u64].filled(words * self.locals.len(), 0)
        for event in self.events {
            if event.what != What.Pins { continue }
            // Behind a pointer it is no part of the local.
            var (path, is_inside) = (w.lists(self.unit).place(u, event.place).path, true)
            while path != 0 {
                let of = w.lists(self.unit).path(u, path)
                if of.step == Step.Deref { is_inside = false }
                path = of.before
            }
            let of = self.of_event(w, event).0
            if of != NONE && is_inside { put(&self.pinned, of) }
        }

        // What may have a value at the start of each block. They stand in reverse postorder, so few rounds are enough.
        var first = List[u64].filled(words * blocks, 0)
        var is_met = List[bool].filled(blocks, false)
        is_met.set(checked 0, true)
        var now = List[u64].filled(words, 0)
        let extra = w.lists(self.unit).extra_of(u)
        var has_changed = true
        while has_changed {
            has_changed = false
            for b in 0..u.blocks.count {
                let block = b.to_usize()
                if !is_met[checked block] { continue }
                for k in 0..words { now[k] = first[checked block * words + k] }
                let of = w.lists(self.unit).block(u, b)
                for number in of.first..of.end { self.run(w, number, &now) }
                let last = w.lists(self.unit).instruction(u, of.end - 1)
                for i in 0..mir_types.target_count(extra, last) {
                    let to = mir_types.target(extra, last, i).to_usize()
                    if !is_met[checked to] {
                        is_met.set(checked to, true)
                        has_changed = true
                    }
                    for k in 0..words {
                        let old = first[checked to * words + k]
                        if now[k] & !old != 0 {
                            first.set(checked to * words + k, old | now[k])
                            has_changed = true
                        }
                    }
                }
            }
        }

        // What is read later, at the start of each block.
        let result = self.numbers[checked RESULT.to_usize()]
        var live = List[u64].filled(words * blocks, 0)
        has_changed = true
        while has_changed {
            has_changed = false
            for i in 0..u.blocks.count {
                let b = u.blocks.count - 1 - i
                if !is_met[checked b.to_usize()] { continue }
                self.live_behind(w, b, live[..], result, &now)
                let of = w.lists(self.unit).block(u, b)
                for j in 0..of.end - of.first { self.back(w, of.end - 1 - j, &now) }
                for k in 0..words {
                    let at = b.to_usize() * words + k
                    let old = live[checked at]
                    if now[k] & !old != 0 {
                        live.set(checked at, old | now[k])
                        has_changed = true
                    }
                }
            }
        }

        var after = List[u64].filled(words * args.len(), 0)
        var states = List[u64].new()
        var needed = List[u64].filled(words, 0)
        for b in 0..u.blocks.count {
            if !is_met[checked b.to_usize()] { continue }
            let of = w.lists(self.unit).block(u, b)
            for k in 0..words { now[k] = first[checked b.to_usize() * words + k] }
            states.clear()
            for number in of.first..of.end {
                self.run(w, number, &now)
                for k in 0..words { states.push(now[k]) }
            }
            self.live_behind(w, b, live[..], result, &now)
            for j in 0..of.end - of.first {
                let number = of.end - 1 - j
                for k in 0..words { needed[k] = (now[k] | self.pinned[checked k]) & states[checked (number - of.first).to_usize() * words + k] }
                let is_call = mir_types.is_call(w.lists(self.unit).instruction(u, number).op)
                self.note_clashes(w, number, needed[..], is_call)
                if is_call {
                    for (i, arg) in args.iter().enumerate() { if arg.block == b { for k in 0..words { after.set(checked i * words + k, needed[k]) } } }
                }
                self.back(w, number, &now)
            }
        }
        after
    }

    fn note_clashes(inout self, w: Whole, number: u32, needed: Slice[u64], is_call: bool) {
        let words = self.words
        let (from, to) = (if number == 0 { 0u32 } else { self.ends[checked number.to_usize() - 1] }, self.ends[checked number.to_usize()])
        for i in from..to {
            let event = self.events[checked i.to_usize()]
            if event.what != What.Writes && event.what != What.Changes { continue }
            let of = self.of_event(w, event).0
            if of == NONE { continue }
            let at = of.to_usize() * words
            for k in 0..words { self.clash.set(checked at + k, self.clash[checked at + k] | needed[checked k]) }
            // It may write its result before it has read everything.
            if is_call {
                for r in from..to {
                    let read = self.events[checked r.to_usize()]
                    let (other, _, is_fixed) = self.of_event(w, read)
                    if other != NONE && read.what != What.Pins && (read.what != What.Writes || !is_fixed) { self.clash.set(checked at + other.to_usize() / 64, self.clash[checked at + other.to_usize() / 64] | 1u64 << (other % 64).to_u64()) }
                }
            }
            self.clash.set(checked at + of.to_usize() / 64, self.clash[checked at + of.to_usize() / 64] & !(1u64 << (of % 64).to_u64()))
        }
    }

    fn live_behind(self, w: Whole, block: u32, live: Slice[u64], result: u32, inout now: List[u64]) {
        let u = w.unit(self.unit)
        let extra = w.lists(self.unit).extra_of(u)
        for k in 0..now.len() { now[k] = 0 }
        let last = w.lists(self.unit).instruction(u, w.lists(self.unit).block(u, block).end - 1)
        if last.op == Op.Return && result != NONE { put(&now, result) }
        for i in 0..mir_types.target_count(extra, last) {
            let next = mir_types.target(extra, last, i).to_usize()
            for k in 0..now.len() { now[k] |= live[checked next * self.words + k] }
        }
    }
}
