// Lists with columns: an array for each field of an `@soa` type.
//
// A place behind an index of such a list goes on with the number of a field, which is then the array it is in. An element as a whole has
// no place. The rest of lowering writes one all the same, and at its end each of them is split: a read makes the value out of its fields in
// a new local, and a write goes there first. The index is checked once, for the first field that is not `()`.

use base.names
use check.body.hir.Body
use check.body.hir.Node
use check.ty.check_types
use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Op
use mir.mir_types.Path
use mir.mir_types.Step
use mir.known
use mir.lower.Lowering
use mir.lower_program.Program
use mir.share_units
use parse.files.File
use parse.tree.NONE

// The fields of an element of a list with columns.
fn fields_in(p: Program, list: u32) -> Slice[u32] {
    p.known.fields(p.checked_program.heads.pool.list(p.checked_program.heads.pool.item(list))[checked 0])
}

// The number of the field whose access checks the index.
fn checked_field(fields: Slice[u32]) -> usize {
    for (i, ty) in fields.iter().enumerate() { if ty != check_types.UNIT { return i } }
    0
}

// Whether the elements of two lists are split in the same way.
pub fn are_alike(p: Program, a: u32, b: u32) -> bool {
    let (x, y) = (fields_in(p, a), fields_in(p, b))
    x.len() == y.len() && x.iter().zip(y.iter()).all(fn(of) => (of.0 == check_types.UNIT) == (of.1 == check_types.UNIT))
}

// Those that a `SortColumns` calls.
pub fn functions_of(b: Body, node: Node) -> Slice[u32] {
    let first = node.b.to_usize()
    b.extra[checked first + 4..first + 4 + 2 * b.extra[checked first + 3].to_usize()]
}

// The type behind a path that starts at a value of type `ty`, or `NONE`.
fn type_behind(p: Program, paths: Slice[Path], path: u32, ty: u32) -> u32 {
    let of = paths[checked path.to_usize()]
    if of.step == Step.Start { return ty }
    let before = type_behind(p, paths, of.before, ty)
    if before == NONE || of.step == Step.Variant { return before }
    let from = paths[checked of.before.to_usize()]
    share_units.part(p, before, of.step, if from.step == Step.Variant { from.number } else { NONE }, of.number).unwrap_or(NONE)
}

// Whether a path from a value of type `ty` ends at an element with columns, as a whole.
pub fn is_whole(p: Program, paths: Slice[Path], path: u32, ty: u32) -> bool {
    let of = paths[checked path.to_usize()]
    if !mir_types.is_index(of.step) { return false }
    let list = type_behind(p, paths, of.before, ty)
    list != NONE && p.has(list, known.HAS_COLUMNS)
}

impl Lowering {
    // Whether the place is an element of a list with columns, as a whole.
    pub fn is_element(self, p: Program, place: u32) -> bool {
        if !self.has_columns || place == NONE { return false }
        let of = self.place(place)
        is_whole(p, self.made.paths[..], of.path, self.made.types[checked self.made.locals[checked of.local.to_usize()].ty.to_usize()])
    }

    // Field `number` of an element. If it is not the one that checks the index, that is right.
    fn field_of(inout self, p: Program, element: u32, number: usize) -> u32 {
        let fields = p.known.fields(self.type_of(element))
        let of = self.place(element)
        let last = self.made.paths[checked of.path.to_usize()]
        let path = if number == checked_field(fields) { of.path } else { self.path(last.before, Step.SureIndex, last.number) }
        let whole = self.place_at(of.local, path, of.ty)
        self.part_of(p, whole, Step.Field, number.wrapping_to_u32(), fields[checked number])
    }

    // Writes all accesses to whole elements as those to their fields. The new locals stand behind all others.
    pub fn split_elements(inout self, p: Program) {
        self.split.clear()
        for i in 0..self.made.blocks.len() {
            let block = self.made.blocks[checked i]
            // One that nothing reaches was never written.
            if block.first == NONE || block.end == NONE { continue }
            let first = self.split.len().wrapping_to_u32()
            for k in block.first..block.end {
                let ins = self.made.ins[checked k.to_usize()]
                self.split_one(p, ins)
            }
            self.made.blocks[checked i].first = first
            self.made.blocks[checked i].end = self.split.len().wrapping_to_u32()
        }
        swap(&self.made.ins, &self.split)
    }

    fn split_one(inout self, p: Program, ins: Ins) {
        var new = ins
        let list = match ins.op {
            Op.Use => NONE,
            Op.Filled => NONE,
            Op.Drop => {
                if self.is_element(p, ins.a) { new.a = mir_types.number_of(self.read_element(p, mir_types.MOVE | ins.a, ins)) }
                return self.split.push(move new)
            }
            Op.Make => ins.b,
            Op.Array => ins.b,
            Op.Tuple => ins.b,
            Op.Variant => ins.b,
            Op.Call => ins.c + 1,
            Op.CallBuiltin => ins.c + 3,
            Op.CallBoxed => ins.c + 1,
            Op.ParFor => ins.c + 6,
            // Nothing else has such a value.
            _ => return self.split.push(move new),
        }
        if list == NONE { new.b = self.read_element(p, ins.b, ins) } else {
            for i in list + 1..list + 1 + self.made.extra[checked list.to_usize()] {
                let value = self.read_element(p, self.made.extra[checked i.to_usize()], ins)
                self.made.extra[checked i.to_usize()] = value
            }
        }
        // A call has a local for its value.
        if mir_types.is_end(ins.op) || !self.is_element(p, ins.a) { return self.split.push(move new) }
        let value = self.temp(p, self.type_of(ins.a))
        new.a = value
        self.split.push(move new)
        let fields = p.known.fields(self.type_of(value))
        for (i, ty) in fields.iter().enumerate() {
            if is_nothing(fields, i) { continue }
            let to = self.field_of(p, ins.a, i)
            let from = self.part_of(p, value, Step.Field, i.wrapping_to_u32(), ty)
            self.split.push(Ins(op: Op.Use, flags: ins.flags, a: to, b: self.owned(p, from), c: NONE, node: ins.node))
        }
    }

    // The operand, or one for a new local with its value if it is an element.
    fn read_element(inout self, p: Program, value: u32, ins: Ins) -> u32 {
        if mir_types.kind_of(value) == mir_types.CONST || !self.is_element(p, mir_types.number_of(value)) { return value }
        let element = mir_types.number_of(value)
        let ty = self.type_of(element)
        let fields = p.known.fields(ty)
        let base = self.waiting.len()
        for i in 0..fields.len() {
            let part = if is_nothing(fields, i) { self.unit(p) } else { mir_types.kind_of(value) | self.field_of(p, element, i) }
            self.waiting.push(part)
        }
        let list = self.take_waiting(base)
        let whole = self.temp(p, ty)
        self.split.push(Ins(op: Op.Make, flags: ins.flags, a: whole, b: list, c: NONE, node: ins.node))
        mir_types.kind_of(value) | whole
    }

    // `sort_by_key`: a list of the keys, the order that they have, and then each column is put in that order.
    pub fn sort_columns(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        let (index, key, order) = (b.number(node.b), b.number(node.b + 1), b.number(node.b + 2))
        let columns = b.number(node.b + 3)
        let key_type = b.node(key).ty
        var list = self.place_of(p, f, b, node.a)
        if self.has_ended { return NONE }
        list = self.hold_indices(p, list, id)
        let (len, keys, perm, status, tested) = (self.temp(p, check_types.USIZE), self.temp(p, check_types.USIZE), self.temp(p, check_types.USIZE), self.temp(p, check_types.I32), self.temp(p, check_types.BOOL))
        let (zero, one, two) = (self.number(p, 0, check_types.USIZE), self.number(p, 1, check_types.USIZE), self.number(p, 2, check_types.USIZE))
        let (sorts, test, inside, sorted, turns, asks, gathers, frees, behind) = (self.new_block(), self.new_block(), self.new_block(), self.new_block(), self.new_block(), self.new_block(), self.new_block(), self.new_block(), self.new_block())
        self.push(Op.Len, 0, len, list, NONE, id)
        self.push(Op.GreaterEq, 0, tested, mir_types.COPY | len, two, id)
        self.end(Op.Switch, 0, mir_types.COPY | tested, sorts, behind, id)
        self.begin(sorts)
        self.raw(p, names.MEM_ALLOC, keys, key_type, [len][..], id)
        let count = self.local_place(p, index)
        self.push(Op.Use, 0, count, zero, NONE, id)
        self.jump(test, id)
        self.begin(test)
        self.push(Op.Less, 0, tested, mir_types.COPY | count, mir_types.COPY | len, id)
        self.end(Op.Switch, 0, mir_types.COPY | tested, inside, sorted, id)
        self.begin(inside)
        let base = self.cleanups.len()
        let value = self.expr(p, f, b, key)
        // The key says how it ends, but it cannot leave the loop.
        self.raw(p, names.MEM_WRITE, NONE, key_type, [keys, count, self.owned(p, value)][..], id)
        self.leave(p, f, b, base, id)
        self.push(Op.Add, 0, count, mir_types.COPY | count, one, id)
        self.jump(test, id)
        self.begin(sorted)
        self.raw(p, names.MEM_ALLOC, perm, check_types.USIZE, [len][..], id)
        self.call_plain(order, status, [keys, perm, len][..], id)
        self.raw(p, names.MEM_DEALLOC, NONE, key_type, [keys, len][..], id)
        let (turned, mixed) = (self.number(p, 1, check_types.I32), self.number(p, 2, check_types.I32))
        self.push(Op.EqualTo, 0, tested, mir_types.COPY | status, turned, id)
        self.end(Op.Switch, 0, mir_types.COPY | tested, turns, asks, id)
        for is_turn in [true, false][..] {
            self.begin(if is_turn { turns } else { gathers })
            for i in 0..columns {
                let fields = p.known.fields(self.type_of(list))
                let column = self.part_of(p, list, Step.Field, i, fields[checked i.to_usize()])
                let address = self.temp(p, check_types.USIZE)
                self.raw(p, names.ADDR, address, p.checked_program.heads.pool.item(self.type_of(column)).a, [column][..], id)
                let function = b.number(node.b + 4 + 2 * i + (if is_turn { 0 } else { 1 }))
                if is_turn { self.call_plain(function, NONE, [address, len][..], id) } else { self.call_plain(function, NONE, [address, perm, len][..], id) }
            }
            self.jump(frees, id)
        }
        self.begin(asks)
        self.push(Op.EqualTo, 0, tested, mir_types.COPY | status, mixed, id)
        self.end(Op.Switch, 0, mir_types.COPY | tested, gathers, frees, id)
        self.begin(frees)
        self.raw(p, names.MEM_DEALLOC, NONE, check_types.USIZE, [perm, len][..], id)
        self.jump(behind, id)
        self.begin(behind)
        self.unit(p)
    }

    // Calls a function that only the compiler knows, for the type `of`. The value goes to a place, if that is not `NONE`.
    fn raw(inout self, p: Program, name: u32, to: u32, of: u32, args: Slice[u32], node: u32) {
        if self.has_ended { return }
        let behind = self.new_block()
        let ty = self.type_number(p, of)
        let at = self.made.extra.len().wrapping_to_u32()
        for number in [behind, ty, NONE, args.len().wrapping_to_u32()][..] { self.made.extra.push(number) }
        for arg in args { self.made.extra.push(arg) }
        self.end(Op.CallBuiltin, 0, to, name, at, node)
        self.begin(behind)
    }

    fn call_plain(inout self, item: u32, to: u32, args: Slice[u32], node: u32) {
        let function = self.function_number(item)
        let behind = self.new_block()
        let at = self.made.extra.len().wrapping_to_u32()
        for number in [behind, args.len().wrapping_to_u32()][..] { self.made.extra.push(number) }
        for arg in args { self.made.extra.push(arg) }
        self.end(Op.Call, 0, to, function, at, node)
        self.begin(behind)
    }
}

// Whether a field holds nothing and its access checks nothing.
fn is_nothing(fields: Slice[u32], number: usize) -> bool {
    fields[checked number] == check_types.UNIT && number != checked_field(fields)
}
