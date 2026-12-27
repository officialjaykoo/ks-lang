// Types in the heads of declarations: type expressions, signatures, and the types of fields.
//
// A row has at most one result: of a function its result and parameters, of a `type` its fields, of an `enum` the
// fields of all variants, one behind the other, of an impl its `Self`, of a constant its type. It is made when something
// asks for it, with the parameters of the row as types. `replaced` puts arguments in. A type without parameters is also
// *made*, as in Rust: with all that its fields need, to find one that contains itself.
//
//     var heads = Heads.new(decls.enter(std, program))
//     heads.check(sources)              // what Rust checks without a use: all that has no type parameters
//     heads.ask(sources, row)           // `State`; the ids are in `heads.of(row)`
//
// A head ends at its first error, as in Rust, so what fails must be known exactly. Where a check is not there yet, the
// result is `Open`: maybe wrong, and nothing behind it is looked at. Errors in a head with type parameters are not
// recorded: whether and how Rust shows them depends on the uses in bodies.

use check.bounds
use check.copies
use check.decls
use check.decls.Decls
use check.decls.STD
use check.decls.Target
use base.errors.Applicability
use base.errors.Code
use base.errors.Report
use base.errors.TextEdit
use parse.files
use parse.files.File
use check.impls
use check.impls.Impls
use parse.lexer.Span
use parse.loader
use parse.loader.Program
use base.names
use base.names.Names
use parse.std_files.StdFile
use parse.tree
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part
use check.types
use check.types.Kind
use check.types.Pool

// All files, in the order of `Decls.files`.
pub type Sources {
    pub std: List[StdFile],
    pub program: Program,
}

impl Sources {
    pub fn file(self, which: usize) -> let File {
        if which < self.std.len() { self.std[which].file } else { self.program.modules[checked which - self.std.len()].file }
    }
}

@derive(Copy, Eq, Show)
pub enum State {
    New,
    Running,
    Right,
    // Right with arguments that are no views and hold none.
    NoViews,
    // Right as it is written, but not with all arguments.
    Needs,
    Open,
    Wrong,
}

@derive(Copy)
type HeadResult {
    state: State,
    // In `lists`.
    start: u32,
    count: u32,
}

// Why there is no type.
@derive(Copy, Eq)
pub enum Fail {
    // An error that is recorded, or follows from one.
    Reported,
    Open,
}

@derive(Copy, Eq, Show)
pub enum ErrorKind {
    UnknownType, // `other` is the qualifier
    UnknownTrait,
    UnknownModule,
    ParamArgs,
    MemberArgs,
    BuiltInArgs,
    Never,
    // `Slice` and `SliceMut` without one argument, and `Array`, `Simd` and `Mask` without two.
    OneArg,
    TwoArgs,
    // The first argument of one of these is a value.
    NoType,
    // A view in `Slice` or `Array`.
    ViewInView,
    ViewInArray,
    Length,
    Element,
    Lanes, // `ty` is the number
    Marks, // `other` are the marks
    ArgCount, // `other` is the row
    NoStdItem, // `other` is the module of std
    NoTypeIn, // `other` is the module
    NoTraitIn, // the same
    Private, // `other` is the row
    NoMember, // `ty` has no associated type `name`
    NoTrait, // `ty` lacks the trait `other`, which type parameter `name` asks for
    NoMarker, // the same for `Sendable` and `Sync`
    NotSendable, // `name` is `Mutex` or `RwLock`
    NoValue, // `ty` for `comptime` parameter `name`
    // About `T.Item` of `name`, with `other` for the rest in `assocs`.
    AssocNoTrait,
    AssocOther,
    // `@derive(Copy)`: part `name` has the type `ty`, or one that is called `other`, or the type has a `Drop`.
    NotCopy,
    PartNotCopy,
    CopyDrops,
    MemberCycle, // `name` of `ty` stands for itself
    NoBound, // `other` is the type parameter
    MissingUse, // `other` is the row
    NoFnIn, // `other` is the module
    // `other` is the row, and `name` its field or variant.
    InField,
    InVariant,
    InResult,
    // A type that contains itself: `ty` through `other`. With an `enum` in between, which can end it, or without.
    NoSize,
    NoEnd,
    Endless,
}

@derive(Copy)
type HeadError {
    // In a body, the first and last token of the statement that ends with it, or `NONE`; `HIDDEN` for one that is not shown.
    from: u32,
    to: u32,
    kind: ErrorKind,
    // Its part has the node, or it is about all of the row if that is `NONE`.
    row: u32,
    node: u32,
    name: u32,
    other: u32,
    ty: u32,
    // Where in `fixes` the types are that need `@derive(Copy)`, or `NONE`.
    fix: u32,
}

// The rest of an error about a bound of `T.Item`.
@derive(Copy)
type AssocError {
    // `Item`.
    name: u32,
    // The trait, or the type that the bound asks for and the one that has the associated type.
    wanted: u32,
    of: u32,
}

// Where a type is written.
@derive(Copy)
pub type Place {
    pub row: u32,
    pub module: u32,
    pub part: Part,
    // Whether errors are recorded.
    pub is_shown: bool,
    // Only what the names mean: no other check of the type, and nothing is made for it. For signatures that are compared.
    pub is_form: bool,
}

// What stands for the parameters in a type. A part that is not there has `NONE` for its row.
@derive(Copy)
pub type Subst {
    // Where the type is written: std does not see the impls of a program.
    pub module: u32,
    // The parameters of `row` are the arguments of the type `of`.
    pub row: u32,
    pub of: u32,
    // `Self` of the trait `of_trait` is `this`, whose impl of it is `imp`.
    pub of_trait: u32,
    pub this: u32,
    pub imp: u32,
    // The parameters of `method` are those of `other`.
    pub method: u32,
    pub other: u32,
}

// A row with its part. `which` is its file, for `Sources.file`.
@derive(Copy)
pub type Spot {
    pub which: usize,
    pub part: Part,
    pub decl: Node,
}

// A field of a `type`, or a variant of an `enum`.
@derive(Copy)
pub type Member {
    pub name: u32,
    pub number: u32,
    // The first of its fields in `of(row)`, and how many there are.
    pub first: u32,
    pub count: u32,
    pub is_pub: bool,
}

// The members of a row, once something asked for one.
@derive(Copy)
type Members {
    start: u32,
    count: u32,
    // The number of the first one that is private, or `NONE`.
    private: u32,
}

// What is known about a type: one entry for each id.
@derive(Copy, Eq, Show)
pub enum Answer {
    // Not asked yet, or the type is not known to be right.
    Unknown,
    Yes,
    No,
    // The types that the parameters in it stand for decide.
    Args,
}

// How far the check of a type without parameters is.
@derive(Copy, Eq)
enum Size {
    Unknown,
    // Its fields are being looked at.
    Making,
    // It is there, and what it contains is still to be looked at.
    Made,
    Right,
    // It contains itself, or a field is wrong.
    Broken,
}

pub type Heads {
    pub decls: Decls,
    pub pool: Pool,
    pub impls: Impls,
    // By the row of a trait and a type: whether the type has it. See `bounds.ks`.
    pub traits: Map[u64, bool],
    results: List[HeadResult],
    lists: List[u32],
    errors: List[HeadError],
    // By row, where each of them is in `members`, which has them in the order of the declaration.
    member_lists: Map[u32, Members],
    members: List[Member],
    // By row and name: the place in `members`.
    member_names: Map[u64, u32],
    assocs: List[AssocError],
    // Rows of types, behind their number.
    fixes: List[u32],
    // The names of types that may be wrong: that is not known, so neither is whether an error with one of them is shown.
    unsure: Set[u32],
    // The rows of std and the views in them that there is an error for.
    with_view: Set[u64],
    // A type whose arguments stand for the parameters of its declaration, or `NONE`.
    any: u32,
    // Types that are not whole yet: the arguments of the open ones.
    parts: List[u32],
    // The open row can be wrong with some arguments; `NoViews` or `Needs`, or else `Right`.
    needs: State,
    // How many types are not whole yet.
    open: usize,
    // Associated types that are read for a form.
    open_forms: usize,
    // The open row has parameters, or something that asked for it does: then no type is made for it.
    is_loose: bool,
    second_class: List[Answer],
    sizes: List[Size],
    drops: List[Answer],
    copies: List[Answer],
    // All types that have or had a size, in the order in which Rust makes them.
    made_types: List[u32],
    made_enums: List[u32],
}

comptime let HIDDEN: u32 = 0xFFFF_FFFE

// The most types that may be in each other, for one that contains itself with larger and larger arguments.
comptime let MOST_OPEN: usize = 32

fn state_of[T](r: Result[T, Fail]) -> State {
    match r {
        Ok(_) => State.Right,
        Err(Fail.Reported) => State.Wrong,
        Err(Fail.Open) => State.Open,
    }
}

comptime let RACE_HINT: Str = "use `move` captures of `Sendable` values for `thread_spawn`, or share via `Mutex[T]`, `RwLock[T]`, or `Atomic*` inside `thread_scope`/`task_group`"

// Only for the traits that no `impl` can give.
fn push_trait_hint(lang: u32, inout hint: String) {
    if lang == names.COPY {
        hint.push_str("a `type` or `enum` is `Copy` with `@derive(Copy)`, if all its parts are; pass a `Copy` value, or let the function take it by `move`")
    } else if lang == names.SIMD_ELEM {
        hint.push_str("only `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `f32` and `f64` are `SimdElem`")
    }
}

fn is_known(state: State) -> bool {
    state == State.Right || state == State.NoViews || state == State.Needs
}

fn is_size(kind: ErrorKind) -> bool {
    kind == ErrorKind.NoSize || kind == ErrorKind.NoEnd || kind == ErrorKind.Endless
}

// Of two parts, if one is enough.
fn either(a: Answer, b: Answer) -> Answer {
    if a == Answer.Yes || b == Answer.Yes { return Answer.Yes }
    if a == Answer.No { b } else { a }
}

// Of two parts, if both have to be.
fn both(a: Answer, b: Answer) -> Answer {
    if a == Answer.No || b == Answer.No { return Answer.No }
    if a == Answer.Yes { b } else { a }
}

pub fn is_type(kind: NodeKind) -> bool {
    kind == NodeKind.Type || kind == NodeKind.Enum
}

impl Heads {
    pub fn new(move decls: Decls) -> Heads {
        let count = decls.rows.len()
        Heads(
            decls: decls,
            pool: Pool.new(),
            impls: Impls.new(),
            traits: Map.new(),
            results: List[HeadResult].filled(count, HeadResult(state: State.New, start: 0, count: 0)),
            lists: List.new(),
            errors: List.new(),
            member_lists: Map.new(),
            members: List.new(),
            member_names: Map.new(),
            assocs: List.new(),
            fixes: List.new(),
            unsure: Set.new(),
            with_view: Set.new(),
            any: NONE,
            parts: List.new(),
            needs: State.Right,
            open: 0,
            open_forms: 0,
            is_loose: false,
            second_class: List.new(),
            sizes: List.new(),
            drops: List.new(),
            copies: List.new(),
            made_types: List.new(),
            made_enums: List.new(),
        )
    }

    pub fn state(self, row: u32) -> State {
        self.results[checked row.to_usize()].state
    }

    pub fn spot(self, s: Sources, id: u32) -> Spot {
        let which = self.decls.rows[checked id.to_usize()].file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        Spot(which: which, part: part, decl: s.file(which).tree.declaration(part))
    }

    // The ids of a result.
    pub fn of(self, row: u32) -> Slice[u32] {
        let r = self.results[checked row.to_usize()]
        self.lists[checked r.start.to_usize()..r.start.to_usize() + r.count.to_usize()]
    }

    // Checks the heads that Rust checks without a use, in its order.
    pub fn check(inout self, s: Sources) {
        let first = if s.std.len() < self.decls.files.len() { self.decls.files[checked s.std.len()].first } else { self.count() }
        for id in first..self.count() {
            let row = self.decls.rows[checked id.to_usize()]
            if row.kind == NodeKind.ComptimeLet && self.is_whole(s, id) && self.ask(s, id) == State.Wrong { self.decls.break_name(id) }
        }
        for id in first..self.count() {
            let row = self.decls.rows[checked id.to_usize()]
            let is_checked = row.owner == NONE && (is_type(row.kind) || row.kind == NodeKind.Fn || row.kind == NodeKind.ExternFn)
            if is_checked && self.is_whole(s, id) && self.is_alone(s, id) {
                if self.ask(s, id) == State.Wrong { self.decls.break_name(id) }
            }
            if row.kind == NodeKind.Impl { self.check_impl(s, id) }
            // Rust puts the derived impls behind the rest of a module.
            if id + 1 == self.count() || self.decls.rows[checked id.to_usize() + 1].file != row.file { self.check_derived(s, row.file) }
        }
        // Last, as in Rust, so that all wrong names are known.
        for id in first..self.count() {
            let row = self.decls.rows[checked id.to_usize()]
            if row.kind != NodeKind.Trait || row.flags & decls.WRONG != 0 { continue }
            for member in id + 1..id + 1 + self.spot(s, id).part.members {
                if self.decls.rows[checked member.to_usize()].kind != NodeKind.Fn { continue }
                if !self.is_whole(s, id) || !self.check_in_trait(s, member) { self.decls.mark(member, decls.OPEN) }
            }
        }
    }

    // The derived impls of a type that is wrong are wrong too, and hide the names in them.
    fn check_derived(inout self, s: Sources, file: u32) {
        let first = self.decls.files[checked file.to_usize()].first
        for id in first..self.count() {
            let row = self.decls.rows[checked id.to_usize()]
            if row.file != file { return }
            if !is_type(row.kind) || row.flags & decls.WRONG != 0 || !self.is_alone(s, id) { continue }
            let state = self.state(id)
            if state != State.Wrong && state != State.Open { continue }
            for name in names.EQ..names.COPYABLE + 1 {
                if !self.derives(s, id, name) && (name != names.COPYABLE || !self.derives(s, id, names.COPY)) { continue }
                let of = self.decls.item(STD, name)
                for member in of..of + 1 + self.spot(s, of).part.members {
                    let hidden = self.decls.rows[checked member.to_usize()].name
                    if state == State.Wrong { self.decls.hide(hidden) } else { let _ = self.unsure.insert(hidden) }
                }
            }
        }
    }

    // Checks the types in the head of a method of a trait, whatever `Self` and its type parameters are. `false` if something
    // is not checked yet. The result is not kept: that of `ask` also says what the arguments of a call have to be.
    fn check_in_trait(inout self, s: Sources, id: u32) -> bool {
        let at = self.spot(s, id)
        let place = Place(row: id, module: self.decls.module(self.decls.rows[checked id.to_usize()]), part: at.part, is_shown: true, is_form: false)
        let (errors, base) = (self.errors.len(), self.parts.len())
        self.needs = State.Right
        let made = self.trait_head(s, s.file(at.which), place, at)
        self.parts.truncate(base)
        let needs = self.needs
        self.needs = State.Right
        match made {
            Ok(_) => needs != State.Needs,
            Err(Fail.Open) => false,
            Err(Fail.Reported) => {
                if self.errors.len() == errors { return false }
                // Rust checks it with values, or with each type that a `Simd` can hold, and shows the first one.
                let ty = self.errors[checked errors].ty
                if ty == types.ERROR || !self.has_param(ty) || !self.has_samples(s, at) { return true }
                self.errors.truncate(errors)
                false
            }
        }
    }

    fn has_samples(self, s: Sources, at: Spot) -> bool {
        let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
        for g in 0..count {
            let generic = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
            if generic.kind == NodeKind.ComptimeGeneric { return true }
            if generic.kind != NodeKind.Generic { continue }
            for b in 0..s.file(at.which).tree.number(at.part, generic.b) {
                if s.file(at.which).tree.number(at.part, generic.b + 1 + b) == names.SIMD_ELEM { return true }
            }
        }
        false
    }

    fn trait_head(inout self, s: Sources, file: File, at: Place, spot: Spot) -> Result[u32, Fail] {
        let (from, generics) = file.tree.generics(at.part, spot.decl)
        // The bounds come first, up to a value whose type is wrong or has no samples.
        var has_values = true
        for g in 0..generics {
            let id = file.tree.number(at.part, from + g)
            let generic = file.tree.node(at.part, id)
            if generic.kind == NodeKind.AssocBound || !has_values { continue }
            if generic.kind == NodeKind.Generic {
                let _ = self.check_bounds(s, file, at, spot, id)?
                continue
            }
            if generic.b == NONE { continue }
            let quiet = Place(row: at.row, module: at.module, part: at.part, is_shown: false, is_form: false)
            match self.resolve(s, file, quiet, generic.b) {
                Ok(ty) => { has_values = self.has_sample(ty) }
                Err(Fail.Open) => return Err(Fail.Open),
                Err(Fail.Reported) => { has_values = false }
            }
        }
        for g in 0..generics {
            let generic = file.tree.node(at.part, file.tree.number(at.part, from + g))
            if generic.kind != NodeKind.ComptimeGeneric || generic.b == NONE { continue }
            let ty = self.resolve(s, file, at, generic.b)?
            // Rust does not know the other parameters there.
            if self.has_param(ty) { return Err(Fail.Open) }
        }
        if !has_values { return Ok(0) }
        for g in 0..generics {
            let generic = file.tree.node(at.part, file.tree.number(at.part, from + g))
            if generic.kind != NodeKind.AssocBound { continue }
            let ty = file.tree.number(at.part, generic.b + 1)
            if ty != NONE { let _ = self.resolve(s, file, at, ty)? }
        }
        let (params, count) = file.tree.inside(at.part, spot.decl)
        for p in 0..count {
            let param = file.tree.node(at.part, file.tree.number(at.part, params + p))
            if !decls.is_self(param.kind) && !self.is_io(file, at.part, param, at.row) { let _ = self.resolve(s, file, at, param.b)? }
        }
        let result = file.tree.number(at.part, spot.decl.b + 1)
        if result == NONE { return Ok(0) }
        let node = file.tree.node(at.part, result)
        if node.kind == NodeKind.NameType && node.a == names.NEVER && node.b == names.NO_NAME { Ok(0) } else { self.resolve(s, file, at, result) }
    }

    // Whether Rust has values of the type to check something with.
    fn has_sample(self, ty: u32) -> bool {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Fixed => ty >= types.BOOL && ty <= types.STR,
            Kind.Array => self.has_sample(item.a),
            Kind.Tuple => {
                for part in self.pool.list(item) { if !self.has_sample(part) { return false } }
                true
            }
            _ => false,
        }
    }

    // The bounds of a type parameter, and those of its associated types.
    fn check_bounds(inout self, s: Sources, file: File, at: Place, spot: Spot, id: u32) -> Result[u32, Fail] {
        let generic = file.tree.node(at.part, id)
        let (from, generics) = file.tree.generics(at.part, spot.decl)
        let count = file.tree.number(at.part, generic.b)
        for b in 0..count { let _ = self.find_trait(s, at, id, file.tree.number(at.part, generic.b + 1 + b), names.NO_NAME)? }
        for b in 0..count {
            let of = self.find_trait(s, at, id, file.tree.number(at.part, generic.b + 1 + b), names.NO_NAME)?
            for member in of + 1..of + 1 + self.spot(s, of).part.members {
                let m = self.decls.rows[checked member.to_usize()]
                if m.kind != NodeKind.AssocType { continue }
                for g in 0..generics {
                    let node = file.tree.number(at.part, from + g)
                    let bound = file.tree.node(at.part, node)
                    if bound.kind != NodeKind.AssocBound || bound.a != m.name || file.tree.number(at.part, bound.b) != generic.a { continue }
                    for i in 0..file.tree.number(at.part, bound.b + 2) {
                        let row = self.find_trait(s, at, node, file.tree.number(at.part, bound.b + 3 + i), names.NO_NAME)?
                        if self.lang(s, row).0 == names.SIMD_ELEM { return Err(Fail.Open) }
                    }
                }
            }
        }
        for g in 0..generics {
            let node = file.tree.number(at.part, from + g)
            let bound = file.tree.node(at.part, node)
            if bound.kind != NodeKind.AssocBound || file.tree.number(at.part, bound.b) != generic.a { continue }
            var is_known = false
            for b in 0..count {
                let of = self.find_trait(s, at, id, file.tree.number(at.part, generic.b + 1 + b), names.NO_NAME)?
                if self.assoc_of(of, bound.a) != NONE { is_known = true }
            }
            if !is_known { return self.fail(s, at, ErrorKind.NoBound, node, bound.a, generic.a, types.ERROR) }
        }
        Ok(0)
    }

    fn count(self) -> u32 {
        self.decls.rows.len().wrapping_to_u32()
    }

    // The methods of an impl without type parameters.
    fn check_impl(inout self, s: Sources, id: u32) {
        let row = self.decls.rows[checked id.to_usize()]
        let at = self.spot(s, id)
        if row.flags & (decls.WRONG | decls.LEFT_OUT) != 0 || s.file(at.which).tree.generics(at.part, at.decl).1 > 0 { return }
        if self.ask(s, id) != State.Right || !self.is_alone(s, id) { return }
        let ty = self.of(id)[checked 0]
        if self.pool.item(ty).kind == Kind.Declared && self.check_size(s, ty).is_err() { return }
        for member in id + 1..id + 1 + at.part.members {
            let m = self.decls.rows[checked member.to_usize()]
            if m.kind != NodeKind.Fn || m.flags & (decls.WRONG | decls.OPEN) != 0 || !self.is_alone(s, member) { continue }
            if self.are_right(s, id, id + 1 + at.part.members) { let _ = self.ask(s, member) }
        }
    }

    // Whether the associated types of an impl are right: Rust asks for them before each method.
    fn are_right(inout self, s: Sources, id: u32, end: u32) -> bool {
        if !self.is_of_trait(s, id + 1) { return true }
        for member in id + 1..end {
            if self.decls.rows[checked member.to_usize()].kind != NodeKind.AssocType { continue }
            let state = self.ask(s, member)
            if state == State.Wrong || state == State.Open { return false }
        }
        true
    }

    // Whether a row was not wrong before its types, and has only attributes whose checks could not fail before them.
    pub fn is_whole(self, s: Sources, id: u32) -> bool {
        self.decls.rows[checked id.to_usize()].flags & decls.WRONG == 0 && self.has_known_attributes(s, id)
    }

    pub fn has_known_attributes(self, s: Sources, id: u32) -> bool {
        let row = self.decls.rows[checked id.to_usize()]
        if self.decls.module(row) == STD { return true }
        let which = row.file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let root = s.file(which).tree.node(part, part.node_count - 1)
        if root.kind != NodeKind.Item { return true }
        for a in 0..s.file(which).tree.number(part, root.b + 1) {
            let attr = s.file(which).tree.node(part, s.file(which).tree.number(part, root.b + 2 + a))
            let args = s.file(which).tree.number(part, attr.b)
            let is_known = if attr.a == names.DERIVE {
                var all_known = is_type(row.kind)
                for k in 0..args {
                    let trait_name = argument(s.file(which), part, attr, k)
                    if trait_name < names.EQ || trait_name > names.COPY { all_known = false }
                }
                all_known
            } else if attr.a == names.SOA {
                // Without a field it is wrong.
                args == 0 && row.kind == NodeKind.Type && s.file(which).tree.inside(part, s.file(which).tree.declaration(part)).1 > 0
            } else {
                (attr.a == names.TEST || attr.a == names.COLD) && args == 0 && row.kind == NodeKind.Fn
            }
            if !is_known { return false }
        }
        true
    }

    pub fn has_attribute(self, s: Sources, id: u32, name: u32) -> bool {
        let at = self.spot(s, id)
        let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
        if root.kind != NodeKind.Item { return false }
        for a in 0..s.file(at.which).tree.number(at.part, root.b + 1) {
            if s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, root.b + 2 + a)).a == name { return true }
        }
        false
    }

    // Whether all types are there without a use: there are no parameters, also none for `io: Io`, a function or a value.
    pub fn is_alone(self, s: Sources, id: u32) -> bool {
        let row = self.decls.rows[checked id.to_usize()]
        let which = row.file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let decl = s.file(which).tree.declaration(part)
        if s.file(which).tree.generics(part, decl).1 > 0 { return false }
        if row.owner != NONE && !is_type(row.kind) && row.kind != NodeKind.Use && !self.is_alone(s, row.owner) { return false }
        if row.kind == NodeKind.Impl {
            // The target may have parameters that the impl leaves out.
            return !self.is_open_target(s, id)
        }
        if row.kind == NodeKind.Trait { return false }
        if row.kind != NodeKind.Fn { return true }
        let (at, count) = s.file(which).tree.inside(part, decl)
        for p in 0..count {
            let param = s.file(which).tree.node(part, s.file(which).tree.number(part, at + p))
            if param.kind == NodeKind.ComptimeParam || param.kind == NodeKind.ComptimeSelfParam { return false }
            if decls.is_self(param.kind) { continue }
            if s.file(which).tree.node(part, param.b).kind == NodeKind.FnType || self.is_io(s.file(which), part, param, id) { return false }
        }
        true
    }

    fn is_open_target(self, s: Sources, id: u32) -> bool {
        let of = self.of(id)
        if of.len() == 0 { return true }
        let item = self.pool.item(of[0])
        if item.kind != Kind.Declared { return item.kind != Kind.Fixed }
        let target = self.decls.rows[checked item.a.to_usize()]
        let which = target.file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(item.a)]
        s.file(which).tree.generics(part, s.file(which).tree.declaration(part)).1 > 0
    }

    // `io: Io`, which stands for a type parameter with the bound `Io`, unless the name is something else there.
    pub fn is_io(self, file: File, part: Part, param: Node, id: u32) -> bool {
        if param.kind == NodeKind.ComptimeParam || decls.is_self(param.kind) { return false }
        let ty = file.tree.node(part, param.b)
        if ty.kind != NodeKind.NameType || ty.a != names.IO || ty.b != names.NO_NAME || self.param_of(file, id, names.IO).0 != NONE { return false }
        let row = self.decls.rows[checked id.to_usize()]
        let module = self.decls.module(row)
        if module == STD { return true }
        var other = self.decls.first(module, names.IO)
        while other != NONE {
            let kind = self.decls.rows[checked other.to_usize()].kind
            if is_type(kind) || kind == NodeKind.Trait || kind == NodeKind.Use { return false }
            other = self.decls.next_same(other)
        }
        true
    }

    // Nothing is said about a type and what has it in it.
    pub fn leave_open(inout self, id: u32) {
        self.results[checked id.to_usize()].state = State.Open
        let _ = self.unsure.insert(self.decls.rows[checked id.to_usize()].name)
    }

    fn members_of(inout self, s: Sources, row: u32) -> Members {
        match self.member_lists.get(row) {
            Some(known) => return known,
            None => {}
        }
        let at = self.spot(s, row)
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        let of = Members(start: self.members.len().wrapping_to_u32(), count: count, private: NONE)
        var made = of
        var first = 0u32
        for i in 0..count {
            let node = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + i))
            let is_pub = node.kind != NodeKind.FieldDef
            let fields = if node.kind == NodeKind.Variant { s.file(at.which).tree.number(at.part, node.b) } else { 1 }
            if !is_pub && made.private == NONE { made.private = i }
            let key = row.to_u64() << 32u64 | node.a.to_u64()
            if !self.member_names.has_key(key) { let _ = self.member_names.insert(key, of.start + i) }
            self.members.push(Member(name: node.a, number: i, first: first, count: fields, is_pub: is_pub))
            first += fields
        }
        let _ = self.member_lists.insert(row, made.copy())
        made
    }

    // The field of a `type` or the variant of an `enum` with this name.
    pub fn member_of(inout self, s: Sources, row: u32, name: u32) -> Option[Member] {
        let _ = self.members_of(s, row)
        let at = self.member_names.get(row.to_u64() << 32u64 | name.to_u64())?
        Some(self.members[checked at.to_usize()])
    }

    // All of them, in the order of the declaration.
    pub fn member_at(inout self, s: Sources, row: u32, number: u32) -> Member {
        self.members[checked (self.members_of(s, row).start + number).to_usize()]
    }

    pub fn member_count(inout self, s: Sources, row: u32) -> u32 {
        self.members_of(s, row).count
    }

    // The number of the first private field of a `type`, or `NONE`.
    pub fn first_private(inout self, s: Sources, row: u32) -> u32 {
        self.members_of(s, row).private
    }

    // The type of a row with these arguments, with all checks, as if it were written at the node `id`.
    pub fn with_types(inout self, s: Sources, at: Place, id: u32, row: u32, args: Slice[u32]) -> Result[u32, Fail] {
        let base = self.parts.len()
        for arg in args { self.parts.push(move arg) }
        let made = self.declared(s, at, id, row, base)
        self.parts.truncate(base)
        made
    }

    // The same for arguments that are written there: `count` nodes, whose numbers are at `from`.
    pub fn with_nodes(inout self, s: Sources, file: File, at: Place, id: u32, row: u32, from: u32, count: u32) -> Result[u32, Fail] {
        let base = self.parts.len()
        for i in 0..count {
            match self.argument(s, file, at, file.tree.number(at.part, from + i)) {
                Ok(arg) => self.parts.push(arg),
                Err(fail) => {
                    self.parts.truncate(base)
                    return Err(fail)
                }
            }
        }
        let made = self.declared(s, at, id, row, base)
        self.parts.truncate(base)
        made
    }

    // How many errors there are, for `end_errors`.
    pub fn error_count(self) -> usize {
        self.errors.len()
    }

    // The errors of a statement of `row` from `count` on: they end with it, from token `from` to `to`. They go away if it uses
    // something that failed before.
    pub fn end_errors(inout self, count: usize, row: u32, from: u32, to: u32, is_shown: bool) {
        for i in count..self.errors.len() {
            if self.errors[i].row != row || self.errors[i].from != NONE { continue }
            self.errors[i].from = if is_shown { from } else { HIDDEN }
            self.errors[i].to = to
        }
    }

    // Hides the errors at the node since there were `count`: one that the check of the body found there comes first.
    pub fn hide_errors(inout self, count: usize, row: u32, node: u32) {
        for i in count..self.errors.len() { if self.errors[i].row == row && self.errors[i].node == node { self.errors[i].from = HIDDEN } }
    }

    // The type at a node in the declaration of `any`, whose arguments stand for the parameters. Errors at the node are not
    // shown, and those at the declarations of other types are.
    pub fn with_args(inout self, s: Sources, file: File, at: Place, id: u32, any: u32) -> Result[u32, Fail] {
        // It may contain itself, with its own parameters.
        if self.has_args(any) { let _ = self.ask_row(s, at.row) }
        let quiet = Place(row: at.row, module: at.module, part: at.part, is_shown: false, is_form: false)
        let (needs, base) = (self.needs, self.parts.len())
        self.any = any
        let made = self.resolve(s, file, quiet, id)
        self.any = NONE
        self.needs = needs
        self.parts.truncate(base)
        made
    }

    fn has_args(self, ty: u32) -> bool {
        self.pool.list(self.pool.item(ty)).len() > 0
    }

    // The name and qualifier of a type at a node, if it is one with a name.
    pub fn name_of(self, file: File, part: Part, id: u32) -> Option[(u32, u32)] {
        let node = file.tree.node(part, id)
        if node.kind == NodeKind.NameType { return Some((node.a, node.b)) }
        if node.kind == NodeKind.AppType { Some((node.a, file.tree.number(part, node.b))) } else { None }
    }

    // The result of a row, made now if it is not there. A type without parameters is checked for its size too.
    pub fn ask(inout self, s: Sources, id: u32) -> State {
        let row = self.decls.rows[checked id.to_usize()]
        let is_whole = is_type(row.kind) && self.decls.module(row) != STD && self.open == 0 && !self.is_loose && self.is_alone(s, id)
        if !is_whole { return self.ask_row(s, id) }
        let known = self.state(id)
        if known != State.New && known != State.Right && known != State.Wrong { return known }
        self.pool.start()
        let ty = self.pool.end(Kind.Declared, id)
        if self.size_of(ty) != Size.Unknown { return known }
        let size = state_of(self.check_size(s, ty))
        if size == State.Open && self.state(id) == State.Right { self.results[checked id.to_usize()].state = State.Open }
        self.state(id)
    }

    fn ask_row(inout self, s: Sources, id: u32) -> State {
        let known = self.state(id)
        if known != State.New { return known }
        let row = self.decls.rows[checked id.to_usize()]
        let which = row.file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let decl = s.file(which).tree.declaration(part)
        let module = self.decls.module(row)
        let is_shown = module != STD && (row.kind == NodeKind.Impl || row.kind == NodeKind.ComptimeLet || self.is_alone(s, id))
        let at = Place(row: id, module: module, part: part, is_shown: is_shown, is_form: false)
        self.results[checked id.to_usize()].state = State.Running
        let (base, needs, is_loose) = (self.parts.len(), self.needs, self.is_loose)
        self.needs = State.Right
        if row.kind != NodeKind.Impl && !self.is_alone(s, id) { self.is_loose = true }
        let made = match row.kind {
            NodeKind.Fn => self.signature(s, s.file(which), at, decl),
            NodeKind.ExternFn => self.c_signature(s, s.file(which), at, decl),
            NodeKind.Type => self.fields(s, s.file(which), at, decl),
            NodeKind.Enum => self.variants(s, s.file(which), at, decl),
            NodeKind.Impl => self.target(s, s.file(which), at, decl),
            NodeKind.ComptimeLet => self.constant(s, s.file(which), at, decl),
            NodeKind.AssocType => self.assoc_type(s, s.file(which), at, decl),
            _ => Err(Fail.Open),
        }
        self.is_loose = is_loose
        var state = state_of(made)
        if state == State.Right { state = self.needs }
        self.needs = needs
        let start = self.lists.len()
        for i in base..self.parts.len() { self.lists.push(self.parts[checked i]) }
        let count = self.lists.len() - start
        self.parts.truncate(base)
        self.results[checked id.to_usize()] = HeadResult(state: state, start: start.wrapping_to_u32(), count: count.wrapping_to_u32())
        state
    }

    pub fn fail(inout self, s: Sources, at: Place, kind: ErrorKind, node: u32, name: u32, other: u32, ty: u32) -> Result[u32, Fail] {
        if at.is_shown {
            let e = HeadError(from: NONE, to: NONE, kind: kind, row: at.row, node: node, name: name, other: other, ty: ty, fix: NONE)
            if !self.unsure.is_empty() && self.mentions(e, fn(n: u32) -> bool => self.unsure.contains(n)) { return Err(Fail.Open) }
            if self.mentions(e, fn(n: u32) -> bool => self.decls.is_broken(n)) { return Err(Fail.Reported) }
            let bound = if kind == ErrorKind.NoTrait { self.decls.rows[checked other.to_usize()].name } else { NONE }
            var fix = NONE
            if kind == ErrorKind.NotCopy || ((bound == names.COPY || bound == names.COPYABLE) && self.lang(s, other).0 == bound) {
                fix = self.copy_fix(s, at.module, ty)?
            }
            self.errors.push(HeadError(from: NONE, to: NONE, kind: kind, row: at.row, node: node, name: name, other: other, ty: ty, fix: fix))
        }
        Err(Fail.Reported)
    }

    // Which types of the program need `@derive(Copy)` so that `ty` is `Copy`, for `with_copy_fix`. `NONE` if that is not enough.
    pub fn copy_fix(inout self, s: Sources, module: u32, ty: u32) -> Result[u32, Fail] {
        let rows = copies.lacking(&self, s, module, ty)?
        if rows.is_empty() { return Ok(NONE) }
        let fix = self.fixes.len().wrapping_to_u32()
        self.fixes.push(rows.len().wrapping_to_u32())
        for row in rows { self.fixes.push(row) }
        Ok(fix)
    }

    // Whether the text of a type has the name of a declaration that is wrong.
    // Whether one of the names in the message is such a name.
    fn mentions(self, e: HeadError, is_one: fn(u32) -> bool) -> bool {
        if is_one(e.name) || (e.ty != types.ERROR && e.kind != ErrorKind.Lanes && self.has_name(e.ty, is_one)) { return true }
        match e.kind {
            ErrorKind.InField => is_one(self.decls.rows[checked e.other.to_usize()].name),
            ErrorKind.InVariant => is_one(self.decls.rows[checked e.other.to_usize()].name),
            ErrorKind.NoTrait => is_one(self.decls.rows[checked e.other.to_usize()].name),
            ErrorKind.NoMarker => is_one(self.decls.rows[checked e.other.to_usize()].name),
            ErrorKind.NotCopy => is_one(self.decls.rows[checked e.row.to_usize()].name),
            ErrorKind.PartNotCopy => is_one(e.other) || is_one(self.decls.rows[checked e.row.to_usize()].name),
            _ => false,
        }
    }

    pub fn names_broken(self, ty: u32) -> bool {
        self.has_name(ty, fn(name: u32) -> bool => self.decls.is_broken(name))
    }

    // Whether one of the names in the text of the type is such a name.
    fn has_name(self, ty: u32, is_one: fn(u32) -> bool) -> bool {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Fixed => {
                if ty == types.STR { return is_one(names.STR_TYPE) }
                ty >= types.BOOL && ty <= types.F64 && is_one(ty - types.BOOL + names.BOOL)
            }
            Kind.Slice => is_one(names.SLICE) || self.has_name(item.a, is_one),
            Kind.SliceMut => is_one(names.SLICE + 1) || self.has_name(item.a, is_one),
            Kind.Array => is_one(names.SLICE + 2) || self.has_name(item.a, is_one),
            Kind.Simd => is_one(names.SLICE + 3) || self.has_name(item.a, is_one),
            Kind.Mask => is_one(names.SLICE + 4) || self.has_name(item.a, is_one),
            Kind.Ptr => self.has_name(item.a, is_one),
            Kind.LetPlace => self.has_name(item.a, is_one),
            Kind.InoutPlace => self.has_name(item.a, is_one),
            Kind.Lent => self.has_name(item.a, is_one),
            Kind.Param => false,
            Kind.Member => self.has_name(item.a, is_one),
            Kind.CharValue => false,
            Kind.SmallInt => false,
            Kind.StrValue => false,
            _ => {
                if item.kind == Kind.Declared && is_one(self.decls.rows[checked item.a.to_usize()].name) { return true }
                if item.kind == Kind.BoxedFn && is_one(names.BOX) { return true }
                for part in self.pool.list(item) { if self.has_name(part, is_one) { return true } }
                false
            }
        }
    }

    // The result first, then the parameters.
    fn signature(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        let t = file.tree.inside(at.part, decl)
        let place = self.parts.len()
        self.parts.push(types.UNIT)
        var hidden = self.param_count(file, at.part, decl)
        for p in 0..t.1 {
            let param = file.tree.node(at.part, file.tree.number(at.part, t.0 + p))
            let ty = if decls.is_self(param.kind) {
                self.self_type(s, at)?
            } else if self.is_io(file, at.part, param, at.row) {
                hidden += 1
                self.pool.pair(Kind.Param, at.row, hidden - 1)
            } else {
                self.resolve(s, file, at, param.b)?
            }
            self.parts.push(ty)
        }
        let result = file.tree.number(at.part, decl.b + 1)
        if result == NONE { return Ok(0) }
        let node = file.tree.node(at.part, result)
        let is_never = node.kind == NodeKind.NameType && node.a == names.NEVER && node.b == names.NO_NAME
        var ty = if is_never { types.NEVER } else { self.resolve(s, file, at, result)? }
        if at.module != STD && !self.is_of_trait(s, at.row) && !self.is_returnable(s, ty)? { return self.fail(s, at, ErrorKind.InResult, NONE, decl.a, at.row, ty) }
        let flags = file.tree.number(at.part, decl.b)
        if flags & tree.LET_PLACE != 0 { ty = self.pool.of_type(Kind.LetPlace, ty) }
        if flags & tree.INOUT_PLACE != 0 { ty = self.pool.of_type(Kind.InoutPlace, ty) }
        self.parts[checked place] = ty
        Ok(0)
    }

    // Whether it is a member of a trait or of an impl of one.
    pub fn is_of_trait(self, s: Sources, id: u32) -> bool {
        let owner = self.decls.rows[checked id.to_usize()].owner
        if owner == NONE { return false }
        let above = self.spot(s, owner)
        above.decl.kind == NodeKind.Trait || (above.decl.kind == NodeKind.Impl && s.file(above.which).tree.number(above.part, above.decl.b + 1) != names.NO_NAME)
    }

    // The checks of C types come later. What could fail there ends the head.
    fn c_signature(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        let place = self.parts.len()
        self.parts.push(types.UNIT)
        let t = file.tree.inside(at.part, decl)
        for p in 0..t.1 {
            let param = file.tree.node(at.part, file.tree.number(at.part, t.0 + p))
            let ty = self.resolve(s, file, at, param.b)?
            if !self.is_c_type(ty) { return Err(Fail.Open) }
            self.parts.push(ty)
        }
        let result = file.tree.number(at.part, decl.b + 1)
        if result == NONE { return Ok(0) }
        let ty = self.resolve(s, file, at, result)?
        if ty != types.UNIT && !self.is_c_type(ty) { return Err(Fail.Open) }
        self.parts[checked place] = ty
        Ok(0)
    }

    fn is_c_type(self, ty: u32) -> bool {
        let kind = self.pool.item(ty).kind
        if kind == Kind.Ptr || kind == Kind.CFnType { return true }
        kind == Kind.Fixed && ty >= types.BOOL && ty <= types.F64 && ty != types.I128 && ty != types.U128
    }

    fn fields(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        let t = file.tree.inside(at.part, decl)
        for f in 0..t.1 {
            let id = file.tree.number(at.part, t.0 + f)
            let field = file.tree.node(at.part, id)
            let ty = self.resolve(s, file, at, field.b)?
            if is_view(self.pool.item(ty).kind) || (at.module != STD && self.is_second_class(s, ty)?) {
                return self.fail(s, at, ErrorKind.InField, id, field.a, at.row, ty)
            }
            self.parts.push(ty)
        }
        Ok(0)
    }

    fn variants(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        let t = file.tree.inside(at.part, decl)
        for v in 0..t.1 {
            let variant = file.tree.node(at.part, file.tree.number(at.part, t.0 + v))
            let inner = file.tree.inside(at.part, variant)
            for f in 0..inner.1 {
                let id = file.tree.number(at.part, inner.0 + f)
                let ty = self.resolve(s, file, at, file.tree.node(at.part, id).b)?
                if is_view(self.pool.item(ty).kind) { return self.fail(s, at, ErrorKind.InVariant, id, variant.a, at.row, ty) }
                self.parts.push(ty)
            }
        }
        Ok(0)
    }

    fn constant(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        let node = file.tree.number(at.part, decl.b)
        if node == NONE { return Err(Fail.Open) }
        let ty = self.resolve(s, file, at, node)?
        self.parts.push(ty)
        Ok(0)
    }

    fn assoc_type(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        if decl.b == NONE { return Err(Fail.Open) }
        let ty = self.resolve(s, file, at, decl.b)?
        self.parts.push(ty)
        Ok(0)
    }

    // The `Self` of an impl. Its errors come with the checks of impls.
    fn target(inout self, s: Sources, file: File, outer: Place, decl: Node) -> Result[u32, Fail] {
        let at = Place(row: outer.row, module: outer.module, part: outer.part, is_shown: false, is_form: false)
        let t = file.tree.inside(at.part, decl)
        let base = self.parts.len()
        for a in 0..t.1 {
            let arg = self.argument(s, file, at, file.tree.number(at.part, t.0 + a))?
            self.parts.push(arg)
        }
        let made = self.named(s, file, at, NONE, decl.a, file.tree.number(at.part, decl.b + 2), base)?
        self.parts.truncate(base)
        self.parts.push(made)
        Ok(0)
    }

    // The type arguments of a type parameter's owner: how many it has, without the bounds of associated types.
    pub fn param_count(self, file: File, part: Part, decl: Node) -> u32 {
        let (at, count) = file.tree.generics(part, decl)
        var found = 0u32
        for g in 0..count {
            if file.tree.node(part, file.tree.number(part, at + g)).kind != NodeKind.AssocBound { found += 1 }
        }
        found
    }

    fn self_type(inout self, s: Sources, at: Place) -> Result[u32, Fail] {
        let owner = self.decls.rows[checked at.row.to_usize()].owner
        if owner == NONE { return Err(Fail.Open) }
        if self.decls.rows[checked owner.to_usize()].kind == NodeKind.Trait { return Ok(self.pool.pair(Kind.Param, owner, types.SELF)) }
        let state = self.ask(s, owner)
        if !is_known(state) { return Err(Fail.Open) }
        if state == State.NoViews { self.no_views() } else if state == State.Needs { self.needs = State.Needs }
        let ty = self.of(owner)[checked 0]
        if at.module != STD && !at.is_form && !self.is_loose && self.open == 0 && self.pool.item(ty).kind == Kind.Declared && !self.has_param(ty) { self.check_size(s, ty)? }
        Ok(ty)
    }

    // The `Self` of an impl of a program, once it is known to cover the type with this head: with the parameters of the impl.
    pub fn set_self(inout self, id: u32, head: u32, count: u32) {
        var ty = if head == impls.SLICE || head == impls.SLICE_MUT { types.ERROR } else { impls.fixed_of(head) }
        if impls.is_row(head) {
            for i in 0..count {
                let param = self.pool.pair(Kind.Param, id, i)
                self.parts.push(param)
            }
            let base = self.parts.len() - count.to_usize()
            ty = self.ended(Kind.Declared, head, base)
        } else if ty == types.ERROR {
            let param = self.pool.pair(Kind.Param, id, 0)
            ty = self.pool.of_type(if head == impls.SLICE { Kind.Slice } else { Kind.SliceMut }, param)
        }
        self.results[checked id.to_usize()] = HeadResult(state: State.Right, start: self.lists.len().wrapping_to_u32(), count: 1)
        self.lists.push(ty)
    }

    // What a name stands for in this place without a lookup: a type parameter, `Self`, or an associated type of the trait or
    // of the impl it is in. Else `NONE`.
    fn known(inout self, s: Sources, file: File, at: Place, id: u32, name: u32) -> Result[u32, Fail] {
        let param = self.param(file, at, name)
        if param != NONE { return Ok(param) }
        let owner = self.decls.rows[checked at.row.to_usize()].owner
        if owner == NONE { return Ok(NONE) }
        if name == names.SELF_TYPE { return self.self_type(s, at) }
        if !self.is_of_trait(s, at.row) { return Ok(NONE) }
        let member = self.assoc_of(owner, name)
        if member == NONE { return Ok(NONE) }
        if self.decls.rows[checked owner.to_usize()].kind == NodeKind.Trait {
            let this = self.pool.pair(Kind.Param, owner, types.SELF)
            return Ok(self.pool.pair(Kind.Member, this, name))
        }
        // One associated type may name only those in front of it.
        if self.decls.rows[checked at.row.to_usize()].kind == NodeKind.AssocType && member >= at.row { return Ok(NONE) }
        if !at.is_form && self.state(member) == State.Running { return self.stands_for_itself(s, at, id, member) }
        self.value_of(s, member, at.is_form)
    }

    fn stands_for_itself(inout self, s: Sources, at: Place, id: u32, member: u32) -> Result[u32, Fail] {
        let row = self.decls.rows[checked member.to_usize()]
        if self.ask(s, row.owner) != State.Right { return Err(Fail.Open) }
        self.fail(s, at, ErrorKind.MemberCycle, id, row.name, NONE, self.of(row.owner)[checked 0])
    }

    // The associated type with this name in a trait or an impl of one, or `NONE`.
    fn assoc_of(self, owner: u32, name: u32) -> u32 {
        var link = self.impls.first(owner, name)
        while link != NONE {
            let row = self.impls.row(link)
            if self.decls.rows[checked row.to_usize()].kind == NodeKind.AssocType { return row }
            link = self.impls.next(link)
        }
        NONE
    }

    // The method with this name in a trait, or `NONE`.
    pub fn method_of(self, of: u32, name: u32) -> u32 {
        var link = self.impls.first(of, name)
        while link != NONE {
            let row = self.impls.row(link)
            if self.decls.rows[checked row.to_usize()].kind == NodeKind.Fn { return row }
            link = self.impls.next(link)
        }
        NONE
    }

    // The trait of an impl, or `NONE`.
    pub fn trait_of(inout self, s: Sources, id: u32) -> u32 {
        let at = self.spot(s, id)
        let name = s.file(at.which).tree.number(at.part, at.decl.b + 1)
        if name == names.NO_NAME { return NONE }
        let place = Place(row: id, module: self.decls.module(self.decls.rows[checked id.to_usize()]), part: at.part, is_shown: false, is_form: true)
        self.find_trait(s, place, NONE, name, s.file(at.which).tree.number(at.part, at.decl.b)).unwrap_or(NONE)
    }

    // The type that an associated type of an impl is.
    pub fn value_of(inout self, s: Sources, member: u32, is_form: bool) -> Result[u32, Fail] {
        if is_form {
            let at = self.spot(s, member)
            if at.decl.b == NONE { return Err(Fail.Open) }
            // It stands for itself.
            if self.open_forms > MOST_OPEN { return Err(Fail.Reported) }
            self.open_forms += 1
            let place = Place(row: member, module: self.decls.module(self.decls.rows[checked member.to_usize()]), part: at.part, is_shown: false, is_form: true)
            let found = self.resolve(s, s.file(at.which), place, at.decl.b)
            self.open_forms -= 1
            return found
        }
        let state = self.ask_row(s, member)
        if state == State.Wrong { return Err(if self.is_alone(s, member) { Fail.Reported } else { Fail.Open }) }
        if state == State.Open || state == State.Running { return Err(Fail.Open) }
        if state != State.Right && self.needs != State.Needs { self.needs = state }
        Ok(self.of(member)[checked 0])
    }

    // The type parameter with this name, of the row or the impl or trait it is in, or `NONE`.
    fn param(inout self, file: File, at: Place, name: u32) -> u32 {
        let (row, number) = self.param_of(file, at.row, name)
        if self.any != NONE && row != NONE && self.pool.item(self.any).a == row { return self.pool.list(self.pool.item(self.any))[checked number.to_usize()] }
        if row == NONE { NONE } else { self.pool.pair(Kind.Param, row, number) }
    }

    // The same as its row and number.
    fn param_of(self, file: File, id: u32, name: u32) -> (u32, u32) {
        var row = id
        while row != NONE {
            let part = file.tree.parts[checked self.decls.part(row)]
            let (from, count) = file.tree.generics(part, file.tree.declaration(part))
            var number = 0u32
            for g in 0..count {
                let generic = file.tree.node(part, file.tree.number(part, from + g))
                if generic.kind == NodeKind.AssocBound { continue }
                if generic.a == name { return (row, number) }
                number += 1
            }
            let kind = self.decls.rows[checked row.to_usize()].kind
            if kind != NodeKind.Fn && kind != NodeKind.AssocType { return (NONE, 0) }
            row = self.decls.rows[checked row.to_usize()].owner
        }
        (NONE, 0)
    }

    // The type that a node stands for.
    pub fn resolve(inout self, s: Sources, file: File, at: Place, id: u32) -> Result[u32, Fail] {
        let node = file.tree.node(at.part, id)
        let base = self.parts.len()
        match node.kind {
            NodeKind.UnitType => Ok(types.UNIT),
            NodeKind.PtrType => {
                let of = self.resolve(s, file, at, node.a)?
                Ok(self.pool.of_type(Kind.Ptr, of))
            }
            NodeKind.TupleType => {
                for i in 0..node.b {
                    let part = self.resolve(s, file, at, file.tree.number(at.part, node.a + i))?
                    self.parts.push(part)
                }
                Ok(self.ended(Kind.Tuple, 0, base))
            }
            NodeKind.FnType => self.function(s, file, at, node, Kind.FnType, base),
            NodeKind.CFnType => self.function(s, file, at, node, Kind.CFnType, base),
            NodeKind.NameType => {
                let of = self.known(s, file, at, id, if node.b == names.NO_NAME { node.a } else { node.b })?
                if of != NONE { return if node.b == names.NO_NAME { Ok(of) } else { self.member(s, file, at, id, of, node.a) } }
                self.named(s, file, at, id, node.a, node.b, base)
            }
            NodeKind.AppType => {
                let qualifier = file.tree.number(at.part, node.b)
                let count = file.tree.number(at.part, node.b + 1)
                let first = if qualifier == names.NO_NAME { node.a } else { qualifier }
                if self.known(s, file, at, id, first)? != NONE {
                    return self.fail(s, at, if qualifier == names.NO_NAME { ErrorKind.ParamArgs } else { ErrorKind.MemberArgs }, id, node.a, NONE, types.ERROR)
                }
                if qualifier == names.NO_NAME && (names.is_primitive(node.a) || node.a == names.STR_TYPE) {
                    return self.fail(s, at, ErrorKind.BuiltInArgs, id, node.a, NONE, types.ERROR)
                }
                if qualifier == names.NO_NAME && node.a == names.NEVER { return self.fail(s, at, ErrorKind.Never, id, node.a, NONE, types.ERROR) }
                if qualifier == names.NO_NAME && node.a >= names.SLICE && node.a <= names.STR_TYPE {
                    return self.built_in(s, file, at, id, node.a, node.b + 2, count)
                }
                if node.a == names.LENT && at.module == STD && count == 1 {
                    let of = self.resolve(s, file, at, file.tree.number(at.part, node.b + 2))?
                    return self.lent(s, of)
                }
                for a in 0..count {
                    let arg = self.argument(s, file, at, file.tree.number(at.part, node.b + 2 + a))?
                    self.parts.push(arg)
                }
                let made = self.named(s, file, at, id, node.a, qualifier, base)
                self.parts.truncate(base)
                made
            }
            _ => Err(Fail.Open),
        }
    }

    // `T.Item`. Of a type parameter it stays, unless a bound says which type it is.
    fn member(inout self, s: Sources, file: File, at: Place, id: u32, of: u32, name: u32) -> Result[u32, Fail] {
        let item = self.pool.item(of)
        if item.kind == Kind.Param || item.kind == Kind.Member {
            if at.is_form { return Ok(self.pool.pair(Kind.Member, of, name)) }
            let fixed = self.fixed_member(s, item, name)?
            if fixed != NONE { return Ok(fixed) }
            if !at.is_shown { self.needs = State.Needs }
            if at.is_shown && !self.any_bound(s, of, fn(row: u32) -> bool => self.assoc_of(row, name) != NONE) { return self.fail(s, at, ErrorKind.NoMember, id, name, NONE, of) }
            return Ok(self.pool.pair(Kind.Member, of, name))
        }
        let found = self.assoc_type_of(s, at, id, of, name)?
        if found == NONE { self.fail(s, at, ErrorKind.NoMember, id, name, NONE, of) } else { Ok(found) }
    }

    // The type that a bound like `I.Item = i64` gives to `T.Item`, or `NONE`.
    fn fixed_member(inout self, s: Sources, param: types.Item, name: u32) -> Result[u32, Fail] {
        if param.kind != Kind.Param || param.b == types.SELF { return Ok(NONE) }
        let at = self.spot(s, param.a)
        let id = self.generic(s.file(at.which), at, param.b)
        if id == NONE { return Ok(NONE) }
        let owner = s.file(at.which).tree.node(at.part, id).a
        let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
        for g in 0..count {
            let bound = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
            if bound.kind != NodeKind.AssocBound || bound.a != name || s.file(at.which).tree.number(at.part, bound.b) != owner { continue }
            let equals = s.file(at.which).tree.number(at.part, bound.b + 1)
            if equals == NONE { continue }
            // It may name itself.
            if self.open_forms > MOST_OPEN { return Err(Fail.Open) }
            self.open_forms += 1
            let place = Place(row: param.a, module: self.decls.module(self.decls.rows[checked param.a.to_usize()]), part: at.part, is_shown: false, is_form: false)
            let found = self.resolve(s, s.file(at.which), place, equals)
            self.open_forms -= 1
            // Its error is where it is written.
            return match found {
                Ok(ty) => Ok(ty),
                Err(_) => Err(Fail.Open),
            }
        }
        Ok(NONE)
    }

    // The associated type of a known type, from the impl that gives it, or `NONE`. Traits of the program come first, and std
    // knows only its own. Of several, it is that of the first impl.
    fn assoc_type_of(inout self, s: Sources, at: Place, id: u32, of: u32, name: u32) -> Result[u32, Fail] {
        let (module, is_form) = (at.module, at.is_form)
        let item = self.pool.item(of)
        let head = impls.head_of(item, if item.kind == Kind.Tuple { self.pool.list(item).len() } else { 0 })
        var (found, is_std) = (NONE, true)
        var link = if head == NONE { NONE } else { self.impls.first_of_traits(name) }
        while link != NONE {
            let row = self.decls.rows[checked self.impls.row(link).to_usize()]
            link = self.impls.next(link)
            if row.kind != NodeKind.AssocType { continue }
            let imp = self.impls.of_trait(row.owner, head)
            if imp == NONE { continue }
            let of_std = self.decls.module(row) == STD
            if (module == STD && !of_std) || (found != NONE && (of_std && !is_std || (of_std == is_std && imp > found))) { continue }
            found = imp
            is_std = of_std
        }
        if found == NONE { return Ok(NONE) }
        let member = self.assoc_of(found, name)
        if member == NONE { return Err(Fail.Open) }
        if !is_form && self.state(member) == State.Running { return self.stands_for_itself(s, at, id, member) }
        let needs = self.needs
        self.needs = State.Right
        let value = self.value_of(s, member, is_form)
        let of_value = self.needs
        self.needs = needs
        let ty = value?
        if of_value == State.Needs || (of_value == State.NoViews && !is_form && self.is_second_class(s, of)?) { return Err(Fail.Open) }
        self.put(s, ty, Subst(module: self.decls.module(self.decls.rows[checked found.to_usize()]), row: found, of: of, of_trait: NONE, this: NONE, imp: NONE, method: NONE, other: NONE))
    }

    // The type with the parts from `base` on, which go away.
    fn ended(inout self, kind: Kind, a: u32, base: usize) -> u32 {
        self.pool.start()
        for i in base..self.parts.len() { self.pool.push(self.parts[checked i]) }
        self.parts.truncate(base)
        self.pool.end(kind, a)
    }

    fn function(inout self, s: Sources, file: File, at: Place, node: Node, kind: Kind, base: usize) -> Result[u32, Fail] {
        let is_c = kind == Kind.CFnType
        // Otherwise only what takes the function knows if it can have marks.
        let marks = if at.is_form && !is_c { file.tree.number(at.part, node.a) } else { 0 }
        self.parts.push(types.UNIT)
        for i in 0..node.b {
            let param = self.resolve(s, file, at, file.tree.number(at.part, node.a + 2 + i))?
            if is_c && !at.is_form && !self.is_c_type(param) { return Err(Fail.Open) }
            self.parts.push(param)
        }
        let result = self.resolve(s, file, at, file.tree.number(at.part, node.a + 1))?
        if is_c && !at.is_form && result != types.UNIT && !self.is_c_type(result) { return Err(Fail.Open) }
        self.parts[checked base] = result
        Ok(self.ended(kind, marks, base))
    }

    // `Slice` to `Ptr`, which are no declarations, with arguments.
    fn built_in(inout self, s: Sources, file: File, at: Place, id: u32, name: u32, from: u32, count: u32) -> Result[u32, Fail] {
        let kind = BUILT_IN[checked (name - names.SLICE).to_usize()]
        let is_sized = kind == Kind.Array || kind == Kind.Simd || kind == Kind.Mask
        // `Ptr` is no name for a type: it is written `*T`.
        if kind == Kind.Ptr { return Err(Fail.Open) }
        let want = if is_sized { 2u32 } else { 1u32 }
        if count != want { return self.fail(s, at, if is_sized { ErrorKind.TwoArgs } else { ErrorKind.OneArg }, id, name, NONE, types.ERROR) }
        let first = file.tree.number(at.part, from)
        if at.is_form {
            let of = self.argument(s, file, at, first)?
            if !is_sized { return Ok(self.pool.of_type(kind, of)) }
            let len = self.argument(s, file, at, file.tree.number(at.part, from + 1))?
            return Ok(self.pool.sized(kind, of, len))
        }
        if !is_type_node(file.tree.node(at.part, first).kind) { return self.fail(s, at, ErrorKind.NoType, first, name, NONE, types.ERROR) }
        let of = self.resolve(s, file, at, first)?
        let has_view = is_view(self.pool.item(of).kind)
        if !is_sized {
            if has_view { return self.fail(s, at, ErrorKind.ViewInView, id, name, NONE, of) }
            if self.has_param(of) { self.no_views() }
            return Ok(self.pool.of_type(kind, of))
        }
        if kind == Kind.Array && has_view { return self.fail(s, at, ErrorKind.ViewInArray, id, name, NONE, of) }
        let len = self.length(s, file, at, file.tree.number(at.part, from + 1))?
        if self.has_param(of) || self.has_param(len) { if kind == Kind.Array { self.no_views() } else if !at.is_shown { self.needs = State.Needs } }
        if kind != Kind.Array {
            let is_element = of >= types.I8 && of <= types.F64 && of != types.I128 && of != types.ISIZE && of != types.U128 && of != types.USIZE
            // Only a bound makes a type parameter one. Those of other heads are checked with the uses.
            let is_wrong = if self.has_param(of) { at.is_shown && !self.has_bound(s, of, names.SIMD_ELEM) } else { !is_element }
            if is_wrong { return self.fail(s, at, ErrorKind.Element, id, name, NONE, of) }
            if !self.has_param(len) {
                let n = self.pool.int_bits(self.pool.item(len))
                if n < 2 || n > 64 || n & (n - 1) != 0 { return self.fail(s, at, ErrorKind.Lanes, id, name, NONE, len) }
            }
        }
        Ok(self.pool.sized(kind, of, len))
    }

    // Whether one of the bounds of a type parameter, or of `T.Item`, is such a trait. `Self` has that of the trait.
    pub fn any_bound(self, s: Sources, ty: u32, is_one: fn(u32) -> bool) -> bool {
        let item = self.pool.item(ty)
        let param = if item.kind == Kind.Member { self.pool.item(item.a) } else { item }
        if param.kind != Kind.Param { return false }
        if param.b == types.SELF { return item.kind == Kind.Param && is_one(param.a) }
        let at = self.spot(s, param.a)
        let module = self.decls.module(self.decls.rows[checked param.a.to_usize()])
        let id = self.generic(s.file(at.which), at, param.b)
        if id == NONE { return item.kind == Kind.Param && is_one(self.decls.std_item(names.IO)) }
        let generic = s.file(at.which).tree.node(at.part, id)
        if generic.kind != NodeKind.Generic { return false }
        if item.kind == Kind.Param { return self.any_of(s, at, module, generic.b, is_one) }
        let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
        for g in 0..count {
            let bound = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
            if bound.kind != NodeKind.AssocBound || bound.a != item.b || s.file(at.which).tree.number(at.part, bound.b) != generic.a { continue }
            if self.any_of(s, at, module, bound.b + 2, is_one) { return true }
        }
        false
    }

    // The same for a list of names in `extra`, behind their number.
    fn any_of(self, s: Sources, at: Spot, module: u32, from: u32, is_one: fn(u32) -> bool) -> bool {
        for b in 0..s.file(at.which).tree.number(at.part, from) {
            let row = self.look_up(module, s.file(at.which).tree.number(at.part, from + 1 + b), true).0
            if row != NONE && is_one(row) { return true }
        }
        false
    }

    // Whether a type is a parameter with a bound for this trait of std.
    fn has_bound(self, s: Sources, ty: u32, lang: u32) -> bool {
        self.any_bound(s, ty, fn(row: u32) -> bool => self.lang(s, row).0 == lang)
    }

    fn length(inout self, s: Sources, file: File, at: Place, id: u32) -> Result[u32, Fail] {
        let node = file.tree.node(at.part, id)
        if node.kind == NodeKind.ConstInt { return Ok(self.pool.int(types.USIZE, tree.join_u64(node.a, node.b).to_u128())) }
        // Expressions have to run.
        if !is_type_node(node.kind) { return Err(Fail.Open) }
        if node.kind == NodeKind.NameType {
            if node.b == names.NO_NAME {
                let param = self.param(file, at, node.a)
                if param != NONE { return Ok(param) }
            }
            let _ = self.find_constant(s, at, id, node.a, node.b)?
        }
        self.fail(s, at, ErrorKind.Length, id, node.a, NONE, types.ERROR)
    }

    // Fails if the name is a constant, whose value is not known yet, or if it is wrong.
    pub fn find_constant(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[u32, Fail] {
        var found = NONE
        if qualifier != names.NO_NAME {
            let module = self.module_of(s, at, id, name, qualifier)?
            if module == NONE { return Ok(0) }
            found = self.decls.item(module, name)
            if found == NONE || self.decls.rows[checked found.to_usize()].kind != NodeKind.ComptimeLet { return Ok(0) }
            if !self.is_visible(at, found) { return self.fail(s, at, ErrorKind.Private, id, name, found, types.ERROR) }
            return Err(Fail.Open)
        }
        found = self.decls.item(at.module, name)
        if found == NONE {
            match self.decls.used(at.module, name) {
                Target.Row(row) => { found = row }
                _ => {}
            }
        }
        if found != NONE && self.decls.rows[checked found.to_usize()].kind == NodeKind.ComptimeLet { Err(Fail.Open) } else { Ok(0) }
    }

    pub fn is_visible(self, at: Place, row: u32) -> bool {
        let r = self.decls.rows[checked row.to_usize()]
        r.flags & decls.PUB != 0 || self.decls.module(r) == at.module
    }

    // The module that `alias.name` looks into, or `NONE`.
    fn module_of(inout self, s: Sources, at: Place, id: u32, name: u32, alias: u32) -> Result[u32, Fail] {
        match self.decls.used(at.module, alias) {
            Target.Module(module) => Ok(module),
            Target.StdModule(module) => {
                let item = self.decls.std_item(name)
                if item != NONE && self.decls.std_name(item) == module { return Ok(STD) }
                self.fail(s, at, ErrorKind.NoStdItem, id, name, module, types.ERROR)
            }
            _ => Ok(NONE),
        }
    }

    // An argument of a declaration: a type, or a value.
    pub fn argument(inout self, s: Sources, file: File, at: Place, id: u32) -> Result[u32, Fail] {
        let node = file.tree.node(at.part, id)
        if node.kind == NodeKind.ConstInt { return Ok(self.pool.int(types.USIZE, tree.join_u64(node.a, node.b).to_u128())) }
        if !is_type_node(node.kind) { return Err(Fail.Open) }
        if node.kind == NodeKind.NameType && !(node.b == names.NO_NAME && self.param(file, at, node.a) != NONE) {
            let is_member = node.b != names.NO_NAME && (node.b == names.SELF_TYPE || self.param(file, at, node.b) != NONE)
            if !is_member { let _ = self.find_constant(s, at, id, node.a, node.b)? }
        }
        let ty = self.resolve(s, file, at, id)?
        let marks = if node.kind == NodeKind.FnType { file.tree.number(at.part, node.a) } else { 0 }
        // Only what takes the argument knows if it can have marks: until then they are in the type.
        if marks == 0 { return Ok(ty) }
        let list = self.parts.len()
        for part in self.pool.list(self.pool.item(ty)) { self.parts.push(part) }
        Ok(self.ended(Kind.FnType, marks, list))
    }

    // The type with this name, with the arguments from `base` on. For a type without a `[..]` there are none.
    fn named(inout self, s: Sources, file: File, at: Place, id: u32, name: u32, qualifier: u32, base: usize) -> Result[u32, Fail] {
        let count = self.parts.len() - base
        if qualifier == names.NO_NAME {
            if names.is_primitive(name) { return Ok(primitive(name)) }
            if name == names.STR_TYPE { return Ok(types.STR) }
            if name == names.NEVER { return self.fail(s, at, ErrorKind.Never, id, name, NONE, types.ERROR) }
            if name >= names.SLICE && name <= names.STR_TYPE {
                let kind = BUILT_IN[checked (name - names.SLICE).to_usize()]
                // The target of an impl.
                if count == 2 && (kind == Kind.Array || kind == Kind.Simd || kind == Kind.Mask) {
                    return Ok(self.pool.sized(kind, self.parts[checked base], self.parts[checked base + 1]))
                }
                if count == 1 && is_view(kind) { return Ok(self.pool.of_type(kind, self.parts[checked base])) }
                if kind == Kind.Ptr || id == NONE { return Err(Fail.Open) }
                return self.fail(s, at, if is_view(kind) { ErrorKind.OneArg } else { ErrorKind.TwoArgs }, id, name, NONE, types.ERROR)
            }
        }
        let row = self.find_type(s, at, id, name, qualifier)?
        // The marks of a function type are only for a box.
        var marks = 0u32
        for i in base..self.parts.len() {
            let item = self.pool.item(self.parts[checked i])
            if item.kind == Kind.FnType && item.a != 0 && marks == 0 { marks = item.a }
        }
        let lang = self.lang(s, row)
        if count == 1 && lang.0 == names.BOX && self.pool.item(self.parts[checked base]).kind == Kind.FnType {
            let list = self.parts.len()
            let of = self.pool.item(self.parts[checked base])
            for part in self.pool.list(of) { self.parts.push(part) }
            return Ok(self.ended(Kind.BoxedFn, marks, list))
        }
        if marks != 0 && !at.is_form { return self.fail(s, at, ErrorKind.Marks, id, name, marks, types.ERROR) }
        self.declared(s, at, id, row, base)
    }

    // The type or trait that a name means in a module: declared there, brought in, or of std. `false` if the file needs a
    // `use` line for it.
    pub fn look_up(self, module: u32, name: u32, is_trait: bool) -> (u32, bool) {
        let own = self.decls.item(module, name)
        if own != NONE && self.is_a(own, is_trait) { return (own, true) }
        match self.decls.used(module, name) {
            Target.Row(row) => { if self.is_a(row, is_trait) { return (row, true) } }
            _ => {}
        }
        let found = if module == STD { NONE } else { self.decls.std_item(name) }
        if found == NONE || !self.is_a(found, is_trait) { return (NONE, true) }
        if self.decls.std_name(found) == names.CORE { return (found, true) }
        let is_c = own != NONE && self.decls.rows[checked own.to_usize()].kind == NodeKind.ExternFn
        if is_c { (NONE, true) } else { (found, false) }
    }

    fn is_a(self, row: u32, is_trait: bool) -> bool {
        let kind = self.decls.rows[checked row.to_usize()].kind
        if is_trait { kind == NodeKind.Trait } else { is_type(kind) }
    }

    pub fn find_type(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[u32, Fail] {
        self.find(s, at, id, name, qualifier, false)
    }

    pub fn find_trait(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[u32, Fail] {
        self.find(s, at, id, name, qualifier, true)
    }

    fn find(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32, is_trait: bool) -> Result[u32, Fail] {
        if qualifier != names.NO_NAME {
            let module = self.module_of(s, at, id, name, qualifier)?
            if module == NONE {
                if is_trait { return self.fail(s, at, ErrorKind.UnknownModule, id, qualifier, NONE, types.ERROR) }
                // The text has both names.
                if self.decls.is_broken(qualifier) { return Err(Fail.Reported) }
                return self.fail(s, at, ErrorKind.UnknownType, id, name, qualifier, types.ERROR)
            }
            let found = self.decls.item(module, name)
            if found == NONE || !self.is_a(found, is_trait) {
                return self.fail(s, at, if is_trait { ErrorKind.NoTraitIn } else { ErrorKind.NoTypeIn }, id, name, module, types.ERROR)
            }
            return if self.is_visible(at, found) { Ok(found) } else { self.fail(s, at, ErrorKind.Private, id, name, found, types.ERROR) }
        }
        let (found, is_known) = self.look_up(at.module, name, is_trait)
        if !is_known { return self.fail(s, at, ErrorKind.MissingUse, id, name, found, types.ERROR) }
        if found != NONE { return Ok(found) }
        self.fail(s, at, if is_trait { ErrorKind.UnknownTrait } else { ErrorKind.UnknownType }, id, name, names.NO_NAME, types.ERROR)
    }

    // The type that a name in an expression means, or `NONE`: it can mean something else then.
    pub fn find_type_or_none(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[u32, Fail] {
        if qualifier != names.NO_NAME {
            return if self.module_of(s, at, id, name, qualifier)? == NONE { Ok(NONE) } else { self.find_type(s, at, id, name, qualifier) }
        }
        let (found, is_known) = self.look_up(at.module, name, false)
        if is_known { Ok(found) } else { self.fail(s, at, ErrorKind.MissingUse, id, name, found, types.ERROR) }
    }

    fn is_fn(self, row: u32) -> bool {
        row != NONE && (self.decls.rows[checked row.to_usize()].kind == NodeKind.Fn || self.decls.rows[checked row.to_usize()].kind == NodeKind.ExternFn)
    }

    // The function that the program declares and that a name means in a module, or `NONE`.
    pub fn own_fn(self, module: u32, name: u32) -> u32 {
        let own = self.decls.fn_item(module, name)
        if own != NONE { return own }
        match self.decls.used(module, name) {
            Target.Row(row) => if self.is_fn(row) { row } else { NONE },
            _ => NONE,
        }
    }

    // The function that a name in an expression means, or `NONE`.
    pub fn find_fn(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[u32, Fail] {
        if qualifier != names.NO_NAME {
            let module = self.module_of(s, at, id, name, qualifier)?
            if module == NONE { return Ok(NONE) }
            let found = self.decls.fn_item(module, name)
            if found == NONE { return self.fail(s, at, ErrorKind.NoFnIn, id, name, module, types.ERROR) }
            return if self.is_visible(at, found) { Ok(found) } else { self.fail(s, at, ErrorKind.Private, id, name, found, types.ERROR) }
        }
        let own = self.own_fn(at.module, name)
        if own != NONE || at.module == STD { return Ok(own) }
        let found = self.decls.std_item(name)
        if !self.is_fn(found) { return Ok(NONE) }
        if self.decls.std_name(found) == names.CORE { return Ok(found) }
        self.fail(s, at, ErrorKind.MissingUse, id, name, found, types.ERROR)
    }

    // The row of the type that an impl names. Its message has no module.
    pub fn find_target(inout self, s: Sources, at: Place, name: u32, qualifier: u32) -> Result[u32, Fail] {
        if qualifier != names.NO_NAME && self.module_of(s, at, NONE, name, qualifier)? == NONE {
            return self.fail(s, at, ErrorKind.UnknownType, NONE, name, names.NO_NAME, types.ERROR)
        }
        self.find_type(s, at, NONE, name, qualifier)
    }

    // What `@lang` says of a type of std: its name for the compiler, and whether it is second-class.
    pub fn lang(self, s: Sources, row: u32) -> (u32, bool) {
        let (at, attr) = self.lang_attribute(s, row)
        if attr == NONE { return (names.NO_NAME, false) }
        let node = s.file(at.which).tree.node(at.part, attr)
        (argument(s.file(at.which), at.part, node, 0), self.has_flag(s, row, names.SECOND_CLASS))
    }

    // The name of a trait of std, which is one that a type can derive or not. `NO_NAME` for those of the program.
    pub fn std_trait(self, row: u32) -> u32 {
        let of = self.decls.rows[checked row.to_usize()]
        if self.decls.module(of) == STD { of.name } else { names.NO_NAME }
    }

    pub fn has_flag(self, s: Sources, row: u32, name: u32) -> bool {
        let (at, attr) = self.lang_attribute(s, row)
        if attr == NONE { return false }
        let node = s.file(at.which).tree.node(at.part, attr)
        for k in 1..s.file(at.which).tree.number(at.part, node.b) { if argument(s.file(at.which), at.part, node, k) == name { return true } }
        false
    }

    fn lang_attribute(self, s: Sources, row: u32) -> (Spot, u32) {
        let at = self.spot(s, row)
        if self.decls.module(self.decls.rows[checked row.to_usize()]) != STD { return (at, NONE) }
        let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
        if root.kind != NodeKind.Item { return (at, NONE) }
        for a in 0..s.file(at.which).tree.number(at.part, root.b + 1) {
            let id = s.file(at.which).tree.number(at.part, root.b + 2 + a)
            if s.file(at.which).tree.node(at.part, id).a == names.LANG { return (at, id) }
        }
        (at, NONE)
    }

    // A `type` or `enum` with the arguments from `base` on.
    fn declared(inout self, s: Sources, at: Place, id: u32, row: u32, base: usize) -> Result[u32, Fail] {
        let r = self.decls.rows[checked row.to_usize()]
        let module = self.decls.module(r)
        let count = self.parts.len() - base
        if !at.is_form && !self.is_whole(s, row) { return Err(Fail.Open) }
        let which = r.file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(row)]
        let decl = s.file(which).tree.declaration(part)
        if count.wrapping_to_u32() != self.param_count(s.file(which), part, decl) {
            return self.fail(s, at, ErrorKind.ArgCount, id, r.name, row, self.pool.int(types.USIZE, count.to_u128()))
        }
        if at.is_form { return Ok(self.ended(Kind.Declared, row, base)) }
        let (from, generics) = s.file(which).tree.generics(part, decl)
        var number = base
        var (has_params, grows, has_second, has_bounds) = (false, false, false, false)
        for g in 0..generics {
            let generic = s.file(which).tree.node(part, s.file(which).tree.number(part, from + g))
            if generic.kind == NodeKind.AssocBound || (generic.kind == NodeKind.Generic && s.file(which).tree.number(part, generic.b) > 0) { has_bounds = true }
            if generic.kind == NodeKind.AssocBound { continue }
            let arg = self.parts[checked number]
            number += 1
            let is_param = self.pool.item(arg).kind == Kind.Param
            if generic.kind == NodeKind.ComptimeGeneric { has_bounds = true } else if is_value(self.pool.item(arg).kind) { return Err(Fail.Open) }
            if self.has_param(arg) {
                has_params = true
                if !is_param { grows = true }
                if at.is_shown && self.is_second_class(s, arg)? {
                    if module != STD { return Err(Fail.Open) }
                    has_second = true
                }
            } else if !is_value(self.pool.item(arg).kind) && self.is_second_class(s, arg)? {
                has_second = true
            }
        }
        if has_bounds {
            self.pool.start()
            for i in base..self.parts.len() { self.pool.push(self.parts[checked i]) }
            let ty = self.pool.end(Kind.Declared, row)
            if self.size_of(ty) == Size.Unknown { self.check_args(s, at, id, row, ty)? }
        }
        let lang = self.lang(s, row).0
        if lang == names.MUTEX || lang == names.RW_LOCK {
            let arg = self.parts[checked base]
            let is_sendable = bounds.implements(&self, s, self.decls.std_item(names.SENDABLE), arg)?
            if !is_sendable { self.lacks(s, at, ErrorKind.NotSendable, id, lang, NONE, arg)? }
        }
        if module == STD && has_second { self.check_std_fields(s, at, id, row, base)? }
        if module != STD && (has_params || self.is_loose) {
            if grows { self.no_views() }
            let state = self.ask_row(s, row)
            if state == State.Wrong { return Err(Fail.Reported) }
            if state == State.Open { return Err(Fail.Open) }
            if count > 0 && (state == State.Needs || has_second) {
                if !has_params { return Err(Fail.Open) }
                self.needs = State.Needs
            } else if count > 0 && (state == State.NoViews || state == State.Running) {
                // What a running one needs is found out for each type that is made.
                self.no_views()
            }
        } else if module != STD && has_second {
            return Err(Fail.Open)
        }
        self.pool.start()
        for i in base..self.parts.len() { self.pool.push(self.parts[checked i]) }
        let ty = self.pool.end(Kind.Declared, row)
        if has_params {
            if module == STD { self.no_views() }
        } else if self.size_of(ty) == Size.Broken {
            return Err(Fail.Reported)
        } else if !self.is_loose {
            if self.open == 0 { self.check_size(s, ty)? } else if self.size_of(ty) == Size.Unknown { self.make(s, ty)? }
        }
        Ok(ty)
    }

    // Whether the arguments of a type fulfil the bounds of its declaration, or of an impl for it.
    pub fn check_args(inout self, s: Sources, at: Place, id: u32, row: u32, ty: u32) -> Result[(), Fail] {
        let of = self.spot(s, row)
        let module = self.decls.module(self.decls.rows[checked row.to_usize()])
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
            for b in 0..s.file(of.which).tree.number(of.part, generic.b) {
                let (bound, is_there) = self.look_up(module, s.file(of.which).tree.number(of.part, generic.b + 1 + b), true)
                // Its error is at the declaration, wherever the type is used first.
                if bound == NONE || !is_there { return Err(Fail.Open) }
                if bounds.implements(&self, s, bound, arg)? { continue }
                let lang = self.lang(s, bound).0
                self.lacks(s, at, if lang == names.SENDABLE || lang == names.SYNC { ErrorKind.NoMarker } else { ErrorKind.NoTrait }, id, generic.a, bound, arg)?
            }
        }
        for g in 0..generics {
            let bound = s.file(of.which).tree.node(of.part, s.file(of.which).tree.number(of.part, from + g))
            if bound.kind == NodeKind.AssocBound { self.check_assoc_arg(s, at, id, row, ty, of, module, bound)? }
        }
        Ok(())
    }

    // The same where the type derives the trait: each parameter has to have it too.
    pub fn check_derive_args(inout self, s: Sources, at: Place, id: u32, of_trait: u32, ty: u32) -> Result[(), Fail] {
        let row = self.pool.item(ty).a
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
            if self.lang(s, of_trait).0 == names.ORD && !bounds.implements(&self, s, eq, arg)? { self.lacks(s, at, ErrorKind.NoTrait, id, generic.a, eq, arg)? }
            if !bounds.implements(&self, s, of_trait, arg)? { self.lacks(s, at, ErrorKind.NoTrait, id, generic.a, of_trait, arg)? }
        }
        Ok(())
    }

    // The same for one bound of an associated type, like `I.Item: Show` or `I.Item = i64`.
    fn check_assoc_arg(inout self, s: Sources, at: Place, id: u32, row: u32, ty: u32, of: Spot, module: u32, bound: Node) -> Result[(), Fail] {
        let owner_name = s.file(of.which).tree.number(of.part, bound.b)
        let owner = self.param_of(s.file(of.which), row, owner_name).1
        let arg = bounds.arg_of(self, ty, owner.to_usize())
        if arg == NONE { return Err(Fail.Open) }
        let there = Place(row: at.row, module: module, part: at.part, is_shown: at.is_shown, is_form: false)
        let found = self.member(s, s.file(of.which), there, id, arg, bound.a)?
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
            let made = self.put(s, wanted, Subst(module: module, row: row, of: ty, of_trait: NONE, this: NONE, imp: NONE, method: NONE, other: NONE))?
            if made != found { self.lacks_assoc(s, at, ErrorKind.AssocOther, id, owner_name, AssocError(name: bound.a, wanted: made, of: arg), found)? }
        }
        for b in 0..s.file(of.which).tree.number(of.part, bound.b + 2) {
            let (wanted, is_there) = self.look_up(module, s.file(of.which).tree.number(of.part, bound.b + 3 + b), true)
            if wanted == NONE || !is_there { return Err(Fail.Open) }
            if bounds.implements(&self, s, wanted, found)? { continue }
            self.lacks_assoc(s, at, ErrorKind.AssocNoTrait, id, owner_name, AssocError(name: bound.a, wanted: wanted, of: arg), found)?
        }
        Ok(())
    }

    // An argument does not fulfil a bound. One with a type parameter may do so where the head is used, if that is not the only
    // time it is checked.
    fn lacks(inout self, s: Sources, at: Place, kind: ErrorKind, id: u32, name: u32, other: u32, ty: u32) -> Result[(), Fail] {
        if !at.is_shown && self.has_param(ty) {
            self.needs = State.Needs
            return Ok(())
        }
        let _ = self.fail(s, at, kind, id, name, other, ty)?
        Ok(())
    }

    fn lacks_assoc(inout self, s: Sources, at: Place, kind: ErrorKind, id: u32, name: u32, rest: AssocError, ty: u32) -> Result[(), Fail] {
        let names_wrong = if kind == ErrorKind.AssocOther { self.names_broken(rest.wanted) || self.names_broken(rest.of) } else { self.decls.is_broken(self.decls.rows[checked rest.wanted.to_usize()].name) }
        if names_wrong { return Err(Fail.Reported) }
        self.assocs.push(rest.copy())
        self.lacks(s, at, kind, id, name, (self.assocs.len() - 1).wrapping_to_u32(), ty)
    }

    // Whether an argument is no value: also a type parameter that is none.
    fn is_type_arg(self, s: Sources, ty: u32) -> bool {
        let item = self.pool.item(ty)
        if item.kind != Kind.Param { return !is_value(item.kind) }
        if item.b == types.SELF { return true }
        let at = self.spot(s, item.a)
        let id = self.generic(s.file(at.which), at, item.b)
        id == NONE || s.file(at.which).tree.node(at.part, id).kind != NodeKind.ComptimeGeneric
    }

    fn no_views(inout self) {
        if self.needs == State.Right { self.needs = State.NoViews }
    }

    // With a view as argument: a field of std that is only a parameter then holds it.
    fn check_std_fields(inout self, s: Sources, at: Place, id: u32, row: u32, base: usize) -> Result[(), Fail] {
        let _ = self.ask(s, row)
        let r = self.decls.rows[checked row.to_usize()]
        let which = r.file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(row)]
        let decl = s.file(which).tree.declaration(part)
        let (from, count) = s.file(which).tree.inside(part, decl)
        var next = 0usize
        for v in 0..count {
            let member = s.file(which).tree.node(part, s.file(which).tree.number(part, from + v))
            let fields = if decl.kind == NodeKind.Enum { s.file(which).tree.inside(part, member).1 } else { 1 }
            for _ in 0..fields {
                if next >= self.of(row).len() { return Err(Fail.Open) }
                let item = self.pool.item(self.of(row)[checked next])
                next += 1
                if item.kind == Kind.Param {
                    let arg = self.parts[checked base + item.b.to_usize()]
                    if is_view(self.pool.item(arg).kind) {
                        // Rust says it once for each type, and then takes the type for one without variants or fields.
                        if at.is_shown && !self.with_view.insert(row.to_u64() << 32u64 | arg.to_u64()) { return Err(Fail.Open) }
                        let _ = self.fail(s, at, if decl.kind == NodeKind.Enum { ErrorKind.InVariant } else { ErrorKind.InField }, id, member.a, row, arg)?
                    }
                } else if item.kind != Kind.Ptr && item.kind != Kind.Fixed {
                    return Err(Fail.Open)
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
        let made = self.declared(s, at, id, item.a, base)
        self.parts.truncate(base)
        let _ = made?
        Ok(())
    }

    // Whether a type parameter is in the type.
    pub fn has_param(self, ty: u32) -> bool {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Param => true,
            Kind.Member => true,
            Kind.Fixed => false,
            Kind.CharValue => false,
            Kind.SmallInt => false,
            Kind.StrValue => false,
            Kind.Slice => self.has_param(item.a),
            Kind.SliceMut => self.has_param(item.a),
            Kind.Ptr => self.has_param(item.a),
            Kind.LetPlace => self.has_param(item.a),
            Kind.InoutPlace => self.has_param(item.a),
            Kind.Lent => self.has_param(item.a),
            Kind.Array => self.has_param(item.a) || self.has_param(item.b),
            Kind.Simd => self.has_param(item.a) || self.has_param(item.b),
            Kind.Mask => self.has_param(item.a) || self.has_param(item.b),
            _ => {
                for part in self.pool.list(item) { if self.has_param(part) { return true } }
                false
            }
        }
    }

    // The type with the arguments of `of`, a `Declared`, for the parameters of its row. `None` if that is not known yet.
    pub fn replaced(inout self, s: Sources, ty: u32, of: u32) -> Option[u32] {
        if !self.has_param(ty) { return Some(ty) }
        let row = self.pool.item(of).a
        let module = self.decls.module(self.decls.rows[checked row.to_usize()])
        self.put(s, ty, Subst(module: module, row: row, of: of, of_trait: NONE, this: NONE, imp: NONE, method: NONE, other: NONE)).ok()
    }

    // The type with something else for its parameters. An associated type of one is then looked up.
    pub fn put(inout self, s: Sources, ty: u32, by: Subst) -> Result[u32, Fail] {
        if !self.has_param(ty) { return Ok(ty) }
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Param => {
                if item.a == by.method { return Ok(self.pool.pair(Kind.Param, by.other, item.b)) }
                if item.a == by.of_trait && item.b == types.SELF { return Ok(by.this) }
                if item.a != by.row { return Ok(ty) }
                let of = self.pool.item(by.of)
                let number = item.b.to_usize()
                match of.kind {
                    Kind.Declared => {}
                    Kind.Tuple => {}
                    _ => return if number == 0 { Ok(of.a) } else if number == 1 && of.kind == Kind.Array { Ok(of.b) } else { Err(Fail.Open) },
                }
                let args = self.pool.list(of)
                if number < args.len() { Ok(args[number]) } else { Err(Fail.Open) }
            }
            Kind.Member => {
                let base = self.pool.item(item.a)
                if by.imp != NONE && base.kind == Kind.Param && base.a == by.of_trait && base.b == types.SELF {
                    let member = self.assoc_of(by.imp, item.b)
                    if member != NONE { return self.value_of(s, member, true) }
                }
                let of = self.put(s, item.a, by)?
                let kind = self.pool.item(of).kind
                if kind == Kind.Param || kind == Kind.Member {
                    let fixed = if by.imp == NONE { self.fixed_member(s, self.pool.item(of), item.b)? } else { NONE }
                    return Ok(if fixed != NONE { fixed } else { self.pool.pair(Kind.Member, of, item.b) })
                }
                let row = if by.row == NONE { by.imp } else { by.row }
                let place = Place(row: row, module: by.module, part: self.spot(s, row).part, is_shown: false, is_form: by.imp != NONE)
                let found = self.assoc_type_of(s, place, NONE, of, item.b)?
                if found == NONE { Err(Fail.Open) } else { Ok(found) }
            }
            Kind.Slice => self.put_one(s, item, by),
            Kind.SliceMut => self.put_one(s, item, by),
            Kind.Ptr => self.put_one(s, item, by),
            Kind.LetPlace => self.put_one(s, item, by),
            Kind.InoutPlace => self.put_one(s, item, by),
            Kind.Lent => {
                let of = self.put(s, item.a, by)?
                self.lent(s, of)
            }
            Kind.Array => self.put_sized(s, item, by),
            Kind.Simd => self.put_sized(s, item, by),
            Kind.Mask => self.put_sized(s, item, by),
            _ => {
                let base = self.parts.len()
                let count = self.pool.list(item).len()
                for i in 0..count {
                    let part = self.pool.list(item)[checked i]
                    match self.put(s, part, by) {
                        Ok(made) => self.parts.push(made),
                        Err(fail) => {
                            self.parts.truncate(base)
                            return Err(fail)
                        }
                    }
                }
                Ok(self.ended(item.kind, item.a, base))
            }
        }
    }

    // What an iterator over elements of the type gives.
    pub fn lent(inout self, s: Sources, of: u32) -> Result[u32, Fail] {
        match self.is_copy(s, of) {
            Answer.Yes => Ok(of),
            Answer.No => Ok(self.pool.of_type(Kind.LetPlace, of)),
            Answer.Args => Ok(self.pool.of_type(Kind.Lent, of)),
            Answer.Unknown => Err(Fail.Open),
        }
    }

    fn put_one(inout self, s: Sources, item: types.Item, by: Subst) -> Result[u32, Fail] {
        let a = self.put(s, item.a, by)?
        Ok(self.pool.of_type(item.kind, a))
    }

    fn put_sized(inout self, s: Sources, item: types.Item, by: Subst) -> Result[u32, Fail] {
        let a = self.put(s, item.a, by)?
        let b = self.put(s, item.b, by)?
        Ok(self.pool.sized(item.kind, a, b))
    }

    // `Slice`s and tuples of what can be returned, and all that is not second-class.
    fn is_returnable(inout self, s: Sources, ty: u32) -> Result[bool, Fail] {
        let item = self.pool.item(ty)
        if item.kind == Kind.Slice { return self.is_returnable(s, item.a) }
        if item.kind != Kind.Tuple { return Ok(!self.is_second_class(s, ty)?) }
        for i in 0..self.pool.list(item).len() {
            let part = self.pool.list(item)[checked i]
            if !self.is_returnable(s, part)? { return Ok(false) }
        }
        Ok(true)
    }

    // Whether a value of the type only lends something, so that it cannot be stored.
    pub fn is_second_class(inout self, s: Sources, ty: u32) -> Result[bool, Fail] {
        if self.pool.item(ty).kind == Kind.Fixed { return Ok(false) }
        while self.second_class.len() < self.pool.len() { self.second_class.push(Answer.Unknown) }
        match self.second_class[checked ty.to_usize()] {
            Answer.Yes => return Ok(true),
            Answer.No => return Ok(false),
            _ => {}
        }
        var seen = List[u32].new()
        let found = self.lends(s, ty, &seen)?
        // Types may be new since.
        while self.second_class.len() < self.pool.len() { self.second_class.push(Answer.Unknown) }
        self.second_class[checked ty.to_usize()] = if found { Answer.Yes } else { Answer.No }
        Ok(found)
    }

    fn lends(inout self, s: Sources, ty: u32, inout seen: List[u32]) -> Result[bool, Fail] {
        let item = self.pool.item(ty)
        if is_view(item.kind) || item.kind == Kind.FnType || item.kind == Kind.Closure || item.kind == Kind.LetPlace || item.kind == Kind.InoutPlace || item.kind == Kind.Lent {
            return Ok(true)
        }
        if item.kind == Kind.Array { return self.lends(s, item.a, &seen) }
        if item.kind != Kind.Tuple && item.kind != Kind.Declared { return Ok(false) }
        if item.kind == Kind.Declared {
            for known in seen { if known == ty { return Ok(false) } }
            // With larger arguments each time: that is an error of its own.
            if seen.len() > MOST_OPEN && self.count_same(seen[..], item.a) > MOST_OPEN { return Ok(false) }
            seen.push(ty)
            if self.lang(s, item.a).1 { return Ok(true) }
        }
        if item.kind == Kind.Tuple || self.decls.rows[checked item.a.to_usize()].kind == NodeKind.Type {
            for i in 0..self.pool.list(item).len() {
                let part = self.pool.list(item)[checked i]
                if !is_value(self.pool.item(part).kind) && self.lends(s, part, &seen)? { return Ok(true) }
            }
        }
        if item.kind == Kind.Tuple { return Ok(false) }
        let state = self.ask_row(s, item.a)
        // An open one looks at its fields itself, and says if one is. For Rust a wrong one has none.
        if state == State.Running || (state == State.Wrong && self.pool.list(item).len() == 0) { return Ok(false) }
        if state == State.Wrong || state == State.Open { return Err(Fail.Open) }
        for i in 0..self.of(item.a).len() {
            let field = self.of(item.a)[checked i]
            match self.replaced(s, field, ty) {
                Some(made) => { if self.lends(s, made, &seen)? { return Ok(true) } }
                None => return Err(Fail.Open),
            }
        }
        Ok(false)
    }

    fn count_same(self, list: Slice[u32], row: u32) -> usize {
        var found = 0usize
        for ty in list { if self.pool.item(ty).a == row { found += 1 } }
        found
    }

    // How many fields a type has, of all variants of an `enum`, once they are known. `field` has the type of one.
    pub fn fields_of(inout self, s: Sources, ty: u32) -> Result[usize, Fail] {
        let row = self.pool.item(ty).a
        let is_there = if self.has_param(ty) { is_known(self.ask_row(s, row)) } else { self.check_size(s, ty).is_ok() }
        if is_there { Ok(self.of(row).len()) } else { Err(Fail.Open) }
    }

    pub fn field(inout self, s: Sources, ty: u32, number: usize) -> Result[u32, Fail] {
        let field = self.of(self.pool.item(ty).a)[checked number]
        match self.replaced(s, field, ty) {
            Some(made) => Ok(made),
            None => Err(Fail.Open),
        }
    }

    // Whether the fields of a type in it are being made, so that nothing can be said about them.
    pub fn is_in_progress(self, ty: u32) -> bool {
        if self.open == 0 { return false }
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Array => self.is_in_progress(item.a),
            Kind.Tuple => {
                for part in self.pool.list(item) { if self.is_in_progress(part) { return true } }
                false
            }
            Kind.Declared => {
                if self.size_of(ty) == Size.Making { return true }
                for part in self.pool.list(item) { if self.is_in_progress(part) { return true } }
                false
            }
            _ => false,
        }
    }

    fn size_of(self, ty: u32) -> Size {
        let i = ty.to_usize()
        if i < self.sizes.len() { self.sizes[i] } else { Size.Unknown }
    }

    fn set_size(inout self, ty: u32, size: Size) {
        while self.sizes.len() < self.pool.len() { self.sizes.push(Size.Unknown) }
        self.sizes[checked ty.to_usize()] = size
    }

    // Makes a type without parameters, and all types that its fields need, if it is new. Then all new ones are checked: a
    // type that contains itself has no size. The order is that of Rust, as it decides which cycle is found first.
    fn check_size(inout self, s: Sources, ty: u32) -> Result[(), Fail] {
        match self.size_of(ty) {
            Size.Right => return Ok(()),
            Size.Broken => return Err(Fail.Reported),
            _ => {}
        }
        let (types, enums) = (self.made_types.len(), self.made_enums.len())
        let made = self.make(s, ty)
        if state_of(made) == State.Open {
            // They are new again.
            for i in types..self.made_types.len() { self.set_size(self.made_types[checked i], Size.Unknown) }
            for i in enums..self.made_enums.len() { self.set_size(self.made_enums[checked i], Size.Unknown) }
            self.made_types.truncate(types)
            self.made_enums.truncate(enums)
            return made
        }
        var found = false
        var path = List[u32].new()
        for i in types..self.made_types.len() {
            let start = self.made_types[checked i]
            if self.is_cycle_from(s, start, &path) { found = true }
        }
        for i in enums..self.made_enums.len() {
            let start = self.made_enums[checked i]
            if self.is_cycle_from(s, start, &path) { found = true }
        }
        if !found { return made }
        self.break_type(ty)
        // Rust forgets another error in the fields of this one.
        let row = self.pool.item(ty).a
        self.errors.retain(fn(e) => e.row != row || is_size(e.kind))
        Err(Fail.Reported)
    }

    fn is_cycle_from(inout self, s: Sources, start: u32, inout path: List[u32]) -> bool {
        path.clear()
        match self.find_cycle(s, start, &path) {
            Some(at) => {
                self.no_size(s, path[checked at..])
                true
            }
            None => false,
        }
    }

    // Nothing can have a value of the type.
    fn break_type(inout self, ty: u32) {
        self.set_size(ty, Size.Broken)
        let item = self.pool.item(ty)
        let is_whole = self.pool.list(item).len() == 0 && self.decls.module(self.decls.rows[checked item.a.to_usize()]) != STD
        if is_whole { self.results[checked item.a.to_usize()].state = State.Wrong }
    }

    // Makes a type and what its fields need. Rust does that when it comes to its name, before it looks at what is behind it.
    fn make(inout self, s: Sources, ty: u32) -> Result[(), Fail] {
        let item = self.pool.item(ty)
        let row = self.decls.rows[checked item.a.to_usize()]
        let is_std = self.decls.module(row) == STD
        if !is_std && self.open >= MOST_OPEN && self.count_recent(item.a, self.open + 1) > MOST_OPEN {
            if !self.decls.is_broken(row.name) {
                self.errors.push(HeadError(from: NONE, to: NONE, kind: ErrorKind.Endless, row: item.a, node: NONE, name: row.name, other: NONE, ty: types.ERROR, fix: NONE))
            }
            return Err(Fail.Reported)
        }
        if row.kind == NodeKind.Enum { self.made_enums.push(ty) } else { self.made_types.push(ty) }
        self.set_size(ty, Size.Making)
        self.open += 1
        let made = self.make_fields(s, ty, is_std)
        self.open -= 1
        self.set_size(ty, Size.Made)
        if state_of(made) == State.Wrong { self.break_type(ty) }
        made
    }

    fn make_fields(inout self, s: Sources, ty: u32, is_std: bool) -> Result[(), Fail] {
        let item = self.pool.item(ty)
        let state = self.ask_row(s, item.a)
        if state == State.Open || state == State.Running || (state == State.Needs && !is_std) { return Err(Fail.Open) }
        for i in 0..self.of(item.a).len() {
            let field = self.of(item.a)[checked i]
            match self.replaced(s, field, ty) {
                Some(made) => {
                    self.make_parts(s, made)?
                    // It was not known with the parameter in it.
                    if !is_std && made != field && self.is_second_class(s, made)? { return Err(Fail.Open) }
                }
                None => return Err(Fail.Open),
            }
        }
        if state == State.Wrong { Err(Fail.Reported) } else { Ok(()) }
    }

    // Makes what is written in a type, from the inside out.
    fn make_parts(inout self, s: Sources, ty: u32) -> Result[(), Fail] {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Slice => return self.make_parts(s, item.a),
            Kind.SliceMut => return self.make_parts(s, item.a),
            Kind.Ptr => return self.make_parts(s, item.a),
            Kind.Array => return self.make_parts(s, item.a),
            Kind.Tuple => {}
            Kind.CFnType => {}
            Kind.FnType => {}
            Kind.BoxedFn => {}
            Kind.Declared => {
                match self.size_of(ty) {
                    Size.Unknown => {}
                    Size.Broken => return Err(Fail.Reported),
                    _ => return Ok(()),
                }
            }
            _ => return Ok(()),
        }
        let count = self.pool.list(item).len()
        let is_function = item.kind != Kind.Tuple && item.kind != Kind.Declared
        for i in 0..count {
            // The result of a function is in front, but Rust makes it last.
            let at = if is_function { (i + 1) % count } else { i }
            let part = self.pool.list(item)[checked at]
            self.make_parts(s, part)?
        }
        if item.kind == Kind.Declared { self.make(s, ty) } else { Ok(()) }
    }

    // How many of the last `open` types come from the row.
    fn count_recent(self, row: u32, open: usize) -> usize {
        var found = 0usize
        for ty in self.made_types.iter().rev().take(open) { if self.pool.item(ty).a == row { found += 1 } }
        for ty in self.made_enums.iter().rev().take(open) { if self.pool.item(ty).a == row { found += 1 } }
        found
    }

    // Where in `path` the types start that contain each other, if it leads to some. Then it ends with the last one.
    fn find_cycle(inout self, s: Sources, ty: u32, inout path: List[u32]) -> Option[usize] {
        for (i, open) in path.iter().enumerate() { if open == ty { return Some(i) } }
        if self.size_of(ty) != Size.Made { return None }
        self.set_size(ty, Size.Right)
        path.push(ty)
        let row = self.pool.item(ty).a
        for i in 0..self.of(row).len() {
            let field = self.of(row)[checked i]
            match self.replaced(s, field, ty) {
                Some(made) => {
                    let found = self.find_cycle_in(s, made, &path)
                    if found.is_some() { return found }
                }
                None => {}
            }
        }
        let _ = path.pop()
        None
    }

    // In the values that are in a value of the type, and not behind a pointer.
    fn find_cycle_in(inout self, s: Sources, ty: u32, inout path: List[u32]) -> Option[usize] {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Array => self.find_cycle_in(s, item.a, &path),
            Kind.Declared => self.find_cycle(s, ty, &path),
            Kind.Tuple => {
                for i in 0..self.pool.list(item).len() {
                    let part = self.pool.list(item)[checked i]
                    let found = self.find_cycle_in(s, part, &path)
                    if found.is_some() { return found }
                }
                None
            }
            _ => None,
        }
    }

    // The error for types that contain each other, at the one that is declared first; best at one without arguments.
    fn no_size(inout self, s: Sources, cycle: Slice[u32]) {
        let count = cycle.len()
        var (first, best) = (0usize, 1u64 << 63u64)
        var has_end = false
        for (i, ty) in cycle.iter().enumerate() {
            let item = self.pool.item(ty)
            if self.decls.rows[checked item.a.to_usize()].kind == NodeKind.Enum { has_end = true }
            var key = item.a.to_u64()
            if self.pool.list(item).len() > 0 { key |= 1u64 << 32u64 }
            if self.is_std(ty) || key >= best { continue }
            first = i
            best = key
        }
        let from = cycle[checked first]
        let next = cycle[checked (first + 1) % count]
        var other = from
        for i in 1..count {
            let ty = cycle[checked (first + i) % count]
            if other == from && !self.is_std(ty) { other = ty }
        }
        for ty in cycle { self.break_type(ty) }
        if self.names_broken(from) || self.names_broken(other) { return }
        let row = self.pool.item(from).a
        let node = self.field_with(s, from, next)
        let name = self.decls.rows[checked row.to_usize()].name
        self.errors.push(HeadError(from: NONE, to: NONE, kind: if has_end { ErrorKind.NoSize } else { ErrorKind.NoEnd }, row: row, node: node, name: name, other: other, ty: from, fix: NONE))
    }

    fn is_std(self, ty: u32) -> bool {
        self.decls.module(self.decls.rows[checked self.pool.item(ty).a.to_usize()]) == STD
    }

    // The node of the first field of `of` with a value of type `ty` in it.
    fn field_with(inout self, s: Sources, of: u32, ty: u32) -> u32 {
        let id = self.pool.item(of).a
        let row = self.decls.rows[checked id.to_usize()]
        let which = row.file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let (from, count) = s.file(which).tree.inside(part, s.file(which).tree.declaration(part))
        var next = 0usize
        for v in 0..count {
            let member = s.file(which).tree.number(part, from + v)
            let (at, fields) = if row.kind == NodeKind.Enum { s.file(which).tree.inside(part, s.file(which).tree.node(part, member)) } else { (from + v, 1) }
            for f in 0..fields {
                let field = self.of(id)[checked next]
                next += 1
                match self.replaced(s, field, of) {
                    Some(made) => { if self.has_inside(made, ty) { return s.file(which).tree.number(part, at + f) } }
                    None => {}
                }
            }
        }
        NONE
    }

    fn has_inside(self, ty: u32, part: u32) -> bool {
        let item = self.pool.item(ty)
        if ty == part { return true }
        if item.kind == Kind.Array { return self.has_inside(item.a, part) }
        if item.kind == Kind.Tuple { for of in self.pool.list(item) { if self.has_inside(of, part) { return true } } }
        false
    }

    // Whether something happens when a value of the type goes away.
    pub fn needs_drop(inout self, s: Sources, ty: u32) -> Answer {
        let i = ty.to_usize()
        while self.drops.len() < self.pool.len() { self.drops.push(Answer.Unknown) }
        if self.drops[checked i] != Answer.Unknown { return self.drops[checked i] }
        let item = self.pool.item(ty)
        let found = match item.kind {
            Kind.BoxedFn => Answer.Yes,
            Kind.Param => self.param_drop(s, ty),
            Kind.Member => self.param_drop(s, ty),
            // What a closure holds is known with its body.
            Kind.Closure => return Answer.Unknown,
            Kind.Array => {
                let of = self.needs_drop(s, item.a)
                if self.pool.item(item.b).kind == Kind.Param {
                    if of == Answer.Yes { Answer.Args } else { of }
                } else if self.pool.int_bits(self.pool.item(item.b)) == 0 { Answer.No } else { of }
            }
            Kind.Tuple => {
                var all = Answer.No
                for i in 0..self.pool.list(item).len() {
                    let part = self.pool.list(item)[checked i]
                    all = either(all, self.needs_drop(s, part))
                }
                all
            }
            Kind.Declared => {
                // Its own `Drop`, or that of a type in it.
                let of = self.decls.std_item(names.DROP)
                if self.impls.is_open(of, item.a) { return Answer.Unknown }
                var all = if self.impls.of_trait(of, item.a) != NONE { Answer.Yes } else { Answer.No }
                if all == Answer.No {
                    let is_there = if self.has_param(ty) { self.size_of(ty) != Size.Making && is_known(self.ask_row(s, item.a)) } else { self.is_made(s, ty) }
                    if !is_there { return Answer.Unknown }
                    // It may contain itself, which is found when all types are there.
                    let size = self.size_of(ty)
                    self.set_size(ty, Size.Making)
                    for i in 0..self.of(item.a).len() {
                        let field = self.of(item.a)[checked i]
                        match self.replaced(s, field, ty) {
                            Some(made) => { all = either(all, self.needs_drop(s, made)) }
                            None => {}
                        }
                    }
                    self.set_size(ty, size)
                }
                all
            }
            _ => Answer.No,
        }
        while self.drops.len() < self.pool.len() { self.drops.push(Answer.Unknown) }
        self.drops[checked i] = found
        found
    }

    // Whether the fields of a type are known, which it is made for if it is new.
    fn is_made(inout self, s: Sources, ty: u32) -> bool {
        match self.size_of(ty) {
            Size.Unknown => if self.open == 0 { self.check_size(s, ty).is_ok() } else { self.make(s, ty).is_ok() },
            Size.Made => true,
            Size.Right => true,
            _ => false,
        }
    }

    fn param_drop(self, s: Sources, ty: u32) -> Answer {
        let is_copy = self.any_bound(s, ty, fn(row: u32) -> bool => self.is_copy_trait(s, row))
        if is_copy { Answer.No } else { Answer.Args }
    }

    // `Copy`, or `SimdElem`, which only numbers have.
    fn is_copy_trait(self, s: Sources, row: u32) -> bool {
        let lang = self.lang(s, row).0
        lang == names.COPY || lang == names.SIMD_ELEM
    }

    // Whether a use that has to own a value copies it.
    pub fn is_copy(inout self, s: Sources, ty: u32) -> Answer {
        let i = ty.to_usize()
        while self.copies.len() < self.pool.len() { self.copies.push(Answer.Unknown) }
        if self.copies[checked i] != Answer.Unknown { return self.copies[checked i] }
        let item = self.pool.item(ty)
        let is_own = item.kind == Kind.Declared && !self.is_std(ty)
        if is_own && !self.derives(s, item.a, names.COPY) {
            self.copies[checked i] = Answer.No
            return Answer.No
        }
        var found = match self.needs_drop(s, ty) {
            Answer.Yes => Answer.No,
            Answer.No => Answer.Yes,
            Answer.Args => Answer.Args,
            Answer.Unknown => return Answer.Unknown,
        }
        if item.kind == Kind.Array { found = both(found, self.is_copy(s, item.a)) }
        // Those of a type of the program have to be `Copy` too, whether there is a value of them or not.
        if item.kind == Kind.Tuple || is_own {
            for i in 0..self.pool.list(item).len() {
                let part = self.pool.list(item)[checked i]
                if !is_value(self.pool.item(part).kind) { found = both(found, self.is_copy(s, part)) }
            }
        }
        if item.kind == Kind.Declared {
            for i in 0..self.of(item.a).len() {
                let field = self.of(item.a)[checked i]
                match self.replaced(s, field, ty) {
                    Some(made) => { found = both(found, self.is_copy(s, made)) }
                    None => {}
                }
            }
        }
        while self.copies.len() < self.pool.len() { self.copies.push(Answer.Unknown) }
        self.copies[checked i] = found
        found
    }

    // Whether a type has a trait in its `@derive`.
    pub fn derives(self, s: Sources, id: u32, name: u32) -> bool {
        let which = self.decls.rows[checked id.to_usize()].file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let root = s.file(which).tree.node(part, part.node_count - 1)
        for a in 0..s.file(which).tree.number(part, root.b + 1) {
            let attr = s.file(which).tree.node(part, s.file(which).tree.number(part, root.b + 2 + a))
            if attr.a != names.DERIVE { continue }
            for k in 0..s.file(which).tree.number(part, attr.b) { if argument(s.file(which), part, attr, k) == name { return true } }
        }
        false
    }

    // The type as errors show it. `from` is `NONE`, or the method whose signature has to be another one: then it is as it can
    // be written there.
    pub fn push_type(self, ty: u32, from: u32, s: Sources, all: Names, inout buf: String) {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Fixed => {
                if ty == types.UNIT { buf.push_str("()") }
                if ty == types.NEVER { buf.push_str("Never") }
                if ty == types.STR { buf.push_str("Str") }
                if ty >= types.BOOL && ty <= types.F64 { buf.push_str(all.name(ty - types.BOOL + names.BOOL)) }
            }
            Kind.SmallInt => buf.write_format(f"{item.b}"),
            Kind.BigInt => buf.write_format(f"{self.pool.int_bits(item)}"),
            Kind.Ptr => {
                buf.push('*')
                self.push_type(item.a, from, s, all, &buf)
            }
            Kind.LetPlace => {
                buf.push_str("let ")
                self.push_type(item.a, from, s, all, &buf)
            }
            Kind.Lent => self.push_type(item.a, from, s, all, &buf),
            Kind.InoutPlace => {
                buf.push_str("inout ")
                self.push_type(item.a, from, s, all, &buf)
            }
            Kind.Slice => self.push_built_in("Slice", item, from, s, all, &buf),
            Kind.SliceMut => self.push_built_in("SliceMut", item, from, s, all, &buf),
            Kind.Array => self.push_built_in("Array", item, from, s, all, &buf),
            Kind.Simd => self.push_built_in("Simd", item, from, s, all, &buf),
            Kind.Mask => self.push_built_in("Mask", item, from, s, all, &buf),
            Kind.Tuple => {
                buf.push('(')
                self.push_types(self.pool.list(item), from, s, all, &buf)
                buf.push(')')
            }
            Kind.FnType => {
                self.push_function("fn(", item, from, s, all, &buf)
                push_marks(item.a, " + ", &buf)
            }
            Kind.Param => self.push_param(s, item, all, &buf),
            Kind.Member => {
                self.push_type(item.a, from, s, all, &buf)
                buf.write_format(f".{all.name(item.b)}")
            }
            Kind.CFnType => self.push_function("extern \"C\" fn(", item, from, s, all, &buf),
            Kind.BoxedFn => {
                self.push_function("Box[fn(", item, from, s, all, &buf)
                push_marks(item.a, " + ", &buf)
                buf.push(']')
            }
            Kind.Declared => {
                let row = self.decls.rows[checked item.a.to_usize()]
                let module = self.decls.module(row)
                let is_far = if from == NONE { module > 1 } else { module != STD && !self.can_write(s, item.a, from) }
                if is_far { buf.write_format(f"{s.program.modules[checked module.to_usize() - 1].name}.") }
                buf.push_str(all.name(row.name))
                let args = self.pool.list(item)
                if args.len() > 0 {
                    buf.push('[')
                    self.push_types(args, from, s, all, &buf)
                    buf.push(']')
                }
            }
            _ => buf.push('_'),
        }
    }

    // The name of a type parameter: `Io` for that behind `io: Io`.
    fn push_param(self, s: Sources, item: types.Item, all: Names, inout buf: String) {
        if item.b == types.SELF {
            buf.push_str("Self")
            return
        }
        let at = self.spot(s, item.a)
        let id = self.generic(s.file(at.which), at, item.b)
        buf.push_str(all.name(if id == NONE { names.IO } else { s.file(at.which).tree.node(at.part, id).a }))
    }

    // The node of type parameter `number` of a declaration, or `NONE`: `io: Io` has none.
    pub fn generic(self, file: File, at: Spot, number: u32) -> u32 {
        let (from, count) = file.tree.generics(at.part, at.decl)
        var next = 0u32
        for g in 0..count {
            let id = file.tree.number(at.part, from + g)
            if file.tree.node(at.part, id).kind == NodeKind.AssocBound { continue }
            if next == number { return id }
            next += 1
        }
        NONE
    }

    // Whether the name of a type alone means it in the module of the method `from`.
    pub fn can_write(self, s: Sources, row: u32, from: u32) -> bool {
        let of = self.decls.rows[checked from.to_usize()]
        let name = self.decls.rows[checked row.to_usize()].name
        for id in [from, of.owner][..] {
            let at = self.spot(s, id)
            let (generics, count) = s.file(at.which).tree.generics(at.part, at.decl)
            for g in 0..count { if s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, generics + g)).a == name { return false } }
        }
        self.look_up(self.decls.module(of), name, false) == (row, true)
    }

    // The same for all in a type.
    pub fn can_write_type(self, s: Sources, ty: u32, from: u32) -> bool {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Fixed => true,
            Kind.Param => true,
            Kind.SmallInt => true,
            Kind.BigInt => true,
            Kind.CharValue => false,
            Kind.StrValue => false,
            Kind.Member => self.can_write_type(s, item.a, from),
            Kind.Slice => self.can_write_type(s, item.a, from),
            Kind.SliceMut => self.can_write_type(s, item.a, from),
            Kind.Ptr => self.can_write_type(s, item.a, from),
            Kind.Array => self.can_write_type(s, item.a, from) && self.can_write_type(s, item.b, from),
            Kind.Simd => self.can_write_type(s, item.a, from) && self.can_write_type(s, item.b, from),
            Kind.Mask => self.can_write_type(s, item.a, from) && self.can_write_type(s, item.b, from),
            _ => {
                if item.kind == Kind.Declared && !self.can_write(s, item.a, from) { return false }
                for part in self.pool.list(item) { if !self.can_write_type(s, part, from) { return false } }
                true
            }
        }
    }

    fn push_types(self, list: Slice[u32], from: u32, s: Sources, all: Names, inout buf: String) {
        for (i, ty) in list.iter().enumerate() {
            if i > 0 { buf.push_str(", ") }
            self.push_type(ty, from, s, all, &buf)
        }
    }

    fn push_built_in(self, name: Str, item: types.Item, from: u32, s: Sources, all: Names, inout buf: String) {
        buf.push_str(name)
        buf.push('[')
        self.push_type(item.a, from, s, all, &buf)
        if item.kind != Kind.Slice && item.kind != Kind.SliceMut {
            buf.push_str(", ")
            self.push_type(item.b, from, s, all, &buf)
        }
        buf.push(']')
    }

    fn push_function(self, head: Str, item: types.Item, from: u32, s: Sources, all: Names, inout buf: String) {
        let list = self.pool.list(item)
        buf.push_str(head)
        self.push_types(list[checked 1..], from, s, all, &buf)
        buf.push_str(") -> ")
        self.push_type(list[checked 0], from, s, all, &buf)
    }

    // Whether one of the names of declarations that are wrong is a word of the text.
    pub fn says_broken(self, all: Names, text: Str) -> bool {
        for name in self.decls.broken.iter() { if has_word(text, all.name(name)) { return true } }
        false
    }

    // All errors of the program as Rust shows them: in the order of the files, the first one of each place, and what is
    // missing once in each file.
    // `of_impls` are those of `coherence.ks`, and `of_bodies` those of `check`.
    pub fn reports(self, s: Sources, all: Names, move of_impls: List[(usize, Report)], move of_bodies: List[(usize, Report)]) -> List[(usize, Report)] {
        var reports = self.decls.reports(s.program, all)
        for r in of_impls.into_iter() { reports.push(move r) }
        for e in self.errors {
            if e.from == HIDDEN { continue }
            if e.from != NONE && !self.decls.broken.is_empty() {
                let at = self.spot(s, e.row)
                if self.says_broken(all, s.file(at.which).text(at.part, e.from, e.to, all)) { continue }
            }
            let row = self.decls.rows[checked e.row.to_usize()]
            reports.push(((self.decls.module(row) - 1).to_usize(), self.report(e, s, all)))
        }
        for r in of_bodies.into_iter() { reports.push(move r) }
        // Sorting is stable, so the first one that was found stays in front.
        reports.sort_by_key(fn(r) => (r.0, r.1.span.start, r.1.span.end))
        var kept = List[(usize, Report)].with_capacity(reports.len())
        var seen = Set[String].new()
        var has_unknown = false
        var last = (!0usize, 0u32, 0u32)
        for (module, report) in reports.into_iter() {
            let key = (module, report.span.start, report.span.end)
            if key == last { continue }
            last = key
            let is_missing = report.code == Code.E0004 || report.code == Code.E0005 || report.message.starts_with("no field") || report.message.starts_with("no variant")
            if is_missing && !seen.insert(f"{module} {report.message}".to_string()) { continue }
            if report.code == Code.E0005 { has_unknown = true }
            kept.push((module, report))
        }
        // Such a type cannot be inferred where it is used.
        if has_unknown { kept.retain(fn(r) => r.1.code != Code.E0014) }
        kept
    }

    // Where a node is, or all of a row. An impl or trait goes on to its `}`, behind the members.
    pub fn span(self, s: Sources, row: u32, id: u32, all: Names) -> Span {
        let at = self.spot(s, row)
        let node = if id == NONE { at.decl } else { s.file(at.which).tree.node(at.part, id) }
        let is_open = id == NONE && (at.decl.kind == NodeKind.Impl || at.decl.kind == NodeKind.Trait)
        s.file(at.which).span(at.part, node.first, if is_open { at.part.close } else { node.last }, all)
    }

    fn report(self, e: HeadError, s: Sources, all: Names) -> Report {
        let row = self.decls.rows[checked e.row.to_usize()]
        let span = self.span(s, e.row, e.node, all)
        let name = all.name(e.name)
        let part = if row.kind == NodeKind.Enum { "variant" } else { "field" }
        var (text, hint, ty) = (String.new(), String.new(), String.new())
        if e.ty != types.ERROR { self.push_type(e.ty, NONE, s, all, &ty) }
        var code = Code.E0006
        match e.kind {
            ErrorKind.UnknownType => {
                code = Code.E0005
                text.push_str("unknown type `")
                if e.other != names.NO_NAME { text.write_format(f"{all.name(e.other)}.") }
                text.write_format(f"{name}`")
                hint.push_str("import the type/trait with `use` or check its spelling")
            }
            ErrorKind.UnknownTrait => {
                code = Code.E0005
                text.write_format(f"unknown trait `{name}`")
                hint.push_str("import the type/trait with `use` or check its spelling")
            }
            ErrorKind.UnknownModule => {
                code = Code.E0020
                text.write_format(f"unknown module `{name}`")
                hint.push_str("verify the `.ks` file path and exported item name")
            }
            ErrorKind.ParamArgs => text.write_format(f"type parameter `{name}` does not take type arguments"),
            ErrorKind.MemberArgs => text.write_format(f"associated type `{name}` does not take type arguments"),
            ErrorKind.BuiltInArgs => text.write_format(f"built-in type `{name}` does not take type arguments"),
            ErrorKind.Never => {
                text.push_str("`Never` is not the type of a value")
                hint.push_str("only a KS function that never returns can have it, as its return type")
            }
            ErrorKind.OneArg => text.write_format(f"`{name}` expects 1 type argument: `{name}[T]`"),
            ErrorKind.TwoArgs => text.write_format(f"`{name}` expects 2 arguments: `{name}[T, N]`"),
            ErrorKind.NoType => {
                text.push_str(if e.name <= names.SLICE + 1 { "argument to `" } else { "first argument to `" })
                text.write_format(f"{name}` must be a type")
            }
            ErrorKind.ViewInView => {
                code = Code.E0024
                text.write_format(f"`{ty}` is second-class and cannot be nested inside `{name}`")
            }
            ErrorKind.ViewInArray => {
                code = Code.E0024
                text.write_format(f"`{ty}` is second-class and cannot be stored in an `Array`")
            }
            ErrorKind.Length => text.push_str("second argument to `Array` must be a constant integer or comptime value"),
            ErrorKind.Element => {
                if self.pool.item(e.ty).kind == Kind.Param || self.pool.item(e.ty).kind == Kind.Member {
                    hint.push_str("only types with the bound `SimdElem` can be in a `Simd`: write `[T: SimdElem]`")
                }
                // Rust finds the code by the text, and this one is in it.
                if ty.contains("Box[fn") {
                    code = Code.E0026
                    hint.push_str("capture outer variables with `move` for escaping `Box[fn(..)]` closures, or add parameter type annotations")
                }
                text.write_format(f"`{name}` element type `{ty}` is not supported; use `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `f32`, or `f64`")
            }
            ErrorKind.Lanes => text.write_format(f"`{name}` lane count must be a compile-time power of two in 2..=64, got {ty}"),
            ErrorKind.Marks => {
                code = Code.E0033
                text.push_str("data-race error: only a `Box[fn(..)]` can promise `")
                push_marks(e.other, "", &text)
                text.push('`')
                hint.push_str(RACE_HINT)
            }
            ErrorKind.ArgCount => {
                code = Code.E0014
                let of = self.decls.rows[checked e.other.to_usize()]
                let there_file = of.file.to_usize()
                let there = s.file(there_file).tree.parts[checked self.decls.part(e.other)]
                text.write_format(f"`{name}` expects {self.param_count(s.file(there_file), there, s.file(there_file).tree.declaration(there))} type argument(s), got {ty}")
                hint.push_str("specify explicit type arguments in brackets, e.g. `f[i64](...)`")
            }
            ErrorKind.NoStdItem => {
                code = Code.E0020
                let module = all.name(e.other)
                text.write_format(f"no item `{name}` in module `std.{module}`")
                let found = self.decls.std_item(e.name)
                if found == NONE {
                    self.decls.push_std_names(e.other, all, &hint)
                } else if self.decls.std_name(found) == names.CORE {
                    // The alias of a module of std is its name.
                    hint.write_format(f"`{name}` is always there: write it without `{module}.`")
                } else {
                    hint.write_format(f"it is `std.{all.name(self.decls.std_name(found))}.{name}`")
                }
            }
            ErrorKind.NoTraitIn => {
                code = Code.E0020
                let module = if e.other == STD { "prelude" } else { s.program.modules[checked e.other.to_usize() - 1].name.as_str() }
                text.write_format(f"no trait `{name}` in module `{module}`")
                hint.push_str("verify the `.ks` file path and exported item name")
            }
            ErrorKind.NoTypeIn => {
                code = Code.E0020
                let module = if e.other == STD { "prelude" } else { s.program.modules[checked e.other.to_usize() - 1].name.as_str() }
                text.write_format(f"no type `{name}` in module `{module}`")
                hint.push_str("verify the `.ks` file path and exported item name")
            }
            ErrorKind.NoFnIn => {
                code = Code.E0020
                let module = if e.other == STD { "prelude" } else { s.program.modules[checked e.other.to_usize() - 1].name.as_str() }
                text.write_format(f"no function `{name}` in module `{module}`")
                hint.push_str("verify the `.ks` file path and exported item name")
            }
            ErrorKind.Private => {
                code = Code.E0021
                let item = self.decls.rows[checked e.other.to_usize()]
                let module = s.program.modules[checked self.decls.module(item).to_usize() - 1].name.as_str()
                text.write_format(f"{decls.kind_text(item.kind)} `{name}` in module `{module}` is private")
                hint.push_str("mark the item or method with `pub` in its defining module")
            }
            ErrorKind.NoMember => {
                code = Code.E0016
                text.write_format(f"type `{ty}` has no associated type `{name}`")
                hint.push_str("check the trait definition and implement all required methods and associated types")
            }
            ErrorKind.NoTrait => {
                code = Code.E0015
                let bound = self.decls.rows[checked e.other.to_usize()].name
                text.write_format(f"type `{ty}` does not implement trait `{all.name(bound)}` (required by bound on `{name}`)")
                push_trait_hint(self.lang(s, e.other).0, &hint)
                if e.fix != NONE {
                    let own = hint
                    hint = self.derive_label(e.fix, all)
                    if !own.is_empty() { hint.write_format(f"; or: {own}") }
                }
            }
            ErrorKind.NotCopy => {
                code = Code.E0063
                text.write_format(f"`{all.name(row.name)}` cannot be `Copy`: the {part} `{name}` has the type `{ty}`, which is not")
                if e.fix != NONE {
                    hint = self.derive_label(e.fix, all)
                    hint.push_str(", or remove `Copy` from the `@derive`")
                } else {
                    hint.push_str("remove `Copy` from the `@derive`; `@derive(Copyable)` gives the type a `.copy()`")
                }
            }
            ErrorKind.PartNotCopy => {
                code = Code.E0063
                let of = all.name(e.other)
                text.write_format(f"`{all.name(row.name)}` cannot be `Copy`: the {part} `{name}` has the type `{of}`, which is not")
                hint.write_format(f"add `@derive(Copy)` to `{of}`, or remove `Copy` from the `@derive`")
            }
            ErrorKind.CopyDrops => {
                code = Code.E0063
                text.write_format(f"`{name}` cannot be `Copy`: it implements `Drop`")
                hint.push_str("each copy would be dropped; remove `Copy` from the `@derive`")
            }
            ErrorKind.AssocNoTrait => {
                code = Code.E0015
                let rest = self.assocs[checked e.other.to_usize()]
                text.write_format(f"type `{ty}` does not implement trait `{all.name(self.decls.rows[checked rest.wanted.to_usize()].name)}` (required by bound on `{name}.{all.name(rest.name)}`)")
                push_trait_hint(self.lang(s, rest.wanted).0, &hint)
            }
            ErrorKind.AssocOther => {
                code = Code.E0015
                let rest = self.assocs[checked e.other.to_usize()]
                let item = all.name(rest.name)
                var (of, wanted) = (String.new(), String.new())
                self.push_type(rest.of, NONE, s, all, &of)
                self.push_type(rest.wanted, NONE, s, all, &wanted)
                text.write_format(f"`{name}.{item}` is `{ty}` for `{of}`, but the bound `{name}.{item} = {wanted}` asks for `{wanted}`")
            }
            ErrorKind.NoMarker => {
                code = Code.E0033
                let marker = all.name(self.decls.rows[checked e.other.to_usize()].name)
                text.write_format(f"data-race error: `{ty}` is not `{marker}` and cannot be used for `{name}: {marker}`")
                hint.push_str(RACE_HINT)
            }
            ErrorKind.NotSendable => {
                code = Code.E0033
                text.write_format(f"data-race error: `{ty}` is not `Sendable` and cannot be wrapped in `{name}[T]`")
                hint.push_str(RACE_HINT)
            }
            ErrorKind.NoValue => {
                code = Code.E0029
                hint.push_str("ensure all values used at comptime are compile-time constants and do not perform I/O or heap allocation")
                text.write_format(f"comptime generic parameter `{name}` requires a compile-time value, found type `{ty}`")
            }
            ErrorKind.MemberCycle => {
                code = Code.E0016
                text.write_format(f"associated type `{name}` of `{ty}` stands for itself")
                hint.push_str("write the type that it stands for")
            }
            ErrorKind.NoBound => {
                code = Code.E0015
                text.write_format(f"no bound of `{all.name(e.other)}` has an associated type `{name}`")
            }
            ErrorKind.MissingUse => return self.missing_use(e, s, all, span),
            ErrorKind.InField => {
                code = Code.E0024
                let item = self.pool.item(e.ty)
                let lang = if item.kind == Kind.Declared { self.lang(s, item.a).0 } else { names.NO_NAME }
                text.write_format(f"`{ty}` is second-class and cannot be stored in struct `{all.name(self.decls.rows[checked e.other.to_usize()].name)}` field `{name}`")
                if lang >= names.MUTEX_GUARD && lang <= names.WRITE_GUARD {
                    hint.push_str("a guard borrows its lock, and a struct could outlive that lock; store the lock itself (or an `Arc` of it), and call `.lock()`, `.read()` or `.write()` where you need the value")
                }
            }
            ErrorKind.InVariant => {
                code = Code.E0024
                text.write_format(f"`{ty}` is second-class and cannot be stored in enum `{all.name(self.decls.rows[checked e.other.to_usize()].name)}` variant `{name}`")
            }
            ErrorKind.InResult => {
                code = Code.E0024
                let what = if row.owner == NONE { "function" } else { "method" }
                text.write_format(f"`{ty}` is second-class and cannot be returned from {what} `{name}`")
            }
            ErrorKind.Endless => {
                text.write_format(f"`{name}` contains itself with larger type arguments each time, without an end")
                hint.write_format(f"use `{name}` with the same type arguments inside of itself")
            }
            _ => {
                var other = String.new()
                self.push_type(e.other, NONE, s, all, &other)
                text.write_format(f"`{ty}` contains itself")
                if e.other != e.ty { text.write_format(f" (through `{other}`)") }
                text.push_str(", so it has no size")
                hint.push_str("write `")
                if e.kind == ErrorKind.NoEnd { hint.write_format(f"Option[Box[{other}]]") } else { hint.write_format(f"Box[{other}]") }
                hint.write_format(f"` in place of `{other}`: a `Box` holds a pointer, so its size is known")
            }
        }
        if is_size(e.kind) { code = Code.E0061 }
        if code == Code.E0024 && hint.is_empty() { hint.push_str("use an owned type such as `List[T]` or `String` when storing in fields or returning") }
        if hint.is_empty() { return Report.new(code, text.as_str(), None, span) }
        let made = Report.hinted(code, text.as_str(), hint.as_str(), span)
        self.with_copy_fix(move made, e.fix, s, all)
    }

    pub fn with_copy_fix(self, move made: Report, fix: u32, s: Sources, all: Names) -> Report {
        if fix == NONE { made } else { made.fixed(self.derive_label(fix, all).as_str(), self.derive_edits(fix, s, all)) }
    }

    pub fn derive_label(self, fix: u32, all: Names) -> String {
        var label = "add `@derive(Copy)` to `".to_string()
        for i in 0..self.fixes[checked fix.to_usize()] {
            if i > 0 { label.push_str("` and `") }
            label.push_str(all.name(self.decls.rows[checked self.fixes[checked (fix + 1 + i).to_usize()].to_usize()].name))
        }
        label.push('`')
        label
    }

    // In front of the `)` of the last `@derive`, or a new one.
    fn derive_edits(self, fix: u32, s: Sources, all: Names) -> List[TextEdit] {
        var edits = List[TextEdit].new()
        for i in 0..self.fixes[checked fix.to_usize()] {
            let id = self.fixes[checked (fix + 1 + i).to_usize()]
            let at = self.spot(s, id)
            let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
            var (place, text) = (self.span(s, id, NONE, all).start, "@derive(Copy)\n")
            if root.kind == NodeKind.Item {
                place = s.file(at.which).span(at.part, root.first, root.last, all).start
                for a in 0..s.file(at.which).tree.number(at.part, root.b + 1) {
                    let attr = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, root.b + 2 + a))
                    if attr.a != names.DERIVE { continue }
                    place = s.file(at.which).span(at.part, attr.first, attr.last, all).end - 1
                    text = ", Copy"
                }
            }
            edits.push(TextEdit(span: Span(start: place, end: place), replacement: text.to_string(), label: f"make `{all.name(self.decls.rows[checked id.to_usize()].name)}` `Copy`".to_string()))
        }
        edits
    }

    fn missing_use(self, e: HeadError, s: Sources, all: Names, span: Span) -> Report {
        let row = self.decls.rows[checked e.row.to_usize()]
        let (name, module) = (all.name(e.name), self.decls.std_name(e.other))
        let line = f"use std.{all.name(module)}.{name}".to_string()
        var hint = f"add the line `{line}` at the top of the file".to_string()
        match self.decls.used(self.decls.module(row), module) {
            Target.StdModule(_) => hint.write_format(f", or write `{all.name(module)}.{name}`"),
            _ => {}
        }
        // In front of the first `use` line, or of all.
        let which = row.file.to_usize()
        var at = 0u32
        for part in s.file(which).tree.parts {
            if s.file(which).tree.root_kind(part) != NodeKind.Use { continue }
            let root = s.file(which).tree.node(part, part.node_count - 1)
            at = s.file(which).span(part, root.first, root.last, all).start
            break
        }
        let text = f"`{name}` is in the module `std.{all.name(module)}`, and no `use` line of this file names it".to_string()
        let label = f"add `{line}`".to_string()
        Report.hinted(Code.E0020, text.as_str(), hint.as_str(), span).replacing_at(Span(start: at, end: at), label.as_str(), f"{line}\n".to_string().as_str())
    }
}

fn is_word_byte(b: u8) -> bool {
    b >= 128 || (b >= 48 && b <= 57) || (b >= 65 && b <= 90) || b == 95 || (b >= 97 && b <= 122)
}

pub fn has_word(text: Str, word: Str) -> bool {
    // An impl can be for a type without a name.
    if word.is_empty() { return false }
    let bytes = text.as_bytes()
    var from = 0usize
    loop {
        let at = match text[checked from..].find(word) {
            Some(at) => from + at,
            None => return false,
        }
        let end = at + word.byte_len()
        if (at == 0 || !is_word_byte(bytes[checked at - 1])) && (end == bytes.len() || !is_word_byte(bytes[checked end])) { return true }
        from = end
    }
}

comptime let BUILT_IN: Array[Kind, 6] = [Kind.Slice, Kind.SliceMut, Kind.Array, Kind.Simd, Kind.Mask, Kind.Ptr]

fn primitive(name: u32) -> u32 {
    types.BOOL + name - names.BOOL
}

fn is_view(kind: Kind) -> bool {
    kind == Kind.Slice || kind == Kind.SliceMut
}

pub fn is_value(kind: Kind) -> bool {
    match kind {
        Kind.CharValue => true,
        Kind.SmallInt => true,
        Kind.StrValue => true,
        Kind.BigInt => true,
        Kind.Float => true,
        Kind.TupleValue => true,
        Kind.ArrayValue => true,
        Kind.TypeValue => true,
        Kind.EnumValue => true,
        _ => false,
    }
}

fn is_type_node(kind: NodeKind) -> bool {
    match kind {
        NodeKind.UnitType => true,
        NodeKind.NameType => true,
        NodeKind.AppType => true,
        NodeKind.TupleType => true,
        NodeKind.PtrType => true,
        NodeKind.FnType => true,
        NodeKind.CFnType => true,
        _ => false,
    }
}

// The name that is argument `k` of an attribute, or no name.
pub fn argument(file: File, part: Part, attr: Node, k: u32) -> u32 {
    if k >= file.tree.number(part, attr.b) { return names.NO_NAME }
    let token = part.token + file.tree.number(part, attr.b + 2 + k)
    file.tokens.list[checked token.to_usize()].value
}

fn push_marks(marks: u32, before: Str, inout buf: String) {
    if marks & tree.SENDABLE_MARK != 0 { buf.write_format(f"{before}Sendable") }
    if marks & tree.SYNC_MARK != 0 {
        buf.push_str(if marks & tree.SENDABLE_MARK != 0 && before.is_empty() { " + " } else { before })
        buf.push_str("Sync")
    }
}

@test
fn results_when_asked() {
    var all = Names.new()
    var std = List[StdFile].new()
    let core = "pub type Pair[A, B] { a: A, b: B }\npub type Other { a: i64 }\n"
    std.push(StdFile(module: names.CORE, file: files.parse_file(core.to_string(), &all)))
    let text = "type P[T] { x: Both[T, i64], y: Both[T, i64] }\nfn f(p: P[u8]) -> bool { true }\nfn g(n: Gone) {}\nfn h[T](p: P[T], n: Gone) {}\ntype Both[A, B] { a: A, b: B }\n"
    var modules = List[loader.Module].new()
    modules.push(loader.Module(name: "m".to_string(), path: "m.ks".to_string(), file: files.parse_file(text.to_string(), &all), uses: List.new()))
    let program = Program(modules: modules, errors: List.new())
    let found = decls.enter(std, program)
    let sources = Sources(std: std, program: program)
    var heads = Heads.new(move found)

    // The rows are `Pair`, `Other`, `P`, `f`, `g`, `h`, `Both`. Only what is reached has a result.
    assert(heads.ask(sources, 3) == State.Right)
    assert(heads.state(0) == State.New && heads.state(1) == State.New && heads.state(4) == State.New)
    let f = (heads.of(3)[checked 0], heads.of(3)[checked 1])
    assert(f.0 == types.BOOL && heads.pool.item(f.1).kind == Kind.Declared && heads.pool.item(f.1).a == 2)

    // The fields of `P` have its parameter, and equal types are one.
    assert(heads.state(2) == State.Right)
    let field = heads.of(2)[checked 0]
    assert(field == heads.of(2)[checked 1] && heads.has_param(field))
    match heads.replaced(sources, field, f.1) {
        Some(ty) => {
            assert(!heads.has_param(ty) && heads.pool.list(heads.pool.item(ty))[checked 0] == types.U8)
            // Made once: nothing is added the second time.
            let (count, lists) = (heads.pool.len(), heads.lists.len())
            assert(heads.replaced(sources, field, f.1).unwrap_or(types.ERROR) == ty)
            assert(heads.ask(sources, 3) == State.Right && heads.ask(sources, 2) == heads.state(2))
            assert(heads.pool.len() == count && heads.lists.len() == lists)
        }
        None => assert(false),
    }

    // An error is there once, and that of a head with parameters is left to the bodies.
    heads.check(sources)
    let _ = heads.ask(sources, 4)
    let _ = heads.ask(sources, 5)
    assert(heads.state(4) == State.Wrong && heads.state(5) != State.Right && heads.state(1) == State.New)
    let reports = heads.reports(sources, all, List.new(), List.new())
    assert(reports.len() == 1 && reports[checked 0].1.message.as_str() == "unknown type `Gone`")
}

// What is known of `Copy` and drops without the impls.
@test
fn copies_and_drops() {
    var all = Names.new()
    var std = List[StdFile].new()
    std.push(StdFile(module: names.CORE, file: files.parse_file("pub type Cell[T] { a: T }\n".to_string(), &all)))
    let text = "type P { a: i64 }\n@derive(Copy)\ntype Q[T] { a: T }\ntype All {\n    a: (i64, Str)\n    b: P\n    c: Q[i64]\n    d: Q[P]\n    e: (i64, P)\n    f: Cell[P]\n    g: Array[P, 2]\n    h: *P\n}\n"
    var modules = List[loader.Module].new()
    modules.push(loader.Module(name: "m".to_string(), path: "m.ks".to_string(), file: files.parse_file(text.to_string(), &all), uses: List.new()))
    let program = Program(modules: modules, errors: List.new())
    let found = decls.enter(std, program)
    let sources = Sources(std: std, program: program)
    var heads = Heads.new(move found)
    assert(heads.ask(sources, 3) == State.Right)

    // `P` has no `@derive(Copy)`, and all that holds one is not `Copy`. No type has an own `Drop`.
    let copies = [Answer.Yes, Answer.No, Answer.Yes, Answer.No, Answer.No, Answer.No, Answer.No, Answer.Yes]
    let drops = [Answer.No, Answer.No, Answer.No, Answer.No, Answer.No, Answer.No, Answer.No, Answer.No]
    assert(heads.of(3).len() == 8)
    let count = heads.pool.len()
    for i in 0..8usize {
        let ty = heads.of(3)[checked i]
        assert(heads.is_copy(sources, ty) == copies[i] && heads.needs_drop(sources, ty) == drops[i])
    }
    // All of them were made with `All`.
    assert(heads.pool.len() == count)
}
