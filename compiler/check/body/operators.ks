// Operators and `[..]` that call a method: of a trait, or of a type of std.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.body.check_calls.MarkedArg
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.decl.lookup
use check.decl.lookup.Method
use check.body.methods.method_item
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.body.check_places
use check.ty.check_types
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

impl Checker {
    // Calls the method that a trait of std has for an operator, or gives `NONE` if the type does not have the trait. `args` are the
    // operands: the first one has the type `ty`.
    pub fn trait_call(inout self, inout h: Heads, s: Sources, id: u32, of: RowId, name: u32, ty: u32, args: Slice[u32], at: tree.Node) -> Result[u32, Fail] {
        let method = match self.of_trait(&h, s, of, ty, name)? {
            Some(method) => method,
            None => return Ok(NONE),
        }
        self.check_bounds(&h, s, id, method, ty)?
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        let result = self.waiting[checked types]
        self.waiting.truncate(types)
        for arg in args { self.waiting.push(arg) }
        let start = self.end_list(types)
        let callee = method_item(&h, method, ty, name)
        Ok(self.add(Op.Call, callee, start, result, at))
    }

    // `l + r` and the like for a type that is no number. `op` is the number of the operator in `reports.OPERATORS`.
    pub fn operator_call(inout self, inout h: Heads, s: Sources, id: u32, node: tree.Node, op: usize, l: u32, r: u32) -> Result[u32, Fail] {
        let number = op.wrapping_to_u32()
        let ty = self.ty(l)
        let of = if number < 8 { names.ADD + number } else if number < 10 { names.SHL + number - 8 } else if number < 12 { names.EQ } else { names.ORD }
        let name = if number < 10 { of - names.ADD + names.ADD_METHOD } else if number < 12 { names.EQ_METHOD } else { names.LT_METHOD }
        // `a > b` is `b < a`, and `a <= b` is `!(b < a)`. With a literal first, `Str.eq` is two compares.
        let swaps = number == 13 || number == 14 || (of == names.EQ && ty == check_types.STR && (self.op(r) == Op.Str || self.op(r) == Op.Value))
        let args = if swaps { [r, l] } else { [l, r] }
        let made = self.trait_call(&h, s, id, h.decls.std_item(of), name, ty, args[..], node)?
        if made == NONE {
            var e = BodyError.new(Wrong.NoOperator, node.first, node.last)
            e.ty = ty
            e.number = number
            e.name = of
            return Err(self.fail(e))
        }
        Ok(if number == 11 || number == 13 || number == 15 { self.add(Op.Not, made, 0, check_types.BOOL, node) } else { made })
    }

    // `-x` and `!x` for a type that is no number.
    pub fn unary_call(inout self, inout h: Heads, s: Sources, id: u32, node: tree.Node, made: u32) -> Result[u32, Fail] {
        let of = if node.kind == NodeKind.Neg { names.NEG } else { names.NOT }
        let ty = self.ty(made)
        let called = self.trait_call(&h, s, id, h.decls.std_item(of), of - names.ADD + names.ADD_METHOD, ty, [made][..], node)?
        if called != NONE { return Ok(called) }
        var e = BodyError.new(Wrong.NoUnary, node.first, node.last)
        e.ty = ty
        e.name = of
        Err(self.fail(e))
    }

    // `place += value` for a type that is no number: `place = place + value`, where the place is found once. `at` is the number of the
    // operator, from 1 on. Gives `NONE` if the type does not have the trait.
    pub fn compound(inout self, inout h: Heads, s: Sources, id: u32, at: u32, place: u32, value: u32, node: tree.Node) -> Result[u32, Fail] {
        let of = if at < 9 { names.ADD + at - 1 } else { names.SHL + at - 9 }
        let ty = self.ty(place)
        // It must have the trait before anything is made.
        if self.of_trait(&h, s, h.decls.std_item(of), ty, of - names.ADD + names.ADD_METHOD)?.is_none() { return Ok(NONE) }
        let (first, again) = self.twice(place, self.may_write(value)?)?
        let sum = self.trait_call(&h, s, id, h.decls.std_item(of), of - names.ADD + names.ADD_METHOD, ty, [first, value][..], node)?
        if sum == NONE { return Err(Fail.Open) }
        Ok(self.add(Op.Assign, again, sum, check_types.UNIT, node))
    }

    // A place to use now, and the same one to use again. What could be another index then is kept in a local.
    fn twice(inout self, place: u32, changes: bool) -> Result[(u32, u32), Fail] {
        let node = self.body.node(place)
        let at = tree.Node(kind: NodeKind.Index, first: node.first, last: node.last, a: 0, b: 0)
        match node.op {
            Op.Local => Ok((place, place)),
            Op.Index => {
                let writes = self.may_write(node.b)?
                let (first, again) = self.twice(node.a, changes || writes)?
                if !changes && !writes { return Ok(if first == node.a && again == node.a { (place, place) } else { (self.add(Op.Index, first, node.b, node.ty, at), self.add(Op.Index, again, node.b, node.ty, at)) }) }
                let (block, other) = self.keep(node.b)
                Ok((self.add(Op.Index, first, block, node.ty, at), self.add(Op.Index, again, other, node.ty, at)))
            }
            Op.Field => {
                let (first, again) = self.twice(node.a, changes)?
                if first == node.a && again == node.a { return Ok((place, place)) }
                Ok((self.add(Op.Field, first, node.b, node.ty, at), self.add(Op.Field, again, node.b, node.ty, at)))
            }
            Op.Deref => {
                if self.op(node.a) == Op.Local { return Ok((place, place)) }
                // The call runs once: it is where it points to that is kept.
                let (block, other) = self.keep(node.a)
                Ok((self.add(Op.Deref, block, 0, node.ty, at), self.add(Op.Deref, other, 0, node.ty, at)))
            }
            _ => Err(Fail.Open),
        }
    }

    // A block that keeps a value in a local and gives it, and the local. If the value is `checked`, so are they.
    fn keep(inout self, value: u32) -> (u32, u32) {
        let node = self.body.node(value)
        let there = tree.Node(kind: NodeKind.Name, first: node.first, last: node.last, a: 0, b: 0)
        let local = self.add_local(names.NO_NAME, node.ty, 0)
        let base = self.waiting.len()
        self.waiting.push(self.add(Op.Let, local, value, check_types.UNIT, there))
        let kept = self.like(node.op, self.add(Op.Local, local, 0, node.ty, there), there)
        let block = self.like(node.op, self.end_block(base, kept, node.ty, there), there)
        (block, self.like(node.op, self.add(Op.Local, local, 0, node.ty, there), there))
    }

    pub fn like(inout self, op: Op, id: u32, at: tree.Node) -> u32 {
        if op == Op.Checked { self.add(Op.Checked, id, 0, self.ty(id), at) } else { id }
    }

    // Whether it may change something that another operand reads.
    pub fn may_write(self, id: u32) -> Result[bool, Fail] {
        let node = self.body.node(id)
        match node.op {
            Op.Call => Ok(true),
            Op.CallPlace => Ok(true),
            Op.CallBuiltin => if node.a == names.SQRT { self.any_writes(node.b + 1) } else { Ok(true) },
            Op.Try => Ok(true),
            Op.Match => Ok(true),
            Op.Return => Ok(true),
            Op.ParFor => Ok(true),
            Op.SortColumns => Ok(true),
            Op.VectorFor => Ok(true),
            Op.Field => self.may_write(node.a),
            Op.Deref => self.may_write(node.a),
            Op.Move => self.may_write(node.a),
            Op.Checked => self.may_write(node.a),
            Op.Neg => self.may_write(node.a),
            Op.Not => self.may_write(node.a),
            Op.Cast => self.may_write(node.a),
            Op.WrappingCast => self.may_write(node.a),
            Op.TruncatedCast => self.may_write(node.a),
            Op.TryCast => self.may_write(node.a),
            Op.Filled => self.may_write(node.a),
            Op.Index => Ok(self.may_write(node.a)? || self.may_write(node.b)?),
            Op.Lanes => if node.a == names.STORE || node.a == names.STORE_UNCHECKED { Ok(true) } else { self.any_writes(node.b) },
            Op.Make => self.any_writes(node.a),
            Op.Variant => self.any_writes(node.a),
            Op.Array => self.any_writes(node.a),
            Op.Tuple => self.any_writes(node.a),
            Op.Slice => {
                let (start, end) = (self.body.number(node.b), self.body.number(node.b + 1))
                Ok(self.may_write(node.a)? || (start != NONE && self.may_write(start)?) || (end != NONE && self.may_write(end)?))
            }
            Op.Local => Ok(false),
            Op.Int => Ok(false),
            Op.Float => Ok(false),
            Op.Str => Ok(false),
            Op.Bool => Ok(false),
            Op.Char => Ok(false),
            Op.Value => Ok(false),
            Op.Unit => Ok(false),
            Op.Function => Ok(false),
            Op.ExternGlobal => Ok(false),
            Op.Address => self.may_write(node.a),
            // Statements.
            Op.Block => {
                let tail = self.body.number(node.a)
                Ok(self.body.number(node.a + 1) > 0 || (tail != NONE && self.may_write(tail)?))
            }
            Op.If => {
                let other = self.body.number(node.b + 1)
                Ok(self.may_write(node.a)? || self.may_write(self.body.number(node.b))? || (other != NONE && self.may_write(other)?))
            }
            Op.Relaxed => self.may_write(node.a),
            _ => Ok(self.may_write(node.a)? || self.may_write(node.b)?),
        }
    }

    fn any_writes(self, list: u32) -> Result[bool, Fail] {
        for id in self.body.list(list) { if self.may_write(id)? { return Ok(true) } }
        Ok(false)
    }

    // `base[index]` for the trait `Index`, or `NONE` if the type does not have it.
    pub fn index_call(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, base: u32) -> Result[u32, Fail] {
        let ty = self.ty(base)
        let method = match self.of_trait(&h, s, self.std.index, ty, names.INDEX_METHOD)? {
            Some(method) => method,
            None => return Ok(NONE),
        }
        self.check_bounds(&h, s, id, method, ty)?
        if self.has_columns(h, s, ty) { self.check_columns(&h, s, node, names.INDEX_METHOD, ty)? }
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        let (result, of) = (self.waiting[checked types], self.waiting[checked types + 2])
        self.waiting.truncate(types)
        let index = self.expr(&h, s, f, node.b, of)?
        let written = self.node(f, node.b)
        if self.ty(index) != of {
            var e = BodyError.new(Wrong.IndexTraitType, written.first, written.last)
            e.ty = of
            e.ty2 = self.ty(index)
            return Err(self.fail(e))
        }
        if written.kind == NodeKind.Checked { self.marked.push(MarkedArg(row: self.body.row, callee: method.row, number: 1, first: written.first, last: written.last)) }
        self.waiting.push(base)
        self.waiting.push(index)
        let start = self.end_list(types)
        let callee = method_item(&h, method, ty, names.INDEX_METHOD)
        Ok(self.add(Op.Call, callee, start, result, node))
    }

    // A call of a method of std with one argument, which is written somewhere else than in a call.
    fn std_call_with(inout self, inout h: Heads, s: Sources, f: File, name: u32, receiver: u32, ty: u32, arg: u32, node: tree.Node) -> Result[u32, Fail] {
        let row = lookup.own(h, STD, h.pool.item(ty).a, name)
        if row == NO_ROW { return Err(Fail.Open) }
        let method = Method(row: row, of: NO_ROW, imp: h.decls.rows[checked row].owner, own: NONE)
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        let (result, of) = (self.waiting[checked types], self.waiting[checked types + 2])
        self.waiting.truncate(types)
        self.waiting.push(receiver)
        let made = self.expr(&h, s, f, arg, of)?
        if self.ty(made) != of { return Err(self.mismatch(h, f, arg, of, made, mistakes.ARGUMENT)) }
        let written = self.node(f, arg)
        if written.kind == NodeKind.Checked { self.marked.push(MarkedArg(row: self.body.row, callee: row, number: 1, first: written.first, last: written.last)) }
        self.waiting.push(made)
        let start = self.end_list(types)
        let callee = method_item(&h, method, ty, name)
        Ok(self.add(Op.Call, callee, start, result, node))
    }

    // `q[i]` of a `Deque`: the place that `q.value(i)` returns.
    pub fn deque_element(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, base: u32) -> Result[u32, Fail] {
        let called = self.std_call_with(&h, s, f, names.VALUE, base, self.ty(base), node.b, node)?
        let of = h.pool.item(self.ty(called)).a
        Ok(self.add(Op.Deref, called, check_places.IS_ELEMENT, of, node))
    }

    // `list[i]` for a new list whose elements are not `Copy`: nobody else can use the list, so the element moves out of it.
    pub fn take_element(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, list: u32) -> Result[u32, Fail] {
        let ty = self.ty(list)
        if self.has_columns(h, s, ty) { return Err(self.wrong(Wrong.TakesColumn, node)) }
        let local = self.add_local(names.NO_NAME, ty, hir.IS_VAR)
        let base = self.waiting.len()
        self.waiting.push(self.add(Op.Let, local, list, check_types.UNIT, self.node(f, node.a)))
        let place = self.add(Op.Local, local, 0, ty, node)
        let receiver = self.add(Op.Inout, place, 0, ty, node)
        let taken = self.std_call_with(&h, s, f, names.SWAP_REMOVE, receiver, ty, node.b, node)?
        Ok(self.end_block(base, taken, self.ty(taken), node))
    }
}
