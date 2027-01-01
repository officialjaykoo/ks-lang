// Heads with type parameters. Rust checks them, and their bodies, with a type for each parameter that can do what the bounds of the
// parameter say and nothing else. Here the parameter itself is that type. So each error comes once, whatever uses there are, also
// in what nothing uses.
//
// The hint of such an error says what the bounds are.

use base.errors.Code
use base.errors.Report
use base.ids
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.ty.bounds
use check.decl.decls
use check.decl.decls.STD
use check.decl.head_errors.ErrorKind
use check.decl.head_errors.HeadError
use check.decl.head_errors.is_size
use check.decl.heads
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Place
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE

impl Heads {
    // Whether a function, `type` or `enum` of the program has type parameters. A parameter that is a function counts as one, and one for a value too if there are samples of its type.
    pub fn is_by_bounds(self, s: Sources, id: RowId) -> bool {
        let row = self.decls.rows[checked id]
        if (row.kind != NodeKind.Fn && !heads.is_type(row.kind)) || self.decls.module(row) == STD || self.is_alone(s, id) || !self.has_plain_params(s, id) { return false }
        if row.kind != NodeKind.Fn { return true }
        let at = self.spot(s, id)
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        for p in 0..count {
            let param = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + p))
            if param.kind == NodeKind.ComptimeSelfParam || (param.kind == NodeKind.ComptimeParam && !has_samples(s.file(at.which), at.part, param.b)) { return false }
        }
        // Rust says that no function takes both.
        if self.value_params(s, id) > 0 && (self.fn_params(s, id) > 0 || (row.owner != NO_ROW && self.is_of_trait(s, id))) { return false }
        if row.owner == NO_ROW { return true }
        let owner = self.decls.rows[checked row.owner]
        // Nothing can call it.
        if owner.kind == NodeKind.Impl && self.is_of_trait(s, id) && self.fn_params(s, id) > 0 { return false }
        // The target may have parameters that the impl leaves out.
        if owner.kind == NodeKind.Impl && self.of(row.owner).is_empty() { return false }
        owner.flags & (decls.WRONG | decls.LEFT_OUT | decls.OPEN) == 0 && self.has_plain_params(s, row.owner)
    }

    pub fn has_plain_params(self, s: Sources, id: RowId) -> bool {
        let at = self.spot(s, id)
        let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
        for g in 0..count {
            let generic = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
            if generic.kind == NodeKind.ComptimeGeneric && generic.b != NONE && !has_samples(s.file(at.which), at.part, generic.b) { return false }
        }
        true
    }

    // The bounds of all type parameters of a declaration.
    pub fn check_generics(inout self, s: Sources, file: File, at: Place, spot: Spot) -> Result[(), Fail] {
        let (from, count) = file.tree.generics(at.part, spot.decl)
        for g in 0..count {
            let id = file.tree.number(at.part, from + g)
            if file.tree.node(at.part, id).kind == NodeKind.Generic { let _ = self.check_bounds(s, file, at, spot, id)? }
        }
        self.check_equals(s, file, at, spot.decl)
    }

    // The types in bounds like `I.Item = i64`.
    pub fn check_equals(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[(), Fail] {
        let (from, count) = file.tree.generics(at.part, decl)
        for g in 0..count {
            let generic = file.tree.node(at.part, file.tree.number(at.part, from + g))
            if generic.kind != NodeKind.AssocBound { continue }
            let ty = file.tree.number(at.part, generic.b + 1)
            if ty != NONE { let _ = self.resolve(s, file, at, ty)? }
        }
        Ok(())
    }

    // A head with type parameters. For an impl, those of its methods.
    pub fn check_by_bounds(inout self, s: Sources, id: RowId) {
        let row = self.decls.rows[checked id]
        if row.kind == NodeKind.Impl { return self.check_generic_impl(s, id) }
        if row.owner != NO_ROW || !self.is_whole(id) || !self.is_by_bounds(s, id) { return }
        let state = self.ask(s, id)
        if !heads.is_type(row.kind) || !heads.is_known(state) { return }
        // One that contains itself.
        let ty = self.own_type(s, id)
        match self.check_size(s, ty) {
            Ok(_) => {}
            Err(Fail.Open) => self.decls.mark(id, decls.OPEN),
            Err(Fail.Reported) => {}
        }
    }

    // A type with its own parameters as arguments.
    pub fn own_type(inout self, s: Sources, id: RowId) -> u32 {
        let at = self.spot(s, id)
        let base = self.parts.len()
        for i in 0..self.param_count(s.file(at.which), at.part, at.decl) {
            let param = self.pool.param(id, i)
            self.parts.push(param)
        }
        self.ended(Kind.Declared, id.n, base)
    }

    fn check_generic_impl(inout self, s: Sources, id: RowId) {
        let row = self.decls.rows[checked id]
        if row.flags & (decls.WRONG | decls.LEFT_OUT | decls.OPEN) != 0 || self.of(id).is_empty() { return }
        let at = self.spot(s, id)
        let first = self.first_generic(s, id)
        if first == NO_ROW { return }
        let place = Place(row: id, module: self.decls.module(row), part: at.part, is_shown: true, is_form: false)
        // All methods have the same error then, and Rust shows one.
        match self.check_target(s, place, at) {
            Ok(_) => {}
            Err(Fail.Open) => return self.decls.mark(id, decls.OPEN),
            Err(Fail.Reported) => return self.decls.mark(id, decls.UNFIT),
        }
        for member in ids.rows(first, id.plus(1).plus(at.part.members)) {
            let m = self.decls.rows[checked member]
            if m.kind != NodeKind.Fn || m.flags & (decls.WRONG | decls.OPEN) != 0 || !self.is_by_bounds(s, member) { continue }
            if self.are_right(s, id, id.plus(1).plus(at.part.members)) { let _ = self.ask(s, member) }
        }
    }

    // The first method of an impl that is checked by its bounds, or `NO_ROW`.
    pub fn first_generic(self, s: Sources, id: RowId) -> RowId {
        for member in ids.rows(id.plus(1), id.plus(1).plus(self.spot(s, id).part.members)) {
            if self.decls.rows[checked member].kind == NodeKind.Fn && self.is_by_bounds(s, member) { return member }
        }
        NO_ROW
    }

    // The bounds of an impl, and whether they are enough for its type.
    fn check_target(inout self, s: Sources, place: Place, at: Spot) -> Result[(), Fail] {
        self.check_generics(s, s.file(at.which), place, at)?
        let ty = self.of(place.row)[checked 0]
        if self.pool.item(ty).kind != Kind.Declared { return Ok(()) }
        let _ = self.check_args(s, place, NONE, self.pool.item(ty).row(), ty)?
        let lang = self.lang(s, self.pool.item(ty).row()).0
        if lang != names.MUTEX && lang != names.RW_LOCK { return Ok(()) }
        let arg = bounds.arg_of(self, ty, 0)
        let is_sendable = bounds.implements(&self, s, self.decls.std_item(names.SENDABLE), arg)?
        if is_sendable { Ok(()) } else { self.lacks(s, place, ErrorKind.NotSendable, NONE, lang, NONE, arg) }
    }

    // Whether the hint of an error in a head is about the bounds. What is wrong with the bounds themselves needs no such hint.
    fn is_about_bounds(self, s: Sources, e: HeadError) -> bool {
        let row = self.decls.rows[checked e.row]
        if derived_trait(e.from, e.to) != names.NO_NAME { return true }
        if e.is_of_instance || is_size(e.kind) || (row.kind != NodeKind.Fn && row.kind != NodeKind.Impl) { return false }
        // Those in bodies say where they end.
        if e.from != NONE { return true }
        if row.kind == NodeKind.Fn && row.owner != NO_ROW && self.decls.rows[checked row.owner].kind == NodeKind.Trait { return false }
        if e.node == NONE { return true }
        let at = self.spot(s, e.row)
        let kind = s.file(at.which).tree.node(at.part, e.node).kind
        kind != NodeKind.Generic && kind != NodeKind.AssocBound
    }

    pub fn with_bounds_of(self, move made: Report, e: HeadError, s: Sources, all: Names) -> Report {
        if !self.is_about_bounds(s, e) { return made }
        let row = if self.decls.rows[checked e.row].kind == NodeKind.Impl { self.first_generic(s, e.row) } else { e.row }
        if row == NO_ROW { made } else { self.with_bounds(move made, row, derived_trait(e.from, e.to), s, all) }
    }

    // An error in function `id`, with a hint that says what its type parameters can do if it has some. In a method of a type that
    // derives `derived`, all of them have that trait too.
    pub fn with_bounds(self, move made: Report, id: RowId, derived: u32, s: Sources, all: Names) -> Report {
        if !self.is_by_bounds(s, id) { return made }
        // These do not depend on the types.
        let is_silent = match made.code {
            Code.E0049 => true,
            Code.E0050 => true,
            Code.E0051 => true,
            Code.E0052 => true,
            Code.E0053 => true,
            Code.E0054 => true,
            Code.E0055 => true,
            Code.E0056 => true,
            Code.E0064 => true,
            _ => false,
        }
        if is_silent || made.message.starts_with("ambiguous ") || made.message.ends_with("cannot take `fn(..)` parameters") { return made }
        var bounds = List[String].new()
        self.push_bounds(s, id, derived, all, &bounds)
        // `io: Io` is a type parameter too, but few errors are about that.
        if bounds.iter().all(fn(b) => is_of_io(b.as_str())) { return made }
        var hint = "a generic function may use only what its bounds promise, whatever types it is used with; here ".to_string()
        for (i, bound) in bounds.iter().enumerate() {
            if i > 0 { hint.push_str(", ") }
            hint.push_str(bound.as_str())
        }
        if made.code == Code.E0011 { hint.push_str("; write `T: Copy` if only values that own nothing are meant, or take a `move` parameter") }
        match made.hint {
            Some(own) => { if made.code != Code.E0011 && (own.contains("SimdElem") || keeps_hint(made.code)) { hint.write_format(f"; {own}") } }
            None => {}
        }
        var with_hint = made
        with_hint.hint = Some(move hint)
        with_hint
    }

    // `derived` is the trait of `@derive` that an error is about, or no name.
    fn push_bounds(self, s: Sources, id: RowId, derived: u32, all: Names, inout bounds: List[String]) {
        let row = self.decls.rows[checked id]
        if row.owner != NO_ROW {
            let owner = self.decls.rows[checked row.owner]
            if owner.kind == NodeKind.Trait { bounds.push(f"`Self: {all.name(owner.name)}`".to_string()) } else { self.push_generics(s, row.owner, derived, all, &bounds) }
        }
        self.push_generics(s, id, derived, all, &bounds)
        let at = self.spot(s, id)
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        for p in 0..count {
            if self.is_io(s.file(at.which), at.part, s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + p)), id) { bounds.push("`Io: Io`".to_string()) }
        }
    }

    fn push_generics(self, s: Sources, id: RowId, derived: u32, all: Names, inout bounds: List[String]) {
        let at = self.spot(s, id)
        let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
        for g in 0..count {
            let generic = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
            if generic.kind != NodeKind.Generic { continue }
            var text = f"`{all.name(generic.a)}".to_string()
            if s.file(at.which).tree.number(at.part, generic.b) == 0 && derived == names.NO_NAME { text.push_str("` has no bounds") } else { self.push_names(s, at, generic.b, derived, all, &text) }
            bounds.push(move text)
            for a in 0..count {
                let assoc = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + a))
                if assoc.kind != NodeKind.AssocBound || s.file(at.which).tree.number(at.part, assoc.b) != generic.a { continue }
                var text = f"`{all.name(generic.a)}.{all.name(assoc.a)}".to_string()
                if s.file(at.which).tree.number(at.part, assoc.b + 1) != NONE { text.push_str("` is fixed") } else { self.push_names(s, at, assoc.b + 2, names.NO_NAME, all, &text) }
                bounds.push(move text)
            }
        }
    }
}

// Whether the type at a node is one that Rust has sample values of.
fn has_samples(file: File, part: tree.Part, id: u32) -> bool {
    let node = file.tree.node(part, id)
    match node.kind {
        NodeKind.NameType => node.b == names.NO_NAME && (names.is_primitive(node.a) || node.a == names.STR_TYPE),
        NodeKind.TupleType => {
            for i in 0..node.b { if !has_samples(file, part, file.tree.number(part, node.a + i)) { return false } }
            true
        }
        NodeKind.AppType => node.a == names.SLICE + 2 && has_samples(file, part, file.tree.number(part, node.b + 2)),
        _ => false,
    }
}

// The trait that an error is about if it is in a method of `@derive`: with no statement, `to` has it. See `derived.ks`.
pub fn derived_trait(from: u32, to: u32) -> u32 {
    if from == NONE && to != NONE { to } else { names.NO_NAME }
}

impl Heads {
    // The names of a list in `extra`, behind their number, and what `@derive` adds to them.
    fn push_names(self, s: Sources, at: Spot, list: u32, derived: u32, all: Names, inout text: String) {
        var before = ": "
        // A trait of the module with the name of one of std is another one.
        let is_own = fn(name: u32) -> bool => self.decls.first(self.decls.files[checked at.which].module, name) != NO_ROW
        var (has_eq, has_derived) = (derived != names.ORD, derived == names.NO_NAME)
        for b in 0..s.file(at.which).tree.number(at.part, list) {
            let name = s.file(at.which).tree.number(at.part, list + 1 + b)
            if name == names.EQ && !is_own(name) { has_eq = true }
            if name == derived && !is_own(name) { has_derived = true }
            text.push_str(before)
            text.push_str(all.name(name))
            before = " + "
        }
        if !has_eq {
            text.push_str(before)
            text.push_str(if is_own(names.EQ) { "std.Eq" } else { "Eq" })
            before = " + "
        }
        if !has_derived {
            text.push_str(before)
            if is_own(derived) { text.push_str("std.") }
            text.push_str(all.name(derived))
        }
        text.push('`')
    }
}

// Whether a bound is `Io`, with or without what a `par for` needs to share it.
fn is_of_io(bound: Str) -> bool {
    bound.ends_with(": Io`") || bound.ends_with(": Io + Sync`") || bound.ends_with(": Sync + Io`") || bound.ends_with(": Io + Sendable`") || bound.ends_with(": Io + Sendable + Sync`") || bound.ends_with(": Io + Sync + Sendable`")
}

// Whether the hint says something that the bounds do not.
fn keeps_hint(code: Code) -> bool {
    match code {
        Code.E0004 => true,
        Code.E0009 => true,
        Code.E0042 => true,
        Code.E0044 => true,
        _ => false,
    }
}
