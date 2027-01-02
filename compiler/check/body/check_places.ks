// Places: a variable, or a part of another place. And the parts of values that are in no place.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.abilities.Answer
use check.body.check_bodies
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.body.derived
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.State
use check.body.hir
use check.body.hir.Op
use check.body.hir.Question
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use check.body.sym_index.SymKind
use check.body.sym_index.SymTarget
use check.decl.decls
use parse.tree.NONE

pub fn is_call(kind: NodeKind) -> bool {
    kind == NodeKind.Call || kind == NodeKind.MethodCall || kind == NodeKind.Try
}

// The `b` of a `Deref` of the call of `value` that `q[i]` is.
pub comptime let IS_ELEMENT: u32 = 1

impl Checker {
    // `a` for `a.b[i].0`.
    pub fn root(self, f: File, id: u32) -> tree.Node {
        self.node(f, self.root_id(f, id))
    }

    pub fn root_id(self, f: File, id: u32) -> u32 {
        var at = id
        loop {
            let node = self.node(f, at)
            if self.is_standing(at) || (node.kind != NodeKind.Field && node.kind != NodeKind.TupleField && node.kind != NodeKind.Index) { return at }
            at = node.a
        }
    }

    // Whether it is `x.clone()` or a part of it. If `x` is `Copy` that is checked as `x`, but what changes is a new value.
    pub fn is_of_copy(self, f: File, id: u32) -> bool {
        self.is_copy_call(f, self.root(f, id))
    }

    // Fails if an expression that is to change is `x.clone()` or a part of it.
    pub fn check_not_copied(inout self, f: File, id: u32, at: tree.Node) -> Result[(), Fail] {
        let whole = self.node(f, id)
        if self.is_copy_call(f, whole) { return Err(self.wrong(Wrong.NoPlace, whole)) }
        if self.is_of_copy(f, id) { Err(self.wrong(Wrong.ChangesTemporary, at)) } else { Ok(()) }
    }

    fn is_copy_call(self, f: File, node: tree.Node) -> bool {
        node.kind == NodeKind.MethodCall && f.tree.number(self.part, node.b) == names.CLONE_METHOD && f.tree.number(self.part, node.b + 2) == 0
    }

    // Whether an expression is a local or a part of one.
    pub fn is_of_local(self, f: File, id: u32) -> bool {
        self.local_of(f, id).is_some()
    }

    pub fn local_of(self, f: File, id: u32) -> Option[u32] {
        let at = self.root_id(f, id)
        if self.is_standing(at) { return Some(self.standing.1) }
        let root = self.node(f, at)
        if root.kind == NodeKind.Name { self.find_local(root.a) } else { None }
    }

    // Whether a place is a variable or what a call returned, or a part of one: not a value that the compiler keeps for a moment.
    pub fn is_storage(self, id: u32) -> bool {
        var at = id
        while self.op(at) == Op.Field || self.op(at) == Op.Index { at = self.body.nodes[checked at.to_usize()].a }
        self.op(at) == Op.Deref || self.op(at) == Op.Local || self.op(at) == Op.ExternGlobal
    }

    fn extern_global_place(inout self, inout h: Heads, s: Sources, id: u32, name: u32, qualifier: u32, node: tree.Node) -> Result[Option[u32], Fail] {
        let grow = h.find_extern_global(s, self.place(), id, name, qualifier)?
        if grow == NO_ROW { return Ok(None) }
        if self.flags & check_bodies.IN_UNSAFE == 0 { return Err(self.wrong_name(Wrong.UnsafeGlobal, node, name)) }
        let state = h.ask(s, grow)
        if state == State.Wrong { return Err(Fail.Reported) }
        if state != State.Right { return Err(Fail.Open) }
        let elem_ty = h.of(grow)[checked 0]
        let ptr_ty = h.pool.of_type(Kind.Ptr, elem_ty)
        Ok(Some(self.add(Op.ExternGlobal, grow.n, ptr_ty, elem_ty, node)))
    }

    // An expression that has to be a place.
    pub fn place_of(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        if self.is_standing(id) { return self.local_place(h, self.standing.1, node) }
        match node.kind {
            NodeKind.Name => {
                match self.use_local(node.a) {
                    Some(local) => {
                        if h.code.record_syms { self.note_local_use(&h, f, local, node.a, node.first) }
                        self.local_place(h, local, node)
                    }
                    None => match self.extern_global_place(&h, s, id, node.a, names.NO_NAME, node)? {
                        Some(made) => Ok(made),
                        None => Err(self.wrong_name(Wrong.Undefined, node, node.a)),
                    },
                }
            }
            NodeKind.Field => {
                let first = self.node(f, node.a)
                if first.kind == NodeKind.Name && self.find_local(first.a).is_none() {
                    match self.extern_global_place(&h, s, id, node.b, first.a, node)? {
                        Some(made) => return Ok(made),
                        None => {}
                    }
                }
                let base = self.base_of(&h, s, f, node.a)?
                self.field(&h, s, base, node)
            }
            NodeKind.TupleField => {
                let base = self.place_of(&h, s, f, node.a)?
                self.tuple_field(h, f, base, node)
            }
            NodeKind.Index => {
                let made = self.part_of_base(&h, s, f, node.a)?
                if self.is_deque(h, self.ty(made)) { return self.deque_element(&h, s, f, node, made) }
                if self.is_table(h, self.ty(made)) { return self.table_element(&h, s, f, node, made) }
                var base = self.kept(&h, s, made)?
                let item = h.pool.item(self.ty(base))
                // An element of `Bytes` is one of the list in it.
                if item.kind == Kind.Declared && item.row() == self.std.bytes {
                    let list = h.field(s, self.ty(base), 0)?
                    base = self.add(Op.Field, base, 0, list, self.node(f, node.a))
                }
                let of = self.element(h, base)
                if of == NONE { return Err(self.no_index(node, self.ty(base), 0)) }
                self.element_at(&h, s, f, base, of, node)
            }
            _ => {
                if !is_call(node.kind) { return Err(self.wrong(Wrong.NoPlace, node)) }
                let made = self.expr(&h, s, f, id, NONE)?
                if self.op(made) == Op.Deref || (self.is_copy_call(f, node) && self.is_place(made) && self.is_storage(made)) { Ok(made) } else { Err(self.wrong(Wrong.NoPlace, node)) }
            }
        }
    }

    // What a field or an element is taken from. A value that is in no place is kept for a moment.
    fn base_of(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[u32, Fail] {
        let made = self.part_of_base(&h, s, f, id)?
        self.kept(&h, s, made)
    }

    fn part_of_base(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[u32, Fail] {
        let root = self.root_id(f, id)
        if self.is_standing(root) || (self.node(f, root).kind == NodeKind.Name && self.known_part(&h, s, f, root)?.0 == NONE) { self.place_of(&h, s, f, id) } else { self.expr(&h, s, f, id, NONE) }
    }

    fn is_deque(self, h: Heads, ty: u32) -> bool {
        let item = h.pool.item(ty)
        item.kind == Kind.Declared && item.row() == self.std.deque
    }

    fn is_table(self, h: Heads, ty: u32) -> bool {
        let item = h.pool.item(ty)
        item.kind == Kind.Declared && item.row() == self.std.table
    }

    // The list in a `Table`, whose elements and ranges are those of the table.
    fn list_of_table(inout self, inout h: Heads, s: Sources, made: u32) -> Result[u32, Fail] {
        let base = self.kept(&h, s, made)?
        let node = self.body.node(base)
        let list = h.field(s, node.ty, 0)?
        Ok(self.add(Op.Field, base, 0, list, tree.Node(kind: NodeKind.Field, first: node.first, last: node.last, a: 0, b: 0)))
    }

    fn table_element(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, made: u32) -> Result[u32, Fail] {
        let id = h.pool.list(h.pool.item(self.ty(made)))[checked 0]
        let list = self.list_of_table(&h, s, made)?
        let index = self.id_position(&h, s, f, node.b, id, 0)?
        let of = self.element(h, list)
        Ok(self.add(Op.Index, list, index, of, node))
    }

    // The `usize` in an id of the type `want`, which says where something is. `checked` is around the number then.
    fn id_position(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32, number: u32) -> Result[u32, Fail] {
        let written = self.node(f, id)
        let made = self.expr(&h, s, f, if written.kind == NodeKind.Checked { written.a } else { id }, want)?
        let node = self.body.node(made)
        if node.ty != want {
            var e = BodyError.new(Wrong.IdType, written.first, written.last)
            e.ty = want
            e.ty2 = node.ty
            e.number = number
            return Err(self.fail(e))
        }
        let index = self.id_number(&h, s, made, tree.Node(kind: NodeKind.Field, first: node.first, last: node.last, a: 0, b: 0))?
        if written.kind != NodeKind.Checked { return Ok(index) }
        Ok(self.add(Op.Checked, index, 0, check_types.USIZE, tree.Node(kind: NodeKind.Checked, first: node.first, last: node.last, a: 0, b: 0)))
    }

    // The number in an id, as a `usize`.
    pub fn id_number(inout self, inout h: Heads, s: Sources, made: u32, at: tree.Node) -> Result[u32, Fail] {
        let ty = self.ty(made)
        if check_types.is_param(h.pool.item(ty).kind) {
            // Each instance is checked again, with the field.
            h.ask_later(Question.Prints, ty)
            return Ok(self.add(Op.Cast, made, 0, check_types.USIZE, at))
        }
        let of = if h.fields_of(s, ty)? == 1 { h.field(s, ty, 0)? } else { check_types.ERROR }
        // The error is at the `@derive`.
        if !derived.is_id_field(of) { return Err(Fail.Open) }
        let number = self.add(Op.Field, made, 0, of, at)
        Ok(if of == check_types.USIZE { number } else { self.add(Op.Cast, number, 0, check_types.USIZE, at) })
    }

    // A new value, kept for a method that changes it.
    pub fn new_place(inout self, made: u32) -> u32 {
        let node = self.body.node(made)
        self.add(Op.CallPlace, made, hir.IS_RECEIVER, node.ty, tree.Node(kind: NodeKind.Call, first: node.first, last: node.last, a: 0, b: 0))
    }

    // The same for one that is made.
    pub fn kept(inout self, inout h: Heads, s: Sources, made: u32) -> Result[u32, Fail] {
        if self.is_place(made) { return Ok(made) }
        let node = self.body.node(made)
        let at = tree.Node(kind: NodeKind.Call, first: node.first, last: node.last, a: 0, b: 0)
        match h.needs_drop(s, node.ty) {
            Answer.No => {}
            Answer.Unknown => return Err(Fail.Open),
            _ => return Err(self.wrong_type(Wrong.PartOfTemporary, at, node.ty)),
        }
        Ok(self.add(Op.CallPlace, made, 0, node.ty, at))
    }

    // What an index of this place names: the type of an element, or `NONE` if it has none.
    pub fn element(self, h: Heads, base: u32) -> u32 {
        let item = h.pool.item(self.ty(base))
        if item.kind == Kind.Array || item.kind == Kind.Slice || item.kind == Kind.SliceMut { return item.a }
        if item.kind == Kind.Declared && item.row() == self.std.list { h.pool.list(item)[checked 0] } else { NONE }
    }

    // `number` is 1 where a trait would help.
    fn no_index(inout self, node: tree.Node, ty: u32, number: u32) -> Fail {
        var e = BodyError.new(Wrong.NoIndex, node.first, node.last)
        e.ty = ty
        e.number = number
        self.fail(e)
    }

    fn element_at(inout self, inout h: Heads, s: Sources, f: File, base: u32, of: u32, node: tree.Node) -> Result[u32, Fail] {
        let index = self.position(&h, s, f, node.b, Wrong.IndexType, 0)?
        Ok(self.add(Op.Index, base, index, of, node))
    }

    // A `usize` that says where something is.
    fn position(inout self, inout h: Heads, s: Sources, f: File, id: u32, kind: Wrong, number: u32) -> Result[u32, Fail] {
        let made = self.expr(&h, s, f, id, check_types.USIZE)?
        if self.ty(made) == check_types.USIZE { return Ok(made) }
        let at = self.node(f, id)
        var e = BodyError.new(kind, at.first, at.last)
        e.ty = self.ty(made)
        e.number = number
        Err(self.fail(e))
    }

    // `x[i]` as a value.
    pub fn index(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node) -> Result[u32, Fail] {
        let base = self.node(f, node.a)
        // `i64[Str].max_value()`: a name with a small letter looks like a list.
        if base.kind == NodeKind.Name && names.is_primitive(base.a) && self.find_local(base.a).is_none() { return Err(self.wrong_name(Wrong.BuiltInArgs, node, base.a)) }
        let made = self.first_check(&h, s, f, node.a, NONE)?
        let ty = self.ty(made)
        if self.is_table(h, ty) { return self.table_element(&h, s, f, node, made) }
        let of = self.element(h, made)
        let item = h.pool.item(ty)
        let is_list = item.kind == Kind.Declared && item.row() == self.std.list
        if of != NONE && (!is_list || self.is_storage(made)) {
            let place = self.kept(&h, s, made)?
            return self.element_at(&h, s, f, place, of, node)
        }
        if is_list || self.is_deque(h, ty) {
            let is_copy = match h.is_copy(s, h.pool.list(item)[checked 0]) {
                Answer.Yes => true,
                Answer.Unknown => return Err(Fail.Open),
                _ => false,
            }
            if !is_copy {
                if is_list { return self.take_element(&h, s, f, node, made) }
                // One of a new `Deque` is read by `Index`.
                if self.is_storage(made) { return self.deque_element(&h, s, f, node, made) }
            }
        }
        let called = if item.kind == Kind.Declared || check_types.is_param(item.kind) { self.index_call(&h, s, f, id, node, made)? } else { NONE }
        if called == NONE { Err(self.no_index(node, ty, 1)) } else { Ok(called) }
    }

    // `x[a..b]`
    pub fn slice(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        var made = self.first_check(&h, s, f, node.a, NONE)?
        // What the bounds are.
        var id = NONE
        if self.is_table(h, self.ty(made)) {
            id = h.pool.list(h.pool.item(self.ty(made)))[checked 0]
            made = self.list_of_table(&h, s, made)?
        }
        let ty = self.ty(made)
        let item = h.pool.item(ty)
        var (base, of) = (made, ty)
        if item.kind == Kind.Array {
            of = h.pool.of_type(Kind.Slice, item.a)
        } else if item.kind == Kind.Declared && (item.row() == self.std.string || item.row() == self.std.list || item.row() == self.std.bytes) {
            if item.row() == self.std.string {
                of = check_types.STR
            } else {
                let part = if item.row() == self.std.list { h.pool.list(item)[checked 0] } else { check_types.U8 }
                of = h.pool.of_type(Kind.Slice, part)
            }
            base = self.view(&h, s, made, item.row(), of, node)?
        } else if item.kind != Kind.Slice && item.kind != Kind.SliceMut && ty != check_types.STR {
            return Err(self.wrong_type(Wrong.NoSlice, node, ty))
        }
        var bounds = (NONE, NONE)
        let (first, last) = (f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1))
        if first != NONE { bounds.0 = if id == NONE { self.position(&h, s, f, first, Wrong.BoundType, 0)? } else { self.id_position(&h, s, f, first, id, 1)? } }
        if last != NONE { bounds.1 = if id == NONE { self.position(&h, s, f, last, Wrong.BoundType, 1)? } else { self.id_position(&h, s, f, last, id, 2)? } }
        let start = self.push_extra(bounds.0)
        self.body.extra.push(bounds.1)
        Ok(self.add(Op.Slice, base, start, of, node))
    }

    // The type of the list that `made` is a range of, if a view of it could give the `want`ed `SliceMut`. Else `ERROR`.
    pub fn range_of(self, h: Heads, want: u32, made: u32) -> u32 {
        let range = self.body.node(made)
        if range.op != Op.Slice || h.pool.item(range.ty).a != h.pool.item(want).a { return check_types.ERROR }
        let view = self.body.node(range.a)
        if view.op != Op.Call { return check_types.ERROR }
        let args = self.body.list(view.b)
        if args.is_empty() { return check_types.ERROR }
        let ty = self.ty(args[0])
        let item = h.pool.item(ty)
        let is_view = item.kind == Kind.Declared && (item.row() == self.std.list || item.row() == self.std.bytes) && h.pool.item(view.a).row() == h.impls.member(item.a, names.AS_SLICE)
        if is_view { ty } else { check_types.ERROR }
    }

    // `.as_str()` of a `String`, or `.as_slice()` of a `List` or `Bytes`.
    pub fn view(inout self, inout h: Heads, s: Sources, made: u32, row: RowId, of: u32, range: tree.Node) -> Result[u32, Fail] {
        let node = self.body.node(made)
        let at = tree.Node(kind: NodeKind.Call, first: node.first, last: node.last, a: 0, b: 0)
        if self.has_columns(h, s, node.ty) {
            var e = BodyError.new(Wrong.NoColumnView, range.first, range.last)
            e.ty = node.ty
            e.name = names.AS_SLICE
            return Err(self.fail(e))
        }
        self.std_call(&h, row.n, if row == self.std.string { names.AS_STR } else { names.AS_SLICE }, if row == self.std.list { h.pool.item(of).a } else { NONE }, made, of, at)
    }

    pub fn field(inout self, inout h: Heads, s: Sources, base: u32, node: tree.Node) -> Result[u32, Fail] {
        let ty = self.ty(base)
        let item = h.pool.item(ty)
        if check_types.is_param(item.kind) { return Err(self.no_member(Wrong.NoField, node, ty)) }
        if item.kind != Kind.Declared || h.decls.rows[checked item.row()].kind != NodeKind.Type { return Err(self.no_member(Wrong.NoStruct, node, ty)) }
        let owner = h.decls.module(h.decls.rows[checked item.row()])
        if owner == STD && self.module != STD && h.lang(s, item.row()).0 == names.UNSAFE_CELL { return Err(self.wrong_name(Wrong.CellField, node, node.b)) }
        let field = match h.member_of(s, item.row(), node.b) {
            Some(field) => field,
            None => return Err(self.no_member(Wrong.NoField, node, ty)),
        }
        if !field.is_pub && owner != self.module { return Err(self.private_field(item.row(), node.b, node)) }
        if h.has_attribute(s, item.row(), names.UNION) && self.flags & check_bodies.IN_UNSAFE == 0 && self.flags & check_bodies.IN_WRITE_LHS == 0 {
            return Err(self.wrong_name(Wrong.UnsafeUnion, node, node.b))
        }
        let of = h.field(s, ty, field.number.to_usize())?
        if h.code.record_syms {
            self.note_sym_tok(&h, s.file(self.which), node.last, SymTarget(kind: SymKind.Field, row: item.row(), index: field.number, name: node.b), false)
        }
        Ok(self.add(Op.Field, base, field.number, of, node))
    }

    pub fn private_field(inout self, row: RowId, name: u32, at: tree.Node) -> Fail {
        var e = BodyError.new(Wrong.PrivateField, at.first, at.last)
        e.name = name
        e.number = row.n
        self.fail(e)
    }

    fn no_member(inout self, kind: Wrong, node: tree.Node, ty: u32) -> Fail {
        var e = BodyError.new(kind, node.first, node.last)
        e.name = node.b
        e.ty = ty
        self.fail(e)
    }

    fn tuple_field(inout self, h: Heads, f: File, base: u32, node: tree.Node) -> Result[u32, Fail] {
        let ty = self.ty(base)
        let item = h.pool.item(ty)
        // It fits: a larger number is an error of the parser.
        let number = self.int_lit(f, node.last).value
        var e = BodyError.new(if item.kind == Kind.Tuple { Wrong.TupleEnds } else { Wrong.NoTupleIndex }, node.first, node.last)
        e.ty = ty
        e.number = number.wrapping_to_u32()
        if item.kind != Kind.Tuple { return Err(self.fail(e)) }
        let parts = h.pool.list(item)
        if number >= parts.len().to_u128() {
            e.other = parts.len().wrapping_to_u32()
            return Err(self.fail(e))
        }
        let of = parts[checked number.wrapping_to_usize()]
        let made = self.add(Op.Field, base, number.wrapping_to_u32(), of, node)
        // One that points at an element that an iterator lends is the element.
        Ok(if check_types.is_place(h.pool.item(of).kind) { self.add(Op.Deref, made, 0, h.pool.item(of).a, node) } else { made })
    }

    // `x.0`, also of a value.
    pub fn tuple_part(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        let base = if self.is_of_local(f, node.a) { self.place_of(&h, s, f, node.a)? } else { self.expr(&h, s, f, node.a, NONE)? }
        self.tuple_field(h, f, base, node)
    }

    // `x.name`, where `x` can also be a module or an `enum`.
    pub fn member(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, want: u32) -> Result[u32, Fail] {
        if h.code.probe_name != names.NO_NAME && node.b == h.code.probe_name {
            self.record_member_probe(&h, s, f, node)
            return Err(Fail.Reported)
        }
        let base = self.node(f, node.a)
        let at = self.place()
        if base.kind == NodeKind.Name && self.names_module(h, base.a) {
            if h.code.record_syms {
                match h.decls.used(self.module, base.a) {
                    decls.Target.Module(tm) => if tm != STD {
                        self.note_sym_tok(&h, f, base.first, SymTarget(kind: SymKind.Module, row: NO_ROW, index: tm.place().wrapping_to_u32(), name: base.a), false)
                    },
                    _ => {}
                }
            }
            let known = self.named_value(&h, s, f, id, node.b, base.a, node)?
            if known != NONE { return Ok(known) }
            let found = h.find_fn(s, at, id, node.b, base.a)?
            if found != NO_ROW {
                let made = self.fn_value(&h, s, node, found, want)?
                if made != NONE {
                    if h.code.record_syms {
                        self.note_sym_tok(&h, f, node.last, SymTarget(kind: SymKind.Decl, row: found, index: 0, name: node.b), false)
                    }
                    return Ok(made)
                }
            }
        }
        match self.named_type(h, f, base) {
            Some(named) => {
                let row = h.find_type_or_none(s, at, node.a, named.name, named.qualifier)?
                self.check_hides(h, f, base, named, row)?
                if row != NO_ROW && h.decls.rows[checked row].kind == NodeKind.Enum {
                    let variant = match h.member_of(s, row, node.b) {
                        Some(variant) => variant,
                        None => {
                            var e = BodyError.new(Wrong.NoVariant, node.first, node.last)
                            e.name = node.b
                            e.other = h.decls.rows[checked row].name
                            return Err(self.fail(e))
                        }
                    }
                    if h.code.record_syms {
                        self.note_sym_span(&h, f, base.first, base.last, named.name, SymTarget(kind: SymKind.Decl, row: row, index: 0, name: named.name))
                        self.note_sym_tok(&h, f, node.last, SymTarget(kind: SymKind.Variant, row: row, index: variant.number, name: node.b), false)
                    }
                    return self.unit_variant(&h, s, f, id, row, variant, named, want)
                }
            }
            None => {}
        }
        self.place_of(&h, s, f, id)
    }

    // The local or call that a place starts at. A `Deref` of a call stays in front of it.
    pub fn start_of(self, place: u32) -> hir.Node {
        var at = self.body.node(place)
        while at.op == Op.Field || at.op == Op.Index { at = self.body.node(at.a) }
        at
    }

    // Fails if it is reached through something that only reads: a `Slice`, or what a call returned.
    // It was written as the expression `written`.
    pub fn check_writable(inout self, h: Heads, f: File, place: u32, written: u32, at: tree.Node) -> Result[(), Fail] {
        self.check_not_copied(f, written, at)?
        self.check_element(f, written, at)?
        var id = place
        loop {
            let node = self.body.node(id)
            if node.op != Op.Field && node.op != Op.Index { break }
            if node.op == Op.Index && h.pool.item(self.ty(node.a)).kind == Kind.Slice { return Err(self.wrong(Wrong.ReadOnlySlice, at)) }
            id = node.a
        }
        let root = self.body.node(id)
        match root.op {
            Op.Local => Ok(()),
            Op.ExternGlobal => Ok(()),
            Op.CallPlace => if h.pool.item(root.ty).kind == Kind.SliceMut { Ok(()) } else { Err(self.wrong(Wrong.ChangesTemporary, at)) },
            Op.Deref => {
                let of = self.body.node(root.a)
                // Storage of std, which `__place_at` names.
                if of.op == Op.CallBuiltin && h.pool.item(of.ty).kind == Kind.InoutPlace { return Ok(()) }
                // Elements that an iterator lends.
                if (of.op == Op.Local || of.op == Op.Field) && h.pool.item(of.ty).kind == Kind.LetPlace { return Err(self.wrong(Wrong.ReadOnlyLent, at)) }
                if of.op != Op.Call { return Err(Fail.Open) }
                if root.b == IS_ELEMENT { return Err(self.wrong(Wrong.ReadOnlyElement, at)) }
                if h.pool.item(of.ty).kind == Kind.InoutPlace { return Ok(()) }
                var e = BodyError.new(Wrong.ReadOnlyPlace, at.first, at.last)
                e.name = h.decls.rows[checked h.pool.item(of.a).row()].name
                e.ty = of.ty
                Err(self.fail(e))
            }
            _ => Err(Fail.Open),
        }
    }

    // Fails if nothing may change the place. `arg` is the argument that lends it.
    pub fn check_may_change(inout self, h: Heads, s: Sources, f: File, place: u32, written: u32, arg: tree.Node) -> Result[(), Fail] {
        let node = self.body.node(place)
        if node.op == Op.Index && self.has_columns(h, s, self.ty(node.a)) { return Err(self.wrong(Wrong.WholeElement, arg)) }
        self.check_writable(h, f, place, written, arg)?
        let root = self.start_of(place)
        if root.op != Op.Local { return Ok(()) }
        let local = self.body.locals[checked root.a.to_usize()]
        self.check_in_place(place, arg)?
        if local.flags & hir.IS_VAR != 0 || self.check_captured(h, place, arg)? { return Ok(()) }
        var e = BodyError.new(Wrong.Immutable, arg.first, arg.last)
        e.name = local.name
        e.number = if h.pool.item(local.ty).kind == Kind.SliceMut { 1 } else { 0 }
        Err(self.fail(e))
    }

    // Whether it is a `List` of a `@soa` type, which has no whole elements.
    pub fn has_columns(self, h: Heads, s: Sources, ty: u32) -> bool {
        let item = h.pool.item(ty)
        if item.kind != Kind.Declared || item.row() != self.std.list { return false }
        let of = h.pool.item(h.pool.list(item)[checked 0])
        of.kind == Kind.Declared && h.has_attribute(s, of.row(), names.SOA)
    }

    // Whether it is an element of a `SliceMut`, or a part of one.
    pub fn is_in_slice_mut(self, h: Heads, place: u32) -> bool {
        var node = self.body.node(place)
        while node.op == Op.Field || node.op == Op.Index {
            if node.op == Op.Index && h.pool.item(self.ty(node.a)).kind == Kind.SliceMut { return true }
            node = self.body.node(node.a)
        }
        false
    }

    // The same for the target of an assignment, which can also go through a `SliceMut` that is no `var`.
    pub fn check_target(inout self, h: Heads, f: File, place: u32, written: u32, at: tree.Node) -> Result[(), Fail] {
        self.check_writable(h, f, place, written, at)?
        let node = self.start_of(place)
        if node.op != Op.Local || self.is_in_slice_mut(h, place) { return Ok(()) }
        let local = self.body.locals[checked node.a.to_usize()]
        self.check_in_place(place, at)?
        if local.flags & hir.IS_VAR != 0 || self.check_captured(h, place, at)? { return Ok(()) }
        Err(self.wrong_name(Wrong.ImmutableTarget, at, local.name))
    }

    // The result of a function that returns a place, `want`: where it is.
    pub fn returned_place(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let result = h.pool.item(want)
        let made = self.expr(&h, s, f, id, result.a)?
        if self.ends[checked made.to_usize()] {
            self.body.nodes[checked made.to_usize()].ty = want
            return Ok(made)
        }
        if !self.is_place(made) || self.is_of_copy(f, id) { return Err(self.wrong_type(Wrong.NewValueReturned, node, want)) }
        if self.ty(made) != result.a {
            var e = BodyError.new(Wrong.PlaceType, node.first, node.last)
            e.ty = result.a
            e.ty2 = self.ty(made)
            return Err(self.fail(e))
        }
        if self.op(made) == Op.Index && self.has_columns(h, s, self.ty(self.body.node(made).a)) { return Err(self.wrong(Wrong.WholeReturned, node)) }
        let root = self.start_of(made)
        if root.op == Op.Local && root.a < self.body.params && !self.is_behind(h, made) {
            let local = self.body.locals[checked root.a.to_usize()]
            let kind = h.pool.item(local.ty).kind
            // For a type parameter it depends on the type.
            if check_types.is_param(kind) { h.ask_later(Question.Owns, local.ty) }
            let is_pointer = check_types.is_param(kind) || local.flags & hir.IS_INOUT != 0 || kind == Kind.Declared || kind == Kind.Tuple || kind == Kind.Array || kind == Kind.Closure
            if !is_pointer {
                var e = BodyError.new(Wrong.ByValue, node.first, node.last)
                e.name = local.name
                e.ty = local.ty
                return Err(self.fail(e))
            }
        }
        if result.kind == Kind.InoutPlace {
            self.check_writable(h, f, made, id, node)?
            if root.op == Op.Local && self.body.locals[checked root.a.to_usize()].flags & hir.IS_VAR == 0 && !self.is_in_slice_mut(h, made) { return Err(self.wrong_name(Wrong.PassedOn, node, self.body.locals[checked root.a.to_usize()].name)) }
        }
        Ok(self.add(Op.Address, made, 0, want, node))
    }

    // Whether a place lies in storage that its variable only points at.
    fn is_behind(self, h: Heads, place: u32) -> bool {
        var node = self.body.node(place)
        while node.op == Op.Field || node.op == Op.Index {
            let inner = self.body.node(node.a)
            let kind = h.pool.item(inner.ty).kind
            if node.op == Op.Index && (kind == Kind.Slice || kind == Kind.SliceMut) { return true }
            node = inner
        }
        node.op != Op.Local
    }
}
