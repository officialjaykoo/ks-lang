// Places: a variable, or a part of another place. And the parts of values that are in no place.

use check
use check.Checker
use check.reports
use check.reports.BodyError
use check.reports.Wrong
use files.File
use heads.Answer
use heads.Fail
use heads.Heads
use heads.Sources
use hir
use hir.Op
use names
use tree
use tree.NodeKind
use tree.NONE
use types
use types.Kind

fn is_call(kind: NodeKind) -> bool {
    kind == NodeKind.Call || kind == NodeKind.MethodCall || kind == NodeKind.Try
}

impl Checker {
    // `a` for `a.b[i].0`.
    fn root(self, f: File, id: u32) -> tree.Node {
        var node = self.node(f, id)
        while node.kind == NodeKind.Field || node.kind == NodeKind.TupleField || node.kind == NodeKind.Index { node = self.node(f, node.a) }
        node
    }

    // Whether an expression is a local or a part of one.
    pub fn is_of_local(self, f: File, id: u32) -> bool {
        let root = self.root(f, id)
        root.kind == NodeKind.Name && self.find_local(root.a).is_some()
    }

    // Whether a place is a variable or what a call returned, or a part of one: not a value that the compiler keeps for a moment.
    fn is_storage(self, id: u32) -> bool {
        var at = id
        while self.op(at) == Op.Field || self.op(at) == Op.Index { at = self.body.nodes[checked at.to_usize()].a }
        self.op(at) == Op.Deref || self.op(at) == Op.Local
    }

    // An expression that has to be a place.
    pub fn place_of(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.Name => {
                match self.use_local(node.a) {
                    Some(local) => self.local_place(h, local, node),
                    None => Err(self.wrong_name(Wrong.Undefined, node, node.a)),
                }
            }
            NodeKind.Field => {
                let base = self.base_of(&h, s, f, node.a)?
                self.field(&h, s, base, node)
            }
            NodeKind.TupleField => {
                let base = self.place_of(&h, s, f, node.a)?
                self.tuple_field(h, f, base, node)
            }
            NodeKind.Index => Err(Fail.Open),
            _ => {
                if !is_call(node.kind) { return Err(self.wrong(Wrong.NoPlace, node)) }
                let made = self.expr(&h, s, f, id, NONE)?
                if self.op(made) == Op.Deref { Ok(made) } else { Err(self.wrong(Wrong.NoPlace, node)) }
            }
        }
    }

    // What a field or an element is taken from. A value that is in no place is kept for a moment.
    fn base_of(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[u32, Fail] {
        if self.root(f, id).kind == NodeKind.Name { return self.place_of(&h, s, f, id) }
        let made = self.expr(&h, s, f, id, NONE)?
        if self.is_storage(made) { return Ok(made) }
        let node = self.body.node(made)
        let at = tree.Node(kind: NodeKind.Call, first: node.first, last: node.last, a: 0, b: 0)
        match h.needs_drop(s, node.ty) {
            Answer.Yes => return Err(self.wrong_type(Wrong.PartOfTemporary, at, node.ty)),
            Answer.No => {}
            _ => return Err(Fail.Open),
        }
        Ok(self.add(Op.CallPlace, made, 0, node.ty, at))
    }

    fn field(inout self, inout h: Heads, s: Sources, base: u32, node: tree.Node) -> Result[u32, Fail] {
        let ty = self.ty(base)
        let item = h.pool.item(ty)
        if item.kind != Kind.Declared || h.decls.rows[checked item.a.to_usize()].kind != NodeKind.Type { return Err(self.no_member(Wrong.NoStruct, node, ty)) }
        let owner = h.decls.module(h.decls.rows[checked item.a.to_usize()])
        if owner == 0 && self.module != 0 && h.lang(s, item.a).0 == names.UNSAFE_CELL { return Err(self.wrong_name(Wrong.CellField, node, node.b)) }
        let field = match h.member_of(s, item.a, node.b) {
            Some(field) => field,
            None => return Err(self.no_member(Wrong.NoField, node, ty)),
        }
        if !field.is_pub && owner != self.module { return Err(self.private_field(item.a, node.b, node)) }
        let of = h.field(s, ty, field.number.to_usize())?
        Ok(self.add(Op.Field, base, field.number, of, node))
    }

    pub fn private_field(inout self, row: u32, name: u32, at: tree.Node) -> Fail {
        var e = BodyError.new(Wrong.PrivateField, at.first, at.last)
        e.name = name
        e.number = row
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
        Ok(self.add(Op.Field, base, number.wrapping_to_u32(), parts[checked number.wrapping_to_usize()], node))
    }

    // `x.0`, also of a value.
    pub fn tuple_part(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        let base = if self.is_of_local(f, node.a) { self.place_of(&h, s, f, node.a)? } else { self.expr(&h, s, f, node.a, NONE)? }
        self.tuple_field(h, f, base, node)
    }

    // `x.name`, where `x` can also be a module or an `enum`.
    pub fn member(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let base = self.node(f, node.a)
        let at = self.place()
        if base.kind == NodeKind.Name && self.names_module(h, base.a) {
            let _ = h.find_constant(s, at, id, node.b, base.a)?
            // A function that is a value.
            if h.find_fn(s, at, id, node.b, base.a)? != NONE { return Err(Fail.Open) }
        }
        match self.named_type(h, f, base) {
            Some(named) => {
                let row = h.find_type_or_none(s, at, node.a, named.name, named.qualifier)?
                if row != NONE && h.decls.rows[checked row.to_usize()].kind == NodeKind.Enum {
                    let variant = match h.member_of(s, row, node.b) {
                        Some(variant) => variant,
                        None => {
                            var e = BodyError.new(Wrong.NoVariant, node.first, node.last)
                            e.name = node.b
                            e.other = h.decls.rows[checked row.to_usize()].name
                            return Err(self.fail(e))
                        }
                    }
                    return self.unit_variant(&h, s, f, id, row, variant, named, want)
                }
            }
            None => {}
        }
        self.place_of(&h, s, f, id)
    }

    // Fails if nothing may change the place. `arg` is the argument that lends it.
    pub fn check_may_change(inout self, h: Heads, f: File, place: u32, arg: tree.Node) -> Result[(), Fail] {
        var at = self.body.node(place)
        while at.op == Op.Field { at = self.body.node(at.a) }
        match at.op {
            Op.Local => {
                let local = self.body.locals[checked at.a.to_usize()]
                if local.flags & hir.IS_VAR != 0 { return Ok(()) }
                var e = BodyError.new(Wrong.Immutable, arg.first, arg.last)
                e.name = local.name
                e.number = if h.pool.item(local.ty).kind == Kind.SliceMut { 1 } else { 0 }
                Err(self.fail(e))
            }
            Op.CallPlace => if h.pool.item(at.ty).kind == Kind.SliceMut { Ok(()) } else { Err(self.wrong(Wrong.ChangesTemporary, arg)) },
            Op.Deref => {
                let of = self.body.node(at.a)
                // Elements that an iterator lends.
                if of.op != Op.Call { return Err(Fail.Open) }
                if h.pool.item(of.ty).kind == Kind.InoutPlace { return Ok(()) }
                var e = BodyError.new(Wrong.ReadOnlyPlace, arg.first, arg.last)
                e.name = h.decls.rows[checked h.pool.item(of.a).a.to_usize()].name
                e.ty = of.ty
                Err(self.fail(e))
            }
            _ => Err(Fail.Open),
        }
    }
}
