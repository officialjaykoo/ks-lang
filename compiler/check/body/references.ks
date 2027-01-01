// `@reference(plain)`: a function that has to give the same results as another one. `ksc test` compares them with the same inputs, and
// `@reference_case(..)` adds some.

use base.errors.Code
use base.ids
use base.ids.NO_ROW
use base.ids.ROOT
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.attributes
use check.decl.decls
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Place
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.decl.heads.State
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types.Kind
use parse.files
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// One comparison, of the module that is run.
pub type Reference {
    pub fast: RowId,
    pub plain: RowId,
    pub tolerance: Option[f64],
    // The arguments of each case, one behind the other. For a list or slice first the number of its elements.
    pub cases: List[u32],
}

// The places in `TEXTS`, for the `number` of a `Wrong.Reference`.
comptime let NOT_FOUND: u32 = 0
comptime let GENERIC: u32 = 1
comptime let REQUIRES: u32 = 2
comptime let NO_TOLERANCE: u32 = 3
comptime let INOUT: u32 = 4
comptime let RESULT: u32 = 5
comptime let TYPE: u32 = 6
comptime let NO_LIST: u32 = 7
comptime let CASE_TYPE: u32 = 8
pub comptime let CASE_COUNT: u32 = 9
pub comptime let HEADS: u32 = 10

// `%n` is the function, `%u` the one that it is compared with or another type, and `%t` a type.
pub comptime let TEXTS: Array[(Code, Str), 11] = [
    (Code.E0006, "`@reference` target function `%u` not found"),
    (Code.E0006, "`@reference` target `%u` cannot be generic"),
    (Code.E0047, "`@reference` target `%u` cannot have `requires`"),
    (Code.E0006, "`@fast_math` function `%n` with `@reference` requires a tolerance (e.g. `@reference(%u, tol = 1e-12)`)"),
    (Code.E0006, "`@reference` on `%n` does not support `inout` parameters"),
    (Code.E0006, "`@reference` unsupported return type `%t`; return a numeric scalar or `List[T]`"),
    (Code.E0006, "`@reference` unsupported type `%t`; only numeric scalars (ints, f32, f64) and `List`/`Slice` of them are supported"),
    (Code.E0006, "`@reference_case` expects an array literal `[...]` for `%t` parameter"),
    (Code.E0006, "`@reference_case` argument type mismatch: expected `%t`, found `%u`"),
    (Code.E0006, "`@reference_case` on `%n` expects %k argument(s), got "),
    (Code.E0006, "`@reference` signature mismatch: "),
]

impl Heads {
    // Checks the attributes of all functions, when their heads are known.
    pub fn check_references(inout self, s: Sources, all: Names) {
        let first = if s.std.len() < self.decls.files.len() { self.decls.first_of_program(s.std.len()) } else { return }
        for id in ids.rows(first, self.decls.end()) {
            let row = self.decls.rows[checked id]
            if row.kind != NodeKind.Fn || row.owner != NO_ROW || row.flags & decls.WRONG != 0 { continue }
            let attribute = self.attribute(s, id, names.REFERENCE)
            if attribute == NONE { continue }
            let _ = self.check_reference(s, all, id, attribute)
        }
    }

    fn check_reference(inout self, s: Sources, all: Names, id: RowId, attribute: u32) -> Result[(), Fail] {
        let at = self.spot(s, id)
        let row = self.decls.rows[checked id]
        let place = Place(row: id, module: self.decls.module(row), part: at.part, is_shown: true, is_form: false)
        let node = s.file(at.which).tree.node(at.part, attribute)
        let name = attributes.first_name(s.file(at.which), at.part, attribute, all)
        var e = BodyError.new(Wrong.Reference, node.first, node.last)
        e.name = row.name
        e.other = name
        if self.ask(s, id) != State.Right { return Err(Fail.Reported) }
        let plain = self.find_fn(s, place, attribute, name, names.NO_NAME)?
        if plain == NO_ROW || self.decls.rows[checked plain].kind != NodeKind.Fn { return self.wrong_reference(place, attribute, e, NOT_FOUND) }
        let of = self.spot(s, plain)
        let params = s.file(of.which).tree.generics(of.part, of.decl).1 + self.value_params(s, plain) + self.fn_params(s, plain)
        if params > 0 { return self.wrong_reference(place, attribute, e, GENERIC) }
        if s.file(of.which).tree.number(of.part, of.decl.b + 2) != NONE { return self.wrong_reference(place, attribute, e, REQUIRES) }
        if self.ask(s, plain) != State.Right { return Err(Fail.Reported) }
        let count = self.of(id).len() - 1
        var is_same = self.of(id) == self.of(plain)
        if is_same { for p in 0..count { if kind_of(s, at, p) != kind_of(s, of, p) { is_same = false } } }
        if !is_same {
            // The text needs the rows.
            e.node = plain.n
            return self.wrong_reference(place, attribute, e, HEADS)
        }
        let tolerance = attributes.tolerance(s.file(at.which), at.part, node)
        if tolerance.is_none() && self.attribute(s, id, names.FAST_MATH) != NONE { return self.wrong_reference(place, attribute, e, NO_TOLERANCE) }
        for p in 1..count + 1 {
            if kind_of(s, at, p - 1) == NodeKind.InoutParam { return self.wrong_reference(place, attribute, e, INOUT) }
            e.ty = self.of(id)[checked p]
            if !self.is_compared(e.ty, true) { return self.wrong_reference(place, attribute, e, TYPE) }
        }
        e.ty = self.of(id)[checked 0]
        if !self.is_compared(e.ty, false) { return self.wrong_reference(place, attribute, e, if self.is_compared(e.ty, true) { RESULT } else { TYPE }) }
        var made = Reference(fast: id, plain: plain, tolerance: tolerance, cases: List.new())
        let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
        for a in 0..s.file(at.which).tree.number(at.part, root.b + 1) {
            let case = s.file(at.which).tree.number(at.part, root.b + 2 + a)
            if s.file(at.which).tree.node(at.part, case).a == names.REFERENCE_CASE { self.check_case(s, place, at, case, &made)? }
        }
        if place.module == ROOT { self.references.push(move made) }
        Ok(())
    }

    fn check_case(inout self, s: Sources, place: Place, at: Spot, id: u32, inout made: Reference) -> Result[(), Fail] {
        let node = s.file(at.which).tree.node(at.part, id)
        // The expressions are behind the words of other attributes, which it has none of.
        let count = s.file(at.which).tree.number(at.part, node.b + 1)
        var e = BodyError.new(Wrong.Reference, node.first, node.last)
        e.name = self.decls.rows[checked made.fast].name
        let wanted = self.of(made.fast).len().wrapping_to_u32() - 1
        if count != wanted {
            e.other = wanted
            e.node = count
            return self.wrong_reference(place, id, e, CASE_COUNT)
        }
        for k in 0..count {
            let ty = self.of(made.fast)[checked k.to_usize() + 1]
            let arg = s.file(at.which).tree.number(at.part, node.b + 2 + k)
            if check_exprs.is_number(ty) {
                made.cases.push(self.case_value(s, place, at, arg, ty)?)
                continue
            }
            let of = self.element_of(ty)
            let written = s.file(at.which).tree.node(at.part, arg)
            if written.kind != NodeKind.Array {
                e.first = written.first
                e.last = written.last
                e.ty = of
                return self.wrong_reference(place, arg, e, NO_LIST)
            }
            made.cases.push(written.b)
            for i in 0..written.b { made.cases.push(self.case_value(s, place, at, s.file(at.which).tree.number(at.part, written.a + i), of)?) }
        }
        Ok(())
    }

    fn case_value(inout self, s: Sources, place: Place, at: Spot, id: u32, want: u32) -> Result[u32, Fail] {
        let (ty, value) = self.evaluate(s, place, id, want)?
        if ty == want { return Ok(value) }
        let node = s.file(at.which).tree.node(at.part, id)
        var e = BodyError.new(Wrong.Reference, node.first, node.last)
        e.ty = want
        e.ty2 = ty
        self.wrong_reference(place, id, e, CASE_TYPE)
    }

    fn wrong_reference[T](inout self, place: Place, id: u32, e: BodyError, number: u32) -> Result[T, Fail] {
        var made = e
        made.number = number
        Err(self.fault(place, id, made))
    }

    // The type of the elements of a `Slice` or `List`.
    fn element_of(self, ty: u32) -> u32 {
        let item = self.pool.item(ty)
        if item.kind == Kind.Slice { item.a } else { self.pool.list(item)[checked 0] }
    }

    // Whether inputs of this type can be made, or results be compared.
    fn is_compared(self, ty: u32, is_param: bool) -> bool {
        if check_exprs.is_number(ty) { return true }
        let item = self.pool.item(ty)
        let is_list = item.kind == Kind.Declared && item.row() == self.decls.std_item(names.LIST)
        (is_list || (item.kind == Kind.Slice && is_param)) && check_exprs.is_number(self.element_of(ty))
    }

    // `(i64, inout f64) -> f64` of a function.
    pub fn push_signature(self, row: RowId, s: Sources, all: Names, inout text: String) {
        let at = self.spot(s, row)
        text.push('(')
        for i in 1..self.of(row).len() {
            if i > 1 { text.push_str(", ") }
            let kind = kind_of(s, at, i - 1)
            if kind == NodeKind.InoutParam { text.push_str("inout ") }
            if kind == NodeKind.MoveParam { text.push_str("move ") }
            self.push_type(self.of(row)[checked i], NO_ROW, s, all, &text)
        }
        text.push_str(") -> ")
        self.push_type(self.of(row)[checked 0], NO_ROW, s, all, &text)
    }
}

fn kind_of(s: Sources, at: Spot, p: usize) -> NodeKind {
    let first = s.file(at.which).tree.inside(at.part, at.decl).0
    s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, first + p.wrapping_to_u32())).kind
}
