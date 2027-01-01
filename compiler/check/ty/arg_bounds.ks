// Whether the arguments of a type fulfil what its declaration asks of them, and which bounds a type parameter has.

use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.abilities.is_view
use check.ty.bounds
use check.decl.decls
use check.decl.head_errors.AssocError
use check.decl.head_errors.ErrorKind
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.is_type
use check.decl.heads.Place
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.decl.heads.State
use check.ty.substs.Subst
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

impl Heads {
    // Whether one of the bounds of a type parameter, or of `T.Item`, is such a trait. `Self` has that of the trait.
    pub fn any_bound(self, s: Sources, ty: u32, is_one: fn(RowId) -> bool) -> bool {
        let item = self.pool.item(ty)
        let param = if item.kind == Kind.Member { self.pool.item(item.a) } else { item }
        if param.kind != Kind.Param { return false }
        if param.b == check_types.SELF { return item.kind == Kind.Param && is_one(param.row()) }
        let at = self.spot(s, param.row())
        let module = self.decls.module(self.decls.rows[checked param.row()])
        let id = self.generic(s.file(at.which), at, param.b)
        if id == NONE { return item.kind == Kind.Param && self.callable_of(s, ty) == NONE && is_one(self.decls.std_item(names.IO)) }
        let generic = s.file(at.which).tree.node(at.part, id)
        if generic.kind != NodeKind.Generic { return false }
        if item.kind == Kind.Param {
            // What `@derive` asks of it. `Ord` needs `Eq` too.
            let (row, lang) = self.deriving
            if row == param.row() && (is_one(self.decls.std_item(lang)) || (lang == names.ORD && is_one(self.decls.std_item(names.EQ)))) { return true }
            return self.any_of(s, at, module, generic.b, is_one)
        }
        let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
        for g in 0..count {
            let bound = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
            if bound.kind != NodeKind.AssocBound || bound.a != item.b || s.file(at.which).tree.number(at.part, bound.b) != generic.a { continue }
            if self.any_of(s, at, module, bound.b + 2, is_one) { return true }
        }
        false
    }

    // The same for a list of names in `extra`, behind their number.
    pub fn any_of(self, s: Sources, at: Spot, module: ModuleId, from: u32, is_one: fn(RowId) -> bool) -> bool {
        for b in 0..s.file(at.which).tree.number(at.part, from) {
            let row = self.look_up(module, s.file(at.which).tree.number(at.part, from + 1 + b), true).0
            if row != NO_ROW && is_one(row) { return true }
        }
        false
    }

    // Whether a type is a parameter with the bound `SimdElem`.
    pub fn has_bound(self, s: Sources, ty: u32) -> bool {
        self.any_bound(s, ty, fn(row: RowId) -> bool => self.lang(s, row).0 == names.SIMD_ELEM)
    }

    // Whether the arguments of a type fulfil the bounds of its declaration, or of an impl for it.
    pub fn check_args(inout self, s: Sources, at: Place, id: u32, row: RowId, ty: u32) -> Result[(), Fail] {
        let module = self.decls.module(self.decls.rows[checked row])
        self.check_args_of(s, at, id, row, ty, Subst(module: module, row: row, of: ty, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: NO_ROW, other: NONE, own: NONE))
    }

    // The same for a method, where `by` also says what stands for the parameters around it.
    pub fn check_args_of(inout self, s: Sources, at: Place, id: u32, row: RowId, ty: u32, by: Subst) -> Result[(), Fail] {
        let of = self.spot(s, row)
        let module = self.decls.module(self.decls.rows[checked row])
        let (from, generics) = s.file(of.which).tree.generics(of.part, of.decl)
        var number = 0usize
        for g in 0..generics {
            let generic = s.file(of.which).tree.node(of.part, s.file(of.which).tree.number(of.part, from + g))
            if generic.kind == NodeKind.AssocBound { continue }
            let arg = bounds.arg_of(self, ty, number)
            number += 1
            if arg == NONE { return Err(Fail.Open) }
            if generic.kind == NodeKind.ComptimeGeneric {
                if self.is_type_arg(s, arg) { self.lacks(s, at, ErrorKind.NoValue, id, generic.a, NONE, arg)? }
                continue
            }
            if !self.is_type_arg(s, arg) {
                self.lacks(s, at, ErrorKind.GotValue, id, generic.a, NONE, arg)?
                continue
            }
            for b in 0..s.file(of.which).tree.number(of.part, generic.b) {
                let (bound, is_there) = self.look_up(module, s.file(of.which).tree.number(of.part, generic.b + 1 + b), true)
                // Its error is at the declaration, wherever the type is used first.
                if bound == NO_ROW || !is_there { return Err(Fail.Open) }
                if bounds.implements(&self, s, bound, arg)? { continue }
                let lang = self.lang(s, bound).0
                self.lacks(s, at, if lang == names.SENDABLE || lang == names.SYNC { ErrorKind.NoMarker } else { ErrorKind.NoTrait }, id, generic.a, bound.n, arg)?
            }
        }
        // Those behind `io: Io`.
        if self.decls.rows[checked row].kind == NodeKind.Fn {
            let io = self.decls.std_item(names.IO)
            let all = self.pool.list(self.pool.item(ty)).len()
            for i in number..all - (self.value_params(s, row) + self.fn_params(s, row)).to_usize() {
                let arg = bounds.arg_of(self, ty, i)
                if !bounds.implements(&self, s, io, arg)? { self.lacks(s, at, ErrorKind.NoIo, id, self.hidden_param(s.file(of.which), of, row, i - number), io.n, arg)? }
            }
        }
        for g in 0..generics {
            let bound = s.file(of.which).tree.node(of.part, s.file(of.which).tree.number(of.part, from + g))
            if bound.kind == NodeKind.AssocBound { self.check_assoc_arg(s, at, id, row, ty, of, module, bound, by)? }
        }
        Ok(())
    }

    // The same for a tuple, which has a trait if all its parts have it.
    pub fn check_parts(inout self, s: Sources, at: Place, id: u32, of_trait: RowId, ty: u32) -> Result[(), Fail] {
        if self.pool.item(ty).kind != Kind.Tuple { return if bounds.implements(&self, s, of_trait, ty)? { Ok(()) } else { Err(Fail.Open) } }
        let eq = self.decls.std_item(names.EQ)
        for i in 0..self.pool.list(self.pool.item(ty)).len() {
            let part = self.pool.list(self.pool.item(ty))[checked i]
            let number = i.wrapping_to_u32()
            if self.lang(s, of_trait).0 == names.ORD && !bounds.implements(&self, s, eq, part)? { self.lacks(s, at, ErrorKind.NoTraitPart, id, number, eq.n, part)? }
            if !bounds.implements(&self, s, of_trait, part)? { self.lacks(s, at, ErrorKind.NoTraitPart, id, number, of_trait.n, part)? }
        }
        Ok(())
    }

    // The same where the type derives the trait: each parameter has to have it too.
    pub fn check_derive_args(inout self, s: Sources, at: Place, id: u32, of_trait: RowId, ty: u32) -> Result[(), Fail] {
        let row = self.pool.item(ty).row()
        let of = self.spot(s, row)
        let (from, generics) = s.file(of.which).tree.generics(of.part, of.decl)
        let eq = self.decls.std_item(names.EQ)
        var number = 0usize
        for g in 0..generics {
            let generic = s.file(of.which).tree.node(of.part, s.file(of.which).tree.number(of.part, from + g))
            if generic.kind == NodeKind.AssocBound { continue }
            let arg = self.pool.list(self.pool.item(ty))[checked number]
            number += 1
            if generic.kind == NodeKind.ComptimeGeneric { continue }
            if self.lang(s, of_trait).0 == names.ORD && !bounds.implements(&self, s, eq, arg)? { self.lacks(s, at, ErrorKind.NoTrait, id, generic.a, eq.n, arg)? }
            if !bounds.implements(&self, s, of_trait, arg)? { self.lacks(s, at, ErrorKind.NoTrait, id, generic.a, of_trait.n, arg)? }
        }
        Ok(())
    }

    // The same for one bound of an associated type, like `I.Item: Show` or `I.Item = i64`.
    fn check_assoc_arg(inout self, s: Sources, at: Place, id: u32, row: RowId, ty: u32, of: Spot, module: ModuleId, bound: Node, by: Subst) -> Result[(), Fail] {
        let owner_name = s.file(of.which).tree.number(of.part, bound.b)
        let owner = self.param_of(s.file(of.which), row, owner_name).1
        let arg = bounds.arg_of(self, ty, owner.to_usize())
        if arg == NONE { return Err(Fail.Open) }
        let there = Place(row: at.row, module: module, part: at.part, is_shown: at.is_shown, is_form: false)
        let found = self.member(s, there, id, arg, bound.a)?
        let equals = s.file(of.which).tree.number(of.part, bound.b + 1)
        if equals != NONE {
            let quiet = Place(row: row, module: module, part: of.part, is_shown: false, is_form: false)
            let needs = self.needs
            let written = self.resolve(s, s.file(of.which), quiet, equals)
            self.needs = needs
            // An error in it is at the declaration.
            let wanted = match written {
                Ok(wanted) => wanted,
                Err(_) => return Err(Fail.Open),
            }
            let made = self.put(s, wanted, by)?
            if made != found { self.lacks_assoc(s, at, ErrorKind.AssocOther, id, owner_name, AssocError(name: bound.a, wanted: made, of: arg), found)? }
        }
        for b in 0..s.file(of.which).tree.number(of.part, bound.b + 2) {
            let (wanted, is_there) = self.look_up(module, s.file(of.which).tree.number(of.part, bound.b + 3 + b), true)
            if wanted == NO_ROW || !is_there { return Err(Fail.Open) }
            if bounds.implements(&self, s, wanted, found)? { continue }
            self.lacks_assoc(s, at, ErrorKind.AssocNoTrait, id, owner_name, AssocError(name: bound.a, wanted: wanted.n, of: arg), found)?
        }
        Ok(())
    }

    // An argument does not fulfil a bound. One with a type parameter may do so where the head is used, if that is not the only
    // time it is checked.
    pub fn lacks(inout self, s: Sources, at: Place, kind: ErrorKind, id: u32, name: u32, other: u32, ty: u32) -> Result[(), Fail] {
        if self.is_wrong_head { return Ok(()) }
        // In a type with parameters, whether something is `Sendable` is only asked for each use.
        let is_for_uses = (kind == ErrorKind.NoMarker || kind == ErrorKind.NotSendable) && is_type(self.decls.rows[checked at.row].kind)
        if (!at.is_shown && self.has_param(ty)) || (is_for_uses && (self.has_param(ty) || (!self.is_alone(s, at.row) && self.by.is_none()))) {
            self.needs = State.Needs
            return if self.has_param(ty) { Ok(()) } else { Err(Fail.Reported) }
        }
        let shown = self.first_element(s, ty)
        let _ = self.fail(s, at, kind, id, name, other, shown)?
        Ok(())
    }

    // The type with the first type that a `T: SimdElem` can be, as an error about one names it.
    fn first_element(inout self, s: Sources, ty: u32) -> u32 {
        if !self.has_param(ty) { return ty }
        let item = self.pool.item(ty)
        if item.kind == Kind.Param { return if self.has_bound(s, ty) { check_types.I64 } else { ty } }
        if item.kind != Kind.Declared && item.kind != Kind.Tuple { return ty }
        let base = self.parts.len()
        for i in 0..self.pool.list(item).len() {
            let part = self.first_element(s, self.pool.list(item)[checked i])
            self.parts.push(part)
        }
        self.ended(item.kind, item.a, base)
    }

    fn lacks_assoc(inout self, s: Sources, at: Place, kind: ErrorKind, id: u32, name: u32, rest: AssocError, ty: u32) -> Result[(), Fail] {
        let names_wrong = if kind == ErrorKind.AssocOther { self.names_broken(rest.wanted) || self.names_broken(rest.of) } else { self.decls.is_broken(self.decls.rows[checked RowId(n: rest.wanted)].name) }
        if names_wrong { return Err(Fail.Reported) }
        self.assocs.push(rest.clone())
        self.lacks(s, at, kind, id, name, (self.assocs.len() - 1).wrapping_to_u32(), ty)
    }

    // Whether an argument is no value: also a type parameter that is none.
    pub fn is_type_arg(self, s: Sources, ty: u32) -> bool {
        let item = self.pool.item(ty)
        if item.kind != Kind.Param { return !self.is_value_id(ty) }
        if item.b == check_types.SELF { return true }
        let at = self.spot(s, item.row())
        let id = self.generic(s.file(at.which), at, item.b)
        if id != NONE { return s.file(at.which).tree.node(at.part, id).kind != NodeKind.ComptimeGeneric }
        let (written, hidden) = self.own_params(s, item.row())
        item.b < written + hidden || self.value_params(s, item.row()) == 0
    }

    // The name of parameter `number` of those that are written as `io: Io`.
    fn hidden_param(self, file: File, at: Spot, row: RowId, number: usize) -> u32 {
        let (from, count) = file.tree.inside(at.part, at.decl)
        var next = 0usize
        for p in 0..count {
            let param = file.tree.node(at.part, file.tree.number(at.part, from + p))
            if !self.is_io(file, at.part, param, row) { continue }
            if next == number { return param.a }
            next += 1
        }
        names.NO_NAME
    }

    // How many type parameters a function has: those that are written, and behind them one for each `io: Io`. Those behind these, for
    // parameters that are functions, are left out: see `callables.ks`.
    pub fn own_params(self, s: Sources, row: RowId) -> (u32, u32) {
        match self.facts_of(row) {
            Some(facts) => return facts.own_params,
            None => {}
        }
        let at = self.spot(s, row)
        self.count_params(s.file(at.which), at, row)
    }

    fn count_params(self, file: File, at: Spot, row: RowId) -> (u32, u32) {
        let (from, count) = file.tree.inside(at.part, at.decl)
        var hidden = 0u32
        // Inside of the head of an impl are type arguments, and no parameters.
        for p in 0..if at.decl.kind == NodeKind.Impl { 0u32 } else { count } { if self.is_io(file, at.part, file.tree.node(at.part, file.tree.number(at.part, from + p)), row) { hidden += 1 } }
        (self.param_count(file, at.part, at.decl), hidden)
    }

    pub fn no_views(inout self) {
        if self.needs == State.Right { self.needs = State.NoViews }
    }

    fn view_in_field(self, ty: u32, base: usize, check_ptr: bool) -> u32 {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Param => {
                let arg = self.parts[checked base + item.b.to_usize()]
                if is_view(self.pool.item(arg).kind) { arg } else { NONE }
            }
            Kind.Ptr => {
                if !check_ptr { return NONE }
                let inside = self.view_in_field(item.a, base, true)
                if inside != NONE { return inside }
                if self.pool.item(item.a).kind == Kind.Fixed {
                    for i in base..self.parts.len() {
                        let arg = self.parts[checked i]
                        if is_view(self.pool.item(arg).kind) { return arg }
                    }
                }
                NONE
            }
            Kind.Array => self.view_in_field(item.a, base, check_ptr),
            Kind.Declared => {
                for i in 0..self.pool.list(item).len() {
                    let found = self.view_in_field(self.pool.list(item)[checked i], base, check_ptr)
                    if found != NONE { return found }
                }
                NONE
            }
            Kind.Tuple => {
                for i in 0..self.pool.list(item).len() {
                    let found = self.view_in_field(self.pool.list(item)[checked i], base, check_ptr)
                    if found != NONE { return found }
                }
                NONE
            }
            _ => NONE,
        }
    }

    // With a view as argument: a field of std that holds it (directly, via a pointer, or inside another container).
    pub fn check_std_fields(inout self, s: Sources, at: Place, id: u32, row: RowId, base: usize) -> Result[(), Fail] {
        let _ = self.ask(s, row)
        let r = self.decls.rows[checked row]
        let which = r.file
        let part = s.file(which).tree.parts[checked self.decls.part(row)]
        let decl = s.file(which).tree.declaration(part)
        let (from, count) = s.file(which).tree.inside(part, decl)
        let (lang, is_sc) = self.lang(s, row)
        let check_ptr = !is_sc && lang != names.MUT_ELEM && lang != names.SLICE_MUT_ITER && lang != names.MAP_ITER_MUT
        var next = 0usize
        for v in 0..count {
            let member = s.file(which).tree.node(part, s.file(which).tree.number(part, from + v))
            let fields = if decl.kind == NodeKind.Enum { s.file(which).tree.inside(part, member).1 } else { 1 }
            for _ in 0..fields {
                if next >= self.of(row).len() { return Err(Fail.Open) }
                let field_ty = self.of(row)[checked next]
                next += 1
                let arg = self.view_in_field(field_ty, base, check_ptr)
                if arg != NONE {
                    // One error for each type is enough.
                    if at.is_shown && !self.with_view.insert(row.with(arg)) { return Err(Fail.Reported) }
                    let _ = self.fail(s, at, if decl.kind == NodeKind.Enum { ErrorKind.InVariant } else { ErrorKind.InField }, id, member.a, row.n, arg)?
                }
            }
        }
        Ok(())
    }

    // Whether one of the arguments of the type only lends something.
    pub fn has_view_arg(inout self, s: Sources, ty: u32) -> Result[bool, Fail] {
        let item = self.pool.item(ty)
        if item.kind != Kind.Declared { return Ok(false) }
        for i in 0..self.pool.list(item).len() {
            if self.is_second_class(s, self.pool.list(item)[checked i])? { return Ok(true) }
        }
        Ok(false)
    }

    // The same checks as for a type that is written, for one that came from a signature with such an argument put in.
    pub fn check_made(inout self, s: Sources, at: Place, id: u32, ty: u32) -> Result[(), Fail] {
        let item = self.pool.item(ty)
        if item.kind != Kind.Declared && item.kind != Kind.Tuple { return Ok(()) }
        for i in 0..self.pool.list(item).len() { self.check_made(s, at, id, self.pool.list(item)[checked i])? }
        if !self.has_view_arg(s, ty)? { return Ok(()) }
        let base = self.parts.len()
        for i in 0..self.pool.list(item).len() { self.parts.push(self.pool.list(item)[checked i]) }
        let made = self.declared(s, at, id, item.row(), base)
        self.parts.truncate(base)
        let _ = made?
        Ok(())
    }
}

// Whether a parameter takes a function.
pub fn takes_fn(file: File, part: Part, id: u32) -> bool {
    let param = file.tree.node(part, id)
    !decls.is_self(param.kind) && param.kind != NodeKind.ComptimeParam && file.tree.node(part, param.b).kind == NodeKind.FnType
}
