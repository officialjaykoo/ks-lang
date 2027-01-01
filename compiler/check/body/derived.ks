// The bodies of the methods that `@derive` gives a type, and those that tuples have.
//
// Rust writes such an `impl` as syntax and checks it like any other. Here its typed code is made at once, and for each type anew: with
// all types known it is nothing but reads, calls and compares of the parts. What can be wrong is that a part does not have the
// trait, which is an error at the attribute. So each type of the program is made once, those with type parameters by their bounds.
//
// All nodes have the place of the attribute, and those of tuples none.
//
//     derived.is_made(&heads, sources, item)           // whether a method has a body from here
//     derived.make(&checker, &heads, sources, item)    // that body, or `None` with an error
//     derived.check_types(&checker, &heads, sources)   // all of the program

use base.ids
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.abilities.Answer
use check.decl.attributes
use check.body.check_bodies.BodyState
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.body.derived_data
use check.body.check_exprs
use check.body.check_exprs.is_lanes
use check.diag.lane_reports
use check.decl.heads
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.State
use check.body.hir
use check.body.hir.Body
use check.body.hir.Op
use check.decl.lookup
use check.decl.lookup.Method
use check.body.methods
use check.body.methods.method_item
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.sizes.Size
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// Whether a number of this type can be in an id.
pub fn is_id_field(ty: u32) -> bool {
    ty == check_types.U8 || ty == check_types.U16 || ty == check_types.U32 || ty == check_types.U64 || ty == check_types.USIZE
}

fn string_type(inout h: Heads, row: RowId) -> u32 {
    h.pool.start()
    h.pool.end_row(Kind.Declared, row)
}

// What `hash` starts with.
comptime let HASH: u64 = 0xCBF2_9CE4_8422_2325

// The number of a trait of `names.DERIVED` whose method `item` a type has by `@derive` or as a tuple. Else `NONE`.
fn trait_of(inout h: Heads, s: Sources, item: u32) -> u32 {
    let method = h.pool.item(item)
    let row = h.decls.rows[checked method.row()]
    if row.kind != NodeKind.Fn || row.owner == NO_ROW || h.decls.module(row) != STD || h.decls.rows[checked row.owner].kind != NodeKind.Trait { return NONE }
    let lang = h.std_trait(row.owner)
    if !names.is_derived(lang) { return NONE }
    let ty = h.pool.list(method)[checked 0]
    let kind = h.pool.item(ty).kind
    if kind != Kind.Declared && kind != Kind.Tuple && !(ty == check_types.UNIT && names.is_data(lang)) { return NONE }
    match lookup.of_trait(h, s, row.owner, ty, row.name) {
        Some(found) => if found.row == method.row() && (found.imp == NO_ROW || heads.is_type(h.decls.rows[checked found.imp].kind)) { lang } else { NONE },
        None => NONE,
    }
}

pub fn is_made(inout h: Heads, s: Sources, item: u32) -> bool {
    trait_of(&h, s, item) != NONE
}

// Whether it is `__id_from[I]` of std, whose body depends on the field of `I`.
pub fn is_id_from(h: Heads, item: u32) -> bool {
    let row = h.decls.rows[checked h.pool.item(item).row()]
    row.name == names.ID_FROM && h.decls.module(row) == STD
}

// Whether it is a function of std whose body depends on its type.
pub fn is_function(h: Heads, item: u32) -> bool {
    is_id_from(h, item) || derived_data.is_decode(h, item)
}

pub fn make(inout c: Checker, inout h: Heads, s: Sources, item: u32) -> Option[Body] {
    let is_new = is_id_from(h, item)
    let lang = if is_new { names.ID } else if derived_data.is_decode(h, item) { names.DECODE } else { trait_of(&h, s, item) }
    let ty = h.pool.list(h.pool.item(item))[checked 0]
    // The `eq` of the fields alone has a second argument.
    let is_whole = h.pool.list(h.pool.item(item)).len() == 1
    let of = h.pool.item(ty)
    let is_plain = of.kind != Kind.Declared || derived_data.is_decode(h, item)
    let id = if is_plain { NONE } else { attribute(h, s, of.row(), lang) }
    let row = if is_plain { h.pool.item(item).row() } else { of.row() }
    let spot = h.spot(s, row)
    c.start(h, row, spot.which, spot.part)
    let at = if id == NONE { tree.Node(kind: NodeKind.Unit, first: NONE, last: NONE, a: 0, b: 0) } else { s.file(spot.which).tree.node(spot.part, id) }
    let made = if lang == names.ID { c.id_body(&h, s, ty, is_new, at) } else if names.is_data(lang) {
        // Without a format it is the check at the attribute.
        if is_whole { c.check_data(&h, s, ty, lang, at) } else { c.data_body(&h, s, item, ty, lang, at) }
    } else { c.derived_body(&h, s, id, ty, lang, is_whole, at) }
    match made {
        Ok(_) => {}
        Err(Fail.Open) => { c.is_open = true }
        Err(_) => {}
    }
    match c.pending {
        Some(e) => c.record(e, NONE, NONE),
        None => {}
    }
    c.pending = None
    c.clear()
    if made.is_err() || c.is_open { return None }
    Some(c.body.take())
}

// The first attribute of a type that derives the trait. `Copy` brings `Clone` with it, unless that is there too.
fn attribute(h: Heads, s: Sources, row: RowId, lang: u32) -> u32 {
    let at = h.spot(s, row)
    let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
    let wanted = if lang == names.CLONE && !h.derives(s, row, lang) { names.COPY } else { lang }
    for a in 0..s.file(at.which).tree.number(at.part, root.b + 1) {
        let id = s.file(at.which).tree.number(at.part, root.b + 2 + a)
        let attr = s.file(at.which).tree.node(at.part, id)
        if attr.a != names.DERIVE { continue }
        for k in 0..s.file(at.which).tree.number(at.part, attr.b) { if attributes.argument(s.file(at.which), at.part, attr, k) == wanted { return id } }
    }
    NONE
}

// Makes the derived methods of all types of the program. The bodies of types without parameters are the first instances.
pub fn check_all_types(inout c: Checker, inout h: Heads, s: Sources) {
    for id in ids.rows(h.decls.first_of_program(s.std.len()), h.decls.end()) {
        if !heads.is_type(h.decls.rows[checked id].kind) { continue }
        let state = check_type(&c, &h, s, id)
        h.code.states[checked id] = state
    }
}

fn check_type(inout c: Checker, inout h: Heads, s: Sources, id: RowId) -> BodyState {
    let state = h.state(id)
    if !h.is_whole(id) || state == State.Open { return BodyState.Open }
    let is_alone = h.is_alone(s, id)
    // An error in the head is all that Rust says then. With type parameters there is no check if any declaration is wrong.
    if !is_alone && !h.all_declared { return BodyState.Right }
    // A bound that the parameters lack hides less in Rust than here.
    if !heads.is_known(state) { return if is_alone || h.says_lent(id) { BodyState.Right } else { BodyState.Open } }
    var found = BodyState.Right
    let ty = h.own_type(s, id)
    if h.size_of(ty) == Size.Broken { return BodyState.Right }
    let at = h.spot(s, id)
    let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
    for a in 0..s.file(at.which).tree.number(at.part, root.b + 1) {
        let attr = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, root.b + 2 + a))
        if attr.a != names.DERIVE { continue }
        for k in 0..s.file(at.which).tree.number(at.part, attr.b) {
            let name = attributes.argument(s.file(at.which), at.part, attr, k)
            if name == names.COPY && h.derives(s, id, names.CLONE) { continue }
            let state = check_trait(&c, &h, s, id, ty, is_alone, if name == names.COPY { names.CLONE } else { name })
            if state == BodyState.Open { return state }
            if state == BodyState.Right { continue }
            found = state
            // Of the errors at one place, the first is shown.
            if state == BodyState.Wrong { break }
        }
    }
    found
}

// The derived methods of one trait. `Running` if there is an error that is not shown, as the type is wrong. After one that is not
// shown for another reason, Rust goes on with the next statement, which is not done here.
fn check_trait(inout c: Checker, inout h: Heads, s: Sources, id: RowId, ty: u32, is_alone: bool, lang: u32) -> BodyState {
    let of = h.decls.std_item(lang)
    // Two impls, or one that is wrong as a whole.
    if h.impls.of_trait(of, id.n) != id { return BodyState.Right }
    var items = List[(u32, RowId)].new()
    for member in ids.rows(of.plus(1), of.plus(1).plus(h.spot(s, of).part.members)) {
        let row = h.decls.rows[checked member]
        if row.kind != NodeKind.Fn { continue }
        items.push((method_item(&h, Method(row: member, of: of, imp: id, own: NONE), ty, row.name), member))
        if lang == names.EQ && has_fields(&h, s, id) { items.push((same_fields_item(&h, member, ty), member)) }
    }
    for (item, member) in items.into_iter() {
        h.deriving = if is_alone { (NO_ROW, NONE) } else { (id, lang) }
        let (errors, of_heads) = (c.errors.len(), h.errors.len())
        let made = make(&c, &h, s, item)
        h.deriving = (NO_ROW, NONE)
        match made {
            Some(body) => {
                if is_alone && !names.is_data(lang) { h.code.add_instance(item, member, move body) }
                continue
            }
            None => {}
        }
        if c.is_open { return BodyState.Open }
        // The statement with the error has the name of the type in it, and that is wrong.
        if h.decls.is_broken(h.decls.rows[checked id].name) && (lang == names.CLONE || (lang == names.EQ && h.decls.rows[checked id].kind == NodeKind.Enum)) {
            c.errors.truncate(errors)
            h.hide_from(of_heads, id)
            return BodyState.Running
        }
        var is_said = false
        for i in errors..c.errors.len() {
            let e = c.errors[checked i]
            if names_one(h, e, fn(n: u32) -> bool => h.unsure.contains(n)) { return BodyState.Open }
            if !names_one(h, e, fn(n: u32) -> bool => h.decls.is_broken(n)) { is_said = true }
            // See `by_bounds.derived_trait`.
            if !is_alone { c.errors[checked i].to = lang }
        }
        for i in of_heads..h.errors.len() {
            if h.errors[i].row != id { continue }
            is_said = true
            if !is_alone { h.errors[i].to = lang }
        }
        c.hand_over(&h)
        return if is_said { BodyState.Wrong } else { BodyState.Open }
    }
    BodyState.Right
}

fn names_one(h: Heads, e: BodyError, is_one: fn(u32) -> bool) -> bool {
    h.names_one(e, is_one) || (e.kind == Wrong.NoCopyMethod && (is_one(names.CLONE_METHOD) || is_one(names.CLONE)))
}

// Whether the type is an `enum` with a variant that has fields: its `eq` has a second part.
fn has_fields(inout h: Heads, s: Sources, id: RowId) -> bool {
    if h.decls.rows[checked id].kind != NodeKind.Enum { return false }
    for i in 0..h.member_count(s, id) { if h.member_at(s, id, i).count > 0 { return true } }
    false
}

fn same_fields_item(inout h: Heads, eq: RowId, ty: u32) -> u32 {
    h.pool.start()
    h.pool.push(ty)
    h.pool.push(check_types.UNIT_VALUE)
    h.pool.end_row(Kind.FnItem, eq)
}

impl Checker {
    fn derived_body(inout self, inout h: Heads, s: Sources, id: u32, ty: u32, lang: u32, is_whole: bool, at: tree.Node) -> Result[(), Fail] {
        let _ = self.add_local(names.NO_NAME, ty, 0)
        self.body.result = check_types.UNIT
        if lang == names.EQ || lang == names.ORD {
            let _ = self.add_local(names.NO_NAME, ty, 0)
            self.body.result = check_types.BOOL
        } else if lang == names.HASH {
            self.body.result = check_types.U64
        } else if lang == names.CLONE {
            self.body.result = ty
        } else {
            let text = string_type(&h, self.std.string)
            let _ = self.add_local(names.NO_NAME, text, hir.IS_INOUT | hir.IS_VAR)
        }
        self.body.params = self.body.locals.len().wrapping_to_u32()
        let _ = h.fields_of_any(s, ty)?
        let item = h.pool.item(ty)
        let is_enum = item.kind == Kind.Declared && h.decls.rows[checked item.row()].kind == NodeKind.Enum
        let base = self.waiting.len()
        let tail = if lang == names.EQ {
            if !is_enum { self.fields_equal(&h, s, id, ty, at)? } else if is_whole { self.enum_equal(&h, s, ty, at)? } else { self.same_fields(&h, s, id, ty, at)? }
        } else if lang == names.ORD {
            if is_enum { self.enum_less(&h, s, id, ty, at)? } else { self.fields_less(&h, s, id, ty, at)? }
        } else if lang == names.HASH {
            if is_enum { self.over_variants(&h, s, id, ty, lang, at)? } else { self.fields_hash(&h, s, id, ty, at)? }
        } else if lang == names.CLONE {
            if is_enum { self.over_variants(&h, s, id, ty, lang, at)? } else { self.fields_copied(&h, s, id, ty, at)? }
        } else {
            if is_enum {
                let made = self.over_variants(&h, s, id, ty, lang, at)?
                self.waiting.push(made)
            } else {
                self.fields_shown(&h, s, id, ty, lang, at)?
            }
            NONE
        }
        let _ = self.end_block(base, tail, self.body.result, at)
        Ok(())
    }

    // The method `index` of an id, or `__id_from`, which makes the id `ty` of a number.
    fn id_body(inout self, inout h: Heads, s: Sources, ty: u32, is_new: bool, at: tree.Node) -> Result[(), Fail] {
        let is_type = h.decls.rows[checked h.pool.item(ty).row()].kind == NodeKind.Type
        let field = if is_type && h.fields_of(s, ty)? == 1 { h.field(s, ty, 0)? } else { check_types.ERROR }
        if !is_id_field(field) {
            var e = BodyError.new(Wrong.IdField, at.first, at.last)
            e.ty = ty
            return Err(self.fail(e))
        }
        let of = if is_new { check_types.USIZE } else { ty }
        let _ = self.add_local(names.NO_NAME, of, 0)
        self.body.params = 1
        self.body.result = if is_new { ty } else { check_types.USIZE }
        let given = self.whole(of, 0, at)
        var made = NONE
        if is_new {
            let base = self.waiting.len()
            self.waiting.push(if field == check_types.USIZE { given } else { self.add(Op.WrappingCast, given, 0, field, at) })
            made = self.add(Op.Make, self.end_list(base), 0, ty, at)
        } else {
            made = self.id_number(&h, s, given, at)?
        }
        let base = self.waiting.len()
        let _ = self.end_block(base, made, self.body.result, at)
        Ok(())
    }

    pub fn whole(inout self, ty: u32, local: u32, at: tree.Node) -> u32 {
        self.add(Op.Local, local, 0, ty, at)
    }

    // Field `i` of a parameter.
    pub fn part(inout self, inout h: Heads, s: Sources, ty: u32, local: u32, i: usize, at: tree.Node) -> Result[u32, Fail] {
        let of = h.field_of_any(s, ty, i)?
        let base = self.whole(ty, local, at)
        Ok(self.add(Op.Field, base, i.wrapping_to_u32(), of, at))
    }

    pub fn bool(inout self, value: bool, at: tree.Node) -> u32 {
        self.add(Op.Bool, if value { 1 } else { 0 }, 0, check_types.BOOL, at)
    }

    fn number(inout self, inout h: Heads, value: u64, at: tree.Node) -> u32 {
        let id = h.pool.int(check_types.U64, value.to_u128())
        self.add(Op.Value, id, 0, check_types.U64, at)
    }

    // `if l != r { return l < r }` is a statement, and so is `if condition { return value }`.
    fn return_if(inout self, condition: u32, value: u32, at: tree.Node) {
        let base = self.waiting.len()
        self.waiting.push(self.add(Op.Return, value, 0, check_types.BOOL, at))
        let block = self.end_block(base, NONE, check_types.UNIT, at)
        let start = self.push_extra(block)
        self.body.extra.push(NONE)
        self.waiting.push(self.add(Op.If, condition, start, check_types.UNIT, at))
    }

    // A `match` on a parameter, with the patterns and values that wait from `base` on.
    pub fn end_match(inout self, value: u32, base: usize, ty: u32, at: tree.Node) -> u32 {
        let arms = self.push_extra(((self.waiting.len() - base) / 2).wrapping_to_u32())
        for id in self.waiting[checked base..] { self.body.extra.push(id) }
        self.waiting.truncate(base)
        self.add(Op.Match, value, arms, ty, at)
    }

    // The pattern of variant `number`. Its fields have new locals, the first of which it returns, or are left out.
    pub fn variant_pattern(inout self, inout h: Heads, s: Sources, ty: u32, number: u32, binds: bool, at: tree.Node) -> Result[(u32, u32), Fail] {
        let of = h.member_at(s, h.pool.item(ty).row(), number)
        let first = self.body.locals.len().wrapping_to_u32()
        let base = self.waiting.len()
        for i in 0..of.count {
            let part = h.field(s, ty, (of.first + i).to_usize())?
            let made = if binds {
                let local = self.add_local(names.NO_NAME, part, 0)
                self.add(Op.Bind, local, 0, part, at)
            } else {
                self.add(Op.AnyPattern, 0, 0, part, at)
            }
            self.waiting.push(made)
        }
        let start = self.end_list(base)
        Ok((self.add(Op.VariantPattern, start, number, ty, at), first))
    }

    fn other_arm(inout self, ty: u32, value: bool, at: tree.Node) {
        self.waiting.push(self.add(Op.AnyPattern, 0, 0, ty, at))
        self.waiting.push(self.bool(value, at))
    }

    // `l == r`, `l != r` or `l < r`: 10, 11 or 12, as operators are numbered.
    fn compared(inout self, inout h: Heads, s: Sources, id: u32, op: usize, l: u32, r: u32, at: tree.Node) -> Result[u32, Fail] {
        // Comparing lanes gives a `Mask`.
        if is_lanes(h.pool.item(self.ty(l)).kind) {
            var e = BodyError.new(Wrong.Lanes, at.first, at.last)
            e.number = lane_reports.DERIVED
            e.ty = self.ty(l)
            return Err(self.fail(e))
        }
        self.binary_of(&h, s, id, at, op, l, r)
    }

    fn fields_equal(inout self, inout h: Heads, s: Sources, id: u32, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        var all = NONE
        for i in 0..h.fields_of_any(s, ty)? {
            let (l, r) = (self.part(&h, s, ty, 0, i, at)?, self.part(&h, s, ty, 1, i, at)?)
            let one = self.compared(&h, s, id, 10, l, r, at)?
            all = if all == NONE { one } else { self.binary_of(&h, s, id, at, 16, all, one)? }
        }
        Ok(if all == NONE { self.bool(true, at) } else { all })
    }

    fn fields_less(inout self, inout h: Heads, s: Sources, id: u32, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        for i in 0..h.fields_of_any(s, ty)? {
            let (l, r) = (self.part(&h, s, ty, 0, i, at)?, self.part(&h, s, ty, 1, i, at)?)
            let differs = self.compared(&h, s, id, 11, l, r, at)?
            let (l, r) = (self.part(&h, s, ty, 0, i, at)?, self.part(&h, s, ty, 1, i, at)?)
            let less = self.compared(&h, s, id, 12, l, r, at)?
            self.return_if(differs, less, at)
        }
        Ok(self.bool(false, at))
    }

    // The number of the variant that a parameter has. A `match` for it would be code for each variant.
    fn variant_of(inout self, inout h: Heads, ty: u32, local: u32, at: tree.Node) -> u32 {
        h.pool.start()
        h.pool.push(ty)
        let list = h.pool.end(Kind.Tuple, 0)
        let value = self.whole(ty, local, at)
        let start = self.push_extra(list)
        self.body.extra.push(1)
        self.body.extra.push(value)
        self.add(Op.CallBuiltin, names.VARIANT_OF, start, check_types.I32, at)
    }

    // `eq` compares the variants first, as a jump by the variant costs more than most compares, which find two different ones. It is
    // small, so that it is inlined: `kind == Kind.Comma` is then only a compare of the variant. The fields are compared elsewhere.
    fn enum_equal(inout self, inout h: Heads, s: Sources, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        let row = h.pool.item(ty).row()
        let count = h.member_count(s, row)
        var with_fields = 0u32
        for i in 0..count { if h.member_at(s, row, i).count > 0 { with_fields += 1 } }
        if with_fields == 0 {
            if count < 2 { return Ok(self.bool(true, at)) }
            let (l, r) = (self.variant_of(&h, ty, 0, at), self.variant_of(&h, ty, 1, at))
            return Ok(self.add(Op.EqualTo, l, r, check_types.BOOL, at))
        }
        if count > 1 {
            let (l, r) = (self.variant_of(&h, ty, 0, at), self.variant_of(&h, ty, 1, at))
            let differs = self.add(Op.NotEqual, l, r, check_types.BOOL, at)
            let no = self.bool(false, at)
            self.return_if(differs, no, at)
        }
        var kinds = NONE
        if with_fields < count {
            // Names those with or those without fields, of which there are fewer.
            let names_empty = with_fields * 2 > count
            let value = self.whole(ty, 0, at)
            let base = self.waiting.len()
            for i in 0..count {
                if (h.member_at(s, row, i).count == 0) != names_empty { continue }
                let pattern = self.variant_pattern(&h, s, ty, i, false, at)?.0
                self.waiting.push(pattern)
                self.waiting.push(self.bool(names_empty, at))
            }
            self.other_arm(ty, !names_empty, at)
            kinds = self.end_match(value, base, check_types.BOOL, at)
        }
        let eq = h.method_of(h.decls.std_item(names.EQ), names.EQ_METHOD)
        let callee = same_fields_item(&h, eq, ty)
        let base = self.waiting.len()
        for local in 0..2u32 { self.waiting.push(self.whole(ty, local, at)) }
        let start = self.end_list(base)
        let same = self.add(Op.Call, callee, start, check_types.BOOL, at)
        Ok(if kinds == NONE { same } else { self.add(Op.Or, kinds, same, check_types.BOOL, at) })
    }

    // Whether the fields of two values of the same variant are equal.
    fn same_fields(inout self, inout h: Heads, s: Sources, id: u32, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        let row = h.pool.item(ty).row()
        let count = h.member_count(s, row)
        let value = self.whole(ty, 0, at)
        let base = self.waiting.len()
        var skips = false
        for i in 0..count {
            let fields = h.member_at(s, row, i).count
            if fields == 0 {
                skips = true
                continue
            }
            let (pattern, first) = self.variant_pattern(&h, s, ty, i, true, at)?
            self.waiting.push(pattern)
            let other = self.whole(ty, 1, at)
            let inner = self.waiting.len()
            let (pattern, second) = self.variant_pattern(&h, s, ty, i, true, at)?
            self.waiting.push(pattern)
            var all = NONE
            for k in 0..fields {
                let (l, r) = (self.bound(first + k, at), self.bound(second + k, at))
                let one = self.compared(&h, s, id, 10, l, r, at)?
                all = if all == NONE { one } else { self.binary_of(&h, s, id, at, 16, all, one)? }
            }
            self.waiting.push(all)
            if count > 1 { self.other_arm(ty, false, at) }
            let made = self.end_match(other, inner, check_types.BOOL, at)
            self.waiting.push(made)
        }
        if skips { self.other_arm(ty, true, at) }
        Ok(self.end_match(value, base, check_types.BOOL, at))
    }

    // A local as a value.
    pub fn bound(inout self, local: u32, at: tree.Node) -> u32 {
        self.add(Op.Local, local, 0, self.body.locals[checked local.to_usize()].ty, at)
    }

    fn enum_less(inout self, inout h: Heads, s: Sources, id: u32, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        for local in 0..2u32 {
            let value = self.variant_of(&h, ty, local, at)
            let kept = self.add_local(names.NO_NAME, check_types.I32, 0)
            self.waiting.push(self.add(Op.Let, kept, value, check_types.UNIT, at))
        }
        let (l, r) = (self.bound(2, at), self.bound(3, at))
        let differs = self.add(Op.NotEqual, l, r, check_types.BOOL, at)
        let (l, r) = (self.bound(2, at), self.bound(3, at))
        let less = self.add(Op.Less, l, r, check_types.BOOL, at)
        self.return_if(differs, less, at)
        let row = h.pool.item(ty).row()
        let count = h.member_count(s, row)
        let value = self.whole(ty, 0, at)
        let base = self.waiting.len()
        for i in 0..count {
            let (pattern, first) = self.variant_pattern(&h, s, ty, i, true, at)?
            self.waiting.push(pattern)
            let fields = h.member_at(s, row, i).count
            if fields == 0 {
                self.waiting.push(self.bool(false, at))
                continue
            }
            let other = self.whole(ty, 1, at)
            let inner = self.waiting.len()
            let (pattern, second) = self.variant_pattern(&h, s, ty, i, true, at)?
            self.waiting.push(pattern)
            let block = self.waiting.len()
            for k in 0..fields {
                let (l, r) = (self.bound(first + k, at), self.bound(second + k, at))
                let differs = self.compared(&h, s, id, 11, l, r, at)?
                let (l, r) = (self.bound(first + k, at), self.bound(second + k, at))
                let less = self.compared(&h, s, id, 12, l, r, at)?
                self.return_if(differs, less, at)
            }
            let no = self.bool(false, at)
            let made = self.end_block(block, no, check_types.BOOL, at)
            self.waiting.push(made)
            if count > 1 { self.other_arm(ty, false, at) }
            let arm = self.end_match(other, inner, check_types.BOOL, at)
            self.waiting.push(arm)
        }
        Ok(self.end_match(value, base, check_types.BOOL, at))
    }

    // A `match` with an arm for each variant that hashes, shows or copies its fields.
    fn over_variants(inout self, inout h: Heads, s: Sources, id: u32, ty: u32, lang: u32, at: tree.Node) -> Result[u32, Fail] {
        let row = h.pool.item(ty).row()
        let result = self.body.result
        let value = self.whole(ty, 0, at)
        let base = self.waiting.len()
        for i in 0..h.member_count(s, row) {
            let of = h.member_at(s, row, i)
            let (pattern, first) = self.variant_pattern(&h, s, ty, i, true, at)?
            self.waiting.push(pattern)
            let block = self.waiting.len()
            if lang == names.CLONE {
                for k in 0..of.count {
                    let part = self.bound(first + k, at)
                    let made = self.copied(&h, s, id, part, at)?
                    self.waiting.push(made)
                }
                let start = self.end_list(block)
                self.waiting.push(self.add(Op.Variant, start, i, ty, at))
                continue
            }
            var tail = NONE
            if lang == names.HASH {
                let (from, number) = (self.number(&h, HASH, at), self.number(&h, i.to_u64(), at))
                let start = self.combined(&h, from, number, at)?
                let sum = self.add_local(names.NO_NAME, check_types.U64, hir.IS_VAR)
                self.waiting.push(self.add(Op.Let, sum, start, check_types.UNIT, at))
                for k in 0..of.count {
                    let part = self.bound(first + k, at)
                    self.add_hash(&h, s, id, sum, part, at)?
                }
                tail = self.bound(sum, at)
            } else {
                let name = h.tables.text(of.name)
                var text = if lang == names.DEBUG { f"{h.tables.text(h.decls.rows[checked row].name)}.{name}".to_string() } else { name.to_string() }
                if of.count > 0 { text.push('(') }
                self.push_text(&h, text.as_str(), at)?
                for k in 0..of.count {
                    if k > 0 { self.push_text(&h, ", ", at)? }
                    let part = self.bound(first + k, at)
                    self.push_shown(&h, s, id, lang, part, at)?
                }
                if of.count > 0 { self.push_text(&h, ")", at)? }
            }
            let made = self.end_block(block, tail, result, at)
            self.waiting.push(made)
        }
        Ok(self.end_match(value, base, result, at))
    }

    fn fields_hash(inout self, inout h: Heads, s: Sources, id: u32, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        let start = self.number(&h, HASH, at)
        let sum = self.add_local(names.NO_NAME, check_types.U64, hir.IS_VAR)
        self.waiting.push(self.add(Op.Let, sum, start, check_types.UNIT, at))
        for i in 0..h.fields_of_any(s, ty)? {
            let part = self.part(&h, s, ty, 0, i, at)?
            self.add_hash(&h, s, id, sum, part, at)?
        }
        Ok(self.bound(sum, at))
    }

    // `sum = __hash_combine(sum, part.hash())`
    fn add_hash(inout self, inout h: Heads, s: Sources, id: u32, sum: u32, part: u32, at: tree.Node) -> Result[(), Fail] {
        let target = self.bound(sum, at)
        let before = self.bound(sum, at)
        let hash = self.method_call(&h, s, id, names.HASH, names.HASH_METHOD, [part][..], at)?
        let value = self.combined(&h, before, hash, at)?
        self.waiting.push(self.add(Op.Assign, target, value, check_types.UNIT, at))
        Ok(())
    }

    fn combined(inout self, inout h: Heads, a: u32, b: u32, at: tree.Node) -> Result[u32, Fail] {
        let row = h.decls.std_own(names.HASH_COMBINE)
        if row == NO_ROW { return Err(Fail.Open) }
        h.pool.start()
        let callee = h.pool.end_row(Kind.FnItem, row)
        let base = self.waiting.len()
        self.waiting.push(a)
        self.waiting.push(b)
        let start = self.end_list(base)
        Ok(self.add(Op.Call, callee, start, check_types.U64, at))
    }

    // The method of a trait of std for the first of `args`. A type without the trait is an error, as if the method was called.
    fn method_call(inout self, inout h: Heads, s: Sources, id: u32, of: u32, name: u32, args: Slice[u32], at: tree.Node) -> Result[u32, Fail] {
        let ty = self.ty(args[checked 0])
        if is_lanes(h.pool.item(ty).kind) {
            var e = BodyError.new(Wrong.Lanes, at.first, at.last)
            e.number = lane_reports.NO_METHOD
            e.name = name
            e.ty = ty
            return Err(self.fail(e))
        }
        let made = self.trait_call(&h, s, id, h.decls.std_item(of), name, ty, args, at)?
        if made != NONE { return Ok(made) }
        var e = BodyError.new(Wrong.UnknownMethod, at.first, at.last)
        e.name = name
        e.ty = ty
        Err(self.fail(e))
    }

    // `part.clone()`
    fn copied(inout self, inout h: Heads, s: Sources, id: u32, part: u32, at: tree.Node) -> Result[u32, Fail] {
        let ty = self.ty(part)
        let is_copy = match h.is_copy(s, ty) {
            Answer.Yes => true,
            Answer.Unknown => return Err(Fail.Open),
            _ => false,
        }
        if methods.needs_no_call(h, h.pool.item(ty), is_copy) { return Ok(part) }
        let made = self.trait_call(&h, s, id, h.decls.std_item(names.CLONE), names.CLONE_METHOD, ty, [part][..], at)?
        if made != NONE { return Ok(made) }
        if is_copy { return Ok(part) }
        var e = BodyError.new(Wrong.NoCopyMethod, at.first, at.last)
        e.ty = ty
        e.number = h.copy_fix(s, self.module, ty)?
        Err(self.fail(e))
    }

    fn fields_copied(inout self, inout h: Heads, s: Sources, id: u32, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        let base = self.waiting.len()
        for i in 0..h.fields_of_any(s, ty)? {
            let part = self.part(&h, s, ty, 0, i, at)?
            let made = self.copied(&h, s, id, part, at)?
            self.waiting.push(made)
        }
        let start = self.end_list(base)
        Ok(self.add(if h.pool.item(ty).kind == Kind.Tuple { Op.Tuple } else { Op.Make }, start, 0, ty, at))
    }

    // `buf.push_str(text)`
    fn push_text(inout self, inout h: Heads, text: Str, at: tree.Node) -> Result[(), Fail] {
        let row = lookup.own(h, STD, self.std.string.n, names.PUSH_STR)
        if row == NO_ROW { return Err(Fail.Open) }
        let base = self.waiting.len()
        let buf = self.bound(1, at)
        let ty = self.ty(buf)
        self.waiting.push(self.add(Op.Inout, buf, 0, ty, at))
        let value = h.pool.str_value(text)
        self.waiting.push(self.add(Op.Value, value, 0, check_types.STR, at))
        let start = self.end_list(base)
        let callee = method_item(&h, Method(row: row, of: NO_ROW, imp: h.decls.rows[checked row].owner, own: NONE), ty, names.PUSH_STR)
        self.waiting.push(self.add(Op.Call, callee, start, check_types.UNIT, at))
        Ok(())
    }

    // `part.show(&buf)` or `part.debug(&buf)`
    fn push_shown(inout self, inout h: Heads, s: Sources, id: u32, lang: u32, part: u32, at: tree.Node) -> Result[(), Fail] {
        let buf = self.bound(1, at)
        let place = self.add(Op.Inout, buf, 0, self.ty(buf), at)
        let made = self.method_call(&h, s, id, lang, if lang == names.DEBUG { names.DEBUG_METHOD } else { names.SHOW_METHOD }, [part, place][..], at)?
        self.waiting.push(made)
        Ok(())
    }

    fn fields_shown(inout self, inout h: Heads, s: Sources, id: u32, ty: u32, lang: u32, at: tree.Node) -> Result[(), Fail] {
        let count = h.fields_of_any(s, ty)?
        let item = h.pool.item(ty)
        let is_tuple = item.kind == Kind.Tuple
        var text = String.new()
        if !is_tuple { text.push_str(h.tables.text(h.decls.rows[checked item.row()].name)) }
        let is_debug = lang == names.DEBUG && !is_tuple
        if is_tuple || count > 0 { text.push_str(if is_debug { " { " } else { "(" }) }
        self.push_text(&h, text.as_str(), at)?
        for i in 0..count {
            if i > 0 { self.push_text(&h, ", ", at)? }
            if !is_tuple {
                let of = h.member_at(s, item.row(), i.wrapping_to_u32())
                let name = f"{h.tables.text(of.name)}: ".to_string()
                self.push_text(&h, name.as_str(), at)?
            }
            let part = self.part(&h, s, ty, 0, i, at)?
            self.push_shown(&h, s, id, lang, part, at)?
        }
        if is_tuple { self.push_text(&h, if count == 1 { ",)" } else { ")" }, at) } else if count > 0 { self.push_text(&h, if is_debug { " }" } else { ")" }, at) } else { Ok(()) }
    }
}
