// A copy of one unit that can be changed. New blocks and instructions come behind the others, and `Sealer` puts all of it in order again.

use mir.mir_types
use mir.mir_types.Block
use mir.mir_types.Const
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Local
use mir.mir_types.Op
use mir.mir_types.Path
use mir.mir_types.Place
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.seal_unit.Sealer
use parse.tree.NONE
use prove.prove_places

pub type Draft {
    pub m: Lists,
    // By block: whether it is in the loop that `copy_blocks` copies.
    pub inside: List[bool],
    // The unit that it was, for what stays the same.
    of: Unit,
    // What new instructions say about where they come from.
    pub node: u32,
    // By block of the loop: its copy.
    copies: List[u32],
    slots: List[u32],
}

fn add_all[T: Copy](from: List[T], of: mir_types.Range, inout to: List[T]) {
    to.clear()
    for i in of.first.to_usize()..of.first.to_usize() + of.count.to_usize() { to.push(move from[checked i]) }
}

fn no_unit() -> Unit {
    let none = mir_types.Range(first: 0, count: 0)
    Unit(item: NONE, body: NONE, inner: NONE, params: 0, ins: none, blocks: none, locals: none, places: none, paths: none, consts: none, extra: none, preds: none, types: none, functions: none)
}

impl Draft {
    pub fn new() -> Draft {
        Draft(m: Lists.new(), inside: List.new(), of: no_unit(), node: NONE, copies: List.new(), slots: List.new())
    }

    pub fn start(inout self, m: Lists, u: Unit) {
        self.of = u
        add_all(m.ins, u.ins, &self.m.ins)
        add_all(m.blocks, u.blocks, &self.m.blocks)
        add_all(m.locals, u.locals, &self.m.locals)
        add_all(m.places, u.places, &self.m.places)
        add_all(m.paths, u.paths, &self.m.paths)
        add_all(m.consts, u.consts, &self.m.consts)
        add_all(m.extra, u.extra, &self.m.extra)
        add_all(m.types, u.types, &self.m.types)
        add_all(m.functions, u.functions, &self.m.functions)
        self.inside.clear()
        for _ in 0..u.blocks.count { self.inside.push(false) }
    }

    // What there is now. It says nothing about loops and what comes before a block.
    pub fn unit(self) -> Unit {
        let u = self.of
        Unit(
            item: u.item, body: u.body, inner: u.inner, params: u.params, ins: mir_types.range_of(0, self.m.ins.len()), blocks: mir_types.range_of(0, self.m.blocks.len()), preds: mir_types.range_of(0, 0),
            locals: mir_types.range_of(0, self.m.locals.len()), places: mir_types.range_of(0, self.m.places.len()), paths: mir_types.range_of(0, self.m.paths.len()), consts: mir_types.range_of(0, self.m.consts.len()),
            extra: mir_types.range_of(0, self.m.extra.len()), types: mir_types.range_of(0, self.m.types.len()), functions: mir_types.range_of(0, self.m.functions.len()),
        )
    }

    pub fn seal(self, inout sealer: Sealer, inout to: Lists) -> Unit {
        sealer.order_blocks(self.m)
        sealer.seal(self.m, self.of.item, self.of.body, self.of.inner, self.of.params, &to)
    }

    pub fn ty(inout self, id: u32) -> u32 {
        for (i, of) in self.m.types.iter().enumerate() { if of == id { return i.wrapping_to_u32() } }
        self.m.types.push(id)
        self.m.types.len().wrapping_to_u32() - 1
    }

    pub fn function(inout self, item: u32) -> u32 {
        for (i, of) in self.m.functions.iter().enumerate() { if of == item { return i.wrapping_to_u32() } }
        self.m.functions.push(item)
        self.m.functions.len().wrapping_to_u32() - 1
    }

    // The operand that is a number without a sign.
    pub fn number(inout self, id: u32, value: u64) -> u32 {
        let ty = self.ty(id)
        for (i, of) in self.m.consts.iter().enumerate() { if of.kind == ConstKind.Int && of.ty == ty && of.low == value && of.high == 0 { return mir_types.CONST | i.wrapping_to_u32() } }
        self.m.consts.push(Const(kind: ConstKind.Int, ty: ty, low: value, high: 0))
        mir_types.CONST | (self.m.consts.len().wrapping_to_u32() - 1)
    }

    fn typed_place(inout self, local: u32, path: u32, ty: u32) -> u32 {
        for (i, of) in self.m.places.iter().enumerate() { if of.local == local && of.path == path { return i.wrapping_to_u32() } }
        self.m.places.push(Place(local: local, path: path, ty: ty))
        self.m.places.len().wrapping_to_u32() - 1
    }

    // The number of a place, which is also the operand that copies it.
    pub fn place(inout self, local: u32, path: u32, id: u32) -> u32 {
        let ty = self.ty(id)
        self.typed_place(local, path, ty)
    }

    pub fn path(inout self, before: u32, step: Step, number: u32) -> u32 {
        for (i, of) in self.m.paths.iter().enumerate() { if of.before == before && of.step == step && of.number == number { return i.wrapping_to_u32() } }
        self.m.paths.push(Path(before: before, step: step, number: number))
        self.m.paths.len().wrapping_to_u32() - 1
    }

    pub fn local_of(self, operand: u32) -> u32 {
        self.m.places[checked mir_types.number_of(operand).to_usize()].local
    }

    // Begins a block. Until `end`, what is made goes there.
    pub fn new_block(inout self) -> u32 {
        let first = self.m.ins.len().wrapping_to_u32()
        self.m.blocks.push(Block(first: first, end: first, preds: 0, pred_count: 0, in_loop: NONE, around: NONE))
        self.inside.push(false)
        self.m.blocks.len().wrapping_to_u32() - 1
    }

    pub fn push(inout self, op: Op, a: u32, b: u32, c: u32) {
        // The program has not written the sum.
        let flags = if op == Op.Add || op == Op.Sub || op == Op.Mul { mir_types.WRAPS } else { 0u8 }
        self.m.ins.push(Ins(op: op, flags: flags, a: a, b: b, c: c, node: self.node))
    }

    // The value of an instruction in a local of its own.
    pub fn make(inout self, op: Op, id: u32, a: u32, b: u32) -> u32 {
        let ty = self.ty(id)
        let local = self.m.locals.len().wrapping_to_u32()
        self.m.locals.push(Local(ty: ty, flags: mir_types.IS_VAR, from: NONE))
        let to = self.typed_place(local, 0, ty)
        self.push(op, to, a, b)
        to
    }

    pub fn end(inout self, op: Op, a: u32, b: u32, c: u32) {
        self.push(op, a, b, c)
        let last = self.m.blocks.len() - 1
        self.m.blocks[checked last].end = self.m.ins.len().wrapping_to_u32()
    }

    pub fn last_of(self, block: u32) -> usize {
        self.m.blocks[checked block.to_usize()].end.to_usize() - 1
    }

    pub fn way_count(self, block: u32) -> u32 {
        mir_types.target_count(self.m.extra[..], self.m.ins[checked self.last_of(block)])
    }

    pub fn way(self, block: u32, number: u32) -> u32 {
        mir_types.target(self.m.extra[..], self.m.ins[checked self.last_of(block)], number)
    }

    pub fn set_way(inout self, block: u32, number: u32, to: u32) {
        let at = self.last_of(block)
        let ins = self.m.ins[checked at]
        match ins.op {
            Op.Goto => { self.m.ins[checked at].a = to }
            Op.Check => { self.m.ins[checked at].b = to }
            Op.Switch => { if number == 0 { self.m.ins[checked at].b = to } else { self.m.ins[checked at].c = to } }
            Op.Choose => { self.m.extra[checked (ins.c + 1 + number).to_usize()] = to }
            _ => { self.m.extra[checked ins.c.to_usize()] = to }
        }
    }

    // Copies the blocks in `inside`, which use the same locals. Ways to one of them lead to its copy there. Gives the copy of `header`.
    pub fn copy_blocks(inout self, header: u32) -> u32 {
        self.copies.clear()
        let count = self.m.blocks.len()
        for b in 0..count {
            if !self.inside[checked b] {
                self.copies.push(NONE)
                continue
            }
            let of = self.m.blocks[checked b]
            let copy = self.new_block()
            self.copies.push(copy)
            for i in of.first.to_usize()..of.end.to_usize() {
                var ins = self.m.ins[checked i]
                self.copy_extra(&ins)
                self.m.ins.push(move ins)
            }
            self.m.blocks[checked copy.to_usize()].end = self.m.ins.len().wrapping_to_u32()
        }
        for b in 0..count {
            let copy = self.copies[checked b]
            if copy == NONE { continue }
            for k in 0..self.way_count(copy) {
                let to = self.copies[checked self.way(copy, k).to_usize()]
                if to != NONE { self.set_way(copy, k, to) }
            }
        }
        self.copies[checked header.to_usize()]
    }

    // Each instruction has its own numbers in `extra`.
    fn copy_extra(inout self, inout ins: Ins) {
        let (in_b, in_c) = extra_counts(self.m.extra[..], ins)
        if in_b != 0 { ins.b = self.copy_numbers(ins.b, in_b) }
        if in_c != 0 { ins.c = self.copy_numbers(ins.c, in_c) }
    }

    fn copy_numbers(inout self, first: u32, count: u32) -> u32 {
        let to = self.m.extra.len().wrapping_to_u32()
        for i in first.to_usize()..first.to_usize() + count.to_usize() {
            let number = self.m.extra[checked i]
            self.m.extra.push(number)
        }
        to
    }

    // All ways to the block from those that are not in `inside` lead to another one.
    pub fn lead_to(inout self, block: u32, to: u32) {
        for b in 0..self.m.blocks.len().wrapping_to_u32() {
            let of = self.m.blocks[checked b.to_usize()]
            if self.inside[checked b.to_usize()] || of.first == of.end { continue }
            for k in 0..self.way_count(b) { if self.way(b, k) == block { self.set_way(b, k, to) } }
        }
    }

    // Everything behind the instruction gets a block of its own, whose number this gives. The instruction has to become a jump there.
    pub fn split(inout self, block: u32, at: usize) -> u32 {
        let end = self.m.blocks[checked block.to_usize()].end.to_usize()
        let rest = self.new_block()
        for i in at + 1..end {
            let ins = self.m.ins[checked i]
            self.m.ins.push(move ins)
        }
        self.m.blocks[checked rest.to_usize()].end = self.m.ins.len().wrapping_to_u32()
        self.m.blocks[checked block.to_usize()].end = (at + 1).wrapping_to_u32()
        rest
    }

    pub fn remove(inout self, block: u32, at: usize) {
        let end = self.m.blocks[checked block.to_usize()].end.to_usize()
        for i in at + 1..end {
            let ins = self.m.ins[checked i]
            self.m.ins[checked i - 1] = ins
        }
        self.m.blocks[checked block.to_usize()].end = (end - 1).wrapping_to_u32()
    }

    // No check for the `number`th index in the places of an instruction.
    pub fn mark_sure(inout self, at: u32, number: u32) {
        let u = self.unit()
        let ins = self.m.instruction(u, at)
        slots_of(self.m, u, ins, &self.slots)
        var before = 0u32
        for i in 0..self.slots.len() {
            let slot = self.slots[checked i]
            let operand = read_slot(self.m, ins, slot)
            let place = self.m.place(u, mir_types.number_of(operand))
            let count = prove_places.index_count(self.m, u, place.path)
            if number >= before + count {
                before += count
                continue
            }
            let path = self.sure_path(place.path, before + count - 1 - number)
            let new = mir_types.kind_of(operand) | self.typed_place(place.local, path, place.ty)
            return self.write_slot(at, slot, new)
        }
        assert(false)
    }

    // The place of a whole local.
    pub fn whole_place(inout self, local: u32) -> u32 {
        let ty = self.m.locals[checked local.to_usize()].ty
        self.typed_place(local, 0, ty)
    }

    // A new block that only copies or moves a place to another one and goes on.
    pub fn move_block(inout self, from: u32, to: u32, next: u32, moves: bool) -> u32 {
        let block = self.new_block()
        self.push(Op.Use, to, (if moves { mir_types.MOVE } else { mir_types.COPY }) | from, NONE)
        self.end(Op.Goto, next, NONE, NONE)
        block
    }

    // Gives a copied block locals of its own. `locals` has the new one for each of the unit so far, and `flags` says what a new one is.
    pub fn rename_locals(inout self, block: u32, inout locals: List[u32], flags: fn(Local, u32) -> u32) {
        let of = self.m.blocks[checked block.to_usize()]
        for at in of.first..of.end {
            let ins = self.m.ins[checked at.to_usize()]
            if ins.op == Op.Goto || ins.op == Op.Return || ins.op == Op.Stop || ins.op == Op.Unreachable { continue }
            let u = self.unit()
            slots_of(self.m, u, ins, &self.slots)
            for i in 0..self.slots.len() {
                let slot = self.slots[checked i]
                let operand = read_slot(self.m, ins, slot)
                let place = self.m.places[checked mir_types.number_of(operand).to_usize()]
                let local = self.renamed(place.local, &locals, flags)
                let path = self.renamed_path(place.path, &locals, flags)
                self.write_slot(at, slot, mir_types.kind_of(operand) | self.typed_place(local, path, place.ty))
            }
            if ins.op == Op.Lend {
                let local = self.renamed(ins.a, &locals, flags)
                self.m.ins[checked at.to_usize()].a = local
            }
        }
    }

    fn renamed(inout self, local: u32, inout locals: List[u32], flags: fn(Local, u32) -> u32) -> u32 {
        if locals[checked local.to_usize()] == NONE {
            locals.set(checked local.to_usize(), self.m.locals.len().wrapping_to_u32())
            let of = self.m.locals[checked local.to_usize()]
            self.m.locals.push(Local(ty: of.ty, flags: flags(of, local), from: NONE))
        }
        locals[checked local.to_usize()]
    }

    fn renamed_path(inout self, path: u32, inout locals: List[u32], flags: fn(Local, u32) -> u32) -> u32 {
        let of = self.m.paths[checked path.to_usize()]
        if of.step == Step.Start { return path }
        let before = self.renamed_path(of.before, &locals, flags)
        let number = if mir_types.is_index(of.step) { self.renamed(of.number, &locals, flags) } else { of.number }
        self.path(before, of.step, number)
    }

    fn write_slot(inout self, at: u32, slot: u32, new: u32) {
        if slot >= IN_EXTRA { self.m.extra[checked (slot - IN_EXTRA).to_usize()] = new } else if slot == 0 { self.m.ins[checked at.to_usize()].a = new } else if slot == 1 { self.m.ins[checked at.to_usize()].b = new } else { self.m.ins[checked at.to_usize()].c = new }
    }

    // The path where the index with so many others behind it is sure.
    fn sure_path(inout self, path: u32, behind: u32) -> u32 {
        let of = self.m.paths[checked path.to_usize()]
        if mir_types.is_index(of.step) && behind == 0 { return self.path(of.before, Step.SureIndex, of.number) }
        let before = self.sure_path(of.before, if mir_types.is_index(of.step) { behind - 1 } else { behind })
        self.path(before, of.step, of.number)
    }
}

// How many numbers in `extra` belong to `b` and to `c`.
fn extra_counts(extra: Slice[u32], ins: Ins) -> (u32, u32) {
    match ins.op {
        Op.Make => (counted(extra, ins.b), 0),
        Op.Array => (counted(extra, ins.b), 0),
        Op.Tuple => (counted(extra, ins.b), 0),
        Op.Variant => (counted(extra, ins.b), 0),
        Op.AtMost => (counted(extra, ins.b), 4 * counted(extra, ins.b)),
        Op.Slice => (0, 2),
        Op.Select => (0, 2),
        Op.Lanes => (0, 2),
        Op.Simd => (0, counted(extra, ins.c) + counted(extra, ins.c + counted(extra, ins.c))),
        Op.Choose => (0, 4 * extra[checked ins.c.to_usize()] - 1),
        Op.Check => (0, 3),
        Op.Call => (0, 1 + counted(extra, ins.c + 1)),
        Op.CallBoxed => (0, 1 + counted(extra, ins.c + 1)),
        Op.CallBuiltin => (0, 3 + counted(extra, ins.c + 3)),
        Op.Inside => (0, 5),
        Op.Spawn => (0, 3),
        Op.ParFor => (0, 6 + counted(extra, ins.c + 6)),
        _ => (0, 0),
    }
}

// Of a list `[n, numbers]`.
fn counted(extra: Slice[u32], at: u32) -> u32 {
    1 + extra[checked at.to_usize()]
}

// Where an instruction has an operand: 0 to 2 for `a` to `c`, or this and the place in `extra`.
comptime let IN_EXTRA: u32 = 3

fn read_slot(m: Lists, ins: Ins, slot: u32) -> u32 {
    if slot >= IN_EXTRA { m.extra[checked (slot - IN_EXTRA).to_usize()] } else if slot == 0 { ins.a } else if slot == 1 { ins.b } else { ins.c }
}

// Where the places are that `prove.places.of` gives, in the same order.
fn slots_of(m: Lists, u: Unit, ins: Ins, inout to: List[u32]) {
    to.clear()
    let (b, c) = (IN_EXTRA + ins.b, IN_EXTRA + ins.c)
    match ins.op {
        Op.Switch => to.push(0),
        Op.Check => to.push(0),
        Op.Choose => to.push(0),
        Op.Drop => to.push(0),
        Op.Make => push_list(m, u, ins.b, &to),
        Op.Array => push_list(m, u, ins.b, &to),
        Op.Tuple => push_list(m, u, ins.b, &to),
        Op.Variant => push_list(m, u, ins.b, &to),
        Op.AtMost => push_list(m, u, ins.b, &to),
        Op.Simd => push_list(m, u, ins.c, &to),
        Op.Call => push_list(m, u, ins.c + 1, &to),
        Op.CallBuiltin => push_list(m, u, ins.c + 3, &to),
        Op.CallBoxed => {
            to.push(1)
            push_list(m, u, ins.c + 1, &to)
        }
        Op.Slice => to.extend_from_slice([1u32, c, c + 1][..]),
        Op.Select => to.extend_from_slice([1u32, c, c + 1][..]),
        Op.Lanes => to.extend_from_slice([1u32, c][..]),
        Op.Inside => to.extend_from_slice([1u32, c + 4][..]),
        Op.Spawn => to.extend_from_slice([1u32, c + 2][..]),
        Op.ParFor => {
            to.extend_from_slice([c + 2, c + 3, c + 4][..])
            push_list(m, u, ins.c + 6, &to)
            to.push(c + 5)
        }
        _ => {
            to.push(1)
            if prove_places.is_binary(ins.op) || ins.op == Op.Load || ins.op == Op.Store { to.push(2) }
        }
    }
    if ins.op != Op.Switch && ins.op != Op.Check && ins.op != Op.Choose && ins.op != Op.Drop && ins.op != Op.Lend { to.push(0) }
    to.retain(fn(slot) => read_slot(m, ins, slot) != NONE && mir_types.kind_of(read_slot(m, ins, slot)) != mir_types.CONST)
    // The two have to agree.
    var all = List[u32].new()
    prove_places.of(m, u, ins, &all)
    assert(all.len() == to.len())
    for i in 0..all.len() { assert(mir_types.number_of(read_slot(m, ins, to[i])) == all[checked i]) }
}

fn push_list(m: Lists, u: Unit, at: u32, inout to: List[u32]) {
    for i in 0..m.number(u, at) { to.push(IN_EXTRA + at + 1 + i) }
}
