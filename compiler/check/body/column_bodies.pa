// The bodies of the methods that a list of an `@soa` type has. Std has them for lists with one array, so here they are made from the
// fields of the elements: the list has a pointer for each, then its length and its capacity.
//
// They are typed code like that of `derived`, so all that comes later sees nothing new. All nodes have no place in a file.
//
//     column_bodies.make(&checker, &heads, sources, row, list)    // that of the function `row` of std, or `None` if there is no such method

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.abilities.Answer
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.decl.heads
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Body
use check.body.hir.Fact
use check.body.hir.Op
use check.body.hir.Term
use check.decl.lookup
use check.decl.lookup.Method
use check.body.check_loops
use check.body.methods.method_item
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

type Columns {
    // The types of the list and its elements, and of each field: the value and the pointer to the array.
    list: u32,
    of: u32,
    fields: List[(u32, u32)],
    // Something happens when an element goes away: its own `drop`, or that of a field.
    owns: bool,
    has_drop: bool,
    fields_own: bool,
}

comptime let NOWHERE: tree.Node = tree.Node(kind: NodeKind.Unit, first: NONE, last: NONE, a: 0, b: 0)

// The list is always the first parameter.
comptime let SELF: u32 = 0

pub fn make(inout c: Checker, inout h: Heads, s: Sources, row: RowId, list: u32) -> Option[Body] {
    let name = h.decls.rows[checked row].name
    if name != names.LEN && name != names.NEW && name != names.DROP_METHOD && name != names.CLONE_METHOD && (name < names.IS_EMPTY || name > names.WITH_CAPACITY) { return None }
    let l = match columns_of(&h, s, list) {
        Ok(l) => l,
        Err(_) => return None,
    }
    let spot = h.spot(s, row)
    c.start(h, row, spot.which, spot.part)
    let made = c.column_body(&h, s, l, name)
    c.pending = None
    c.clear()
    if made.is_err() || c.is_open { return None }
    Some(c.body.take())
}

fn columns_of(inout h: Heads, s: Sources, list: u32) -> Result[Columns, Fail] {
    let of = h.pool.list(h.pool.item(list))[checked 0]
    let row = h.pool.item(of).row()
    var l = Columns(list: list, of: of, fields: List.new(), owns: h.needs_drop(s, of) == Answer.Yes, has_drop: h.impls.of_trait(h.decls.std_item(names.DROP), row.n) != NO_ROW, fields_own: false)
    for i in 0..h.of(row).len() {
        let ty = h.field(s, of, i)?
        l.fields.push((ty, h.pool.of_type(Kind.Ptr, ty)))
        if h.needs_drop(s, ty) == Answer.Yes { l.fields_own = true }
    }
    Ok(l)
}

// Whether the program itself says how a value of the type is copied.
fn has_written_copy(h: Heads, ty: u32) -> bool {
    let item = h.pool.item(ty)
    if item.kind != Kind.Declared || h.decls.module(h.decls.rows[checked item.row()]) == STD { return false }
    let imp = h.impls.of_trait(h.decls.std_item(names.CLONE), item.a)
    imp != NO_ROW && !heads.is_type(h.decls.rows[checked imp].kind)
}

// Whether `.clone()` does no more than copy the bits.
fn copies_bits(inout h: Heads, s: Sources, ty: u32) -> Result[bool, Fail] {
    if h.needs_drop(s, ty) != Answer.No || has_written_copy(h, ty) { return Ok(false) }
    let item = h.pool.item(ty)
    if item.kind == Kind.Array { return copies_bits(&h, s, item.a) }
    if item.kind != Kind.Tuple && item.kind != Kind.Declared { return Ok(true) }
    for i in 0..h.fields_of_any(s, ty)? {
        let part = h.field_of_any(s, ty, i)?
        if !copies_bits(&h, s, part)? { return Ok(false) }
    }
    Ok(true)
}

impl Checker {
    fn column_body(inout self, inout h: Heads, s: Sources, l: Columns, name: u32) -> Result[(), Fail] {
        self.body.result = check_types.UNIT
        // Which of the parameters are an index of an element.
        var indices = 0u32
        if name != names.NEW && name != names.WITH_CAPACITY {
            let changes = name != names.LEN && name != names.IS_EMPTY && name != names.CAPACITY && name != names.CLONE_METHOD
            let _ = self.add_local(names.NO_NAME, l.list, if changes { hir.IS_INOUT | hir.IS_VAR } else { 0 })
        }
        if name == names.WITH_CAPACITY || name == names.RESERVE || name == names.SET_METHOD || name == names.SWAP || name == names.TRUNCATE {
            let _ = self.add_local(names.NO_NAME, check_types.USIZE, 0)
            if name == names.SET_METHOD { indices = 1 }
        }
        if name == names.SWAP {
            let _ = self.add_local(names.NO_NAME, check_types.USIZE, 0)
            indices = 2
        }
        if name == names.PUSH || name == names.SET_METHOD { let _ = self.add_local(names.NO_NAME, l.of, hir.IS_MOVE) }
        self.body.params = self.body.locals.len().wrapping_to_u32()
        for i in 1..indices + 1 { self.is_index(i) }
        let base = self.waiting.len()
        var tail = NONE
        if name == names.NEW || name == names.WITH_CAPACITY || name == names.CLONE_METHOD {
            self.body.result = l.list
            tail = if name == names.NEW { self.empty_columns(&h, l) } else if name == names.WITH_CAPACITY { self.new_columns(&h, l) } else { self.copied_columns(&h, s, l)? }
        } else if name == names.LEN || name == names.CAPACITY {
            self.body.result = check_types.USIZE
            tail = if name == names.LEN { self.count_of(l, SELF) } else { self.room_of(l) }
        } else if name == names.IS_EMPTY {
            self.body.result = check_types.BOOL
            tail = self.is_empty(&h, l)
        } else if name == names.POP {
            tail = self.popped(&h, l)
        } else if name == names.RESERVE {
            self.grow(&h, l)
        } else if name == names.PUSH {
            self.push_element(&h, l)
        } else if name == names.SET_METHOD {
            self.drop_element(&h, s, l, 1)
            self.write_element(&h, l, SELF, 1, 2)
        } else if name == names.SWAP {
            self.swap_elements(&h, l)
        } else if name == names.TRUNCATE {
            self.truncate_columns(&h, s, l)
        } else if name == names.CLEAR {
            let zero = self.size(&h, 0)
            self.call_own(&h, l, names.TRUNCATE, SELF, zero)
        } else {
            self.free_columns(&h, s, l)
        }
        let _ = self.end_block(base, tail, self.body.result, NOWHERE)
        Ok(())
    }

    // `requires i < self.len()`, as the same method of std has it.
    fn is_index(inout self, param: u32) {
        let (first, path) = (self.body.terms.len().wrapping_to_u32(), self.body.paths.len().wrapping_to_u32())
        self.body.paths.push(0)
        self.body.terms.push(Term(param: SELF, path: path, kind: hir.IS_LEN, factor: -1))
        self.body.terms.push(Term(param: param, path: path, kind: hir.IS_VALUE, factor: 1))
        self.body.facts.push(Fact(first: first, count: 2, max: -1))
    }

    // Parts of the code: values first, then those that add a statement to what waits.

    fn value_of(inout self, local: u32) -> u32 {
        self.add(Op.Local, local, 0, self.body.locals[checked local.to_usize()].ty, NOWHERE)
    }

    fn field_at(inout self, local: u32, number: usize, ty: u32) -> u32 {
        let base = self.value_of(local)
        self.add(Op.Field, base, number.wrapping_to_u32(), ty, NOWHERE)
    }

    fn column(inout self, l: Columns, local: u32, number: usize) -> u32 {
        self.field_at(local, number, l.fields[checked number].1)
    }

    fn count_of(inout self, l: Columns, local: u32) -> u32 {
        self.field_at(local, l.fields.len(), check_types.USIZE)
    }

    fn room_of(inout self, l: Columns) -> u32 {
        self.field_at(SELF, l.fields.len() + 1, check_types.USIZE)
    }

    fn size(inout self, inout h: Heads, value: u64) -> u32 {
        let id = h.pool.int(check_types.USIZE, value.to_u128())
        self.add(Op.Value, id, 0, check_types.USIZE, NOWHERE)
    }

    fn tested(inout self, op: Op, left: u32, right: u32) -> u32 {
        self.add(op, left, right, check_types.BOOL, NOWHERE)
    }

    fn is_empty(inout self, inout h: Heads, l: Columns) -> u32 {
        let (count, zero) = (self.count_of(l, SELF), self.size(&h, 0))
        self.tested(Op.EqualTo, count, zero)
    }

    // A function that only the compiler knows, for the type `of`, with the arguments that wait from `base` on.
    fn raw(inout self, inout h: Heads, name: u32, of: u32, base: usize, ty: u32) -> u32 {
        h.pool.start()
        h.pool.push(of)
        let list = h.pool.end(Kind.Tuple, 0)
        let start = self.push_extra(list)
        let _ = self.end_list(base)
        self.add(Op.CallBuiltin, name, start, ty, NOWHERE)
    }

    // One about the element at the index in a local.
    fn raw_at(inout self, inout h: Heads, name: u32, l: Columns, number: usize, index: u32, ty: u32) -> u32 {
        let base = self.waiting.len()
        self.waiting.push(self.column(l, SELF, number))
        self.waiting.push(self.value_of(index))
        self.raw(&h, name, l.fields[checked number].0, base, ty)
    }

    fn write_at(inout self, inout h: Heads, l: Columns, list: u32, number: usize, index: u32, value: u32) {
        let base = self.waiting.len()
        self.waiting.push(self.column(l, list, number))
        self.waiting.push(self.value_of(index))
        self.waiting.push(value)
        let made = self.raw(&h, names.PTR_WRITE, l.fields[checked number].0, base, check_types.UNIT)
        self.waiting.push(made)
    }

    // All fields of an element as one value, which is taken out of the list. `index` gives the node for the index.
    fn read_element(inout self, inout h: Heads, l: Columns, index: u32) -> u32 {
        let base = self.waiting.len()
        for i in 0..l.fields.len() {
            let args = self.waiting.len()
            self.waiting.push(self.column(l, SELF, i))
            self.waiting.push(if index == NONE { self.count_of(l, SELF) } else { self.value_of(index) })
            let made = self.raw(&h, names.PTR_READ_AT, l.fields[i].0, args, l.fields[i].0)
            self.waiting.push(made)
        }
        let start = self.end_list(base)
        self.add(Op.Make, start, 0, l.of, NOWHERE)
    }

    // Puts the value in a parameter there. Its parts go one by one.
    fn write_element(inout self, inout h: Heads, l: Columns, list: u32, index: u32, value: u32) {
        for i in 0..l.fields.len() {
            let part = self.field_at(value, i, l.fields[i].0)
            self.write_at(&h, l, list, i, index, part)
        }
        self.forget_empty(&h, l, value)
    }

    // All fields that own something went away, so nothing is dropped later. If there is none, the `drop` of the value itself has to be kept off.
    fn forget_empty(inout self, inout h: Heads, l: Columns, value: u32) {
        if l.owns && !l.fields_own { self.forget(&h, value) }
    }

    // The value has another owner now.
    fn forget(inout self, inout h: Heads, local: u32) {
        let base = self.waiting.len()
        self.waiting.push(self.value_of(local))
        let made = self.raw(&h, names.MEM_FORGET, self.body.locals[checked local.to_usize()].ty, base, check_types.UNIT)
        self.waiting.push(made)
    }

    // The element at the index in a local goes away.
    fn drop_element(inout self, inout h: Heads, s: Sources, l: Columns, index: u32) {
        if l.has_drop {
            // Its `drop` gets it as a whole, which only a value has. That ends with the statement.
            let whole = self.read_element(&h, l, index)
            return self.waiting.push(whole)
        }
        for i in 0..l.fields.len() {
            if h.needs_drop(s, l.fields[i].0) != Answer.Yes { continue }
            let made = self.raw_at(&h, names.PTR_DROP_IN_PLACE, l, i, index, check_types.UNIT)
            self.waiting.push(made)
        }
    }

    // A call of another method, for a list that it changes.
    fn call_own(inout self, inout h: Heads, l: Columns, name: u32, list: u32, arg: u32) {
        let base = self.waiting.len()
        let place = self.value_of(list)
        self.waiting.push(self.add(Op.Inout, place, 0, l.list, NOWHERE))
        self.waiting.push(arg)
        let made = self.call_with(&h, l, name, base, check_types.UNIT)
        self.waiting.push(made)
    }

    fn call_with(inout self, inout h: Heads, l: Columns, name: u32, base: usize, ty: u32) -> u32 {
        let callee = self.method_with(&h, check_loops.std_method(h, h.decls.std_item(names.LIST).n, name), l.of)
        let start = self.end_list(base)
        self.add(Op.Call, callee, start, ty, NOWHERE)
    }

    fn assigned(inout self, op: Op, place: u32, value: u32) {
        self.waiting.push(self.add(op, place, value, check_types.UNIT, NOWHERE))
    }

    fn kept(inout self, ty: u32, flags: u32, value: u32) -> u32 {
        let local = self.add_local(names.NO_NAME, ty, flags)
        self.waiting.push(self.add(Op.Let, local, value, check_types.UNIT, NOWHERE))
        local
    }

    // `if condition { .. }` with the statements that wait from `base` on.
    fn end_if(inout self, condition: u32, base: usize) {
        let block = self.end_block(base, NONE, check_types.UNIT, NOWHERE)
        let start = self.push_extra(block)
        self.body.extra.push(NONE)
        self.waiting.push(self.add(Op.If, condition, start, check_types.UNIT, NOWHERE))
    }

    // `if condition { return value }`
    fn returns_if(inout self, condition: u32, value: u32) {
        let base = self.waiting.len()
        self.waiting.push(self.add(Op.Return, value, 0, check_types.NEVER, NOWHERE))
        self.end_if(condition, base)
    }

    // `for index in start..self.len { .. }` with the statements that wait from `base` on. The local is made before them.
    fn end_for(inout self, local: u32, start: u32, end: u32, base: usize) {
        let block = self.end_block(base, NONE, check_types.UNIT, NOWHERE)
        let at = self.push_extra(local)
        self.body.extra.push(start)
        self.body.extra.push(end)
        self.waiting.push(self.add(Op.For, block, at, check_types.UNIT, NOWHERE))
    }

    // The methods.

    fn empty_columns(inout self, inout h: Heads, l: Columns) -> u32 {
        let base = self.waiting.len()
        for of in l.fields {
            let made = self.raw(&h, names.NULL, of.0, self.waiting.len(), of.1)
            self.waiting.push(made)
        }
        for _ in 0..2 { self.waiting.push(self.size(&h, 0)) }
        let start = self.end_list(base)
        self.add(Op.Make, start, 0, l.list, NOWHERE)
    }

    fn new_columns(inout self, inout h: Heads, l: Columns) -> u32 {
        let (room, zero) = (self.value_of(0), self.size(&h, 0))
        let is_zero = self.tested(Op.EqualTo, room, zero)
        let empty = self.empty_columns(&h, l)
        self.returns_if(is_zero, empty)
        var first = NONE
        for of in l.fields {
            let base = self.waiting.len()
            self.waiting.push(self.value_of(0))
            let made = self.raw(&h, names.PTR_ALLOC, of.0, base, of.1)
            let local = self.kept(of.1, 0, made)
            if first == NONE { first = local }
        }
        let base = self.waiting.len()
        for i in 0..l.fields.len().wrapping_to_u32() { self.waiting.push(self.value_of(first + i)) }
        self.waiting.push(self.size(&h, 0))
        self.waiting.push(self.value_of(0))
        let start = self.end_list(base)
        self.add(Op.Make, start, 0, l.list, NOWHERE)
    }

    fn grow(inout self, inout h: Heads, l: Columns) {
        let (count, more) = (self.count_of(l, SELF), self.value_of(1))
        let needed = self.kept(check_types.USIZE, 0, self.add(Op.Add, count, more, check_types.USIZE, NOWHERE))
        let (least, room) = (self.value_of(needed), self.room_of(l))
        let fits = self.tested(Op.LessEq, least, room)
        self.returns_if(fits, NONE)
        let (room, two) = (self.room_of(l), self.size(&h, 2))
        let new = self.kept(check_types.USIZE, hir.IS_VAR, self.add(Op.Mul, room, two, check_types.USIZE, NOWHERE))
        for is_first in [true, false][..] {
            let (now, least) = (self.value_of(new), if is_first { self.size(&h, 4) } else { self.value_of(needed) })
            let is_less = self.tested(Op.Less, now, least)
            let base = self.waiting.len()
            let (to, value) = (self.value_of(new), if is_first { self.size(&h, 4) } else { self.value_of(needed) })
            self.assigned(Op.Assign, to, value)
            self.end_if(is_less, base)
        }
        let (room, zero) = (self.room_of(l), self.size(&h, 0))
        let has_none = self.tested(Op.EqualTo, room, zero)
        var blocks = List[u32].new()
        for is_first in [true, false][..] {
            let base = self.waiting.len()
            for i in 0..l.fields.len() {
                let to = self.column(l, SELF, i)
                let args = self.waiting.len()
                if !is_first {
                    self.waiting.push(self.column(l, SELF, i))
                    self.waiting.push(self.room_of(l))
                }
                self.waiting.push(self.value_of(new))
                let made = self.raw(&h, if is_first { names.PTR_ALLOC } else { names.PTR_REALLOC }, l.fields[i].0, args, l.fields[i].1)
                self.assigned(Op.Assign, to, made)
            }
            let block = self.end_block(base, NONE, check_types.UNIT, NOWHERE)
            blocks.push(block)
        }
        let start = self.push_extra(blocks[checked 0])
        self.body.extra.push(blocks[checked 1])
        self.waiting.push(self.add(Op.If, has_none, start, check_types.UNIT, NOWHERE))
        let (to, value) = (self.room_of(l), self.value_of(new))
        self.assigned(Op.Assign, to, value)
    }

    fn push_element(inout self, inout h: Heads, l: Columns) {
        let (count, room) = (self.count_of(l, SELF), self.room_of(l))
        let is_full = self.tested(Op.EqualTo, count, room)
        let base = self.waiting.len()
        let one = self.size(&h, 1)
        self.call_own(&h, l, names.RESERVE, SELF, one)
        self.end_if(is_full, base)
        for i in 0..l.fields.len() {
            let args = self.waiting.len()
            self.waiting.push(self.column(l, SELF, i))
            self.waiting.push(self.count_of(l, SELF))
            self.waiting.push(self.field_at(1, i, l.fields[i].0))
            let made = self.raw(&h, names.PTR_WRITE, l.fields[i].0, args, check_types.UNIT)
            self.waiting.push(made)
        }
        self.forget_empty(&h, l, 1)
        let (to, one) = (self.count_of(l, SELF), self.size(&h, 1))
        self.assigned(Op.AddAssign, to, one)
    }

    fn popped(inout self, inout h: Heads, l: Columns) -> u32 {
        h.pool.start()
        h.pool.push(l.of)
        let ty = h.pool.end_row(Kind.Declared, h.decls.std_item(names.OPTION))
        self.body.result = ty
        let is_empty = self.is_empty(&h, l)
        let none = self.end_list(self.waiting.len())
        let nothing = self.add(Op.Variant, none, 1, ty, NOWHERE)
        self.returns_if(is_empty, nothing)
        let (to, one) = (self.count_of(l, SELF), self.size(&h, 1))
        self.assigned(Op.SubAssign, to, one)
        let base = self.waiting.len()
        let last = self.read_element(&h, l, NONE)
        self.waiting.push(last)
        let start = self.end_list(base)
        self.add(Op.Variant, start, 0, ty, NOWHERE)
    }

    fn swap_elements(inout self, inout h: Heads, l: Columns) {
        let (i, j) = (self.value_of(1), self.value_of(2))
        let is_same = self.tested(Op.EqualTo, i, j)
        self.returns_if(is_same, NONE)
        for i in 0..l.fields.len() {
            let ty = l.fields[i].0
            let a = self.kept(ty, 0, self.raw_at(&h, names.PTR_READ_AT, l, i, 1, ty))
            let b = self.kept(ty, 0, self.raw_at(&h, names.PTR_READ_AT, l, i, 2, ty))
            for (index, local) in [(1u32, b), (2u32, a)][..].iter() {
                let base = self.waiting.len()
                self.waiting.push(self.column(l, SELF, i))
                self.waiting.push(self.value_of(index))
                self.waiting.push(self.value_of(local))
                let made = self.raw(&h, names.PTR_WRITE, ty, base, check_types.UNIT)
                self.waiting.push(made)
            }
        }
    }

    // Drops the elements from an index on, if they own something.
    fn drop_from(inout self, inout h: Heads, s: Sources, l: Columns, start: u32) {
        if !l.owns { return }
        let end = self.count_of(l, SELF)
        let index = self.add_local(names.NO_NAME, check_types.USIZE, 0)
        let base = self.waiting.len()
        self.drop_element(&h, s, l, index)
        self.end_for(index, start, end, base)
    }

    fn truncate_columns(inout self, inout h: Heads, s: Sources, l: Columns) {
        let (new, count) = (self.value_of(1), self.count_of(l, SELF))
        let is_there = self.tested(Op.GreaterEq, new, count)
        self.returns_if(is_there, NONE)
        let start = self.value_of(1)
        self.drop_from(&h, s, l, start)
        let (to, value) = (self.count_of(l, SELF), self.value_of(1))
        self.assigned(Op.Assign, to, value)
    }

    fn free_columns(inout self, inout h: Heads, s: Sources, l: Columns) {
        let (room, zero) = (self.room_of(l), self.size(&h, 0))
        let has_some = self.tested(Op.Greater, room, zero)
        let base = self.waiting.len()
        let start = self.size(&h, 0)
        self.drop_from(&h, s, l, start)
        for i in 0..l.fields.len() {
            let args = self.waiting.len()
            self.waiting.push(self.column(l, SELF, i))
            self.waiting.push(self.room_of(l))
            let made = self.raw(&h, names.PTR_DEALLOC, l.fields[i].0, args, check_types.UNIT)
            self.waiting.push(made)
        }
        self.end_if(has_some, base)
    }

    fn copied_columns(inout self, inout h: Heads, s: Sources, l: Columns) -> Result[u32, Fail] {
        let base = self.waiting.len()
        self.waiting.push(self.count_of(l, SELF))
        let made = self.call_with(&h, l, names.WITH_CAPACITY, base, l.list)
        let to = self.kept(l.list, hir.IS_VAR, made)
        let (count, zero) = (self.count_of(l, SELF), self.size(&h, 0))
        let has_some = self.tested(Op.Greater, count, zero)
        let base = self.waiting.len()
        if has_written_copy(h, l.of) {
            let (start, end) = (self.size(&h, 0), self.count_of(l, SELF))
            let index = self.add_local(names.NO_NAME, check_types.USIZE, 0)
            let inner = self.waiting.len()
            // Only a view of the bits in the list.
            let whole = self.kept(l.of, 0, self.read_element(&h, l, index))
            let copied = self.copy_of_local(&h, s, whole)?
            self.call_own(&h, l, names.PUSH, to, copied)
            if l.owns { self.forget(&h, whole) }
            self.end_for(index, start, end, inner)
        } else {
            var index = NONE
            for i in 0..l.fields.len() {
                let ty = l.fields[i].0
                if copies_bits(&h, s, ty)? {
                    let args = self.waiting.len()
                    self.waiting.push(self.column(l, SELF, i))
                    self.waiting.push(self.column(l, to, i))
                    self.waiting.push(self.count_of(l, SELF))
                    let made = self.raw(&h, names.PTR_COPY_NONOVERLAPPING, ty, args, check_types.UNIT)
                    self.waiting.push(made)
                    continue
                }
                let (start, end) = (self.size(&h, 0), self.count_of(l, SELF))
                // One for all loops.
                if index == NONE { index = self.add_local(names.NO_NAME, check_types.USIZE, 0) }
                let inner = self.waiting.len()
                let one = self.kept(ty, 0, self.raw_at(&h, names.PTR_READ_AT, l, i, index, ty))
                let args = self.waiting.len()
                self.waiting.push(self.column(l, to, i))
                self.waiting.push(self.value_of(index))
                let copied = self.copy_of_local(&h, s, one)?
                self.waiting.push(copied)
                let made = self.raw(&h, names.PTR_WRITE, ty, args, check_types.UNIT)
                self.waiting.push(made)
                if h.needs_drop(s, ty) == Answer.Yes { self.forget(&h, one) }
                self.end_for(index, start, end, inner)
            }
        }
        self.end_if(has_some, base)
        let (place, value) = (self.count_of(l, to), self.count_of(l, SELF))
        self.assigned(Op.Assign, place, value)
        let result = self.value_of(to)
        Ok(self.add(Op.Move, result, hir.IS_UNMARKED, l.list, NOWHERE))
    }

    // The type has a `clone`, or the list had none.
    fn copy_of_local(inout self, inout h: Heads, s: Sources, local: u32) -> Result[u32, Fail] {
        let ty = self.body.locals[checked local.to_usize()].ty
        let of = h.decls.std_item(names.CLONE)
        let method = match lookup.of_trait(h, s, of, ty, names.CLONE_METHOD) {
            Some(found) => found,
            None => return Err(Fail.Open),
        }
        let callee = method_item(&h, Method(row: method.row, of: of, imp: method.imp, own: NONE), ty, names.CLONE_METHOD)
        let base = self.waiting.len()
        self.waiting.push(self.value_of(local))
        let start = self.end_list(base)
        Ok(self.add(Op.Call, callee, start, ty, NOWHERE))
    }
}
