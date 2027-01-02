// Integers that hold an address.
//
// `p.addr()` makes a `usize`, which may go to another thread, from a `*T`, which may not. So a variable that got its value from there
// counts as a `*T` when a thread takes it. This follows the variables of one function. Of a call only the types count: its result and
// every `inout` argument may hold any address that it gets, and a function of the program may turn a `*T` into one. A type of the
// program with an `unsafe impl` of the marker answers for its fields.
//
// It is only needed where a thread starts, and a program with one rarely has a `*T`. So nothing is noted on the way: the nodes in front of the
// thread, which are in the order in which they run, are read then.

use base.names
use check.ty.bounds
use check.body.check_bodies.Checker
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.decls.STD
use check.body.hir
use check.body.hir.Op
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NONE

// A `*T`, or a tuple, array or closure with one in it.
fn is_pointer(inout h: Heads, s: Sources, ty: u32) -> bool {
    let item = h.pool.item(ty)
    var list = ty
    match item.kind {
        Kind.Ptr => return true,
        Kind.Array => return is_pointer(&h, s, item.a),
        Kind.Tuple => {}
        Kind.Closure => {
            let info = match h.closure(s, ty) {
                Some(info) => info,
                None => return false,
            }
            if is_pointer(&h, s, info.borrowed) { return true }
            list = info.taken
        }
        _ => return false,
    }
    for i in 0..h.pool.list(h.pool.item(list)).len() {
        let part = h.pool.list(h.pool.item(list))[checked i]
        if is_pointer(&h, s, part) { return true }
    }
    false
}

// Whether an address can be in a value of the type that no `unsafe impl` answers for.
fn may_hold(inout h: Heads, s: Sources, ty: u32, marker: u32) -> Result[bool, Fail] {
    let item = h.pool.item(ty)
    match item.kind {
        Kind.Fixed => return Ok(ty == check_types.I64 || ty == check_types.U64 || ty == check_types.I128 || ty == check_types.U128 || ty == check_types.ISIZE || ty == check_types.USIZE),
        Kind.Closure => return Ok(true),
        Kind.Array => return may_hold(&h, s, item.a, marker),
        Kind.Slice => return may_hold(&h, s, item.a, marker),
        Kind.SliceMut => return may_hold(&h, s, item.a, marker),
        Kind.Tuple => {}
        Kind.Declared => if !h.is_std(ty) { return Ok(!bounds.vouches(&h, s, h.decls.std_item(marker), ty)?) },
        _ => return Ok(false),
    }
    for i in 0..h.pool.list(item).len() {
        let part = h.pool.list(item)[checked i]
        if !h.is_value_id(part) && may_hold(&h, s, part, marker)? { return Ok(true) }
    }
    Ok(false)
}

fn is_of_one(op: Op) -> bool {
    match op {
        Op.Move => true,
        Op.Filled => true,
        Op.Try => true,
        Op.Slice => true,
        Op.Cast => true,
        Op.WrappingCast => true,
        Op.TruncatedCast => true,
        Op.TryCast => true,
        Op.Neg => true,
        Op.Not => true,
        Op.Relaxed => true,
        Op.Inout => true,
        Op.Checked => true,
        _ => false,
    }
}

// Whether an address that is on one side is still one in the result.
fn is_sum(op: Op) -> bool {
    match op {
        Op.Add => true,
        Op.BitAnd => true,
        Op.BitOr => true,
        Op.BitXor => true,
        Op.Shl => true,
        Op.Shr => true,
        _ => false,
    }
}

impl Checker {
    // Whether the value of `id`, which a closure captures, holds an address.
    pub fn holds_address(inout self, inout h: Heads, s: Sources, id: u32, marker: u32) -> Result[bool, Fail] {
        var has_pointer = false
        for i in 0..self.body.nodes.len() {
            if is_pointer(&h, s, self.body.nodes[checked i].ty) {
                has_pointer = true
                break
            }
        }
        if !has_pointer { return Ok(false) }
        var known = List[bool].filled(self.body.locals.len(), false)
        for i in 0..self.body.nodes.len() {
            let node = self.body.nodes[checked i]
            if node.op == Op.Let {
                if self.has_address(&h, s, known, node.b, names.SENDABLE)? { known[checked node.a.to_usize()] = true }
            } else if hir.is_assign(node.op) {
                if self.has_address(&h, s, known, node.b, names.SENDABLE)? { self.mark(node.a, &known) }
            } else if node.op == Op.Call || node.op == Op.CallValue {
                self.note_stored(&h, s, node.op == Op.Call, node.a, node.b, &known)?
            }
        }
        self.has_address(&h, s, known, id, marker)
    }

    // The call may store an address that it gets in its `inout` arguments.
    fn note_stored(inout self, inout h: Heads, s: Sources, is_call: bool, callee: u32, list: u32, inout known: List[bool]) -> Result[(), Fail] {
        var stores = false
        for i in 0..self.body.list(list).len() {
            let arg = self.body.node(self.body.list(list)[checked i])
            stores |= arg.op == Op.Inout && may_hold(&h, s, arg.ty, names.SENDABLE)?
        }
        if !stores || !self.gets_address(&h, s, known, is_call, callee, list, names.SENDABLE)? { return Ok(()) }
        for i in 0..self.body.list(list).len() {
            let arg = self.body.node(self.body.list(list)[checked i])
            if arg.op == Op.Inout && may_hold(&h, s, arg.ty, names.SENDABLE)? { self.mark(arg.a, &known) }
        }
        Ok(())
    }

    // The variable of a place. What a closure captured is that of the function around it. `NONE` for a place behind a call.
    fn variable(self, id: u32) -> u32 {
        var at = self.body.node(id)
        while at.op == Op.Field || at.op == Op.Index || at.op == Op.Inout || at.op == Op.Move { at = self.body.node(at.a) }
        if at.op != Op.Local { return NONE }
        var local = at.a
        for pair in self.outer.iter().rev() { if pair.0 == local { local = pair.1 } }
        local
    }

    fn mark(self, place: u32, inout known: List[bool]) {
        let local = self.variable(place)
        if local != NONE { known[checked local.to_usize()] = true }
    }

    fn gets_address(inout self, inout h: Heads, s: Sources, known: List[bool], is_call: bool, callee: u32, list: u32, marker: u32) -> Result[bool, Fail] {
        var is_user = true
        if is_call {
            let row = h.decls.rows[checked h.pool.item(callee).row()]
            is_user = h.decls.module(row) != STD
            if !is_user && row.name == names.LEN { return Ok(false) }
        }
        for i in 0..self.body.list(list).len() {
            let arg = self.body.list(list)[checked i]
            if (is_user && is_pointer(&h, s, self.ty(arg))) || self.has_address(&h, s, known, arg, marker)? { return Ok(true) }
        }
        Ok(false)
    }

    fn has_address(inout self, inout h: Heads, s: Sources, known: List[bool], id: u32, marker: u32) -> Result[bool, Fail] {
        if id == NONE { return Ok(false) }
        let node = self.body.node(id)
        if !may_hold(&h, s, node.ty, marker)? { return Ok(false) }
        match node.op {
            Op.Local => { let local = self.variable(id)
                Ok(known[checked local.to_usize()]) }
            Op.Field => self.part_has(&h, s, known, id, marker),
            Op.Index => self.part_has(&h, s, known, id, marker),
            Op.CallBuiltin => {
                if node.a == names.ADDR { return Ok(true) }
                self.any_has(&h, s, known, node.b + 1, marker)
            }
            Op.Call => self.gets_address(&h, s, known, true, node.a, node.b, marker),
            Op.CallValue => self.gets_address(&h, s, known, false, node.a, node.b, marker),
            // A distance is no address.
            Op.Sub => { let first = self.has_address(&h, s, known, node.a, marker)?
                Ok(first != self.has_address(&h, s, known, node.b, marker)?) }
            Op.Make => self.any_has(&h, s, known, node.a, marker),
            Op.Variant => self.any_has(&h, s, known, node.a, marker),
            Op.Array => self.any_has(&h, s, known, node.a, marker),
            Op.Tuple => self.any_has(&h, s, known, node.a, marker),
            Op.Closure => self.any_has(&h, s, known, node.b + 2, marker),
            Op.Block => self.has_address(&h, s, known, self.body.number(node.a), marker),
            Op.If => Ok(self.has_address(&h, s, known, self.body.number(node.b), marker)? || self.has_address(&h, s, known, self.body.number(node.b + 1), marker)?),
            Op.Match => {
                for i in 0..self.body.number(node.b) { if self.has_address(&h, s, known, self.body.number(node.b + 2 + 2 * i), marker)? { return Ok(true) } }
                Ok(false)
            }
            _ => {
                if is_of_one(node.op) { self.has_address(&h, s, known, node.a, marker) } else if is_sum(node.op) {
                    Ok(self.has_address(&h, s, known, node.a, marker)? || self.has_address(&h, s, known, node.b, marker)?)
                } else { Ok(false) }
            }
        }
    }

    // A part of a variable, or of a new value.
    fn part_has(inout self, inout h: Heads, s: Sources, known: List[bool], id: u32, marker: u32) -> Result[bool, Fail] {
        let local = self.variable(id)
        if local != NONE { return Ok(known[checked local.to_usize()]) }
        if self.is_place(id) { return Ok(false) }
        self.has_address(&h, s, known, self.body.node(id).a, marker)
    }

    fn any_has(inout self, inout h: Heads, s: Sources, known: List[bool], list: u32, marker: u32) -> Result[bool, Fail] {
        for i in 0..self.body.list(list).len() {
            let part = self.body.list(list)[checked i]
            if self.has_address(&h, s, known, part, marker)? { return Ok(true) }
        }
        Ok(false)
    }
}
