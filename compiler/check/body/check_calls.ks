// Calls, the values of types and variants, tuples and arrays.
//
// Rust checks a value twice where its type gives a type argument: first to find that out, and then with the type that the field has.
// Here the first check counts too, if it gave the right type. If not, its nodes and all behind them are made again.

use base.ids.NO_ROW
use base.ids.ROOT
use base.ids.RowId
use base.names
use check.body.check_bodies
use check.ty.abilities.Answer
use check.ty.bounds
use check.body.check_bodies.Checker
use check.decl.decls
use check.decl.decls.STD
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Member
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.decl.heads.State
use check.body.hir
use check.body.hir.Op
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.borrow.moves
use check.body.raw
use check.ty.substs.Subst
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use check.body.sym_index.SymKind
use check.body.sym_index.SymTarget
use parse.tree.NONE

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
pub type Given {
    pub node: u32,
    pub value: u32,
    // `NO_NAME` if it has none.
    pub name: u32,
    pub mark: Mark,
}

@derive(Copy, Eq)
pub enum Mark { Nothing, Inout, Move }

// What is made: a value of a `type`, or of `variant`.
@derive(Copy)
pub type Made {
    pub row: RowId,
    pub variant: Option[Member],
}

// What is called: a function with a row, or one that the compiler knows, whose only parameter has the type `only`.
@derive(Copy)
pub type Callee {
    pub name: u32,
    pub row: RowId,
    pub at: Option[Spot],
    pub count: u32,
    pub only: u32,
    // Where its types are in `waiting`: the result, and then the parameters. `NONE` if they are those of the head of `row`.
    pub types: u32,
    // How many parameters come before the first argument: 1 for a method.
    pub skip: u32,
    // The type of the closure that is called, or `NONE`.
    pub closure: u32,
}

// Whose type arguments are looked for. `skip` is 1 for a method with a `self`, and the errors are those for a wrong number and for one
// that is not known.
@derive(Copy)
pub type TypeArgs {
    pub row: RowId,
    pub skip: u32,
    pub name: u32,
    pub wrong: Wrong,
    pub unknown: Wrong,
    // The type in front of the `.`, or `NO_ROW`.
    pub owner: RowId,
}

// What a call gives: where the nodes of its `types` and of its `count` arguments are.
@derive(Copy)
pub type Written {
    pub types_from: u32,
    pub types: u32,
    pub from: u32,
    pub count: u32,
}

// `checked` in front of an argument, for parameter `number` of `callee`. The function has to require something of it.
@derive(Copy)
pub type MarkedArg {
    pub row: RowId,
    pub callee: RowId,
    pub number: u32,
    pub first: u32,
    pub last: u32,
}

// The parts of `Peeked` for each value, in `waiting`: its node, and how many nodes, numbers and locals there were before. Without
// the number of nodes the check of the value is final, if it has a node, or it is not checked yet.
comptime let PEEKED: usize = 4

fn is_plain_copy(kind: Kind, ty: u32) -> bool {
    ty == check_types.UNIT || (ty >= check_types.BOOL && ty <= check_types.F64) || kind == Kind.Ptr || kind == Kind.CFnType || check_types.is_place(kind) || kind == Kind.Simd || kind == Kind.Mask
}

pub fn is_callable(kind: Kind) -> bool {
    kind == Kind.Closure || kind == Kind.FnItem || kind == Kind.BoxedFn || kind == Kind.CFnType || kind == Kind.FnType || check_types.is_place(kind)
}

// Finds what stands for the parameters of `row` in `pattern`, so that it is `ty`. The first type for each one counts. As in Rust, a
// pointer or a function says nothing.
pub fn unify(h: Heads, row: RowId, pattern: u32, ty: u32, inout found: List[u32]) {
    let (p, t) = (h.pool.item(pattern), h.pool.item(ty))
    if p.kind == Kind.Param {
        if p.row() == row && found[checked p.b.to_usize()] == NONE { found[checked p.b.to_usize()] = ty }
        return
    }
    if p.kind != t.kind { return }
    match p.kind {
        Kind.Slice => unify(h, row, p.a, t.a, &found),
        Kind.SliceMut => unify(h, row, p.a, t.a, &found),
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
        _ => {}
    }
}

fn unify_lists(h: Heads, row: RowId, p: check_types.Item, t: check_types.Item, inout found: List[u32]) {
    let (patterns, all) = (h.pool.list(p), h.pool.list(t))
    if patterns.len() != all.len() { return }
    for i in 0..all.len() { unify(h, row, patterns[i], all[checked i], &found) }
}

// The type with what is found for the parameters of `row`, or `NONE` if one of them is not known yet.
pub fn known(inout h: Heads, s: Sources, row: RowId, pattern: u32, found: List[u32]) -> u32 {
    if !h.has_param(pattern) { return pattern }
    let item = h.pool.item(pattern)
    if item.kind == Kind.Param { return if item.row() == row { found[checked item.b.to_usize()] } else { NONE } }
    if needs_more(h, row, pattern, found) { return NONE }
    h.pool.start()
    for ty in found { h.pool.push(if ty == NONE { check_types.ERROR } else { ty }) }
    let of = h.pool.end_row(Kind.Declared, row)
    h.replaced(s, pattern, of).unwrap_or(NONE)
}

fn needs_more(h: Heads, row: RowId, pattern: u32, found: List[u32]) -> bool {
    if !h.has_param(pattern) { return false }
    let item = h.pool.item(pattern)
    match item.kind {
        Kind.Param => item.row() != row || found[checked item.b.to_usize()] == NONE,
        Kind.Array => needs_more(h, row, item.a, found) || needs_more(h, row, item.b, found),
        Kind.Simd => needs_more(h, row, item.a, found) || needs_more(h, row, item.b, found),
        Kind.Mask => needs_more(h, row, item.a, found) || needs_more(h, row, item.b, found),
        Kind.Declared => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
        Kind.Tuple => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
        Kind.FnType => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
        Kind.CFnType => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
        Kind.BoxedFn => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
        Kind.Later => h.pool.list(item).iter().any(fn(part) => needs_more(h, row, part, found)),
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

    pub fn given(self, f: File, id: u32) -> Given {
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
    pub fn check_no_inout(inout self, f: File, from: u32, count: u32) -> Result[(), Fail] {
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

    pub fn wrong_count(inout self, kind: Wrong, at: tree.Node, name: u32, expected: u32, count: u32) -> Fail {
        var e = BodyError.new(kind, at.first, at.last)
        e.name = name
        e.number = expected
        e.other = count
        self.fail(e)
    }

    // An error with two names.
    pub fn wrong_names(inout self, kind: Wrong, at: tree.Node, name: u32, other: u32) -> Fail {
        var e = BodyError.new(kind, at.first, at.last)
        e.name = name
        e.other = other
        self.fail(e)
    }

    // `E.V` without values.
    pub fn unit_variant(inout self, inout h: Heads, s: Sources, f: File, id: u32, row: RowId, variant: Member, named: Named, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let name = h.decls.rows[checked row].name
        if variant.count > 0 { return Err(self.wrong_names(Wrong.NeedsValues, node, variant.name, name)) }
        let at = self.place()
        var ty = NONE
        if named.count > 0 {
            ty = h.with_nodes(s, f, at, id, row, named.from, named.count)?
        } else if type_params(h, s, row) == 0 {
            ty = h.with_nodes(s, f, at, id, row, 0, 0)?
        } else {
            let item = if want == NONE { h.pool.item(check_types.ERROR) } else { h.pool.item(want) }
            if item.kind != Kind.Declared || item.row() != row { return Err(self.wrong_names(Wrong.UnknownArgs, node, variant.name, name)) }
            ty = want
        }
        let start = self.push_extra(0)
        Ok(self.add(Op.Variant, start, variant.number, ty, node))
    }

    // A type parameter with the name of the type `row` hides it.
    pub fn check_hides(inout self, h: Heads, f: File, at: tree.Node, named: Named, row: RowId) -> Result[(), Fail] {
        if row == NO_ROW || named.qualifier != names.NO_NAME { return Ok(()) }
        let (of, number) = h.param_of(f, self.body.row, named.name)
        if of == NO_ROW { return Ok(()) }
        let part = f.tree.parts[checked h.decls.part(of)]
        let (from, count) = f.tree.generics(part, f.tree.declaration(part))
        for g in 0..count {
            let generic = f.tree.node(part, f.tree.number(part, from + g))
            if generic.kind == NodeKind.Generic && generic.a == named.name { return Err(self.wrong_name(Wrong.HidesType, at, named.name)) }
        }
        Ok(())
    }

    // `P(x: 1)`, `mod.P(x: 1)`. For a name that is no type, what else was meant.
    pub fn struct_lit(inout self, inout h: Heads, s: Sources, f: File, id: u32, named: Named, from: u32, count: u32, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let row = h.find_type_or_none(s, self.place(), id, named.name, named.qualifier)?
        self.check_hides(h, f, node, named, row)?
        if row != NO_ROW && h.decls.rows[checked row].kind == NodeKind.Type {
            return self.made(&h, s, f, id, Made(row: row, variant: None), named, from, count, want)
        }
        if named.qualifier == names.NO_NAME {
            let of = check_exprs.variant_owner(h, s, self.which, named.name)
            if of != names.NO_NAME { return Err(self.wrong_names(Wrong.Unqualified, node, named.name, of)) }
            match self.find_local(named.name) {
                Some(local) => { if h.is_callable(s, self.body.locals[checked local.to_usize()].ty) { return Err(self.named_args(f, id, named.name, NO_ROW, from)) } }
                None => {}
            }
            let found = h.own_fn(self.module, named.name)
            if found != NO_ROW && h.decls.module(h.decls.rows[checked found]) != STD { return Err(self.named_args(f, id, named.name, found, from)) }
        }
        Err(self.wrong_name(Wrong.UnknownStruct, node, named.name))
    }

    // The arguments of a function have names. `first` is where the number of the first one with a name is.
    pub fn named_args(inout self, f: File, id: u32, name: u32, row: RowId, first: u32) -> Fail {
        let at = self.node(f, f.tree.number(self.part, first))
        var e = BodyError.new(Wrong.NamedArgs, at.first, at.last)
        e.name = name
        e.number = row.n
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
    fn value_name(self, h: Heads, s: Sources, row: RowId, variant: Member, k: u32) -> u32 {
        let at = h.spot(s, row)
        let (from, _) = s.file(at.which).tree.inside(at.part, at.decl)
        let node = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + variant.number))
        s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, node.b + 1 + k)).a
    }

    // A value of a `type` or a variant, from `count` values whose nodes are at `from`. `id` is all of it.
    pub fn made(inout self, inout h: Heads, s: Sources, f: File, id: u32, m: Made, named: Named, from: u32, count: u32, want: u32) -> Result[u32, Fail] {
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
        let owner = h.decls.module(h.decls.rows[checked m.row])
        let (fields, name) = match m.variant {
            Some(variant) => (variant.count, variant.name),
            None => (h.member_count(s, m.row), h.decls.rows[checked m.row].name),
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
            e.number = m.row.n
            return Err(self.fail(e))
        }
        let is_union = m.variant.is_none() && h.has_attribute(s, m.row, names.UNION)
        let want_count = if is_union { 1u32 } else { fields }
        if count != want_count { return Err(self.wrong_count(if m.variant.is_some() { Wrong.ValueCount } else { Wrong.FieldCount }, node, name, want_count, count)) }
        match m.variant {
            Some(variant) => { self.check_all_named(f, m.row, variant, from, count)? }
            None => {}
        }
        if h.code.record_syms {
            match m.variant {
                Some(variant) => {
                    self.note_sym_span(&h, f, node.first, node.last, variant.name, SymTarget(kind: SymKind.Variant, row: m.row, index: variant.number, name: variant.name))
                }
                None => {
                    let tname = h.decls.rows[checked m.row].name
                    if tname != names.NO_NAME {
                        self.note_sym_span(&h, f, node.first, node.last, tname, SymTarget(kind: SymKind.Decl, row: m.row, index: 0, name: tname))
                    }
                }
            }
        }
        // The nodes in the order of the declaration (or just the 1 initialized field for `@union`).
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
            if h.code.record_syms && m.variant.is_none() && g.name != names.NO_NAME {
                self.note_sym_tok(&h, f, arg.first, SymTarget(kind: SymKind.Field, row: m.row, index: number, name: g.name), false)
            }
            let slot_idx = if is_union { 0usize } else { number.to_usize() }
            if self.waiting[checked slots + slot_idx] != NONE { return Err(self.wrong_name(Wrong.DuplicateField, arg, g.name)) }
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
            self.waiting[checked slots + slot_idx] = made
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

    fn check_all_named(inout self, f: File, row: RowId, variant: Member, from: u32, count: u32) -> Result[(), Fail] {
        var (named, bare) = (0u32, NONE)
        for i in 0..count {
            let g = self.given(f, f.tree.number(self.part, from + i))
            if g.name != names.NO_NAME { named += 1 } else if bare == NONE { bare = g.node }
        }
        if named == 0 || bare == NONE { return Ok(()) }
        let at = self.node(f, bare)
        var e = BodyError.new(Wrong.SomeNamed, at.first, at.last)
        e.name = variant.name
        e.number = row.n
        Err(self.fail(e))
    }

    // Cuts off all nodes, numbers and locals behind these counts.
    pub fn undo(inout self, nodes: u32, extra: u32, locals: u32) {
        self.body.nodes.truncate(nodes.to_usize())
        self.ends.truncate(nodes.to_usize())
        self.body.extra.truncate(extra.to_usize())
        self.body.locals.truncate(locals.to_usize())
        self.states.truncate(locals.to_usize())
    }

    // Checks an expression only as far as its first error, which nobody has recorded then.
    fn peek(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[u32, Fail] {
        let flags = self.flags
        self.flags |= check_bodies.IN_PEEK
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
            if item.kind == Kind.Declared && item.row() == m.row { for (i, arg) in h.pool.list(item).iter().enumerate() { found[checked i] = arg } }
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
            e.other = m.row.n
            e.name = match m.variant { Some(variant) => variant.name, None => names.NO_NAME }
            return Err(self.fail(e))
        }
        h.with_types(s, self.place(), id, m.row, found[..])
    }

    pub fn tuple(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let base = self.waiting.len()
        let item = if want == NONE { h.pool.item(check_types.ERROR) } else { h.pool.item(want) }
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
        let len = h.pool.int(check_types.USIZE, node.b.to_u128())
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
        match self.use_local(name) {
            Some(local) => {
                if h.code.record_syms { self.note_local_use(&h, f, local, name, node.first) }
                let place = self.local_place(h, local, node)?
                if types == 0 {
                    match self.call_place(&h, s, f, node, name, place, from, count)? {
                        Some(made) => return Ok(made),
                        None => {}
                    }
                } else if types == 1 {
                    match self.called_element(&h, s, f, node, place, f.tree.number(self.part, node.b + 2))? {
                        Some(element) => return self.call_of(&h, s, f, node, element, from, count),
                        None => {}
                    }
                }
            }
            None => {}
        }
        let row = h.find_fn(s, self.place(), id, name, names.NO_NAME)?
        if row == NO_ROW {
            let of = check_exprs.variant_owner(h, s, self.which, name)
            if of != names.NO_NAME { return Err(self.wrong_names(Wrong.Unqualified, node, name, of)) }
        }
        let is_own = row != NO_ROW && h.decls.module(h.decls.rows[checked row]) != STD
        if !is_own && (name == names.ASSERT || (name >= names.SQRT && name <= names.THREAD_SPAWN)) { return self.call_known(&h, s, f, id, named, from, count) }
        if row == NO_ROW {
            // It may be one that only std can call.
            if self.module == STD { return self.raw_call(&h, s, f, id, named, from, count) }
            if h.tables.raws.contains_key(name) { return Err(self.pointer_error(raw.NOT_FOR_PROGRAMS, node, name, 0)) }
            if h.code.probe_name != names.NO_NAME {
                for i in 0..count {
                    let g = self.given(f, f.tree.number(self.part, from + i))
                    let _ = self.expr(&h, s, f, g.value, NONE)
                }
            }
            return Err(self.wrong_name(Wrong.UndefinedFn, node, name))
        }
        if h.code.record_syms {
            self.note_sym_tok(&h, f, node.first, SymTarget(kind: SymKind.Decl, row: row, index: 0, name: name), false)
        }
        self.call_fn(&h, s, f, id, row, named, from, count, want)
    }

    pub fn thread_spawn(inout self, inout h: Heads, s: Sources, f: File, id: u32, named: Named, from: u32, count: u32) -> Result[u32, Fail] {
        let made = self.spawn(&h, s, f, self.node(f, id), names.THREAD_SPAWN, NONE, from, count)?
        if named.count > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, self.node(f, id), named.name)) }
        Ok(made)
    }

    // A function that the compiler knows.
    fn call_known(inout self, inout h: Heads, s: Sources, f: File, id: u32, named: Named, from: u32, count: u32) -> Result[u32, Fail] {
        if named.name == names.THREAD_SPAWN { return self.thread_spawn(&h, s, f, id, named, from, count) }
        if named.name == names.PAR_SET_THREADS || named.name == names.PAR_NUM_THREADS {
            // Functions of std with another name.
            let row = h.decls.std_own(names.POOL_SET_THREADS + (named.name - names.PAR_SET_THREADS))
            let made = self.call_fn(&h, s, f, id, row, Named(qualifier: names.NO_NAME, name: named.name, from: 0, count: 0), from, count, NONE)?
            return if named.count > 0 { Err(self.wrong_name(Wrong.NoTypeArgs, self.node(f, id), named.name)) } else { Ok(made) }
        }
        let node = self.node(f, id)
        let base = self.waiting.len()
        var (ty, of) = (check_types.UNIT, NONE)
        if named.name == names.PTR_OF {
            let arg = if count == 1 { self.given(f, f.tree.number(self.part, from)) } else { Given(node: 0, value: 0, name: 0, mark: Mark.Nothing) }
            if arg.mark != Mark.Inout { return Err(self.wrong(Wrong.PtrOf, node)) }
            let place = self.place_of(&h, s, f, arg.value)?
            self.check_not_copied(f, arg.value, self.node(f, arg.node))?
            of = self.ty(place)
            ty = h.pool.of_type(Kind.Ptr, of)
            self.waiting.push(self.add(Op.Inout, place, 0, of, self.node(f, arg.node)))
        } else {
            if named.name == names.COMPILE_ERROR && count == 1 && self.flags & check_bodies.IN_BRANCH == 0 {
                let arg = self.node(f, self.given(f, f.tree.number(self.part, from)).value)
                if arg.kind == NodeKind.Str {
                    var e = BodyError.new(Wrong.SaysError, node.first, node.last)
                    e.ty2 = h.pool.str_value(files.text_at(f, self.part, arg.last))
                    return Err(self.fail(e))
                }
            }
            let only = if named.name == names.SQRT { check_types.F64 } else if named.name == names.COMPILE_ERROR { check_types.STR } else if named.name == names.ASSERT { check_types.BOOL } else { NONE }
            if named.name == names.SQRT { ty = check_types.F64 }
            self.args(&h, s, f, node, Callee(name: named.name, row: NO_ROW, at: None, count: if only == NONE { 0 } else { 1 }, only: only, types: NONE, skip: 0, closure: NONE), from, count, NONE)?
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
    pub fn call_fn(inout self, inout h: Heads, s: Sources, f: File, id: u32, row: RowId, named: Named, from: u32, count: u32, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let at = h.spot(s, row)
        let name = h.decls.rows[checked row].name
        let module = h.decls.module(h.decls.rows[checked row])
        let is_unsafe = self.flags & check_bodies.IN_UNSAFE != 0
        let is_c = at.decl.kind == NodeKind.ExternFn
        if is_c {
            if named.count > 0 { return Err(self.wrong_name(Wrong.CTypeArgs, node, name)) }
            if !is_unsafe { return Err(self.wrong_name(Wrong.UnsafeC, node, name)) }
        } else {
            if (name == names.MAIN && module == ROOT) || h.has_attribute(s, row, names.TEST) { return Err(self.wrong_name(Wrong.ProgramStart, node, name)) }
            if s.file(at.which).tree.number(at.part, at.decl.b) & tree.UNSAFE != 0 && !is_unsafe { return Err(self.wrong_name(Wrong.UnsafeCall, node, name)) }
            if h.is_uncallable(s, row) { return Err(Fail.Reported) }
            let (written, hidden) = h.own_params(s, row)
            if written + hidden + h.value_params(s, row) + h.fn_params(s, row) > 0 { return self.call_generic(&h, s, f, id, row, named, from, count, want) }
            if !h.is_alone(s, row) { return Err(Fail.Open) }
            if named.count > 0 {
                for i in 0..named.count { let _ = h.argument(s, f, self.place(), f.tree.number(self.part, named.from + i))? }
                // Nothing is said about a function whose head is wrong.
                if h.ask(s, row) == State.Open { return Err(Fail.Open) }
                return Err(self.wrong_count(Wrong.FnTypeArgs, node, name, 0, named.count))
            }
        }
        let state = h.ask(s, row)
        if state == State.Wrong { return Err(Fail.Reported) }
        if state != State.Right { return Err(Fail.Open) }
        let base = self.waiting.len()
        let params = h.of(row).len().wrapping_to_u32() - 1
        let is_variadic = is_c && s.file(at.which).tree.number(at.part, at.decl.b) & tree.VARIADIC != 0
        if is_variadic {
            if count < params { return Err(self.wrong_count(Wrong.ArgCount, node, name, params, count)) }
            self.args(&h, s, f, node, Callee(name: named.name, row: row, at: Some(at), count: params, only: NONE, types: NONE, skip: 0, closure: NONE), from, params, NONE)?
            for i in params..count {
                let g = self.given(f, f.tree.number(self.part, from + i))
                let made = self.expr(&h, s, f, g.value, NONE)?
                let val = self.consume(&h, s, made)?
                let vty = self.ty(val)
                if !h.is_c_type(vty) && !h.is_c_struct(s, vty) {
                    return Err(self.wrong_argument(h, f, g, check_types.I64, val))
                }
                self.waiting.push(val)
            }
        } else {
            self.args(&h, s, f, node, Callee(name: named.name, row: row, at: Some(at), count: params, only: NONE, types: NONE, skip: 0, closure: NONE), from, count, NONE)?
        }
        h.pool.start()
        let callee = h.pool.end_row(Kind.FnItem, row)
        let start = self.end_list(base)
        Ok(self.add(Op.Call, callee, start, h.of(row)[checked 0], node))
    }

    // The same with type parameters: their arguments are written, or follow from the type that is needed and from the arguments.
    fn call_generic(inout self, inout h: Heads, s: Sources, f: File, id: u32, row: RowId, named: Named, from: u32, count: u32, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let name = h.decls.rows[checked row].name
        let at = h.spot(s, row)
        let params = s.file(at.which).tree.inside(at.part, at.decl).1
        let (written, hidden) = h.own_params(s, row)
        if named.count == 0 && written + hidden > 0 && count != params { return Err(self.wrong_count(Wrong.ArgCount, node, name, params, count)) }
        if named.count > 0 && count != params && h.value_params(s, row) > 0 {
            for i in 0..named.count { let _ = h.argument(s, f, self.place(), f.tree.number(self.part, named.from + i))? }
            return Err(self.wrong_count(Wrong.ArgCount, node, named.name, params, count))
        }
        let state = h.ask(s, row)
        if state == State.Wrong && h.of(row).is_empty() { return Err(Fail.Reported) }
        // What std needs, it checks itself: a number of lanes, say, is right for each instance.
        if state != State.Right && state != State.NoViews && state != State.Wrong && state != State.Needs { return Err(Fail.Open) }
        let base = self.waiting.len()
        let of = TypeArgs(row: row, skip: 0, name: name, wrong: Wrong.FnTypeArgs, unknown: Wrong.UnknownFnArg, owner: NO_ROW)
        let by = Subst(module: h.decls.module(h.decls.rows[checked row]), row: NO_ROW, of: NONE, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: row, other: NONE, own: NONE)
        var own = self.type_args(&h, s, f, node, of, by, Written(types_from: named.from, types: named.count, from: from, count: count), want)?
        own.0 = self.value_args(&h, s, f, node, named.name, row, 0, own.0, by, from, count)?
        h.pool.start()
        for i in 0..h.pool.list(h.pool.item(own.0)).len() { h.pool.push(h.pool.list(h.pool.item(own.0))[checked i]) }
        let callee = h.pool.end_row(Kind.FnItem, row)
        h.check_args(s, self.place(), id, row, callee)?
        if state == State.Wrong { return Err(Fail.Reported) }
        self.note_use(&h, s, callee)
        // With a view the types of the function can be wrong.
        let has_view = self.lends(&h, s, own.0, written + hidden)?
        let needs_check = state == State.Needs && h.decls.module(h.decls.rows[checked row]) != STD && !h.has_param(own.0)
        if has_view || needs_check { self.check_lent(&h, s, row, own.0, Subst(module: by.module, row: NO_ROW, of: NONE, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: row, other: NONE, own: own.0))? }
        let types = self.waiting.len()
        for i in 0..h.of(row).len() {
            let made = h.put(s, h.of(row)[checked i], Subst(module: by.module, row: NO_ROW, of: NONE, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: row, other: NONE, own: own.0))?
            self.waiting.push(made)
        }
        let args = self.waiting.len()
        self.args(&h, s, f, node, Callee(name: named.name, row: row, at: Some(at), count: params, only: NONE, types: types.wrapping_to_u32(), skip: 0, closure: NONE), from, count, own.1)?
        let result = self.waiting[checked types]
        let start = self.end_list(args)
        self.waiting.truncate(base)
        Ok(self.add(Op.Call, callee, start, result, node))
    }

    // Whether one of the first `count` types in a tuple only lends something.
    pub fn lends(self, inout h: Heads, s: Sources, list: u32, count: u32) -> Result[bool, Fail] {
        for i in 0..count.to_usize() { if h.is_second_class(s, h.pool.list(h.pool.item(list))[checked i])? { return Ok(true) } }
        Ok(false)
    }

    // Whether the head of a function is right with arguments of which one lends something.
    pub fn check_lent(self, inout h: Heads, s: Sources, row: RowId, own: u32, by: Subst) -> Result[(), Fail] {
        if h.has_param(own) { return Err(Fail.Open) }
        if h.decls.module(h.decls.rows[checked row]) != STD { return h.check_head_with(s, row, by) }
        for i in 0..h.of(row).len() {
            let ty = h.of(row)[checked i]
            let kind = h.pool.item(ty).kind
            if h.has_param(ty) && kind != Kind.Param { return Err(Fail.Open) }
        }
        Ok(())
    }

    // The arguments for the type parameters of a function, as a tuple, and where what `PEEKED` says waits, or `NONE`. `by` is what stands
    // for the parameters around it.
    pub fn type_args(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, of: TypeArgs, by: Subst, c: Written, want: u32) -> Result[(u32, u32), Fail] {
        let (written, hidden) = h.own_params(s, of.row)
        let all = written + hidden
        let (first, base) = (self.counts(), self.waiting.len())
        var found = List[u32].with_capacity(all.to_usize())
        for i in 0..c.types {
            let ty = h.argument(s, f, self.place(), f.tree.number(self.part, c.types_from + i))?
            found.push(ty)
        }
        if c.types > 0 && (c.types < written || c.types > all || (c.types < all && hidden == 0)) { return Err(self.wrong_count(of.wrong, node, of.name, all, c.types)) }
        var peeked = NONE
        if c.types < all {
            let params = h.of(of.row).len().wrapping_to_u32() - 1 - of.skip
            if c.types == 0 && c.count != params { return Err(self.wrong_count(Wrong.ArgCount, node, of.name, params, c.count)) }
            while found.len() < all.to_usize() { found.push(NONE) }
            if c.types == 0 && want != NONE { unify(h, of.row, h.of(of.row)[checked 0], want, &found) }
            let start = self.waiting.len()
            for i in 0..c.count {
                let g = self.given(f, f.tree.number(self.part, c.from + i))
                let before = self.counts()
                var made = NONE
                if i < params && h.pool.item(h.of(of.row)[checked (of.skip + i).to_usize() + 1]).kind != Kind.FnType {
                    let pattern = h.of(of.row)[checked (of.skip + i).to_usize() + 1]
                    let hint = with_found(&h, s, of.row, pattern, found, by)
                    let value = self.node(f, g.value)
                    made = self.first_check(&h, s, f, if value.kind == NodeKind.Checked { value.a } else { g.value }, hint)?
                    unify(h, of.row, pattern, self.ty(made), &found)
                }
                self.push_peeked(made, before)
            }
            peeked = start.wrapping_to_u32()
        }
        var passed = List[u32].new()
        if h.fn_params(s, of.row) > 0 {
            // The functions come last, and all others are checked again behind them.
            self.back_to(first)
            self.waiting.truncate(base)
            if of.skip == 0 && of.owner == NO_ROW {
                for i in 0..c.count {
                    let pattern = h.of(of.row)[checked i.to_usize() + 1]
                    if h.pool.item(pattern).kind != Kind.FnType || !found.contains(NONE) { continue }
                    let flags = self.flags
                    self.flags |= check_bodies.IN_PEEK
                    let made = self.passed_fn(&h, s, f, f.tree.number(self.part, c.from + i), of.row, pattern, by, found)
                    self.flags = flags
                    let ty = self.ty(made?)
                    self.unify_fn(&h, s, of.row, pattern, ty, &found)
                    self.back_to(first)
                }
                self.check_found(node, of, found)?
            }
            peeked = self.waiting.len().wrapping_to_u32()
            for i in 0..c.count {
                let id = f.tree.number(self.part, c.from + i)
                let at = (of.skip + i).to_usize() + 1
                var made = NONE
                if at < h.of(of.row).len() && h.pool.item(h.of(of.row)[checked at]).kind == Kind.FnType {
                    let pattern = h.of(of.row)[checked at]
                    let value = self.passed_fn(&h, s, f, id, of.row, pattern, by, found)?
                    made = if self.borrows_callable(h, s, of.row, at) { value } else { self.consume(&h, s, value)? }
                    let ty = self.ty(made)
                    self.unify_fn(&h, s, of.row, pattern, ty, &found)
                    let wanted = with_found(&h, s, of.row, pattern, found, by)
                    if wanted != NONE { self.check_callable(&h, s, made, wanted, self.node(f, id))? }
                    passed.push(ty)
                }
                for part in [made, NONE, 0, 0][..] { self.waiting.push(part) }
            }
        }
        self.check_found(node, of, found)?
        let params = h.of(of.row).len().wrapping_to_u32() - 1 - of.skip
        if passed.len() < h.fn_params(s, of.row).to_usize() { return Err(self.wrong_count(if of.skip == 0 { Wrong.ArgCount } else { Wrong.MethodCount }, node, of.name, params, c.count)) }
        h.pool.start()
        for ty in found { h.pool.push(ty) }
        for ty in passed { h.pool.push(ty) }
        Ok((h.pool.end(Kind.Tuple, 0), peeked))
    }

    // Whether the `number`-th parameter of `row` only borrows a function value (not `move`).
    fn borrows_callable(self, h: Heads, s: Sources, row: RowId, number: usize) -> bool {
        let at = h.spot(s, row)
        if at.decl.kind != NodeKind.Fn { return false }
        let (list, _) = s.file(at.which).tree.inside(at.part, at.decl)
        s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, list + number.wrapping_to_u32() - 1)).kind == NodeKind.Param
    }

    // Fails for the first type parameter that is not found.
    fn check_found(inout self, node: tree.Node, of: TypeArgs, found: List[u32]) -> Result[(), Fail] {
        for i in 0..found.len() {
            if found[i] != NONE { continue }
            var e = BodyError.new(of.unknown, node.first, node.last)
            e.number = i.wrapping_to_u32()
            e.other = of.row.n
            e.name = of.name
            e.node = of.owner.n
            return Err(self.fail(e))
        }
        Ok(())
    }

    // The argument `id` for a parameter with the `FnType` `pattern`, as far as the types in that are found.
    fn passed_fn(inout self, inout h: Heads, s: Sources, f: File, id: u32, row: RowId, pattern: u32, by: Subst, found: List[u32]) -> Result[u32, Fail] {
        var sig = List[u32].with_capacity(h.pool.list(h.pool.item(pattern)).len())
        for i in 0..h.pool.list(h.pool.item(pattern)).len() {
            let part = h.pool.list(h.pool.item(pattern))[checked i]
            sig.push(with_found(&h, s, row, part, found, by))
        }
        self.callable_arg(&h, s, f, self.given(f, id).value, sig[..])
    }

    // `unify` for such a parameter: what can be called says all its types.
    fn unify_fn(self, inout h: Heads, s: Sources, row: RowId, pattern: u32, ty: u32, inout found: List[u32]) {
        if !h.is_callable(s, ty) { return }
        let sig = h.sig_of(s, ty)
        if sig == NONE { return }
        let (patterns, all) = (h.pool.list(h.pool.item(pattern)), h.pool.list(h.pool.item(sig)))
        for i in 1..patterns.len() { if i < all.len() { unify(h, row, patterns[i], all[i], &found) } }
        unify(h, row, patterns[checked 0], all[checked 0], &found)
    }

    // Checks the arguments of a call. Their nodes wait then. If they were checked once already, `peeked` is where that waits.
    pub fn args(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, callee: Callee, from: u32, count: u32, peeked: u32) -> Result[(), Fail] {
        if count != callee.count { return Err(self.wrong_count(Wrong.ArgCount, node, callee.name, callee.count, count)) }
        let base = self.waiting.len()
        // The first argument whose check does not hold. It is undone before any node of another one is made behind it.
        var last = if peeked == NONE { 0u32 } else { count }
        for i in 0..count {
            if i >= last || self.is_known_arg(s, callee, i) { continue }
            let first = peeked.to_usize() + i.to_usize() * PEEKED
            if self.waiting[checked first + 1] == NONE { continue }
            let (kind, ty) = self.param(h, s, callee, i)
            if self.ty(self.waiting[checked first]) == ty && kind != NodeKind.InoutParam { continue }
            self.undo(self.waiting[checked first + 1], self.waiting[checked first + 2], self.waiting[checked first + 3])
            last = i
        }
        // The first `checked` that says nothing.
        var useless = NONE
        let is_fn = match callee.at { Some(at) => at.decl.kind == NodeKind.Fn, None => false }
        for i in 0..count {
            // It is one of the type arguments.
            if self.is_known_arg(s, callee, i) { continue }
            var g = self.given(f, f.tree.number(self.part, from + i))
            let mark = self.node(f, g.value)
            if mark.kind == NodeKind.Checked { g.value = mark.a }
            let (kind, ty) = self.param(h, s, callee, i)
            var known = NONE
            if i < last {
                let first = peeked.to_usize() + i.to_usize() * PEEKED
                known = self.waiting[checked first]
                if self.waiting[checked first + 1] == NONE && known != NONE {
                    self.waiting.push(known)
                    continue
                }
            }
            let made = self.arg(&h, s, f, g, kind, ty, known)?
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
        var number = 0u32
        for i in 0..count {
            if self.is_known_arg(s, callee, i) { continue }
            number += 1
            if self.op(self.waiting[checked base + number.to_usize() - 1]) != Op.Checked { continue }
            let mark = self.node(f, self.given(f, f.tree.number(self.part, from + i)).value)
            self.marked.push(MarkedArg(row: self.body.row, callee: callee.row, number: callee.skip + number - 1, first: mark.first, last: mark.last))
        }
        Ok(())
    }

    // The kind and the type of the parameter for argument `i`.
    fn param(self, h: Heads, s: Sources, callee: Callee, i: u32) -> (NodeKind, u32) {
        var kind = NodeKind.Param
        match callee.at {
            Some(at) => {
                if at.decl.kind == NodeKind.Fn {
                    let (list, _) = s.file(at.which).tree.inside(at.part, at.decl)
                    kind = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, list + callee.skip + i)).kind
                }
            }
            None => {}
        }
        if callee.row == NO_ROW && callee.types != NONE && callee.only == i { kind = NodeKind.MoveParam }
        if callee.closure != NONE && h.is_inout_of(s, callee.closure, i) { kind = NodeKind.InoutParam }
        let number = (callee.skip + i).to_usize() + 1
        (kind, if callee.types != NONE { self.waiting[checked callee.types.to_usize() + number] } else if callee.row == NO_ROW { callee.only } else { h.of(callee.row)[checked number] })
    }

    // Whether argument `i` is for a parameter `comptime n: T`.
    fn is_known_arg(self, s: Sources, callee: Callee, i: u32) -> bool {
        let at = match callee.at { Some(at) => at, None => return false }
        if at.decl.kind != NodeKind.Fn { return false }
        let (list, _) = s.file(at.which).tree.inside(at.part, at.decl)
        s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, list + callee.skip + i)).kind == NodeKind.ComptimeParam
    }

    // One argument for a parameter of this kind and type. `known` is its node, or `NONE` if it is not checked yet.
    pub fn arg(inout self, inout h: Heads, s: Sources, f: File, g: Given, kind: NodeKind, ty: u32, known: u32) -> Result[u32, Fail] {
        let at = self.node(f, g.node)
        if kind == NodeKind.InoutParam || kind == NodeKind.InoutSelfParam {
            if g.mark != Mark.Inout { return Err(self.wrong_arg(Wrong.NeedsInout, f, g)) }
            let place = self.place_of(&h, s, f, g.value)?
            self.check_may_change(h, s, f, place, g.value, at)?
            if self.ty(place) != ty {
                var e = BodyError.new(Wrong.Mismatch, at.first, at.last)
                e.ty = ty
                e.ty2 = self.ty(place)
                e.number = mistakes.ARGUMENT
                return Err(self.fail(e))
            }
            return Ok(self.add(Op.Inout, place, 0, ty, at))
        }
        if g.mark == Mark.Inout { return Err(self.unexpected_inout(f, g)) }
        let takes = kind == NodeKind.MoveParam || kind == NodeKind.MoveSelfParam
        let is_local = takes && self.is_of_local(f, g.value)
        let is_plain = is_plain_copy(h.pool.item(ty).kind, ty)
        if is_local && !is_plain && g.mark != Mark.Move {
            // A variable without a value has had its error.
            match self.local_of(f, g.value) {
                Some(local) => { if self.states[checked local.to_usize()] & check_bodies.BROKEN != 0 { return Err(Fail.Reported) } }
                None => {}
            }
            if !bounds.copies(&h, s, ty)? { return Err(self.wrong_arg(Wrong.NeedsMove, f, g)) }
        }
        let made = if known != NONE { known } else { self.expr(&h, s, f, g.value, ty)? }
        if self.ty(made) != ty {
            return Err(self.wrong_argument(h, f, g, ty, made))
        }
        if !takes || !self.is_place(made) { return Ok(made) }
        if !is_local { return self.consume(&h, s, made) }
        // Another value that is copied moves too, unless something uses the variable later: see `keep` in `moves.ks`. Nothing looks
        // for that in std.
        if g.mark != Mark.Move && (is_plain || self.module == STD) { return Ok(made) }
        self.moved(&h, s, made, moves.AS_ARGUMENT, at)
    }

    // The value of a place moves out of it because the program says so. `at` is where.
    pub fn moved(inout self, inout h: Heads, s: Sources, id: u32, how: u32, at: tree.Node) -> Result[u32, Fail] {
        let node = self.body.node(id)
        // One that a closure copied is there for each of its calls.
        let is_copied = node.op == Op.Local && self.body.locals[checked node.a.to_usize()].flags & hir.IS_CAPTURED != 0 && h.is_copy(s, node.ty) == Answer.Yes
        if node.op == Op.Local && !is_copied && self.take(node.a) {
            self.check_stays(h, s, node.a, at)?
            return Ok(self.add(Op.Move, id, 0, node.ty, tree.Node(kind: NodeKind.Move, first: node.first, last: node.last, a: 0, b: 0)))
        }
        let made = self.move_out(&h, s, id, how, at)?
        if self.op(made) == Op.Move {
            self.body.nodes[checked made.to_usize()].first = at.first
            self.body.nodes[checked made.to_usize()].last = at.last
        }
        Ok(made)
    }
}

// The type with what is found for the type parameters of a function, or `NONE` if one of them is not known yet.
fn with_found(inout h: Heads, s: Sources, row: RowId, pattern: u32, found: List[u32], by: Subst) -> u32 {
    if !h.has_param(pattern) { return pattern }
    if lacks_own(h, row, pattern, found) { return NONE }
    h.pool.start()
    for ty in found { h.pool.push(if ty == NONE { check_types.ERROR } else { ty }) }
    var with_own = by
    with_own.method = row
    with_own.own = h.pool.end(Kind.Tuple, 0)
    h.put(s, pattern, with_own).unwrap_or(NONE)
}

// Whether a type has a parameter of `row` in it that is not found.
fn lacks_own(h: Heads, row: RowId, pattern: u32, found: List[u32]) -> bool {
    if !h.has_param(pattern) { return false }
    let item = h.pool.item(pattern)
    if item.kind == Kind.Param { return item.row() == row && found[checked item.b.to_usize()] == NONE }
    if item.kind == Kind.Array || item.kind == Kind.Simd || item.kind == Kind.Mask { return lacks_own(h, row, item.a, found) || lacks_own(h, row, item.b, found) }
    if check_types.has_list(item.kind) { h.pool.list(item).iter().any(fn(part) => lacks_own(h, row, part, found)) } else { lacks_own(h, row, item.a, found) }
}

// How many arguments a type needs.
pub fn type_params(h: Heads, s: Sources, row: RowId) -> u32 {
    let at = h.spot(s, row)
    h.param_count(s.file(at.which), at.part, at.decl)
}
