// Types in the heads of declarations: signatures, and the types of fields. The other methods of `Heads` are in files of their own.
//
// A row has at most one result: of a function its result and parameters, of a `type` its fields, of an `enum` the
// fields of all variants, one behind the other, of an impl its `Self`, of a constant its type. It is made when something
// asks for it, with the parameters of the row as types. `replaced` puts arguments in. A type without parameters is also
// *made*, as in Rust: with all that its fields need, to find one that contains itself.
//
//     var heads = Heads.new(decls.enter(std, program))
//     heads.check(sources, names)       // what Rust checks without a use: all that has no type parameters
//     heads.ask(sources, row)           // `State`; the ids are in `heads.of(row)`
//
// A head ends at its first error, as in Rust, so what fails must be known exactly. Where a check is not there yet, the
// result is `Open`: maybe wrong, and nothing behind it is looked at. A head with type parameters is checked once, for all types that
// its bounds allow: see `is_by_bounds`.

use base.ids
use base.ids.FileId
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.body.callables.Closures
use check.ty.abilities
use check.ty.abilities.Answer
use check.ty.abilities.is_view
use check.ty.arg_bounds
use check.decl.attributes
use check.ty.bounds
use check.decl.c_calls
use check.decl.decls
use check.decl.decls.Decls
use check.decl.decls.STD
use check.decl.head_errors
use check.body.instances.Forms
use check.decl.head_errors.AssocError
use check.decl.head_errors.ErrorKind
use check.decl.head_errors.HeadError
use check.body.hir.Asked
use check.decl.impls
use check.decl.impls.Impls
use check.body.references
use check.body.references.Reference
use check.decl.check_scopes
use check.diag.shown_types
use check.ty.by_bounds
use check.body.check_bodies.Bodies
use check.eval.compile_time_eval
use check.eval.compile_time_eval.Early
use check.body.edits.Kept
use check.body.parallel_check.Crew
use check.ty.sizes
use check.ty.sizes.MOST_OPEN
use check.ty.sizes.Size
use check.ty.substs
use check.ty.substs.Subst
use check.ty.type_exprs
use check.ty.check_types
use check.ty.check_types.Kind
use check.ty.check_types.Pool
use check.body.check_bodies.Tables
use base.names.Names
use parse.files.File
use parse.loader.Module
use parse.loader.Program
use parse.std_files.StdFile
use parse.tree
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part
use std.collections.Table

// All files, in the order of `Decls.files`.
pub type Sources {
    pub std: List[StdFile],
    pub program: Program,
}

impl Sources {
    pub fn file(self, which: FileId) -> let File {
        let i = which.index()
        if i < self.std.len() { self.std[i].file } else { self.program.modules[checked i - self.std.len()].file }
    }

    // The file of `program.modules[checked i]`.
    pub fn file_of_module(self, i: usize) -> FileId {
        FileId(n: (self.std.len() + i).wrapping_to_u32())
    }

    // Not for `STD`, which has many files.
    pub fn module(self, id: ModuleId) -> let Module {
        self.program.modules[checked id.place()]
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
    pub state: State,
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

// Where a type is written.
@derive(Copy)
pub type Place {
    pub row: RowId,
    pub module: ModuleId,
    pub part: Part,
    // Whether errors are recorded.
    pub is_shown: bool,
    // Only what the names mean: no other check of the type, and nothing is made for it. For signatures that are compared.
    pub is_form: bool,
}

// A row with its part. `which` is its file, for `Sources.file`.
@derive(Copy)
pub type Spot {
    pub which: FileId,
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

// What the tree says about a row, and is asked for again and again.
@derive(Copy)
pub type Facts {
    pub lang: u32,
    pub is_second_class: bool,
    // `None` if the head of the impl around it is not there yet.
    is_alone: Option[bool],
    pub own_params: (u32, u32),
    pub value_params: u32,
    pub fn_params: u32,
    pub has_values: bool,
}

// What is in a `Mutex` or `RwLock`, if a type around that is not whole yet: whether it is `Sendable` is asked later.
type Waiting {
    at: Place,
    by: Option[Subst],
    id: u32,
    lang: u32,
    ty: u32,
}

// A program with fewer rows does not ask often enough.
comptime let MANY_ROWS: usize = 1000

pub type Heads {
    pub decls: Decls,
    pub pool: Pool,
    pub impls: Impls,
    // By the row of a trait and a type: whether the type has it. See `bounds.ks`.
    pub traits: Map[u64, bool],
    pub results: Table[RowId, HeadResult],
    // By row, if the program is large: see `facts_of`.
    facts: Table[RowId, Facts],
    // By type, whether a function that gets a value of it can wait: see `locks.ks`.
    pub io_givers: Map[u32, bool],
    pub lists: List[u32],
    pub errors: List[HeadError],
    // The errors from here on are those of heads with type parameters. They are not shown if a declaration has an error.
    pub first_by_bounds: usize,
    // Whether all names were right before the heads of functions and types were checked. Only then are those with type parameters.
    pub all_declared: bool,
    // Only of the module that is run.
    pub references: List[Reference],
    // The first declaration of each C function, by `impls.key` of a package and the name, and with `NONE` that of all packages.
    pub c_names: Map[u64, u32],
    // The functions with `@export`, by their name for C.
    pub exports: Map[String, u32],
    // By row, where each of them is in `members`, which has them in the order of the declaration.
    member_lists: Map[u32, Members],
    members: List[Member],
    // By row and name: the place in `members`.
    member_names: Map[u64, u32],
    pub assocs: List[AssocError],
    // Rows of types, behind their number.
    pub fixes: List[u32],
    // The names of types that may be wrong: that is not known, so neither is whether an error with one of them is shown.
    pub unsure: Set[u32],
    // The rows of std and the views in them that there is an error for.
    pub with_view: Set[u64],
    // Types of which it was said that a field only lends.
    // Twice the row, and one more for a use with type parameters.
    pub said_lent: Set[u32],
    // A type whose arguments stand for the parameters of its declaration, or `NONE`.
    pub any: u32,
    // What stands for the type parameters of the instance whose body is checked. Not while a head is made.
    pub by: Option[Subst],
    // What the body that is checked depends on, if it is a generic one: see `instances.ks`.
    pub notes: bool,
    // The check asks for all functions of std: see `std_bodies.ks`. It leaves those for which it found no arguments.
    pub wants_std: bool,
    pub left_std: List[RowId],
    pub asked: List[Asked],
    pub noted: Set[u64],
    // Types that are not whole yet: the arguments of the open ones.
    pub parts: List[u32],
    // The open row can be wrong with some arguments; `NoViews` or `Needs`, or else `Right`.
    pub needs: State,
    // How many types are not whole yet.
    pub open: usize,
    // Associated types that are read for a form.
    pub open_forms: usize,
    // The open row has parameters, or something that asked for it does: then no type is made for it.
    pub is_loose: bool,
    // The head that is made is wrong, and only its types are needed: nothing is said about what they lack.
    pub is_wrong_head: bool,
    pub second_class: List[Answer],
    pub sizes: List[Size],
    pub drops: List[Answer],
    pub copies: List[Answer],
    // All types that have or had a size, in the order in which Rust makes them.
    pub made_types: List[u32],
    pub made_enums: List[u32],
    // The types with arguments that the heads name, also wrong ones, in their order.
    pub named: List[u32],
    // Until all heads are there.
    pub is_naming: bool,
    waiting: List[Waiting],
    // See `callables.ks`.
    pub closures: Closures,
    // All bodies while they are checked, and what the checkers of these have in common. See `early.ks`.
    pub code: Bodies,
    pub tables: Tables,
    pub early: Early,
    // The type whose derived methods are checked by its bounds, and the trait: each type parameter has that too.
    pub deriving: (RowId, u32),
    // The bodies of the check before: see `edits.ks`.
    pub kept: Kept,
    pub forms: Forms,
    // What other threads found: see `rounds.ks`.
    pub crew: Crew,
}

pub fn state_of[T](r: Result[T, Fail]) -> State {
    match r {
        Ok(_) => State.Right,
        Err(Fail.Reported) => State.Wrong,
        Err(Fail.Open) => State.Open,
    }
}

pub fn is_known(state: State) -> bool {
    state == State.Right || state == State.NoViews || state == State.Needs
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
            results: Table.from_list(List[HeadResult].filled(count, HeadResult(state: State.New, start: 0, count: 0))),
            facts: Table.new(),
            io_givers: Map.new(),
            lists: List.new(),
            errors: List.new(),
            first_by_bounds: 0,
            all_declared: false,
            member_lists: Map.new(),
            members: List.new(),
            member_names: Map.new(),
            assocs: List.new(),
            fixes: List.new(),
            unsure: Set.new(),
            with_view: Set.new(),
            said_lent: Set.new(),
            any: NONE,
            by: None,
            notes: false,
            wants_std: false,
            left_std: List.new(),
            asked: List.new(),
            noted: Set.new(),
            parts: List.new(),
            needs: State.Right,
            open: 0,
            open_forms: 0,
            is_loose: false,
            is_wrong_head: false,
            c_names: Map.new(),
            exports: Map.new(),
            references: List.new(),
            second_class: List.new(),
            sizes: List.new(),
            drops: List.new(),
            copies: List.new(),
            made_types: List.new(),
            made_enums: List.new(),
            named: List.new(),
            is_naming: true,
            waiting: List.new(),
            closures: Closures.new(),
            code: Bodies.new(count),
            tables: Tables.new(),
            early: Early.new(),
            deriving: (NO_ROW, NONE),
            kept: Kept.new(),
            forms: Forms.new(),
            crew: Crew.new(),
        )
    }

    // A copy for another thread, for the check of bodies. It has no errors yet.
    pub fn for_thread(self) -> Heads {
        Heads(
            decls: self.decls.clone(),
            pool: self.pool.clone(),
            impls: self.impls.clone(),
            traits: self.traits.clone(),
            results: self.results.clone(),
            facts: self.facts.clone(),
            io_givers: self.io_givers.clone(),
            lists: self.lists.clone(),
            errors: List.new(),
            first_by_bounds: 0,
            all_declared: self.all_declared,
            member_lists: self.member_lists.clone(),
            members: self.members.clone(),
            member_names: self.member_names.clone(),
            assocs: List.new(),
            fixes: List.new(),
            unsure: self.unsure.clone(),
            with_view: self.with_view.clone(),
            said_lent: self.said_lent.clone(),
            any: self.any,
            by: None,
            notes: false,
            wants_std: false,
            left_std: List.new(),
            asked: List.new(),
            noted: Set.new(),
            parts: List.new(),
            needs: self.needs,
            open: self.open,
            open_forms: self.open_forms,
            is_loose: self.is_loose,
            is_wrong_head: self.is_wrong_head,
            c_names: self.c_names.clone(),
            exports: self.exports.clone(),
            references: List.new(),
            second_class: self.second_class.clone(),
            sizes: self.sizes.clone(),
            drops: self.drops.clone(),
            copies: self.copies.clone(),
            made_types: self.made_types.clone(),
            made_enums: self.made_enums.clone(),
            named: self.named.clone(),
            is_naming: self.is_naming,
            waiting: List.new(),
            closures: self.closures.clone(),
            code: self.code.clone(),
            tables: self.tables.copied(),
            early: self.early.for_thread(),
            deriving: self.deriving,
            kept: Kept.new(),
            forms: Forms.new(),
            crew: Crew.new(),
        )
    }

    pub fn state(self, row: RowId) -> State {
        self.results[checked row].state
    }

    pub fn spot(self, s: Sources, id: RowId) -> Spot {
        let which = self.decls.rows[checked id].file
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        Spot(which: which, part: part, decl: s.file(which).tree.declaration(part))
    }

    // The ids of a result.
    pub fn of(self, row: RowId) -> Slice[u32] {
        let r = self.results[checked row]
        self.lists[checked r.start.to_usize()..r.start.to_usize() + r.count.to_usize()]
    }

    // From here on constants have values.
    // Whether what is in a `Mutex` or `RwLock` is `Sendable`. A type that contains itself through one is not known yet.
    pub fn check_locked(inout self, s: Sources, at: Place, id: u32, lang: u32, ty: u32) -> Result[(), Fail] {
        match bounds.implements(&self, s, self.decls.std_item(names.SENDABLE), ty) {
            Ok(is_sendable) => if is_sendable { Ok(()) } else { self.lacks(s, at, ErrorKind.NotSendable, id, lang, NONE, ty) },
            Err(fail) => {
                if (!self.is_naming && self.open == 0) || fail == Fail.Reported { return Err(fail) }
                if self.has_param(ty) { self.needs = State.Needs } else if at.is_shown { self.waiting.push(Waiting(at: at, by: self.by, id: id, lang: lang, ty: ty)) }
                Ok(())
            }
        }
    }

    // Asks that now. In heads it is about the types themselves, and else about one with its arguments.
    pub fn check_waiting(inout self, s: Sources) -> Result[(), Fail] {
        if self.waiting.is_empty() { return Ok(()) }
        var waiting = List[Waiting].new()
        swap(&waiting, &self.waiting)
        let (by, is_naming) = (self.by, self.is_naming)
        self.is_naming = false
        var all = Ok[(), Fail](())
        for of in waiting {
            self.by = of.by
            let found = self.check_locked(s, of.at, of.id, of.lang, of.ty)
            if !is_naming {
                if found.is_err() { all = found }
                continue
            }
            match found {
                Ok(_) => {}
                Err(Fail.Reported) => {
                    self.results[checked of.at.row].state = State.Wrong
                    self.decls.break_name(of.at.row)
                }
                Err(Fail.Open) => self.leave_open(of.at.row),
            }
        }
        self.by = by
        self.is_naming = is_naming
        all
    }

    pub fn start(inout self, s: Sources, all: Names) {
        self.tables.fill(self.decls, all)
        self.note_texts(s, all)
        self.early.is_ready = true
        self.note_rows(s)
        for id in self.decls.rows.ids() {
            if self.decls.rows[checked id].kind == NodeKind.ComptimeLet && self.decls.module(self.decls.rows[checked id]) != STD && self.is_whole(id) { let _ = self.ask(s, id) }
        }
        var held = List[HeadError].new()
        swap(&held, &self.early.held)
        for e in held.into_iter() { self.errors.push(move e) }
    }

    // Checks the heads that Rust checks without a use, in its order, after `start`.
    pub fn check(inout self, s: Sources, all: Names) {
        let first = self.decls.first_of_program(s.std.len())
        // A constant that is not known can be wrong.
        var has_open = false
        for id in ids.rows(first, self.decls.end()) {
            let row = self.decls.rows[checked id]
            if (row.kind != NodeKind.ComptimeLet && row.kind != NodeKind.ComptimeBlock) || !self.is_whole(id) { continue }
            let state = self.ask(s, id)
            if row.kind == NodeKind.ComptimeBlock { continue }
            if state == State.Wrong { self.decls.break_name(id) }
            if state == State.Open { has_open = true }
        }
        self.all_declared = self.decls.broken.is_empty() && !has_open
        for id in ids.rows(first, self.decls.end()) {
            let row = self.decls.rows[checked id]
            if row.owner != NO_ROW || (self.is_whole(id) && (!is_type(row.kind) || self.state(id) != State.Open)) { continue }
            self.all_declared = false
            // Its attribute can be wrong, and then so is each bound with it.
            if row.kind == NodeKind.Trait && row.flags & decls.WRONG == 0 { let _ = self.unsure.insert(row.name) }
        }
        for id in ids.rows(first, self.decls.end()) {
            let row = self.decls.rows[checked id]
            let is_checked = row.owner == NO_ROW && (is_type(row.kind) || row.kind == NodeKind.Fn || row.kind == NodeKind.ExternFn || row.kind == NodeKind.ExternLet)
            if is_checked && self.is_whole(id) && self.is_alone(s, id) {
                let state = self.ask(s, id)
                match if row.kind == NodeKind.ExternFn && state == State.Right { self.check_c_name(s, all, id) } else if row.kind == NodeKind.Fn && state == State.Right { self.check_export(s, all, id) } else { state } {
                    State.Wrong => self.decls.break_name(id),
                    State.Open => {
                        let _ = self.unsure.insert(row.name)
                        // Its impls may be wrong, and then nothing is said about bounds.
                        if is_type(row.kind) { for name in names.DERIVED[..] { if self.derives(s, id, name) { self.all_declared = false } } }
                    }
                    _ => {}
                }
            }
            if row.kind == NodeKind.Impl { self.check_impl(s, id) }
            self.check_callable(s, id)
            // Rust puts the derived impls behind the rest of a module.
            if id.plus(1) == self.decls.end() || self.decls.rows[checked id.plus(1)].file != row.file { self.check_derived(s, row.file) }
        }
        let _ = self.check_waiting(s)
        self.check_references(s, all)
        // Last, as in Rust, so that all wrong names are known.
        for id in ids.rows(first, self.decls.end()) {
            let row = self.decls.rows[checked id]
            if row.kind != NodeKind.Trait || row.flags & decls.WRONG != 0 { continue }
            for member in ids.rows(id.plus(1), id.plus(1).plus(self.spot(s, id).part.members)) {
                if self.decls.rows[checked member].kind != NodeKind.Fn { continue }
                if !self.is_whole(id) || !self.check_in_trait(s, member) { self.decls.mark(member, decls.OPEN) }
            }
        }
        self.first_by_bounds = self.errors.len()
        if self.all_declared { for id in ids.rows(first, self.decls.end()) { self.check_by_bounds(s, id) } }
        self.is_naming = false
    }

    // The derived impls of a type that is wrong are wrong too, and hide the names in them.
    fn check_derived(inout self, s: Sources, file: FileId) {
        let first = self.decls.files[checked file].first
        for id in ids.rows(first, self.decls.end()) {
            let row = self.decls.rows[checked id]
            if row.file != file { return }
            if !is_type(row.kind) || row.flags & decls.WRONG != 0 || !self.is_alone(s, id) { continue }
            let state = if self.is_whole(id) { self.state(id) } else { State.Open }
            if state != State.Wrong && state != State.Open { continue }
            for name in names.DERIVED[..] {
                if !self.derives(s, id, name) && (name != names.CLONE || !self.derives(s, id, names.COPY)) { continue }
                let of = self.decls.item(STD, name)
                for member in ids.rows(of, of.plus(1).plus(self.spot(s, of).part.members)) {
                    let hidden = self.decls.rows[checked member].name
                    if state == State.Wrong { self.decls.hide(hidden) } else { let _ = self.unsure.insert(hidden) }
                }
            }
        }
    }

    // Checks the types in the head of a method of a trait, whatever `Self` and its type parameters are. `false` if something
    // is not checked yet. The result is not kept: that of `ask` also says what the arguments of a call have to be.
    fn check_in_trait(inout self, s: Sources, id: RowId) -> bool {
        let at = self.spot(s, id)
        let place = Place(row: id, module: self.decls.module(self.decls.rows[checked id]), part: at.part, is_shown: true, is_form: false)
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
                if ty == check_types.ERROR || !self.has_param(ty) || !self.has_samples(s, at) { return true }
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
        self.check_equals(s, file, at, spot.decl)?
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
            Kind.Fixed => ty >= check_types.BOOL && ty <= check_types.STR,
            Kind.Array => self.has_sample(item.a),
            Kind.Tuple => {
                for part in self.pool.list(item) { if !self.has_sample(part) { return false } }
                true
            }
            _ => false,
        }
    }

    // The bounds of a type parameter, and those of its associated types.
    pub fn check_bounds(inout self, s: Sources, file: File, at: Place, spot: Spot, id: u32) -> Result[u32, Fail] {
        let generic = file.tree.node(at.part, id)
        let (from, generics) = file.tree.generics(at.part, spot.decl)
        let count = file.tree.number(at.part, generic.b)
        for b in 0..count { let _ = self.find_trait(s, at, id, file.tree.number(at.part, generic.b + 1 + b), names.NO_NAME)? }
        for b in 0..count {
            let of = self.find_trait(s, at, id, file.tree.number(at.part, generic.b + 1 + b), names.NO_NAME)?
            for member in ids.rows(of.plus(1), of.plus(1).plus(self.spot(s, of).part.members)) {
                let m = self.decls.rows[checked member]
                if m.kind != NodeKind.AssocType { continue }
                for g in 0..generics {
                    let node = file.tree.number(at.part, from + g)
                    let bound = file.tree.node(at.part, node)
                    if bound.kind != NodeKind.AssocBound || bound.a != m.name || file.tree.number(at.part, bound.b) != generic.a { continue }
                    for i in 0..file.tree.number(at.part, bound.b + 2) {
                        let row = self.find_trait(s, at, node, file.tree.number(at.part, bound.b + 3 + i), names.NO_NAME)?
                        if self.lang(s, row).0 == names.SIMD_ELEM { return self.fail(s, at, ErrorKind.ElementOf, node, bound.a, generic.a, check_types.ERROR) }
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
                if self.assoc_of(of, bound.a) != NO_ROW { is_known = true }
            }
            if !is_known { return self.fail(s, at, ErrorKind.NoBound, node, bound.a, generic.a, check_types.ERROR) }
        }
        Ok(0)
    }

    // The methods of an impl without type parameters.
    fn check_impl(inout self, s: Sources, id: RowId) {
        let row = self.decls.rows[checked id]
        let at = self.spot(s, id)
        if row.flags & (decls.WRONG | decls.LEFT_OUT) != 0 || s.file(at.which).tree.generics(at.part, at.decl).1 > 0 { return }
        if self.ask(s, id) != State.Right || !self.is_alone(s, id) { return }
        let ty = self.of(id)[checked 0]
        if self.pool.item(ty).kind == Kind.Declared && self.check_size(s, ty).is_err() { return }
        for member in ids.rows(id.plus(1), id.plus(1).plus(at.part.members)) {
            let m = self.decls.rows[checked member]
            if m.kind != NodeKind.Fn || m.flags & (decls.WRONG | decls.OPEN) != 0 || !self.is_alone(s, member) { continue }
            if self.are_right(s, id, id.plus(1).plus(at.part.members)) { let _ = self.ask(s, member) }
        }
    }

    // Whether the associated types of an impl are right: Rust asks for them before each method.
    pub fn are_right(inout self, s: Sources, id: RowId, end: RowId) -> bool {
        if !self.is_of_trait(s, id.plus(1)) { return true }
        for member in ids.rows(id.plus(1), end) {
            if self.decls.rows[checked member].kind != NodeKind.AssocType { continue }
            let state = self.ask(s, member)
            if state == State.Wrong || state == State.Open { return false }
        }
        true
    }

    // Whether all types are there without a use: there are no parameters, also none for `io: Io`, a function or a value.
    pub fn is_alone(self, s: Sources, id: RowId) -> bool {
        match self.facts_of(id) {
            Some(facts) => match facts.is_alone {
                Some(is_alone) => return is_alone,
                None => {}
            },
            None => {}
        }
        self.finds_alone(s, id)
    }

    pub fn facts_of(self, id: RowId) -> Option[Facts] {
        self.facts.get(id)
    }

    fn note_rows(inout self, s: Sources) {
        let of_std = self.decls.first_of_program(s.std.len()).index()
        if self.decls.rows.len() - of_std < MANY_ROWS { return }
        var all = List[Facts].with_capacity(self.decls.rows.len())
        for id in self.decls.rows.ids() {
            let row = self.decls.rows[checked id]
            let owner = if row.kind == NodeKind.Impl { id } else { row.owner }
            let is_known = owner == NO_ROW || self.decls.rows[checked owner].kind != NodeKind.Impl || !self.of(owner).is_empty()
            let (lang, is_second_class) = self.lang(s, id)
            let is_fn = row.kind == NodeKind.Fn
            all.push(Facts(
                lang: lang,
                is_second_class: is_second_class,
                is_alone: if is_known { Some(self.finds_alone(s, id)) } else { None },
                own_params: self.own_params(s, id),
                value_params: self.value_params(s, id),
                fn_params: self.fn_params(s, id),
                has_values: is_fn && self.has_values(s, id),
            ))
        }
        self.facts = Table.from_list(move all)
    }

    fn finds_alone(self, s: Sources, id: RowId) -> bool {
        let row = self.decls.rows[checked id]
        let which = row.file
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let decl = s.file(which).tree.declaration(part)
        if s.file(which).tree.generics(part, decl).1 > 0 { return false }
        if row.owner != NO_ROW && !is_type(row.kind) && row.kind != NodeKind.Use && !self.is_alone(s, row.owner) { return false }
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

    fn is_open_target(self, s: Sources, id: RowId) -> bool {
        let of = self.of(id)
        if of.len() == 0 { return true }
        let item = self.pool.item(of[0])
        if item.kind != Kind.Declared { return item.kind != Kind.Fixed }
        let target = self.decls.rows[checked item.row()]
        let which = target.file
        let part = s.file(which).tree.parts[checked self.decls.part(item.row())]
        s.file(which).tree.generics(part, s.file(which).tree.declaration(part)).1 > 0
    }

    // `io: Io`, which stands for a type parameter with the bound `Io`, unless the name is something else there.
    pub fn is_io(self, file: File, part: Part, param: Node, id: RowId) -> bool {
        if param.kind == NodeKind.ComptimeParam || decls.is_self(param.kind) { return false }
        let ty = file.tree.node(part, param.b)
        if ty.kind != NodeKind.NameType || ty.a != names.IO || ty.b != names.NO_NAME || self.param_of(file, id, names.IO).0 != NO_ROW { return false }
        let row = self.decls.rows[checked id]
        let module = self.decls.module(row)
        if module == STD { return true }
        var other = self.decls.first(module, names.IO)
        while other != NO_ROW {
            let kind = self.decls.rows[checked other].kind
            if is_type(kind) || kind == NodeKind.Trait || kind == NodeKind.Use { return false }
            other = self.decls.next_same(other)
        }
        true
    }

    // Nothing is said about a type and what has it in it.
    pub fn leave_open(inout self, id: RowId) {
        self.results[checked id].state = State.Open
        let _ = self.unsure.insert(self.decls.rows[checked id].name)
    }

    fn members_of(inout self, s: Sources, row: RowId) -> Members {
        match self.member_lists.get(row.n) {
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
            let key = row.with(node.a)
            if !self.member_names.contains_key(key) { let _ = self.member_names.insert(key, of.start + i) }
            self.members.push(Member(name: node.a, number: i, first: first, count: fields, is_pub: is_pub))
            first += fields
        }
        let _ = self.member_lists.insert(row.n, made.clone())
        made
    }

    // The field of a `type` or the variant of an `enum` with this name.
    pub fn member_of(inout self, s: Sources, row: RowId, name: u32) -> Option[Member] {
        let _ = self.members_of(s, row)
        let at = self.member_names.get(row.with(name))?
        Some(self.members[checked at.to_usize()])
    }

    // All of them, in the order of the declaration.
    pub fn member_at(inout self, s: Sources, row: RowId, number: u32) -> Member {
        self.members[checked (self.members_of(s, row).start + number).to_usize()]
    }

    pub fn member_count(inout self, s: Sources, row: RowId) -> u32 {
        self.members_of(s, row).count
    }

    // The number of the first private field of a `type`, or `NONE`.
    pub fn first_private(inout self, s: Sources, row: RowId) -> u32 {
        self.members_of(s, row).private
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

    // The result of a row, made now if it is not there. A type without parameters is checked for its size too.
    pub fn ask(inout self, s: Sources, id: RowId) -> State {
        let row = self.decls.rows[checked id]
        let is_whole = is_type(row.kind) && self.decls.module(row) != STD && self.open == 0 && !self.is_loose && self.is_alone(s, id)
        if !is_whole { return self.ask_row(s, id) }
        let known = self.state(id)
        if known != State.New && known != State.Right && known != State.Wrong { return known }
        self.pool.start()
        let ty = self.pool.end_row(Kind.Declared, id)
        if self.size_of(ty) != Size.Unknown { return known }
        let size = state_of(self.check_size(s, ty))
        if size == State.Open && self.state(id) == State.Right { self.results[checked id].state = State.Open }
        self.state(id)
    }

    pub fn ask_row(inout self, s: Sources, id: RowId) -> State {
        let known = self.state(id)
        if known != State.New { return known }
        let row = self.decls.rows[checked id]
        let which = row.file
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let decl = s.file(which).tree.declaration(part)
        let module = self.decls.module(row)
        let is_by_bounds = self.is_by_bounds(s, id) && self.decls.rows[checked (if row.owner == NO_ROW { id } else { row.owner })].kind != NodeKind.Trait
        let is_shown = module != STD && (row.kind == NodeKind.Impl || row.kind == NodeKind.ComptimeLet || row.kind == NodeKind.ComptimeBlock || is_by_bounds || self.is_alone(s, id))
        let at = Place(row: id, module: module, part: part, is_shown: is_shown, is_form: false)
        self.results[checked id].state = State.Running
        let by = self.by
        self.by = None
        let (base, needs, is_loose) = (self.parts.len(), self.needs, self.is_loose)
        self.needs = State.Right
        if row.kind != NodeKind.Impl && !self.is_alone(s, id) { self.is_loose = true }
        let of_bounds = if is_by_bounds { self.check_generics(s, s.file(which), at, Spot(which: which, part: part, decl: decl)) } else { Ok(()) }
        let made = match of_bounds {
            Err(fail) => Result[u32, Fail].Err(fail),
            Ok(_) => match row.kind {
                NodeKind.Fn => self.checked_signature(s, s.file(which), at, decl),
                NodeKind.ExternFn => self.c_signature(s, s.file(which), at, decl),
                NodeKind.ExternLet => self.c_global(s, s.file(which), at, decl),
                NodeKind.Type => self.fields(s, s.file(which), at, decl),
                NodeKind.Enum => self.variants(s, s.file(which), at, decl),
                NodeKind.Impl => self.target(s, s.file(which), at, decl),
                NodeKind.ComptimeLet => self.constant(s, s.file(which), at, decl),
                NodeKind.ComptimeBlock => self.comptime_block(s, at, decl),
                NodeKind.AssocType => self.assoc_type(s, s.file(which), at, decl),
                _ => Err(Fail.Open),
            },
        }
        var state = state_of(made)
        // A call still finds its type arguments and what they lack.
        if state == State.Wrong && is_by_bounds && row.kind == NodeKind.Fn && !self.is_wrong_head {
            self.parts.truncate(base)
            self.is_wrong_head = true
            let types = self.signature(s, s.file(which), Place(row: id, module: module, part: part, is_shown: false, is_form: false), decl)
            self.is_wrong_head = false
            if types.is_err() { self.parts.truncate(base) }
        }
        self.is_loose = is_loose
        self.by = by
        if state == State.Right { state = self.needs }
        self.needs = needs
        let start = self.lists.len()
        for i in base..self.parts.len() { self.lists.push(self.parts[checked i]) }
        let count = self.lists.len() - start
        self.parts.truncate(base)
        self.results[checked id] = HeadResult(state: state, start: start.wrapping_to_u32(), count: count.wrapping_to_u32())
        state
    }

    // Checks the types of the fields again for a type with these arguments: with its parameters, nobody asks if they are `Sendable`.
    pub fn check_fields_with(inout self, s: Sources, id: RowId, ty: u32) -> Result[(), Fail] {
        self.check_head_with(s, id, Subst(module: self.decls.module(self.decls.rows[checked id]), row: id, of: ty, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: NO_ROW, other: NONE, own: NONE))
    }

    // Checks the head of a function of the program with other types for its parameters, one of which lends something. The bounds do
    // not say that it may not.
    pub fn check_head_with(inout self, s: Sources, id: RowId, by: Subst) -> Result[(), Fail] {
        let at = self.spot(s, id)
        let place = Place(row: id, module: self.decls.module(self.decls.rows[checked id]), part: at.part, is_shown: true, is_form: false)
        let (before, base, needs, is_loose) = (self.by, self.parts.len(), self.needs, self.is_loose)
        self.by = Some(by)
        self.is_loose = false
        let made = match at.decl.kind {
            NodeKind.Type => self.fields(s, s.file(at.which), place, at.decl),
            NodeKind.Enum => self.variants(s, s.file(at.which), place, at.decl),
            _ => self.signature(s, s.file(at.which), place, at.decl),
        }
        self.by = before
        self.is_loose = is_loose
        self.needs = needs
        self.parts.truncate(base)
        let _ = made?
        Ok(())
    }

    // With what `@export` asks for.
    fn checked_signature(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        let base = self.parts.len()
        let made = self.signature(s, file, at, decl)?
        if at.module == STD || !self.has_attribute(s, at.row, names.EXPORT) { return Ok(made) }
        if file.tree.generics(at.part, decl).1 > 0 || self.fn_params(s, at.row) > 0 { return self.fail(s, at, ErrorKind.ExportGeneric, NONE, decl.a, NONE, check_types.ERROR) }
        let t = file.tree.inside(at.part, decl)
        for p in 0..t.1 {
            if file.tree.node(at.part, file.tree.number(at.part, t.0 + p)).kind != NodeKind.Param { return self.fail(s, at, ErrorKind.ExportMarks, NONE, decl.a, NONE, check_types.ERROR) }
            self.check_c_type(s, at, self.parts[checked base + 1 + p.to_usize()], NONE, decl.a, c_calls.EXPORT_PARAM)?
        }
        self.check_c_type(s, at, self.parts[checked base], NONE, decl.a, c_calls.EXPORT_RESULT)?
        Ok(made)
    }

    // The result first, then the parameters.
    fn signature(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        let t = file.tree.inside(at.part, decl)
        if self.takes_fn_without_self(s, at.row) { return self.fail(s, at, ErrorKind.TakesFn, NONE, decl.a, NONE, check_types.ERROR) }
        let place = self.parts.len()
        self.parts.push(check_types.UNIT)
        var hidden = self.param_count(file, at.part, decl)
        for p in 0..t.1 {
            let param = file.tree.node(at.part, file.tree.number(at.part, t.0 + p))
            let ty = if decls.is_self(param.kind) {
                let of = self.self_type(s, at)?
                self.here(s, of)?
            } else if self.is_io(file, at.part, param, at.row) {
                hidden += 1
                self.pool.param(at.row, hidden - 1)
            } else {
                self.resolve(s, file, at, param.b)?
            }
            self.parts.push(ty)
        }
        let result = file.tree.number(at.part, decl.b + 1)
        if result == NONE { return if self.is_wrong_test(s, at.row, check_types.UNIT) { self.fail(s, at, ErrorKind.TestHead, NONE, names.NO_NAME, NONE, check_types.ERROR) } else { Ok(0) } }
        let node = file.tree.node(at.part, result)
        let is_never = node.kind == NodeKind.NameType && node.a == names.NEVER && node.b == names.NO_NAME
        var ty = if is_never { check_types.NEVER } else { self.resolve(s, file, at, result)? }
        if at.module != STD && !self.is_of_trait(s, at.row) && !self.is_returnable(s, ty)? { return self.fail(s, at, ErrorKind.InResult, NONE, decl.a, at.row.n, ty) }
        if self.is_wrong_test(s, at.row, ty) { return self.fail(s, at, ErrorKind.TestHead, NONE, names.NO_NAME, NONE, check_types.ERROR) }
        let flags = file.tree.number(at.part, decl.b)
        if flags & tree.LET_PLACE != 0 { ty = self.pool.of_type(Kind.LetPlace, ty) }
        if flags & tree.INOUT_PLACE != 0 { ty = self.pool.of_type(Kind.InoutPlace, ty) }
        self.parts[checked place] = ty
        Ok(0)
    }

    // Whether it is a `@test` with parameters or a result. Rust does not look at one that takes a function or a value.
    fn is_wrong_test(self, s: Sources, id: RowId, result: u32) -> bool {
        if !self.has_attribute(s, id, names.TEST) || self.value_params(s, id) > 0 || self.fn_params(s, id) > 0 { return false }
        let at = self.spot(s, id)
        result != check_types.UNIT || s.file(at.which).tree.inside(at.part, at.decl).1 > 0 || s.file(at.which).tree.generics(at.part, at.decl).1 > 0
    }

    // Whether it is a function of a type that takes functions and no `self`.
    fn takes_fn_without_self(self, s: Sources, id: RowId) -> bool {
        if self.decls.rows[checked id].owner == NO_ROW || self.fn_params(s, id) == 0 || self.is_of_trait(s, id) { return false }
        let at = self.spot(s, id)
        let first = s.file(at.which).tree.inside(at.part, at.decl).0
        !decls.is_self(s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, first)).kind)
    }

    // Whether nothing can call it, as it takes both functions and values.
    pub fn is_uncallable(self, s: Sources, id: RowId) -> bool {
        self.decls.rows[checked id].kind == NodeKind.Fn && self.value_params(s, id) > 0 && self.fn_params(s, id) > 0 && !self.is_of_trait(s, id)
    }

    fn check_callable(inout self, s: Sources, id: RowId) {
        if !self.is_uncallable(s, id) { return }
        let row = self.decls.rows[checked id]
        let at = Place(row: id, module: self.decls.module(row), part: self.spot(s, id).part, is_shown: true, is_form: false)
        let _ = self.fail(s, at, if self.takes_fn_without_self(s, id) { ErrorKind.TakesFn } else { ErrorKind.TakesBoth }, NONE, row.name, NONE, check_types.ERROR)
        self.results[checked id].state = State.Wrong
        // A free function keeps its name.
        if row.owner != NO_ROW { self.decls.mark(id, decls.WRONG) }
    }

    // Whether it is a member of a trait or of an impl of one.
    pub fn is_of_trait(self, s: Sources, id: RowId) -> bool {
        let owner = self.decls.rows[checked id].owner
        if owner == NO_ROW { return false }
        let above = self.spot(s, owner)
        above.decl.kind == NodeKind.Trait || (above.decl.kind == NodeKind.Impl && s.file(above.which).tree.number(above.part, above.decl.b + 1) != names.NO_NAME)
    }

    fn c_global(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        let ty_node = file.tree.number(at.part, decl.b + 1)
        let ty = self.resolve(s, file, at, ty_node)?
        self.check_c_type(s, at, ty, ty_node, decl.a, c_calls.FIELD)?
        self.parts.push(ty)
        Ok(1)
    }

    fn c_signature(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        let place = self.parts.len()
        self.parts.push(check_types.UNIT)
        let t = file.tree.inside(at.part, decl)
        for p in 0..t.1 {
            let param = file.tree.node(at.part, file.tree.number(at.part, t.0 + p))
            let ty = self.resolve(s, file, at, param.b)?
            self.check_c_type(s, at, ty, file.tree.number(at.part, t.0 + p), param.a, c_calls.PARAM)?
            self.parts.push(ty)
        }
        let result = file.tree.number(at.part, decl.b + 1)
        if result == NONE { return Ok(0) }
        let ty = self.resolve(s, file, at, result)?
        self.check_c_type(s, at, ty, result, decl.a, c_calls.RESULT)?
        self.parts[checked place] = ty
        Ok(0)
    }

    fn fields(inout self, s: Sources, file: File, at: Place, decl: Node) -> Result[u32, Fail] {
        let t = file.tree.inside(at.part, decl)
        if t.1 == 0 && at.module != STD && self.has_attribute(s, at.row, names.SOA) { return self.fail(s, at, ErrorKind.NoColumns, NONE, decl.a, NONE, check_types.ERROR) }
        let is_c = at.module != STD && self.has_attribute(s, at.row, names.C)
        for f in 0..t.1 {
            let id = file.tree.number(at.part, t.0 + f)
            let field = file.tree.node(at.part, id)
            let ty = self.resolve(s, file, at, field.b)?
            // Whether another type lends is known when all types are there: see `check_lent_fields`.
            if is_view(self.pool.item(ty).kind) {
                return self.fail(s, at, ErrorKind.InField, id, field.a, at.row.n, ty)
            }
            if is_c { self.check_c_type(s, at, ty, id, field.a, c_calls.FIELD)? }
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
                if is_view(self.pool.item(ty).kind) { return self.fail(s, at, ErrorKind.InVariant, id, variant.a, at.row.n, ty) }
                self.parts.push(ty)
            }
        }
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
        let made = self.named(s, at, NONE, decl.a, file.tree.number(at.part, decl.b + 2), base)?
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

    pub fn self_type(inout self, s: Sources, at: Place) -> Result[u32, Fail] {
        let owner = self.decls.rows[checked at.row].owner
        if owner == NO_ROW { return Err(Fail.Open) }
        if self.decls.rows[checked owner].kind == NodeKind.Trait { return Ok(self.pool.param(owner, check_types.SELF)) }
        let state = self.ask(s, owner)
        if !is_known(state) { return Err(Fail.Open) }
        if state == State.NoViews { self.no_views() } else if state == State.Needs { self.needs = State.Needs }
        let ty = self.of(owner)[checked 0]
        if at.module != STD && !at.is_form && !self.is_loose && self.open == 0 && self.pool.item(ty).kind == Kind.Declared && !self.has_param(ty) { self.check_size(s, ty)? }
        Ok(ty)
    }

    // The `Self` of an impl of a program, once it is known to cover the type with this head: with the parameters of the impl.
    pub fn set_self(inout self, id: RowId, head: u32, count: u32) {
        var ty = if head == impls.SLICE || head == impls.SLICE_MUT { check_types.ERROR } else { impls.fixed_of(head) }
        if impls.is_row(head) {
            for i in 0..count {
                let param = self.pool.param(id, i)
                self.parts.push(param)
            }
            let base = self.parts.len() - count.to_usize()
            ty = self.ended(Kind.Declared, head, base)
        } else if ty == check_types.ERROR {
            let param = self.pool.param(id, 0)
            ty = self.pool.of_type(if head == impls.SLICE { Kind.Slice } else { Kind.SliceMut }, param)
        }
        self.results[checked id] = HeadResult(state: State.Right, start: self.lists.len().wrapping_to_u32(), count: 1)
        self.lists.push(ty)
    }

    // The associated type with this name in a trait or an impl of one, or `NO_ROW`.
    pub fn assoc_of(self, owner: RowId, name: u32) -> RowId {
        var link = self.impls.first(owner.n, name)
        while link != NONE {
            let row = self.impls.row(link)
            if self.decls.rows[checked row].kind == NodeKind.AssocType { return row }
            link = self.impls.next(link)
        }
        NO_ROW
    }

    // The method with this name in a trait, or `NO_ROW`.
    pub fn method_of(self, of: RowId, name: u32) -> RowId {
        var link = self.impls.first(of.n, name)
        while link != NONE {
            let row = self.impls.row(link)
            if self.decls.rows[checked row].kind == NodeKind.Fn { return row }
            link = self.impls.next(link)
        }
        NO_ROW
    }

    // The trait of an impl, or `NO_ROW`.
    pub fn trait_of(inout self, s: Sources, id: RowId) -> RowId {
        let at = self.spot(s, id)
        let name = s.file(at.which).tree.number(at.part, at.decl.b + 1)
        if name == names.NO_NAME { return NO_ROW }
        let place = Place(row: id, module: self.decls.module(self.decls.rows[checked id]), part: at.part, is_shown: false, is_form: true)
        self.find_trait(s, place, NONE, name, s.file(at.which).tree.number(at.part, at.decl.b)).unwrap_or(NO_ROW)
    }

    // The type that an associated type of an impl is.
    pub fn value_of(inout self, s: Sources, member: RowId, is_form: bool) -> Result[u32, Fail] {
        if is_form {
            let at = self.spot(s, member)
            if at.decl.b == NONE { return Err(Fail.Open) }
            // It stands for itself.
            if self.open_forms > MOST_OPEN { return Err(Fail.Reported) }
            self.open_forms += 1
            let place = Place(row: member, module: self.decls.module(self.decls.rows[checked member]), part: at.part, is_shown: false, is_form: true)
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
}
