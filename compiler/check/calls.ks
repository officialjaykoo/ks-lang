// Calls, the values of types and variants, tuples and arrays.
//
// Rust checks a value twice where its type gives a type argument: first to find that out, and then with the type that the field has.
// Here the first check counts too, if it gave the right type. If not, its nodes and all behind them are made again.

use check
use check.Checker
use check.exprs
use check.reports
use check.reports.BodyError
use check.reports.Wrong
use decls
use decls.STD
use files.File
use heads
use heads.Fail
use heads.Heads
use heads.Member
use heads.Sources
use heads.Spot
use heads.State
use hir
use hir.Op
use names
use tree
use tree.NodeKind
use tree.NONE
use types
use types.Kind

// A type that is written in front of a `.`, with `count` arguments, whose nodes are at `from`.
@derive(Copy)
pub type Named {
    pub qualifier: u32,
    pub name: u32,
    pub from: u32,
    pub count: u32,
}

// An argument, or a field with its value.
@derive(Copy)
type Given {
    node: u32,
    value: u32,
    // `NO_NAME` if it has none.
    name: u32,
    mark: Mark,
}

@derive(Copy, Eq)
enum Mark { Nothing, Inout, Move }

// What is made: a value of a `type`, or of `variant`.
@derive(Copy)
type Made {
    row: u32,
    variant: Option[Member],
}

// What is called: a function with a row, or one that the compiler knows, whose only parameter has the type `only`.
@derive(Copy)
type Callee {
    name: u32,
    row: u32,
    at: Option[Spot],
    count: u32,
    only: u32,
}

// `checked` in front of an argument, for parameter `number` of `callee`. The function has to require something of it.
@derive(Copy)
pub type MarkedArg {
    pub row: u32,
    pub callee: u32,
    pub number: u32,
    pub first: u32,
    pub last: u32,
}

// The parts of `Peeked` for each value, in `waiting`: its node, and how many nodes, numbers and locals there were before.
comptime let PEEKED: usize = 4

fn is_plain_copy(kind: Kind, ty: u32) -> bool {
    ty == types.UNIT || (ty >= types.BOOL && ty <= types.F64) || kind == Kind.Ptr || kind == Kind.CFnType || kind == Kind.LetPlace || kind == Kind.InoutPlace || kind == Kind.Simd || kind == Kind.Mask
}

fn is_callable(kind: Kind) -> bool {
    kind == Kind.Closure || kind == Kind.FnItem || kind == Kind.BoxedFn || kind == Kind.CFnType || kind == Kind.FnType || kind == Kind.LetPlace || kind == Kind.InoutPlace
}

// Finds what stands for the parameters of `row` in `pattern`, so that it is `ty`. The first type for each one counts.
fn unify(h: Heads, row: u32, pattern: u32, ty: u32, inout found: List[u32]) {
    let (p, t) = (h.pool.item(pattern), h.pool.item(ty))
    if p.kind == Kind.Param {
        if p.a == row && found[checked p.b.to_usize()] == NONE { found[checked p.b.to_usize()] = ty }
        return
    }
    if p.kind != t.kind { return }
    match p.kind {
        Kind.Slice => unify(h, row, p.a, t.a, &found),
        Kind.SliceMut => unify(h, row, p.a, t.a, &found),
        Kind.Ptr => unify(h, row, p.a, t.a, &found),
        Kind.Array => {
            unify(h, row, p.a, t.a, &found)
            unify(h, row, p.b, t.b, &found)
        }
        Kind.Simd => {
            unify(h, row, p.a, t.a, &found)
            unify(h, row, p.b, t.b, &found)
        }
        Kind.Mask => {
            unify(h, row, p.a, t.a, &found)
            unify(h, row, p.b, t.b, &found)
        }
        Kind.Declared => { if p.a == t.a { unify_lists(h, row, p, t, &found) } }
        Kind.Tuple => unify_lists(h, row, p, t, &found),
        Kind.FnType => unify_lists(h, row, p, t, &found),
        Kind.CFnType => unify_lists(h, row, p, t, &found),
        Kind.BoxedFn => unify_lists(h, row, p, t, &found),
        _ => {}
    }
}

fn unify_lists(h: Heads, row: u32, p: types.Item, t: types.Item, inout found: List[u32]) {
    let (patterns, all) = (h.pool.list(p), h.pool.list(t))
    if patterns.len() != all.len() { return }
    for i in 0..all.len() { unify(h, row, patterns[i], all[checked i], &found) }
}

// The type with what is found for the parameters of `row`, or `NONE` if one of them is not known yet.
fn known(inout h: Heads, s: Sources, row: u32, pattern: u32, found: List[u32]) -> u32 {
    if !h.has_param(pattern) { return pattern }
    let item = h.pool.item(pattern)
    if item.kind == Kind.Param { return if item.a == row { found[checked item.b.to_usize()] } else { NONE } }
    if needs_more(h, row, pattern, found) { return NONE }
    h.pool.start()
    for ty in found { h.pool.push(if ty == NONE { types.ERROR } else { ty }) }
    let of = h.pool.end(Kind.Declared, row)
    h.replaced(s, pattern, of).unwrap_or(NONE)
}

fn needs_more(h: Heads, row: u32, pattern: u32, found: List[u32]) -> bool {
    if !h.has_param(pattern) { return false }
    let item = h.pool.item(pattern)
    match item.kind {
        Kind.Param => item.a != row || found[checked item.b.to_usize()] == NONE,
        Kind.Array => needs_more(h, row, item.a, found) || needs_more(h, row, item.b, found),
        Kind.Simd => needs_more(h, row, item.a, found) || needs_more(h, row, item.b, found),
        Kind.Mask => needs_more(h, row, item.a, found) || needs_more(h, row, item.b, found),
        Kind.Declared => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
        Kind.Tuple => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
        Kind.FnType => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
        Kind.CFnType => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
        Kind.BoxedFn => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
        _ => needs_more(h, row, item.a, found),
    }
}

impl Checker {
    pub fn names_module(self, h: Heads, name: u32) -> bool {
        if self.find_local(name).is_some() { return false }
        match h.decls.used(self.module, name) {
            decls.Target.Module(_) => true,
            decls.Target.StdModule(_) => true,
            _ => false,
        }
    }

    // What an expression in front of a `.` names, if that can be a type.
    pub fn named_type(self, h: Heads, f: File, base: tree.Node) -> Option[Named] {
        match base.kind {
            NodeKind.Name => {
                if self.find_local(base.a).is_some() { return None }
                Some(Named(qualifier: names.NO_NAME, name: base.a, from: 0, count: 0))
            }
            NodeKind.TypeName => {
                let qualifier = f.tree.number(self.part, base.b)
                if qualifier == names.NO_NAME && self.find_local(base.a).is_some() { return None }
                Some(Named(qualifier: qualifier, name: base.a, from: base.b + 2, count: f.tree.number(self.part, base.b + 1)))
            }
            NodeKind.Field => {
                let module = self.node(f, base.a)
                if module.kind != NodeKind.Name || !self.names_module(h, module.a) { return None }
                Some(Named(qualifier: module.a, name: base.b, from: 0, count: 0))
            }
            _ => None,
        }
    }

    fn given(self, f: File, id: u32) -> Given {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.FieldInit => Given(node: id, value: node.b, name: node.a, mark: Mark.Nothing),
            NodeKind.NamedArg => Given(node: id, value: node.a, name: node.b, mark: Mark.Nothing),
            NodeKind.InoutArg => Given(node: id, value: node.a, name: node.b, mark: Mark.Inout),
            NodeKind.MoveArg => Given(node: id, value: node.a, name: node.b, mark: Mark.Move),
            _ => Given(node: id, value: id, name: names.NO_NAME, mark: Mark.Nothing),
        }
    }

    // `count` arguments, whose nodes are at `from`: the values of a literal move or are copied into it, so none has a `&`.
    fn check_no_inout(inout self, f: File, from: u32, count: u32) -> Result[(), Fail] {
        for i in 0..count {
            let g = self.given(f, f.tree.number(self.part, from + i))
            if g.mark == Mark.Inout { return Err(self.unexpected_inout(f, g)) }
        }
        Ok(())
    }

    fn unexpected_inout(inout self, f: File, g: Given) -> Fail {
        self.wrong_arg(Wrong.UnexpectedInout, f, g)
    }

    fn wrong_arg(inout self, kind: Wrong, f: File, g: Given) -> Fail {
        let at = self.node(f, g.node)
        var e = BodyError.new(kind, at.first, at.last)
        e.node = g.value
        e.name = g.name
        self.fail(e)
    }

    fn wrong_count(inout self, kind: Wrong, at: tree.Node, name: u32, expected: u32, count: u32) -> Fail {
        var e = BodyError.new(kind, at.first, at.last)
        e.name = name
        e.number = expected
        e.other = count
        self.fail(e)
    }

    // An error with two names.
    fn wrong_names(inout self, kind: Wrong, at: tree.Node, name: u32, other: u32) -> Fail {
        var e = BodyError.new(kind, at.first, at.last)
        e.name = name
        e.other = other
        self.fail(e)
    }

    // `E.V` without values.
    pub fn unit_variant(inout self, inout h: Heads, s: Sources, f: File, id: u32, row: u32, variant: Member, named: Named, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let name = h.decls.rows[checked row.to_usize()].name
        if variant.count > 0 { return Err(self.wrong_names(Wrong.NeedsValues, node, variant.name, name)) }
        let at = self.place()
        var ty = NONE
        if named.count > 0 {
            ty = h.with_nodes(s, f, at, id, row, named.from, named.count)?
        } else if type_params(h, s, row) == 0 {
            ty = h.with_nodes(s, f, at, id, row, 0, 0)?
        } else {
            let item = if want == NONE { h.pool.item(types.ERROR) } else { h.pool.item(want) }
            if item.kind != Kind.Declared || item.a != row { return Err(self.wrong_names(Wrong.UnknownArgs, node, variant.name, name)) }
            ty = want
        }
        let start = self.push_extra(0)
        Ok(self.add(Op.Variant, start, variant.number, ty, node))
    }

    // `P(x: 1)`, `mod.P(x: 1)`. For a name that is no type, what else was meant.
    fn struct_lit(inout self, inout h: Heads, s: Sources, f: File, id: u32, named: Named, from: u32, count: u32, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let row = h.find_type_or_none(s, self.place(), id, named.name, named.qualifier)?
        if row != NONE && h.decls.rows[checked row.to_usize()].kind == NodeKind.Type {
            return self.made(&h, s, f, id, Made(row: row, variant: None), named, from, count, want)
        }
        if named.qualifier == names.NO_NAME {
            let of = exprs.variant_owner(h, s, self.which, named.name)
            if of != names.NO_NAME { return Err(self.wrong_names(Wrong.Unqualified, node, named.name, of)) }
            match self.find_local(named.name) {
                Some(local) => { if is_callable(h.pool.item(self.body.locals[checked local.to_usize()].ty).kind) { return Err(Fail.Open) } }
                None => {}
            }
            let found = h.own_fn(self.module, named.name)
            if found != NONE && h.decls.module(h.decls.rows[checked found.to_usize()]) != STD { return Err(self.named_args(f, id, named.name, found, from)) }
        }
        Err(self.wrong_name(Wrong.UnknownStruct, node, named.name))
    }

    // The arguments of a function have names. `first` is where the number of the first one with a name is.
    fn named_args(inout self, f: File, id: u32, name: u32, row: u32, first: u32) -> Fail {
        let at = self.node(f, f.tree.number(self.part, first))
        var e = BodyError.new(Wrong.NamedArgs, at.first, at.last)
        e.name = name
        e.number = row
        e.node = id
        self.fail(e)
    }

    // The number of the value with this name, or of value `i` if it has none. `NONE` if there is no such value.
    fn part_of(self, inout h: Heads, s: Sources, m: Made, name: u32, i: u32) -> u32 {
        let variant = match m.variant {
            None => return match h.member_of(s, m.row, name) {
                Some(field) => field.number,
                None => NONE,
            },
            Some(variant) => variant,
        }
        if name == names.NO_NAME { return if i < variant.count { i } else { NONE } }
        for k in 0..variant.count { if self.value_name(h, s, m.row, variant, k) == name { return k } }
        NONE
    }

    // The name of value `k` of a variant, or `NO_NAME`.
    fn value_name(self, h: Heads, s: Sources, row: u32, variant: Member, k: u32) -> u32 {
        let at = h.spot(s, row)
        let (from, _) = s.file(at.which).tree.inside(at.part, at.decl)
        let node = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + variant.number))
        s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, node.b + 1 + k)).a
    }

    // A value of a `type` or a variant, from `count` values whose nodes are at `from`. `id` is all of it.
    fn made(inout self, inout h: Heads, s: Sources, f: File, id: u32, m: Made, named: Named, from: u32, count: u32, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let at = self.place()
        let base = self.waiting.len()
        let first = match m.variant { Some(variant) => variant.first, None => 0u32 }
        if m.variant.is_some() { self.check_no_inout(f, from, count)? }
        let params = if named.count > 0 { 0u32 } else { type_params(h, s, m.row) }
        let ty = if named.count > 0 {
            h.with_nodes(s, f, at, id, m.row, named.from, named.count)?
        } else if params == 0 {
            h.with_nodes(s, f, at, id, m.row, 0, 0)?
        } else {
            self.inferred(&h, s, f, id, m, params, from, count, want)?
        }
        let _ = h.fields_of(s, ty)?
        let owner = h.decls.module(h.decls.rows[checked m.row.to_usize()])
        let (fields, name) = match m.variant {
            Some(variant) => (variant.count, variant.name),
            None => (h.member_count(s, m.row), h.decls.rows[checked m.row.to_usize()].name),
        }
        if m.variant.is_none() && owner != self.module && h.first_private(s, m.row) != NONE {
            for i in 0..count {
                let g = self.given(f, f.tree.number(self.part, from + i))
                match h.member_of(s, m.row, g.name) {
                    Some(field) => { if !field.is_pub { return Err(self.private_field(m.row, g.name, self.node(f, g.node))) } }
                    None => {}
                }
            }
            let private = h.first_private(s, m.row)
            var e = BodyError.new(if owner == STD { Wrong.PrivateField } else { Wrong.CannotMake }, node.first, node.last)
            e.name = h.member_at(s, m.row, private).name
            e.number = m.row
            return Err(self.fail(e))
        }
        if count != fields { return Err(self.wrong_count(if m.variant.is_some() { Wrong.ValueCount } else { Wrong.FieldCount }, node, name, fields, count)) }
        match m.variant {
            Some(variant) => { self.check_all_named(f, m.row, variant, from, count)? }
            None => {}
        }
        // The nodes in the order of the declaration.
        let slots = self.waiting.len()
        for _ in 0..count { self.waiting.push(NONE) }
        var is_peeked = params > 0
        for i in 0..count {
            let g = self.given(f, f.tree.number(self.part, from + i))
            let arg = self.node(f, g.node)
            let number = self.part_of(&h, s, m, g.name, i)
            if number == NONE {
                // A value without a name is called `_0`.
                if m.variant.is_some() && self.private[checked g.name.to_usize()] { return Err(Fail.Open) }
                return Err(self.wrong_names(if m.variant.is_some() { Wrong.NoFieldOnVariant } else { Wrong.NoFieldOn }, arg, g.name, name))
            }
            if self.waiting[checked slots + number.to_usize()] != NONE { return Err(self.wrong_name(Wrong.DuplicateField, arg, g.name)) }
            let of = h.field(s, ty, (first + number).to_usize())?
            var made = NONE
            if is_peeked {
                let peeked = base + i.to_usize() * PEEKED
                made = self.waiting[checked peeked]
                if self.ty(made) != of {
                    self.undo(self.waiting[checked peeked + 1], self.waiting[checked peeked + 2], self.waiting[checked peeked + 3])
                    is_peeked = false
                }
            }
            if !is_peeked {
                made = self.expr(&h, s, f, g.value, of)?
                made = self.consume(&h, s, made)?
            }
            if self.ty(made) != of {
                let place = if m.variant.is_some() { arg } else { self.node(f, g.value) }
                var e = BodyError.new(if m.variant.is_some() { Wrong.PartMismatch } else { Wrong.FieldType }, place.first, place.last)
                e.name = g.name
                e.ty = of
                e.ty2 = self.ty(made)
                return Err(self.fail(e))
            }
            self.waiting[checked slots + number.to_usize()] = made
        }
        // Nothing is asked of a value.
        for i in 0..count {
            let value = self.node(f, self.given(f, f.tree.number(self.part, from + i)).value)
            if value.kind == NodeKind.Checked { return Err(self.wrong(Wrong.UselessChecked, value)) }
        }
        let start = self.end_list(slots)
        self.waiting.truncate(base)
        Ok(match m.variant {
            Some(variant) => self.add(Op.Variant, start, variant.number, ty, node),
            None => self.add(Op.Make, start, 0, ty, node),
        })
    }

    fn check_all_named(inout self, f: File, row: u32, variant: Member, from: u32, count: u32) -> Result[(), Fail] {
        var (named, bare) = (0u32, NONE)
        for i in 0..count {
            let g = self.given(f, f.tree.number(self.part, from + i))
            if g.name != names.NO_NAME { named += 1 } else if bare == NONE { bare = g.node }
        }
        if named == 0 || bare == NONE { return Ok(()) }
        let at = self.node(f, bare)
        var e = BodyError.new(Wrong.SomeNamed, at.first, at.last)
        e.name = variant.name
        e.number = row
        Err(self.fail(e))
    }

    // Cuts off all nodes, numbers and locals behind these counts.
    fn undo(inout self, nodes: u32, extra: u32, locals: u32) {
        self.body.nodes.truncate(nodes.to_usize())
        self.ends.truncate(nodes.to_usize())
        self.body.extra.truncate(extra.to_usize())
        self.body.locals.truncate(locals.to_usize())
        self.states.truncate(locals.to_usize())
    }

    // Checks an expression only as far as its first error, which nobody has recorded then.
    fn peek(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[u32, Fail] {
        let flags = self.flags
        self.flags |= check.IN_PEEK
        let made = self.expr(&h, s, f, id, want)
        self.flags = flags
        self.consume(&h, s, made?)
    }

    // The type whose arguments follow from the type that is needed and from those of the values. What `PEEKED` says waits then.
    fn inferred(inout self, inout h: Heads, s: Sources, f: File, id: u32, m: Made, params: u32, from: u32, count: u32, want: u32) -> Result[u32, Fail] {
        let state = h.ask(s, m.row)
        if state != State.Right && state != State.NoViews && state != State.Needs { return Err(Fail.Open) }
        let first = match m.variant { Some(variant) => variant.first, None => 0u32 }
        var found = List[u32].filled(params.to_usize(), NONE)
        if want != NONE {
            let item = h.pool.item(want)
            if item.kind == Kind.Declared && item.a == m.row { for (i, arg) in h.pool.list(item).iter().enumerate() { found[checked i] = arg } }
        }
        for i in 0..count {
            let g = self.given(f, f.tree.number(self.part, from + i))
            let number = self.part_of(&h, s, m, g.name, i)
            let (nodes, extra, locals) = (self.body.nodes.len(), self.body.extra.len(), self.body.locals.len())
            var made = NONE
            if number != NONE {
                let pattern = h.of(m.row)[checked (first + number).to_usize()]
                let hint = if m.variant.is_some() { known(&h, s, m.row, pattern, found) } else { NONE }
                made = self.peek(&h, s, f, g.value, hint)?
                unify(h, m.row, pattern, self.ty(made), &found)
            }
            self.waiting.push(made)
            self.waiting.push(nodes.wrapping_to_u32())
            self.waiting.push(extra.wrapping_to_u32())
            self.waiting.push(locals.wrapping_to_u32())
        }
        for i in 0..found.len() {
            if found[i] != NONE { continue }
            let node = self.node(f, id)
            var e = BodyError.new(Wrong.UnknownArg, node.first, node.last)
            e.number = i.wrapping_to_u32()
            e.other = m.row
            e.name = match m.variant { Some(variant) => variant.name, None => names.NO_NAME }
            return Err(self.fail(e))
        }
        h.with_types(s, self.place(), id, m.row, found[..])
    }

    pub fn tuple(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let base = self.waiting.len()
        let item = if want == NONE { h.pool.item(types.ERROR) } else { h.pool.item(want) }
        let has_hint = item.kind == Kind.Tuple && h.pool.list(item).len() == node.b.to_usize()
        for i in 0..node.b {
            let hint = if has_hint { h.pool.list(item)[checked i.to_usize()] } else { NONE }
            let made = self.expr(&h, s, f, f.tree.number(self.part, node.a + i), hint)?
            self.waiting.push(self.consume(&h, s, made)?)
        }
        h.pool.start()
        for made in self.waiting[checked base..] { h.pool.push(self.ty(made)) }
        let ty = h.pool.end(Kind.Tuple, 0)
        let start = self.end_list(base)
        Ok(self.add(Op.Tuple, start, 0, ty, node))
    }

    pub fn array(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, want: u32) -> Result[u32, Fail] {
        if node.b == 0 { return Err(self.wrong(Wrong.EmptyArray, node)) }
        let base = self.waiting.len()
        var of = NONE
        if want != NONE && h.pool.item(want).kind == Kind.Array { of = h.pool.item(want).a }
        for i in 0..node.b {
            let id = f.tree.number(self.part, node.a + i)
            let made = self.expr(&h, s, f, id, of)?
            self.waiting.push(self.consume(&h, s, made)?)
            let ty = self.ty(made)
            if i > 0 && ty != of {
                let at = self.node(f, id)
                var e = BodyError.new(Wrong.PartMismatch, at.first, at.last)
                e.ty = of
                e.ty2 = ty
                e.number = 1
                return Err(self.fail(e))
            }
            of = ty
        }
        let len = h.pool.int(types.USIZE, node.b.to_u128())
        let ty = h.pool.sized(Kind.Array, of, len)
        let start = self.end_list(base)
        Ok(self.add(Op.Array, start, 0, ty, node))
    }

    pub fn struct_node(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let (types, count) = (f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1))
        self.struct_lit(&h, s, f, id, Named(qualifier: names.NO_NAME, name: node.a, from: node.b + 2, count: types), node.b + 2 + types, count, want)
    }

    pub fn call(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let name = node.a
        let (types, count) = (f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1))
        let named = Named(qualifier: names.NO_NAME, name: name, from: node.b + 2, count: types)
        let from = node.b + 2 + types
        if name >= names.SOME && name <= names.ERR {
            let row = if name <= names.NONE_VARIANT { self.std.option } else { self.std.result }
            return self.made(&h, s, f, id, Made(row: row, variant: h.member_of(s, row, name)), named, from, count, want)
        }
        let row = h.find_fn(s, self.place(), id, name, names.NO_NAME)?
        if row == NONE {
            let of = exprs.variant_owner(h, s, self.which, name)
            if of != names.NO_NAME { return Err(self.wrong_names(Wrong.Unqualified, node, name, of)) }
        }
        // A closure, or a list of functions.
        if self.find_local(name).is_some() { return Err(Fail.Open) }
        let is_own = row != NONE && h.decls.module(h.decls.rows[checked row.to_usize()]) != STD
        if !is_own && (name == names.ASSERT || (name >= names.SQRT && name <= names.THREAD_SPAWN)) { return self.call_known(&h, s, f, id, named, from, count) }
        if row == NONE {
            // It may be one that only std can call.
            if self.private[checked name.to_usize()] { return Err(Fail.Open) }
            return Err(self.wrong_name(Wrong.UndefinedFn, node, name))
        }
        self.call_fn(&h, s, f, id, row, named, from, count)
    }

    // A function that the compiler knows.
    fn call_known(inout self, inout h: Heads, s: Sources, f: File, id: u32, named: Named, from: u32, count: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let base = self.waiting.len()
        var (ty, of) = (types.UNIT, NONE)
        if named.name == names.PTR_OF {
            let arg = if count == 1 { self.given(f, f.tree.number(self.part, from)) } else { Given(node: 0, value: 0, name: 0, mark: Mark.Nothing) }
            if arg.mark != Mark.Inout { return Err(self.wrong(Wrong.PtrOf, node)) }
            let place = self.place_of(&h, s, f, arg.value)?
            of = self.ty(place)
            ty = h.pool.of_type(Kind.Ptr, of)
            self.waiting.push(self.add(Op.Inout, place, 0, of, self.node(f, arg.node)))
        } else {
            if named.name != names.SQRT && named.name != names.ASSERT && named.name != names.COLD_PATH { return Err(Fail.Open) }
            let only = if named.name == names.SQRT { types.F64 } else if named.name == names.ASSERT { types.BOOL } else { NONE }
            if named.name == names.SQRT { ty = types.F64 }
            self.args(&h, s, f, node, Callee(name: named.name, row: NONE, at: None, count: if only == NONE { 0 } else { 1 }, only: only), from, count)?
        }
        if named.count > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, node, named.name)) }
        h.pool.start()
        if of != NONE { h.pool.push(of) }
        let list = h.pool.end(Kind.Tuple, 0)
        let start = self.push_extra(list)
        let _ = self.end_list(base)
        Ok(self.add(Op.CallBuiltin, named.name, start, ty, node))
    }

    // A function with a row.
    fn call_fn(inout self, inout h: Heads, s: Sources, f: File, id: u32, row: u32, named: Named, from: u32, count: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let at = h.spot(s, row)
        let name = h.decls.rows[checked row.to_usize()].name
        let module = h.decls.module(h.decls.rows[checked row.to_usize()])
        let is_unsafe = self.flags & check.IN_UNSAFE != 0
        let is_c = at.decl.kind == NodeKind.ExternFn
        if is_c {
            if named.count > 0 { return Err(self.wrong_name(Wrong.CTypeArgs, node, name)) }
            if !is_unsafe { return Err(self.wrong_name(Wrong.UnsafeC, node, name)) }
        } else {
            if (name == names.MAIN && module == 1) || h.has_attribute(s, row, names.TEST) { return Err(self.wrong_name(Wrong.ProgramStart, node, name)) }
            if s.file(at.which).tree.number(at.part, at.decl.b) & tree.UNSAFE != 0 && !is_unsafe { return Err(self.wrong_name(Wrong.UnsafeCall, node, name)) }
            if named.count > 0 || !h.is_alone(s, row) { return Err(Fail.Open) }
        }
        let state = h.ask(s, row)
        if state == State.Wrong { return Err(Fail.Reported) }
        if state != State.Right { return Err(Fail.Open) }
        let base = self.waiting.len()
        let params = h.of(row).len().wrapping_to_u32() - 1
        self.args(&h, s, f, node, Callee(name: named.name, row: row, at: Some(at), count: params, only: NONE), from, count)?
        h.pool.start()
        let callee = h.pool.end(Kind.FnItem, row)
        let start = self.end_list(base)
        Ok(self.add(Op.Call, callee, start, h.of(row)[checked 0], node))
    }

    // Checks the arguments of a call. Their nodes wait then.
    fn args(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, callee: Callee, from: u32, count: u32) -> Result[(), Fail] {
        if count != callee.count { return Err(self.wrong_count(Wrong.ArgCount, node, callee.name, callee.count, count)) }
        let base = self.waiting.len()
        // The first `checked` that says nothing.
        var useless = NONE
        let is_fn = match callee.at { Some(at) => at.decl.kind == NodeKind.Fn, None => false }
        for i in 0..count {
            var g = self.given(f, f.tree.number(self.part, from + i))
            let mark = self.node(f, g.value)
            if mark.kind == NodeKind.Checked { g.value = mark.a }
            var kind = NodeKind.Param
            match callee.at {
                Some(at) => {
                    if at.decl.kind == NodeKind.Fn {
                        let (list, _) = s.file(at.which).tree.inside(at.part, at.decl)
                        kind = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, list + i)).kind
                    }
                }
                None => {}
            }
            let ty = if callee.row == NONE { callee.only } else { h.of(callee.row)[checked i.to_usize() + 1] }
            let made = self.arg(&h, s, f, g, kind, ty)?
            if mark.kind != NodeKind.Checked {
                self.waiting.push(made)
                continue
            }
            if !is_fn || self.op(made) == Op.Inout {
                if useless == NONE { useless = g.node }
                self.waiting.push(made)
                continue
            }
            let inner = self.body.node(made)
            self.waiting.push(self.add(Op.Checked, made, 0, inner.ty, tree.Node(kind: NodeKind.Checked, first: inner.first, last: inner.last, a: 0, b: 0)))
        }
        if useless != NONE { return Err(self.wrong(Wrong.UselessChecked, self.node(f, self.given(f, useless).value))) }
        // Only if all arguments are right.
        for i in 0..count {
            if self.op(self.waiting[checked base + i.to_usize()]) != Op.Checked { continue }
            let mark = self.node(f, self.given(f, f.tree.number(self.part, from + i)).value)
            self.marked.push(MarkedArg(row: self.body.row, callee: callee.row, number: i, first: mark.first, last: mark.last))
        }
        Ok(())
    }

    // One argument for a parameter of this kind and type.
    fn arg(inout self, inout h: Heads, s: Sources, f: File, g: Given, kind: NodeKind, ty: u32) -> Result[u32, Fail] {
        let at = self.node(f, g.node)
        if kind == NodeKind.InoutParam || kind == NodeKind.InoutSelfParam {
            if g.mark != Mark.Inout { return Err(self.wrong_arg(Wrong.NeedsInout, f, g)) }
            let place = self.place_of(&h, s, f, g.value)?
            self.check_may_change(h, s, place, at)?
            if self.ty(place) != ty {
                var e = BodyError.new(Wrong.Mismatch, at.first, at.last)
                e.ty = ty
                e.ty2 = self.ty(place)
                e.number = reports.ARGUMENT
                return Err(self.fail(e))
            }
            return Ok(self.add(Op.Inout, place, 0, ty, at))
        }
        if g.mark == Mark.Inout { return Err(self.unexpected_inout(f, g)) }
        let moves = kind == NodeKind.MoveParam || kind == NodeKind.MoveSelfParam
        let is_local = moves && self.is_of_local(f, g.value)
        let is_plain = is_plain_copy(h.pool.item(ty).kind, ty)
        if is_local && !is_plain && g.mark != Mark.Move { return Err(self.wrong_arg(Wrong.NeedsMove, f, g)) }
        let made = self.expr(&h, s, f, g.value, ty)?
        if self.ty(made) != ty {
            let r = self.mismatch(h, f, g.value, ty, made, reports.ARGUMENT)
            match self.pending {
                Some(e) => {
                    var with_mark = e
                    with_mark.first = at.first
                    with_mark.last = at.last
                    self.pending = Some(with_mark)
                }
                None => {}
            }
            return Err(r)
        }
        if !moves || !self.is_place(made) { return Ok(made) }
        if !is_local { return self.consume(&h, s, made) }
        if is_plain && g.mark != Mark.Move { return Ok(made) }
        self.moved(&h, s, made, at)
    }

    // The value of a place moves out of it because the program says so. `at` is where.
    pub fn moved(inout self, inout h: Heads, s: Sources, id: u32, at: tree.Node) -> Result[u32, Fail] {
        let node = self.body.node(id)
        if node.op == Op.Local && self.states[checked node.a.to_usize()] & check.BORROWED == 0 { return Ok(self.add(Op.Move, id, 0, node.ty, tree.Node(kind: NodeKind.Move, first: node.first, last: node.last, a: 0, b: 0))) }
        let made = self.consume(&h, s, id)?
        if self.op(made) == Op.Move {
            self.body.nodes[checked made.to_usize()].first = at.first
            self.body.nodes[checked made.to_usize()].last = at.last
        }
        Ok(made)
    }

    pub fn method_call(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let name = f.tree.number(self.part, node.b)
        let (types, count) = (f.tree.number(self.part, node.b + 1), f.tree.number(self.part, node.b + 2))
        let (types_from, from) = (node.b + 3, node.b + 3 + types)
        let base = self.node(f, node.a)
        if base.kind == NodeKind.Name && self.names_module(h, base.a) {
            // What the compiler knows itself.
            if name == names.ARGS || name == names.THREAD_SPAWN { return Err(Fail.Open) }
            let named = Named(qualifier: base.a, name: name, from: types_from, count: types)
            var (first, with_name) = (NONE, 0u32)
            for i in 0..count {
                if self.given(f, f.tree.number(self.part, from + i)).name == names.NO_NAME { continue }
                with_name += 1
                if first == NONE { first = from + i }
            }
            if first != NONE {
                var quiet = self.place()
                quiet.is_shown = false
                let row = h.find_fn(s, quiet, id, name, base.a).unwrap_or(NONE)
                if row != NONE { return Err(self.named_args(f, id, name, row, first)) }
                if with_name == count {
                    self.check_no_inout(f, from, count)?
                    return self.struct_lit(&h, s, f, id, named, from, count, want)
                }
            }
            let row = h.find_fn(s, self.place(), id, name, base.a)?
            if row == NONE { return Err(Fail.Open) }
            return self.call_fn(&h, s, f, id, row, named, from, count)
        }
        match self.named_type(h, f, base) {
            Some(named) => {
                let row = h.find_type_or_none(s, self.place(), node.a, named.name, named.qualifier)?
                if row != NONE && h.decls.rows[checked row.to_usize()].kind == NodeKind.Enum {
                    let variant = h.member_of(s, row, name)
                    if variant.is_some() { return self.made(&h, s, f, id, Made(row: row, variant: variant), named, from, count, want) }
                }
                // The functions of types.
                if row != NONE { return Err(Fail.Open) }
            }
            None => {}
        }
        if name >= names.FIRST_CAST && name <= names.LAST_CAST { return self.cast(&h, s, f, id, node, name, count) }
        // Methods.
        Err(Fail.Open)
    }
}

// How many arguments a type needs.
fn type_params(h: Heads, s: Sources, row: u32) -> u32 {
    let at = h.spot(s, row)
    h.param_count(s.file(at.which), at.part, at.decl)
}
