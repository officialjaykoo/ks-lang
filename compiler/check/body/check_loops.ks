// Loops, what leaves them, `defer`, and `?`.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.body.check_bodies
use check.ty.abilities.Answer
use check.ty.bounds
use check.body.check_bodies.Checker
use check.body.check_columns
use check.decl.decls.STD
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.decl.impls
use check.decl.lookup
use check.decl.lookup.Found
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// The variables of a `for`.
@derive(Copy)
type Pattern {
    is_tuple: bool,
    // Where their names are.
    from: u32,
    count: u32,
}

// A local that stands for the element `list[index]` of an `@soa` list, which is in no place as a whole.
@derive(Copy)
pub type Virtual {
    pub local: u32,
    pub list: u32,
    pub index: u32,
    // `READS`, `CHANGES` or `LENDS` of `columns.ks`.
    pub kind: u32,
}

impl Checker {
    // The block of a loop, and whether a `break` leaves it.
    pub fn loop_body(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[(u32, bool), Fail] {
        self.loops.push(false)
        let r = self.block(&h, s, f, id, check_types.UNIT)
        let breaks = self.loops.pop().unwrap_or(false)
        let made = r?
        self.check_tail_used(&h, s, f, id, made)?
        Ok((made, breaks))
    }

    pub fn endless(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        let (body, breaks) = self.loop_body(&h, s, f, node.a)?
        self.statement(Op.Loop, body, if breaks { 1 } else { 0 }, node)
    }

    pub fn while_loop(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        let c = self.expr(&h, s, f, node.a, check_types.BOOL)?
        if self.ty(c) != check_types.BOOL {
            let at = self.node(f, node.a)
            var e = BodyError.new(Wrong.NoBool, at.first, at.last)
            e.number = 1
            return Err(self.fail(e))
        }
        let body = self.loop_body(&h, s, f, node.b)?.0
        self.statement(Op.While, c, body, node)
    }

    fn statement(inout self, op: Op, a: u32, b: u32, node: tree.Node) -> Result[u32, Fail] {
        let made = self.add(op, a, b, check_types.UNIT, node)
        self.waiting.push(made)
        Ok(made)
    }

    // `break` or `continue`
    pub fn jump(inout self, node: tree.Node) -> Result[u32, Fail] {
        let is_break = node.kind == NodeKind.Break
        let around = match self.in_place {
            Some(of) => of.loops,
            None => 0,
        }
        let is_outside = self.loops.len() <= around
        if is_break && is_outside && self.flags & check_bodies.IN_PAR != 0 { return Err(self.wrong(Wrong.ParBreak, node)) }
        // A loop in the block of the `defer` is its own.
        if self.flags & check_bodies.IN_DEFER != 0 && self.loops.len() <= self.before_defer { return Err(self.wrong(if is_break { Wrong.BreakInDefer } else { Wrong.ContinueInDefer }, node)) }
        if is_outside && self.flags & check_bodies.IN_PAR == 0 {
            var e = BodyError.new(if is_break { Wrong.NoLoopToBreak } else { Wrong.NoLoopToContinue }, node.first, node.last)
            e.number = if self.in_place.is_some() || self.flags & check_bodies.IN_CLOSURE != 0 { 1 } else { 0 }
            return Err(self.fail(e))
        }
        if is_break {
            let last = self.loops.len() - 1
            self.loops[checked last] = true
        }
        Ok(self.add(if is_break { Op.Break } else { Op.Continue }, 0, 0, check_types.UNIT, node))
    }

    // `for i in a..b`
    pub fn for_range(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        let name = f.tree.number(self.part, node.b)
        self.check_variable(node, name)?
        let (first, last) = (f.tree.number(self.part, node.b + 1), f.tree.number(self.part, node.b + 2))
        let (start, end) = self.range_bounds(&h, s, f, name, first, last, last + 1, node.a)?
        let ty = self.ty(end)
        if !check_exprs.is_int(self.ty(start)) || ty != self.ty(start) { return Err(self.wrong_type(Wrong.RangeType, node, self.ty(start))) }
        let scope = self.scope()
        let local = self.add_local(name, ty, 0)
        if h.code.record_syms { self.note_local_decl(&h, f, local, name, node.first, node.last) }
        let body = self.loop_body(&h, s, f, node.a)?.0
        self.leave(scope)
        self.counted(local, start, end, body, node)
    }

    // The two ends of a range, for a variable that is used in the nodes from `from` to `to`.
    pub fn range_bounds(inout self, inout h: Heads, s: Sources, f: File, name: u32, first: u32, last: u32, from: u32, to: u32) -> Result[(u32, u32), Fail] {
        var hint = self.int_hint(f, last)
        if hint == NONE { hint = self.int_hint(f, first) }
        if hint == NONE && self.is_index(f, name, from, to) { hint = check_types.USIZE }
        let (written, until) = (self.node(f, first), self.node(f, last))
        var start = self.expr(&h, s, f, first, if hint == NONE { check_types.I64 } else { hint })?
        let end = self.expr(&h, s, f, last, self.ty(start))?
        let ty = self.ty(end)
        // A plain number at the start takes the type of the end.
        if self.ty(start) != ty && check_exprs.is_int(ty) && written.kind == NodeKind.Int && self.int_lit(f, written.last).suffix == names.NO_NAME { start = self.expr(&h, s, f, first, ty)? }
        self.check_range(&h, f, start, end, written, until)?
        Ok((start, end))
    }

    fn counted(inout self, local: u32, start: u32, end: u32, body: u32, node: tree.Node) -> Result[u32, Fail] {
        let at = self.push_extra(local)
        self.body.extra.push(start)
        self.body.extra.push(end)
        self.statement(Op.For, body, at, node)
    }

    fn check_range(inout self, inout h: Heads, f: File, start: u32, end: u32, first: tree.Node, last: tree.Node) -> Result[(), Fail] {
        match (self.int_value(h, f, start), self.int_value(h, f, end)) {
            (Some(a), Some(b)) => {
                if a <= b { return Ok(()) }
                var e = BodyError.new(Wrong.EmptyRange, first.first, last.last)
                e.ty = h.pool.int(check_types.I128, a.wrapping_to_u128())
                e.ty2 = h.pool.int(check_types.I128, b.wrapping_to_u128())
                Err(self.fail(e))
            }
            _ => Ok(()),
        }
    }

    // Whether the variable is in an index somewhere in the nodes from `from` to `to`, which are those of a block.
    fn is_index(self, f: File, name: u32, from: u32, to: u32) -> bool {
        for id in from..to {
            let node = self.node(f, id)
            if node.kind == NodeKind.Index && self.has_name(f, node.b, name) { return true }
        }
        false
    }

    // Whether it is an operand there.
    fn has_name(self, f: File, id: u32, name: u32) -> bool {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.Name => node.a == name,
            NodeKind.Neg => self.has_name(f, node.a, name),
            NodeKind.Not => self.has_name(f, node.a, name),
            NodeKind.Checked => self.has_name(f, node.a, name),
            _ => check_exprs.operator(node.kind) < 18 && (self.has_name(f, node.a, name) || self.has_name(f, node.b, name)),
        }
    }

    // `for x in xs` and `for (a, b) in xs`
    pub fn for_each(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        let value = f.tree.number(self.part, node.b)
        let names_of = Pattern(is_tuple: f.tree.number(self.part, node.b + 1) != 0, from: node.b + 3, count: f.tree.number(self.part, node.b + 2))
        for i in 0..names_of.count { self.check_variable(node, f.tree.number(self.part, names_of.from + i))? }
        let at = self.node(f, value)
        if !names_of.is_tuple && at.kind == NodeKind.MethodCall && (f.tree.number(self.part, at.b) == names.ITER || f.tree.number(self.part, at.b) == names.ITER_MUT) && f.tree.number(self.part, at.b + 1) == 0 && f.tree.number(self.part, at.b + 2) == 0 {
            let before = self.counts()
            match self.for_iter(&h, s, f, node, at, names_of)? {
                Some(made) => return Ok(made),
                None => self.back_to(before),
            }
        }
        let made = self.expr(&h, s, f, value, NONE)?
        let ty = self.ty(made)
        if self.is_place(made) && self.is_list(h, ty) {
            if (self.has_made_index(made) || (names_of.is_tuple && !self.is_from_call(made))) && !self.has_columns(h, s, ty) {
                // The names for the parts of a tuple are for an element that stays in the list too.
                let of = h.pool.of_type(Kind.Slice, h.pool.list(h.pool.item(ty))[checked 0])
                let list = self.std.list
                let base = self.view(&h, s, made, list, of, at)?
                let bounds = self.push_extra(NONE)
                self.body.extra.push(NONE)
                let whole = self.add(Op.Slice, base, bounds, of, at)
                return self.for_view(&h, s, f, node, at, names_of, whole)
            }
            if !self.is_from_call(made) {
                if !names_of.is_tuple { return self.for_place(&h, s, f, node, at, names_of, made, true, check_columns.READS) }
            } else if !self.has_columns(h, s, ty) || h.is_copy(s, h.pool.list(h.pool.item(ty))[checked 0]) == Answer.Yes {
                // The place is a view then, so that the call runs only once.
                let view = self.iter_of(&h, s, made, at)?
                return self.for_items(&h, s, f, node, at, names_of, view)
            }
        }
        let taken = self.consume(&h, s, made)?
        let kind = h.pool.item(ty).kind
        if kind == Kind.Slice || kind == Kind.SliceMut { return self.for_view(&h, s, f, node, at, names_of, taken) }
        self.for_items(&h, s, f, node, at, names_of, taken)
    }

    fn is_list(self, h: Heads, ty: u32) -> bool {
        let item = h.pool.item(ty)
        item.kind == Kind.Declared && item.row() == self.std.list
    }

    // Whether a place goes through an index that is more than a variable or a number, as in `rows[checked i]`. The loop reads it once, as in
    // `rows[checked i][..]`: it would be another number for the prover in each round.
    fn has_made_index(self, id: u32) -> bool {
        if self.is_from_call(id) { return false }
        var node = self.body.node(id)
        while node.op == Op.Field || node.op == Op.Index || node.op == Op.Deref {
            if node.op == Op.Index {
                let index = self.body.node(node.b).op
                if index != Op.Local && index != Op.Value { return true }
            }
            node = self.body.node(node.a)
        }
        false
    }

    // Whether a place starts at what a call returned.
    fn is_from_call(self, id: u32) -> bool {
        var node = self.body.node(id)
        while node.op == Op.Field || node.op == Op.Index || node.op == Op.Deref { node = self.body.node(node.a) }
        node.op != Op.Local
    }

    // `for x in xs.iter()`: over elements that are not `Copy`, that is the loop over `xs`. So is one over `xs.iter_mut()` if the list has
    // columns. `None` if it is a method like any other here.
    fn for_iter(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, at: tree.Node, names_of: Pattern) -> Result[Option[u32], Fail] {
        let name = f.tree.number(self.part, at.b)
        let made = self.first_check(&h, s, f, at.a, NONE)?
        let ty = self.ty(made)
        let item = h.pool.item(ty)
        let of = if self.is_list(h, ty) { h.pool.list(item)[checked 0] } else if item.kind == Kind.Slice || item.kind == Kind.SliceMut { item.a } else { NONE }
        if of == NONE || !self.is_place(made) || self.is_from_call(made) || !self.is_std_method(h, s, ty, name)? { return Ok(None) }
        if self.has_columns(h, s, ty) {
            if name == names.ITER_MUT { self.check_columns_change(h, f, made, at.a, name)? }
        } else {
            if name == names.ITER_MUT { return Ok(None) }
            let copy = h.is_copy(s, of)
            if copy == Answer.Yes || copy == Answer.Unknown { return Ok(None) }
        }
        Ok(Some(self.for_place(&h, s, f, node, at, names_of, made, false, if name == names.ITER_MUT { check_columns.LENDS } else { check_columns.READS })?))
    }

    fn is_std_method(self, h: Heads, s: Sources, ty: u32, name: u32) -> Result[bool, Fail] {
        match lookup.find(h, s, self.module, ty, name)? {
            Found.One(method) => Ok(h.decls.module(h.decls.rows[checked method.row]) == STD),
            _ => Ok(false),
        }
    }

    // A loop over the indices of a list or slice in a place, whose elements stay where they are. `at` is what the loop goes through.
    // `kind` is that of the variable if the list has columns, and `is_lent` whether it is always a name for the element else. It can also be a copy of one that owns nothing.
    fn for_place(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, at: tree.Node, names_of: Pattern, list: u32, is_lent: bool, kind: u32) -> Result[u32, Fail] {
        let item = h.pool.item(self.ty(list))
        let of = if item.kind == Kind.Declared { h.pool.list(item)[checked 0] } else { item.a }
        let is_virtual = self.has_columns(h, s, self.ty(list))
        let is_name = !is_virtual && (is_lent || self.needs_drop(&h, s, of)?)
        let index = self.add_local(names.NO_NAME, check_types.USIZE, 0)
        let zero = self.zero(&h, at)
        let len = self.std_call(&h, impls.head_of(item, 0), names.LEN, of, list, check_types.USIZE, at)?
        let scope = self.scope()
        let given = if kind == check_columns.LENDS { h.with_types(s, self.place(), NONE, h.decls.std_item(names.MUT_ELEM), [of][..])? } else { of }
        let lname = f.tree.number(self.part, names_of.from)
        let local = self.add_local(lname, given, if is_name { hir.IS_LENT } else { 0 })
        if h.code.record_syms { self.note_local_decl(&h, f, local, lname, node.first, node.last) }
        if is_virtual || h.is_copy(s, of) != Answer.Yes { self.states[checked local.to_usize()] |= check_bodies.BORROWED }
        let base = self.waiting.len()
        self.waiting.push(self.add(if kind == check_columns.LENDS { Op.HoldOthers } else if is_virtual { Op.HoldElements } else { Op.HoldLen }, list, if is_virtual { index } else { 0 }, check_types.UNIT, at))
        if is_virtual {
            self.states[checked local.to_usize()] |= check_bodies.VIRTUAL
            self.virtuals.push(Virtual(local: local, list: list, index: index, kind: kind))
        } else {
            let place = self.add(Op.Index, list, self.add(Op.Local, index, 0, check_types.USIZE, at), of, at)
            self.waiting.push(self.add(if is_name { Op.Lend } else { Op.Let }, local, place, check_types.UNIT, at))
        }
        let r = self.loop_body(&h, s, f, node.a)
        if is_virtual { let _ = self.virtuals.pop() }
        let body = r?.0
        self.leave(scope)
        self.put_first(base, body)
        self.counted(index, zero, len, body, node)
    }

    // The statements that wait from `base` on run at the start of a block.
    pub fn put_first(inout self, base: usize, block: u32) {
        let at = self.body.node(block).a
        for i in 0..self.body.number(at + 1) { self.waiting.push(self.body.number(at + 2 + i)) }
        let start = self.push_extra(self.body.number(at))
        let _ = self.end_list(base)
        self.body.nodes[checked block.to_usize()].a = start
        self.body.nodes[checked block.to_usize()].ty = check_types.UNIT
    }

    pub fn zero(inout self, inout h: Heads, at: tree.Node) -> u32 {
        self.add(Op.Value, h.pool.int(check_types.USIZE, 0u128), 0, check_types.USIZE, at)
    }

    // A call of the method that std has for all types with this head, whose only type argument is `of`.
    pub fn std_call(inout self, inout h: Heads, head: u32, name: u32, of: u32, value: u32, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        let method = std_method(h, head, name)
        if method == NO_ROW { return Err(Fail.Open) }
        let callee = self.method_with(&h, method, of)
        let base = self.waiting.len()
        self.waiting.push(value)
        let start = self.end_list(base)
        Ok(self.add(Op.Call, callee, start, ty, at))
    }

    // The function with one type argument, or none if that is `NONE`.
    pub fn method_with(self, inout h: Heads, method: RowId, of: u32) -> u32 {
        h.pool.start()
        if of != NONE { h.pool.push(of) }
        h.pool.end_row(Kind.FnItem, method)
    }

    // `.iter()` of a list.
    fn iter_of(inout self, inout h: Heads, s: Sources, list: u32, at: tree.Node) -> Result[u32, Fail] {
        let ty = self.ty(list)
        let row = std_method(h, self.std.list.n, names.ITER)
        if row == NO_ROW { return Err(Fail.Open) }
        var all = List[u32].new()
        lookup.push_types(&h, s, lookup.Method(row: row, of: NO_ROW, imp: h.decls.rows[checked row].owner, own: NONE), ty, &all)?
        self.std_call(&h, self.std.list.n, names.ITER, h.pool.list(h.pool.item(ty))[checked 0], list, all[checked 0], at)
    }

    // A function that only the compiler knows, for one type.
    fn raw(inout self, inout h: Heads, name: u32, of: u32, args: Slice[u32], ty: u32, at: tree.Node) -> u32 {
        h.pool.start()
        h.pool.push(of)
        let list = h.pool.end(Kind.Tuple, 0)
        let base = self.waiting.len()
        for arg in args { self.waiting.push(arg) }
        let start = self.push_extra(list)
        let _ = self.end_list(base)
        self.add(Op.CallBuiltin, name, start, ty, at)
    }

    // A slice that is a value: its pointer and length are read once, and the elements through the pointer.
    fn for_view(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, at: tree.Node, names_of: Pattern, view: u32) -> Result[u32, Fail] {
        let ty = self.ty(view)
        let item = h.pool.item(ty)
        let (of, is_mut) = (item.a, item.kind == Kind.SliceMut)
        let owns = self.needs_drop(&h, s, of)?
        let pointer = h.pool.of_type(Kind.Ptr, of)
        let whole = self.add_local(names.NO_NAME, ty, 0)
        let base = self.waiting.len()
        let first = self.add_local(names.NO_NAME, pointer, 0)
        let of_whole = self.add(Op.Local, whole, 0, ty, at)
        let read = self.raw(&h, if is_mut { names.SLICE_MUT_RAW_PTR } else { names.SLICE_RAW_PTR }, of, [of_whole][..], pointer, at)
        self.waiting.push(self.add(Op.Let, first, read, check_types.UNIT, node))
        let count = self.add_local(names.NO_NAME, check_types.USIZE, 0)
        let again = self.add(Op.Local, whole, 0, ty, at)
        let len = self.raw(&h, if is_mut { names.SLICE_MUT_LEN } else { names.SLICE_LEN }, of, [again][..], check_types.USIZE, at)
        self.waiting.push(self.add(Op.Let, count, len, check_types.UNIT, node))
        let index = self.add_local(names.NO_NAME, check_types.USIZE, 0)
        let start = self.zero(&h, at)
        let end = self.add(Op.Local, count, 0, check_types.USIZE, at)
        let scope = self.scope()
        let lname = if names_of.is_tuple { names.NO_NAME } else { f.tree.number(self.part, names_of.from) }
        let local = self.add_local(lname, of, if owns { hir.IS_LENT } else { 0 })
        if h.code.record_syms && !names_of.is_tuple { self.note_local_decl(&h, f, local, lname, node.first, node.last) }
        self.lend(&h, s, local)?
        let inner = self.waiting.len()
        let (from, number) = (self.add(Op.Local, first, 0, pointer, at), self.add(Op.Local, index, 0, check_types.USIZE, at))
        // One that owns something stays there, and its name is a pointer to it.
        let element = self.raw(&h, if owns { names.PTR_OFFSET_USIZE } else { names.PTR_READ_AT }, of, [from, number][..], if owns { pointer } else { of }, at)
        self.waiting.push(self.add(Op.Let, local, element, check_types.UNIT, node))
        if names_of.is_tuple { self.parts(&h, s, f, node, names_of, local, true)? }
        let body = self.loop_body(&h, s, f, node.a)?.0
        self.leave(scope)
        self.put_first(inner, body)
        let _ = self.counted(index, start, end, body, node)?
        self.with(view, whole, base, node)
    }

    // Nothing can move out of the local if it is not `Copy`.
    pub fn lend(inout self, inout h: Heads, s: Sources, local: u32) -> Result[(), Fail] {
        match h.is_copy(s, self.body.locals[checked local.to_usize()].ty) {
            Answer.Yes => {}
            Answer.Unknown => return Err(Fail.Open),
            _ => { self.states[checked local.to_usize()] |= check_bodies.BORROWED }
        }
        Ok(())
    }

    // `match value { local => { .. } }` with the statements that wait from `base` on: what a temporary value borrows from lives until
    // the end of the `match`.
    fn with(inout self, value: u32, local: u32, base: usize, node: tree.Node) -> Result[u32, Fail] {
        let block = self.end_block(base, NONE, check_types.UNIT, node)
        let pattern = self.add(Op.Bind, local, 0, self.ty(value), node)
        let arms = self.push_extra(1)
        self.body.extra.push(pattern)
        self.body.extra.push(block)
        self.statement(Op.Match, value, arms, node)
    }

    // The variables for the parts of the tuple in `whole`, which stay there if it is lent and else move out.
    fn parts(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, names_of: Pattern, whole: u32, is_lent: bool) -> Result[(), Fail] {
        let ty = self.body.locals[checked whole.to_usize()].ty
        let item = h.pool.item(ty)
        if item.kind != Kind.Tuple { return Err(self.wrong_type(Wrong.NoTupleItem, node, ty)) }
        let count = h.pool.list(item).len().wrapping_to_u32()
        if count != names_of.count {
            var e = BodyError.new(Wrong.ItemCount, node.first, node.last)
            e.number = names_of.count
            e.other = count
            return Err(self.fail(e))
        }
        for i in 0..count {
            let name = f.tree.number(self.part, names_of.from + i)
            let part = h.pool.list(item)[checked i.to_usize()]
            let owns = self.needs_drop(&h, s, part)?
            if name == names.UNDERSCORE && (is_lent || !owns) { continue }
            let local = self.add_local(name, part, if is_lent && owns { hir.IS_LENT } else { 0 })
            if h.code.record_syms { self.note_local_decl(&h, f, local, name, node.first, node.last) }
            if is_lent { self.lend(&h, s, local)? }
            let base = self.add(Op.Local, whole, 0, ty, node)
            let field = self.add(Op.Field, base, i, part, node)
            let value = if owns && !is_lent { self.add(Op.Move, field, 0, part, node) } else { field }
            self.waiting.push(self.add(if owns && is_lent { Op.Lend } else { Op.Let }, local, value, check_types.UNIT, node))
        }
        Ok(())
    }

    // Everything else: `next` of the trait `Iter`, until it gives `None`.
    fn for_items(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, at: tree.Node, names_of: Pattern, value: u32) -> Result[u32, Fail] {
        let ty = self.ty(value)
        let of = h.decls.std_item(names.ITER_TRAIT)
        if !bounds.implements(&h, s, of, ty)? { return Err(self.not_a_loop(&h, s, at, ty)) }
        let (option, given) = self.next_of(&h, s, ty)?
        let iterator = self.add_local(names.NO_NAME, ty, hir.IS_VAR)
        let base = self.waiting.len()
        let callee = self.method_with(&h, h.method_of(of, names.NEXT), ty)
        let place = self.add(Op.Local, iterator, 0, ty, at)
        self.waiting.push(self.add(Op.Inout, place, 0, ty, at))
        let args = self.end_list(base)
        let next = self.add(Op.Call, callee, args, option, at)
        let scope = self.scope()
        let lname = if names_of.is_tuple { names.NO_NAME } else { f.tree.number(self.part, names_of.from) }
        let item = self.add_local(lname, given, 0)
        if h.code.record_syms && !names_of.is_tuple { self.note_local_decl(&h, f, item, lname, node.first, node.last) }
        if names_of.is_tuple { self.parts(&h, s, f, node, names_of, item, false)? }
        let body = self.loop_body(&h, s, f, node.a)?.0
        self.leave(scope)
        self.put_first(base, body)
        let bind = self.add(Op.Bind, item, 0, given, node)
        let fields = self.push_extra(1)
        self.body.extra.push(bind)
        let some = self.add(Op.VariantPattern, fields, 0, option, node)
        let none = self.add(Op.VariantPattern, self.push_extra(0), 1, option, node)
        let leave = self.add(Op.Break, 0, 0, check_types.UNIT, node)
        let arms = self.push_extra(2)
        for part in [some, body, none, leave][..] { self.body.extra.push(part) }
        let _ = self.statement(Op.Match, next, arms, node)?
        let block = self.end_block(base, NONE, check_types.UNIT, node)
        let _ = self.statement(Op.Loop, block, hir.IS_FOR, node)?
        self.with(value, iterator, base, node)
    }

    fn not_a_loop(inout self, inout h: Heads, s: Sources, at: tree.Node, ty: u32) -> Fail {
        let item = h.pool.item(ty)
        var e = BodyError.new(Wrong.NoIter, at.first, at.last)
        e.ty = ty
        if ty == check_types.STR || (item.kind == Kind.Declared && item.row() == self.std.string) {
            e.number = 1
        } else if item.kind == Kind.Array {
            e.number = 2
        } else {
            match lookup.find(h, s, self.module, ty, names.INTO_ITER) {
                Err(open) => return open,
                Ok(Found.Nothing) => {}
                Ok(_) => { e.number = if at.kind == NodeKind.Call || at.kind == NodeKind.MethodCall { 4 } else { 3 } }
            }
        }
        self.fail(e)
    }

    // `defer { .. }` and `errdefer { .. }`
    pub fn deferred(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        let is_defer = node.kind == NodeKind.Defer
        if !is_defer && !self.returns(h, self.std.result) { return Err(self.wrong(Wrong.ErrDeferResult, node)) }
        let (before, around) = (self.flags, self.before_defer)
        self.flags |= check_bodies.IN_DEFER
        self.before_defer = self.loops.len()
        let r = self.block(&h, s, f, node.a, check_types.UNIT)
        self.flags = before
        self.before_defer = around
        let made = r?
        self.check_tail_used(&h, s, f, node.a, made)?
        // `?` is not allowed in there, so a wait must be able to end. Nothing waits without an `Io`.
        if self.names_io(&h, s, f, node.a)? { self.shield(&h, s, made, node)? }
        self.statement(if is_defer { Op.Defer } else { Op.ErrDefer }, made, 0, node)
    }

    pub fn returns(self, h: Heads, row: RowId) -> bool {
        let item = h.pool.item(self.body.result)
        item.kind == Kind.Declared && item.row() == row
    }

    // Whether block `id` names a variable around it that holds an `Io`, also in a branch that is left out.
    fn names_io(self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[bool, Fail] {
        var (bound, free) = (List[u32].new(), List[u32].new())
        self.free_names(f, id, &bound, &free)
        for name in free {
            match self.find_local(name) {
                Some(local) => {
                    var seen = List[u32].new()
                    if holds_io(&h, s, self.body.locals[checked local.to_usize()].ty, &seen)? { return Ok(true) }
                }
                None => {}
            }
        }
        Ok(false)
    }

    // `value?`
    pub fn try_value(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        if self.in_place.is_some() { return Err(self.column_error(check_columns.TRIES, node, names.NO_NAME)) }
        if self.flags & check_bodies.IN_PAR != 0 { return Err(self.wrong(Wrong.ParTry, node)) }
        if self.flags & check_bodies.IN_DEFER != 0 { return Err(self.wrong(Wrong.TryInDefer, node)) }
        let made = self.expr(&h, s, f, node.a, NONE)?
        let value = self.consume(&h, s, made)?
        let item = h.pool.item(self.ty(value))
        if item.kind != Kind.Declared || (item.row() != self.std.option && item.row() != self.std.result) { return Err(self.no_try(h, node, self.ty(value))) }
        if !self.returns(h, item.row()) { return Err(self.wrong(if item.row() == self.std.option { Wrong.TryOption } else { Wrong.TryResult }, node)) }
        if item.row() == self.std.result {
            let (failure, wanted) = (h.pool.list(item)[checked 1], h.pool.list(h.pool.item(self.body.result))[checked 1])
            if failure != wanted {
                var e = BodyError.new(Wrong.TryFailure, node.first, node.last)
                e.ty = failure
                e.ty2 = wanted
                return Err(self.fail(e))
            }
        }
        Ok(self.add(Op.Try, value, 0, h.pool.list(item)[checked 0], node))
    }

    fn no_try(inout self, h: Heads, node: tree.Node, ty: u32) -> Fail {
        let item = h.pool.item(ty)
        // Of an `enum` only the name.
        if item.kind != Kind.Declared || h.decls.rows[checked item.row()].kind != NodeKind.Enum { return self.wrong_type(Wrong.NoTry, node, ty) }
        self.wrong_name(Wrong.NoTry, node, h.decls.rows[checked item.row()].name)
    }
}

// The method that std has for all types with this head, or `NO_ROW`.
pub fn std_method(h: Heads, head: u32, name: u32) -> RowId {
    var link = h.impls.first(head, name)
    while link != NONE {
        let row = h.impls.row(link)
        if h.decls.module(h.decls.rows[checked row]) == STD { return row }
        link = h.impls.next(link)
    }
    NO_ROW
}

// `seen` are the types that are being looked at.
pub fn holds_io(inout h: Heads, s: Sources, ty: u32, inout seen: List[u32]) -> Result[bool, Fail] {
    let item = h.pool.item(ty)
    match item.kind {
        Kind.Array => return holds_io(&h, s, item.a, &seen),
        Kind.LetPlace => return holds_io(&h, s, item.a, &seen),
        Kind.InoutPlace => return holds_io(&h, s, item.a, &seen),
        Kind.Lent => return holds_io(&h, s, item.a, &seen),
        Kind.Param => return bounds.implements(&h, s, h.decls.std_item(names.IO), ty),
        Kind.Member => return bounds.implements(&h, s, h.decls.std_item(names.IO), ty),
        Kind.Declared => { if bounds.implements(&h, s, h.decls.std_item(names.IO), ty)? { return Ok(true) } }
        Kind.Tuple => {}
        _ => return Ok(false),
    }
    for known in seen { if known == ty { return Ok(false) } }
    seen.push(ty)
    for i in 0..h.pool.list(item).len() {
        let part = h.pool.list(item)[checked i]
        if holds_io(&h, s, part, &seen)? { return Ok(true) }
    }
    if item.kind == Kind.Tuple { return Ok(false) }
    for i in 0..h.fields_of(s, ty)? {
        let field = h.field(s, ty, i)?
        if holds_io(&h, s, field, &seen)? { return Ok(true) }
    }
    Ok(false)
}
