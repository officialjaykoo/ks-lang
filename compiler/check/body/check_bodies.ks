// The check of bodies: a part of the syntax tree to a `hir.Body`. Its other methods are in the files of this folder.
//
// A statement that fails is left out, and the names that it declares are broken: another statement that uses one fails
// too, without an error of its own. A block with such a statement fails, so that nothing around it is checked against a
// type that nobody knows. What waits for a later job fails with `Fail.Open` and makes the body open, and all else goes on.

use base.ids
use base.ids.FileId
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.ty.abilities.Answer
use check.borrow.addresses
use check.body.check_calls
use check.body.check_calls.MarkedArg
use check.body.check_casts
use check.body.check_closures
use check.body.check_columns.InPlace
use check.decl.decls
use check.decl.decls.STD
use check.borrow.access.Builder
use check.body.derived
use check.ty.elements.Site
use check.body.parallel_check.Crew
use check.body.check_exprs
use check.decl.heads
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.State
use check.body.hir
use check.body.hir.Body
use check.body.hir.Local
use check.body.hir.Op
use check.borrow.check_regions
use check.borrow.check_regions.Opened
use check.body.instances
use check.body.instances.Instances
use check.body.iters
use check.body.check_lanes
use check.body.check_loops
use check.body.check_loops.Virtual
use check.body.check_matches
use check.body.check_matches.OpenMatch
use check.body.methods
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.body.check_places
use check.body.probe.ProbeResult
use check.body.sym_index
use check.body.sym_index.SymIndex
use check.body.sym_index.SymKind
use check.body.sym_index.SymTarget
use check.body.raw
use check.body.requires
use check.borrow.loan_calls
use check.borrow.loans.Loans
use check.borrow.moves
use check.body.operators
use check.borrow.moves.Moves
use check.body.check_parallel
use check.diag.suspicious_code
use check.body.std_bodies
use check.body.check_stmts
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part
use std.collections.Table

// What is known about a local.
pub comptime let READ: u32 = 1
pub comptime let ASSIGNED: u32 = 2
// It belongs to someone else, so nothing can move out of it.
pub comptime let BORROWED: u32 = 4
// Its statement failed.
pub comptime let BROKEN: u32 = 8
// It was named, also in an assignment to it.
pub comptime let NAMED: u32 = 16
// It is one of `virtuals`.
pub comptime let VIRTUAL: u32 = 32
// From this bit on: the number of the one in `matches` that the local gets a part of, plus 1.
pub comptime let MATCH: u32 = 8

// Where the check is.
pub comptime let IN_DEFER: u32 = 1
pub comptime let IN_UNSAFE: u32 = 2
pub comptime let IN_RELAXED: u32 = 4
// The first error ends the check, and is not recorded.
pub comptime let IN_PEEK: u32 = 8
// A branch of an `if` whose condition is not known.
pub comptime let IN_BRANCH: u32 = 16
// The code runs at compile time, and is no part of the function around it.
pub comptime let IN_EARLY: u32 = 32
// The body of a `par for`, and not a closure in it.
pub comptime let IN_PAR: u32 = 64
pub comptime let IN_WRITE_LHS: u32 = 128
// It is that of a closure.
pub comptime let IN_CLOSURE: u32 = 128

// A variable of the open blocks, for the check that it is read.
@derive(Copy)
pub type Declared {
    pub local: u32,
    pub node: u32,
    // There is another variable with its name around it.
    pub hides: bool,
}

// A name that means another local again when the block ends.
@derive(Copy)
type Hidden {
    name: u32,
    local: u32,
}

// What goes back if a statement fails.
@derive(Copy)
pub type Point {
    hidden: usize,
    waiting: usize,
    declared: usize,
    loops: usize,
    flags: u32,
    uses_broken: bool,
    head_errors: usize,
}

// The rows of std that have rules of their own.
@derive(Copy)
pub type StdRows {
    pub option: RowId,
    pub result: RowId,
    pub string: RowId,
    pub list: RowId,
    pub bytes: RowId,
    pub deque: RowId,
    pub table: RowId,
    // The trait `Index`.
    pub index: RowId,
}

@derive(Copy, Eq, Show)
pub enum BodyState {
    Unchecked,
    Running,
    Right,
    Open,
    Wrong,
}

// All bodies of a program.
@derive(Clone)
pub type Bodies {
    pub errors: List[BodyError],
    // By row.
    pub states: Table[RowId, BodyState],
    // The number in `bodies` of each row that is right.
    pub numbers: Table[RowId, u32],
    pub bodies: List[Body],
    // The rows of functions and the numbers of their parameters that `requires` asks something of.
    pub about: Set[u64],
    // Values that a `match` leaves out, for its error: see `matches`.
    pub missing: List[u32],
    // The uses of functions with values as arguments, in all bodies.
    pub wanted: List[u32],
    pub instances: Instances,
    // The arguments with `checked` of all bodies.
    pub marked: List[MarkedArg],
    // For functions with `T: SimdElem + Q`, see `elements.ks`: the trait of each call on a `T`, by row and node; the rows that are done; and
    // while one of these is checked, its row and the calls in it.
    pub chosen: Map[u64, u32],
    pub are_chosen: Set[RowId],
    pub sites_of: RowId,
    pub sites: List[Site],
    // The types that only stand in for another in this check, each with that one.
    pub stands: List[(u32, u32)],
    // How many instances and bodies there were before `hidden.add`.
    pub own: Option[(usize, usize)],
    // Optional LSP probe identifier and captured result (NO_NAME during normal compiles).
    pub probe_name: u32,
    pub probe: ProbeResult,
    // Optional LSP symbol index recording (false during normal compiles).
    pub record_syms: bool,
    pub syms: SymIndex,
}

impl Bodies {
    // The body of an instance that nothing asked for.
    pub fn add_instance(inout self, item: u32, row: RowId, move body: Body) {
        let number = self.bodies.len().wrapping_to_u32()
        self.bodies.push(move body)
        self.instances.add(item, row, number)
    }

    // Of a program with this number of rows.
    pub fn new(count: usize) -> Bodies {
        Bodies(
            errors: List.new(), states: Table.from_list(List[BodyState].filled(count, BodyState.Unchecked)), numbers: Table.from_list(List[u32].filled(count, NONE)), bodies: List.new(),
            about: Set.new(), missing: List.new(), wanted: List.new(), instances: Instances.new(), marked: List.new(),
            chosen: Map.new(), are_chosen: Set.new(), sites_of: NO_ROW, sites: List.new(), stands: List.new(), own: None,
            probe_name: names.NO_NAME, probe: ProbeResult.empty(),
            record_syms: false, syms: SymIndex.new(),
        )
    }
}

// What all checkers know of the names.
pub type Tables {
    // Of each name: whether it starts with `_`.
    pub private: List[bool],
    // The functions that only std can call: see `raw.ks`.
    pub raws: Map[u32, u32],
    // The rows of the `enum`s of std that a later std may add variants to.
    growing: Set[RowId],
    // The names that the `show` and `debug` of `@derive` write.
    pub texts: Map[u32, String],
    // All of them, for text that is parsed while bodies are checked.
    pub names: Names,
}

impl Heads {
    // Keeps the names of the types that derive `Show` or `Debug`, and of what is in them.
    pub fn note_texts(inout self, s: Sources, all: Names) {
        if !self.tables.texts.is_empty() { return }
        for id in self.decls.rows.ids() {
            let row = self.decls.rows[checked id]
            if !heads.is_type(row.kind) || (!self.derives(s, id, names.SHOW) && !self.derives(s, id, names.DEBUG)) { continue }
            let _ = self.tables.texts.insert(row.name, all.name(row.name).to_string())
            let at = self.spot(s, id)
            let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
            for i in 0..count {
                let name = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + i)).a
                let _ = self.tables.texts.insert(name, all.name(name).to_string())
            }
        }
    }
}

impl Tables {
    pub fn text(self, name: u32) -> Str {
        match self.texts.get(name) {
            Some(text) => text.as_str(),
            None => "",
        }
    }

    pub fn new() -> Tables {
        Tables(private: List.new(), raws: Map.new(), growing: Set.new(), texts: Map.new(), names: Names.empty())
    }

    pub fn copied(self) -> Tables {
        Tables(private: self.private.clone(), raws: self.raws.clone(), growing: self.growing.clone(), texts: self.texts.clone(), names: self.names.copied())
    }

    pub fn fill(inout self, of: decls.Decls, all: Names) {
        if !self.private.is_empty() { return }
        for id in 0..all.len() { self.private.push(all.name(id.wrapping_to_u32()).starts_with("_")) }
        self.raws = raw.table(all)
        self.names = all.copied()
        for id in of.rows.ids() {
            let row = of.rows[checked id]
            if of.module(row) == STD && row.kind == NodeKind.Enum && all.name(row.name).ends_with("Error") { let _ = self.growing.insert(move id) }
        }
    }
}

pub type Checker {
    pub body: Body,
    // Of each node: whether nothing behind it runs.
    pub ends: List[bool],
    pub which: FileId,
    pub module: ModuleId,
    pub part: Part,
    pub flags: u32,
    // Of each local.
    pub states: List[u32],
    // What reads the body once it is right.
    pub flow: Builder,
    pub moves: Moves,
    pub loans: Loans,
    // The local that each name means now, plus 1.
    pub locals: List[u32],
    hidden: List[Hidden],
    // Of each name: whether it starts with `_`.
    pub private: List[bool],
    // The children of the nodes that are not finished. The last list on it is the innermost one.
    pub waiting: List[u32],
    pub declared: List[Declared],
    // Of each loop around: whether a `break` leaves it.
    pub loops: List[bool],
    // How many of them are around the `defer` that is looked at.
    pub before_defer: usize,
    pub virtuals: List[Virtual],
    // The closure on an element of a list with columns that is checked as a part of the body.
    pub in_place: Option[InPlace],
    // Those around whose variables may still take the value away.
    pub matches: List[OpenMatch],
    // Lists of patterns, one behind the other, while a `match` is checked.
    pub rows: List[u32],
    pub missing: List[u32],
    // The rows of the `enum`s of std that a later std may add variants to.
    pub growing: Set[RowId],
    // A statement used a name whose declaration failed.
    pub uses_broken: bool,
    // A branch was left out, because its condition is known.
    pub skips_branch: bool,
    // A statement failed because of an error in another declaration.
    lacks_stmt: bool,
    // The block of the function.
    whole_block: u32,
    // The variables that got a new value in such a statement.
    pub left_out: List[u32],
    // The body is that of a closure that several threads may call at once.
    pub is_frozen: bool,
    // The body, or that of the closure, makes an `Io` of its own.
    pub makes_io: bool,
    // The next closure that is checked is started once, as a thread or task, and the body is that of such a one: it may give away what it
    // captured.
    pub starts_once: bool,
    pub runs_once: bool,
    // The first local of the function or closure behind its parameters.
    pub first_inner: u32,
    // The locals of closures that captured something, each with the local that it was.
    pub outer: List[(u32, u32)],
    // The regions that it opens.
    pub opened: List[Opened],
    // The first and last token of a `par for` while its body is checked, for errors about all of it.
    pub whole: Option[(u32, u32)],
    pub is_open: bool,
    // The body is that of an instance, so the generic one is right.
    pub is_again: bool,
    // The body has types or values that are others in each instance, and whether it is checked with these.
    pub varies: bool,
    pub is_instance: bool,
    // The error of what just failed, if nobody recorded it.
    pub pending: Option[BodyError],
    pub errors: List[BodyError],
    pub marked: List[MarkedArg],
    // The values of the literals in the condition of `requires`, by node.
    pub literals: Map[u32, u128],
    pub in_requires: bool,
    // A node that is no name but stands for a local, and that: see `table_part` in `early.ks`.
    pub standing: (u32, u32),
    pub std: StdRows,
}

// Checks each function of the program that Rust checks without a use, and once each one with type parameters: see `by_bounds.ks`.
pub fn check(inout h: Heads, s: Sources, all: Names) -> Bodies {
    if s.program.modules.is_empty() { return Bodies.new(h.decls.rows.len()) }
    h.tables.fill(h.decls, all)
    h.note_texts(s, all)
    var c = h.checker()
    h.check_ahead(s)
    for id in ids.rows(h.decls.first_of_program(s.std.len()), h.decls.end()) {
        if h.decls.rows[checked id].kind == NodeKind.Fn && h.code.states[checked id] == BodyState.Unchecked { check_one(&c, &h, s, id) }
    }
    c.hand_over(&h)
    derived.check_all_types(&c, &h, s)
    let count = h.code.errors.len()
    if h.wants_std { std_bodies.want_all(&c, &h, s) }
    instances.check(&c, &h, s)
    c.hand_over(&h)
    h.crew = Crew.new()
    // Those with the function that an instance takes come first.
    var errors = List[BodyError].with_capacity(h.code.errors.len())
    errors.extend_from_slice(h.code.errors[checked count..])
    errors.extend_from_slice(h.code.errors[checked ..count])
    swap(&errors, &h.code.errors)
    h.early.missing = h.code.missing.clone()
    var found = Bodies.new(0)
    swap(&found, &h.code)
    var marked = List[MarkedArg].new()
    swap(&marked, &found.marked)
    requires.check_marked(marked, h, s, &found)
    if found.record_syms {
        sym_index.collect_heads_syms(h, s, all, &found.syms)
        found.syms.finish()
    }
    found
}

// Checks a function of the program, if Rust does.
pub fn check_one(inout c: Checker, inout h: Heads, s: Sources, id: RowId) {
    // Those are checked with the values.
    if !is_checked(&h, s, id) || h.has_values(s, id) { return }
    // A test with parameters or a result is wrong as a whole.
    if (!h.is_alone(s, id) || h.of(id).len() != 1 || h.of(id)[checked 0] != check_types.UNIT) && h.has_attribute(s, id, names.TEST) { return }
    let at = h.spot(s, id)
    if s.file(at.which).tree.number(at.part, at.decl.b + 3) == NONE { return }
    if h.take_body(id) { return }
    let (trace, wanted, marked) = (h.trace(c), h.code.wanted.len(), c.marked.len())
    h.code.states[checked id] = BodyState.Running
    c.start(h, id, at.which, at.part)
    // Something may be checked in between.
    var before = (List[hir.Asked].new(), Set[u64].new())
    swap(&before.0, &h.asked)
    swap(&before.1, &h.noted)
    h.notes = !h.is_alone(s, id)
    let is_right = c.function(&h, s, s.file(at.which), at.decl)
    h.notes = false
    c.body.asked = h.take_asked()
    swap(&before.0, &h.asked)
    swap(&before.1, &h.noted)
    note_facts(&h, c.body, id)
    let state = if c.is_open { BodyState.Open } else if is_right { BodyState.Right } else { BodyState.Wrong }
    h.code.states[checked id] = state
    if state == BodyState.Right {
        c.body.is_settled = h.trace(c) == trace
        c.body.wanted.extend_from_slice(h.code.wanted[checked wanted..])
        c.body.marked.extend_from_slice(c.marked[checked marked..])
    }
    c.hand_over(&h)
    if state != BodyState.Right { return }
    h.code.numbers[checked id] = h.code.bodies.len().wrapping_to_u32()
    h.code.bodies.push(c.body.take())
}

// The parameters that `requires` asks something of.
pub fn note_facts(inout h: Heads, body: Body, id: RowId) {
    for fact in body.facts {
        for t in body.terms[checked fact.first.to_usize()..fact.first.to_usize() + fact.count.to_usize()] {
            if t.kind != hir.IS_LEN && body.path(t).is_empty() { let _ = h.code.about.insert(id.with(t.param)) }
        }
    }
}

// Whether the head of a function is right, as far as its body needs it.
pub fn is_checked(inout h: Heads, s: Sources, id: RowId) -> bool {
    if h.is_alone(s, id) { return h.state(id) == State.Right }
    if !h.all_declared || !h.is_by_bounds(s, id) { return false }
    let row = h.decls.rows[checked id]
    if row.flags & (decls.WRONG | decls.OPEN) != 0 { return false }
    let is_of_trait = row.owner != NO_ROW && h.decls.rows[checked row.owner].kind == NodeKind.Trait
    // The head of a method of a trait is checked without the types that it has here.
    let state = if is_of_trait { h.ask(s, id) } else { h.state(id) }
    heads.is_known(state)
}

impl Checker {
    pub fn new(h: Heads) -> Checker {
        Checker(
            body: Body.new(NO_ROW),
            ends: List.new(),
            which: FileId(n: 0),
            module: STD,
            part: Part(token: 0, nodes: 0, node_count: 0, extra: 0, extra_count: 0, inner: 0, members: 0, close: 0),
            flags: 0,
            states: List.new(),
            flow: Builder.new(),
            moves: Moves.new(),
            loans: Loans.new(),
            locals: List[u32].filled(h.tables.private.len(), 0),
            hidden: List.new(),
            private: h.tables.private.clone(),
            waiting: List.new(),
            declared: List.new(),
            loops: List.new(),
            before_defer: 0,
            virtuals: List.new(),
            in_place: None,
            matches: List.new(),
            rows: List.new(),
            missing: List.new(),
            growing: h.tables.growing.clone(),
            uses_broken: false,
            skips_branch: false,
            lacks_stmt: false,
            whole_block: NONE,
            left_out: List.new(),
            is_frozen: false,
            makes_io: false,
            starts_once: false,
            runs_once: false,
            first_inner: 0,
            outer: List.new(), opened: List.new(), whole: None,
            is_open: false,
            is_again: false,
            varies: false,
            is_instance: false,
            pending: None,
            errors: List.new(),
            marked: List.new(),
            literals: Map.new(),
            in_requires: false,
            standing: (NONE, NONE),
            std: StdRows(
                option: h.decls.std_item(names.OPTION), result: h.decls.std_item(names.RESULT), string: h.decls.std_item(names.STRING),
                list: h.decls.std_item(names.LIST), bytes: h.decls.std_item(names.BYTES), deque: h.decls.std_item(names.DEQUE), table: h.decls.std_item(names.TABLE),
                index: h.decls.std_item(names.INDEX),
            ),
        )
    }

    pub fn start(inout self, h: Heads, row: RowId, which: FileId, part: Part) {
        self.body.clear(row)
        self.ends.clear()
        self.which = which
        self.module = h.decls.module(h.decls.rows[checked row])
        self.part = part
        self.flags = 0
        self.states.clear()
        self.uses_broken = false
        self.skips_branch = false
        self.is_frozen = false
        self.makes_io = false
        self.starts_once = false
        self.runs_once = false
        self.outer.clear()
        self.opened.clear()
        self.whole = None
        self.is_open = false
        self.pending = None
        self.standing = (NONE, NONE)
    }

    // Whether the body has no error, as far as it is checked.
    pub fn function(inout self, inout h: Heads, s: Sources, f: File, decl: tree.Node) -> bool {
        if f.tree.number(self.part, decl.b) & tree.UNSAFE != 0 { self.flags |= IN_UNSAFE }
        self.varies = !h.is_alone(s, self.body.row)
        self.lacks_stmt = false
        self.left_out.clear()
        self.is_instance = self.varies && (self.is_again || !h.has_type_params(s, self.body.row) || h.has_elements(s, self.body.row))
        match self.head_types(&h, s) {
            Ok(_) => {}
            Err(_) => {
                self.is_open = true
                self.waiting.clear()
                return false
            }
        }
        // The types of the head wait at the start of `waiting`.
        self.body.result = self.waiting[checked 0]
        let (from, count) = f.tree.inside(self.part, decl)
        for p in 0..count {
            let param = f.tree.node(self.part, f.tree.number(self.part, from + p))
            // Its value is known.
            if param.kind == NodeKind.ComptimeParam { continue }
            let ty = self.waiting[checked p.to_usize() + 1]
            let is_inout = param.kind == NodeKind.InoutParam || param.kind == NodeKind.InoutSelfParam
            let is_move = param.kind == NodeKind.MoveParam || param.kind == NodeKind.MoveSelfParam
            let copy = h.is_copy(s, ty)
            if copy == Answer.Unknown { self.is_open = true }
            let name = if param.kind == NodeKind.SelfParam || param.kind == NodeKind.InoutSelfParam || param.kind == NodeKind.MoveSelfParam { names.SELF } else { param.a }
            let id = self.add_local(name, ty, if is_inout { hir.IS_INOUT | hir.IS_VAR } else if is_move { hir.IS_MOVE | hir.IS_VAR } else { 0 })
            if h.code.record_syms { self.note_local_decl(&h, f, id, name, param.first, param.last) }
            if !is_move && copy != Answer.Yes { self.states[checked id.to_usize()] |= BORROWED }
        }
        self.body.params = self.body.locals.len().wrapping_to_u32()
        self.first_inner = self.body.params
        self.waiting.clear()
        let condition = f.tree.number(self.part, decl.b + 2)
        if condition != NONE {
            self.in_requires = true
            let r = self.requires (&h, s, f, condition)
            self.in_requires = false
            self.literals.clear()
            if r.is_err() {
                match r {
                    Err(Fail.Open) => { self.is_open = true }
                    _ => {}
                }
                self.end_function()
                return false
            }
        }
        let id = f.tree.number(self.part, decl.b + 3)
        self.whole_block = id
        let written = self.node(f, id)
        let never = self.body.result == check_types.NEVER
        let want = if never { check_types.UNIT } else { self.body.result }
        let is_right = match self.block(&h, s, f, id, want) {
            Err(e) => {
                if e == Fail.Open { self.is_open = true }
                false
            }
            Ok(made) => {
                let ty = self.ty(made)
                if never && !self.ends[checked made.to_usize()] {
                    var e = BodyError.new(Wrong.FnEnds, written.first, written.last)
                    e.name = decl.a
                    self.pending = Some(e)
                    false
                } else if ty != want {
                    var e = BodyError.new(Wrong.FnReturns, written.first, written.last)
                    e.name = decl.a
                    e.ty = want
                    e.ty2 = ty
                    if written.kind == NodeKind.ValueBlock { e.node = f.tree.number(self.part, written.a + written.b - 1) }
                    if written.kind == NodeKind.Block && written.b > 0 {
                        let last = self.node(f, f.tree.number(self.part, written.a + written.b - 1))
                        if last.kind == NodeKind.While {
                            let condition = self.node(f, last.a)
                            if condition.kind == NodeKind.Bool && condition.a == 1 { e.number = 1 }
                        }
                    }
                    self.pending = Some(e)
                    false
                } else {
                    true
                }
            }
        }
        self.end_function()
        if self.is_open || self.module == STD { return is_right && !self.lacks_stmt }
        if is_right {
            let moves_right = self.check_moves(&h, s)
            if !self.lacks_stmt && moves_right && self.check_loans(&h, s) { return true }
        }
        // The errors in the instances that it needs do not depend on its own ones.
        if h.is_alone(s, self.body.row) { for item in self.body.called().into_iter() { h.code.wanted.push(item) } }
        false
    }

    // The result and the parameters, with the types of the instance if it is one.
    fn head_types(inout self, inout h: Heads, s: Sources) -> Result[(), Fail] {
        let (written, hidden) = h.own_params(s, self.body.row)
        var next = written + hidden
        for i in 0..h.of(self.body.row).len() {
            var ty = h.of(self.body.row)[checked i]
            // One that takes a function has the type of that.
            if i > 0 && h.pool.item(ty).kind == Kind.FnType {
                ty = h.pool.param(self.body.row, next)
                next += 1
            }
            self.waiting.push(h.here(s, ty)?)
        }
        Ok(())
    }

    pub fn end_function(inout self) {
        match self.pending {
            Some(e) => self.record(e, NONE, NONE),
            None => {}
        }
        self.pending = None
        self.clear()
    }

    // Leaves all scopes.
    pub fn clear(inout self) {
        self.leave(0)
        self.waiting.clear()
        self.declared.clear()
        self.loops.clear()
        self.virtuals.clear()
        self.in_place = None
    }

    pub fn node(self, f: File, id: u32) -> tree.Node {
        f.tree.node(self.part, id)
    }

    pub fn ty(self, id: u32) -> u32 {
        self.body.nodes[checked id.to_usize()].ty
    }

    pub fn op(self, id: u32) -> Op {
        self.body.nodes[checked id.to_usize()].op
    }

    // A node with the place of one of the syntax tree.
    pub fn add(inout self, op: Op, a: u32, b: u32, ty: u32, at: tree.Node) -> u32 {
        let ends = self.is_end(op, a, b)
        let id = self.body.nodes.len().wrapping_to_u32()
        self.body.nodes.push(hir.Node(op: op, a: a, b: b, ty: ty, first: at.first, last: at.last))
        self.ends.push(ends)
        id
    }

    fn is_end(self, op: Op, a: u32, b: u32) -> bool {
        match op {
            Op.Return => true,
            Op.Break => true,
            Op.Continue => true,
            Op.CallBuiltin => a == names.ABORT,
            Op.Loop => b == 0,
            Op.Relaxed => self.ends[checked a.to_usize()],
            Op.Block => {
                let tail = self.body.number(a)
                if tail != NONE && self.ends[checked tail.to_usize()] { return true }
                for id in self.body.list(a + 1) { if self.ends[checked id.to_usize()] { return true } }
                false
            }
            Op.If => {
                let other = self.body.number(b + 1)
                other != NONE && self.ends[checked self.body.number(b).to_usize()] && self.ends[checked other.to_usize()]
            }
            Op.Match => {
                if self.ends[checked a.to_usize()] { return true }
                for i in 0..self.body.number(b) { if !self.ends[checked self.body.number(b + 2 + 2 * i).to_usize()] { return false } }
                true
            }
            _ => false,
        }
    }

    pub fn push_extra(inout self, number: u32) -> u32 {
        self.body.extra.push(number)
        self.body.extra.len().wrapping_to_u32() - 1
    }

    // `[n, nodes]` of those that wait from `base` on.
    pub fn end_list(inout self, base: usize) -> u32 {
        let at = self.push_extra((self.waiting.len() - base).wrapping_to_u32())
        for id in self.waiting[checked base..] { self.body.extra.push(id) }
        self.waiting.truncate(base)
        at
    }

    // A block with the statements that wait from `base` on.
    pub fn end_block(inout self, base: usize, tail: u32, ty: u32, at: tree.Node) -> u32 {
        let start = self.push_extra(tail)
        let _ = self.end_list(base)
        self.add(Op.Block, start, 0, ty, at)
    }

    // A new local that its name means until the block ends.
    pub fn add_local(inout self, name: u32, ty: u32, flags: u32) -> u32 {
        let id = self.body.locals.len().wrapping_to_u32()
        self.body.locals.push(Local(name: name, ty: ty, flags: flags))
        self.states.push(0)
        if name != names.NO_NAME && name != names.UNDERSCORE {
            self.hidden.push(Hidden(name: name, local: self.locals[checked name.to_usize()]))
            self.locals[checked name.to_usize()] = id + 1
        }
        id
    }

    // Resolve closure-captured local back to the root outer local id if captured.
    pub fn canonical_local(self, id: u32) -> u32 {
        var cur = id
        for pair in self.outer {
            if pair.0 == cur { cur = pair.1 }
        }
        cur
    }

    pub fn note_local_decl(self, inout h: Heads, f: File, id: u32, name: u32, first: u32, last: u32) {
        if !h.code.record_syms || self.module == STD || name == names.NO_NAME || name == names.UNDERSCORE { return }
        let cid = self.canonical_local(id)
        let sp = sym_index.ident_token_span(f, self.part, first, last, name, h.tables.names)
        h.code.syms.add(self.which, sp, SymTarget(kind: SymKind.Local, row: self.body.row, index: cid, name: name), true)
    }

    pub fn note_local_use(self, inout h: Heads, f: File, id: u32, name: u32, tok: u32) {
        if !h.code.record_syms || self.module == STD || name == names.NO_NAME || name == names.UNDERSCORE { return }
        let cid = self.canonical_local(id)
        let sp = sym_index.tok_span(f, self.part, tok, h.tables.names)
        h.code.syms.add(self.which, sp, SymTarget(kind: SymKind.Local, row: self.body.row, index: cid, name: name), false)
    }

    pub fn note_sym_tok(self, inout h: Heads, f: File, tok: u32, target: SymTarget, is_decl: bool) {
        if !h.code.record_syms || self.module == STD { return }
        let sp = sym_index.tok_span(f, self.part, tok, h.tables.names)
        h.code.syms.add(self.which, sp, target, is_decl)
    }

    pub fn note_sym_after(self, inout h: Heads, f: File, after_tok: u32, name: u32, target: SymTarget) {
        if !h.code.record_syms || self.module == STD { return }
        let sp = sym_index.token_after(f, self.part, after_tok, name, h.tables.names)
        h.code.syms.add(self.which, sp, target, false)
    }

    pub fn note_sym_span(self, inout h: Heads, f: File, first: u32, last: u32, name: u32, target: SymTarget) {
        if !h.code.record_syms || self.module == STD { return }
        let sp = sym_index.ident_token_span(f, self.part, first, last, name, h.tables.names)
        h.code.syms.add(self.which, sp, target, false)
    }

    // Makes all names mean nothing, until `leave`.
    pub fn hide_locals(inout self) {
        for i in 0..self.hidden.len() {
            let name = self.hidden[checked i].name
            let local = self.locals[checked name.to_usize()]
            if local == 0 { continue }
            self.hidden.push(Hidden(name: name, local: local))
            self.locals[checked name.to_usize()] = 0
        }
    }

    // The names that are in scope, for `leave`.
    pub fn scope(self) -> usize {
        self.hidden.len()
    }

    pub fn leave(inout self, scope: usize) {
        while self.hidden.len() > scope {
            let last = self.hidden.pop().unwrap()
            self.locals[checked last.name.to_usize()] = last.local
        }
    }

    pub fn find_local(self, name: u32) -> Option[u32] {
        let found = self.locals[checked name.to_usize()]
        if found == 0 { None } else { Some(found - 1) }
    }

    // The same for a name that is used there.
    pub fn use_local(inout self, name: u32) -> Option[u32] {
        let id = self.find_local(name)?
        if self.states[checked id.to_usize()] & BROKEN != 0 { self.uses_broken = true }
        self.states[checked id.to_usize()] |= READ | NAMED
        Some(id)
    }

    pub fn fail(inout self, e: BodyError) -> Fail {
        self.pending = Some(e)
        Fail.Reported
    }

    // An error that says nothing but its place.
    pub fn wrong(inout self, kind: Wrong, at: tree.Node) -> Fail {
        self.fail(BodyError.new(kind, at.first, at.last))
    }

    pub fn wrong_type(inout self, kind: Wrong, at: tree.Node, ty: u32) -> Fail {
        var e = BodyError.new(kind, at.first, at.last)
        e.ty = ty
        self.fail(e)
    }

    pub fn wrong_name(inout self, kind: Wrong, at: tree.Node, name: u32) -> Fail {
        var e = BodyError.new(kind, at.first, at.last)
        e.name = name
        self.fail(e)
    }

    // `from` and `to` are the tokens of the statement that ends with the error, or `NONE`.
    pub fn record(inout self, e: BodyError, from: u32, to: u32) {
        var with_place = e
        with_place.row = self.body.row
        with_place.from = from
        with_place.to = to
        with_place.is_of_instance = self.is_again
        self.errors.push(move with_place)
    }

    pub fn point(inout self, h: Heads) -> Point {
        let at = Point(
            hidden: self.hidden.len(), waiting: self.waiting.len(), declared: self.declared.len(), loops: self.loops.len(), flags: self.flags,
            uses_broken: self.uses_broken, head_errors: h.error_count(),
        )
        self.uses_broken = false
        at
    }

    // Ends the check of a statement or expression that began at `point`. `false` if it failed: its error is recorded then.
    pub fn settle(inout self, inout h: Heads, point: Point, r: Result[u32, Fail], at: tree.Node) -> bool {
        let uses_broken = self.uses_broken
        self.uses_broken = point.uses_broken
        match r {
            Ok(_) => { if !uses_broken { return true } }
            Err(Fail.Open) => { self.is_open = true }
            Err(_) => {}
        }
        self.leave(point.hidden)
        self.waiting.truncate(point.waiting)
        self.declared.truncate(point.declared)
        self.loops.truncate(point.loops)
        self.flags = point.flags
        if self.flags & IN_PEEK != 0 { return false }
        h.end_errors(point.head_errors, self.body.row, at.first, at.last, !uses_broken)
        match self.pending {
            Some(e) => { if !uses_broken { self.record(e, at.first, at.last) } }
            None => {}
        }
        self.pending = None
        false
    }

    // Checks an expression only for its errors: something next to it failed already. `knows_type` is false if its type should have
    // come from there.
    pub fn look_for_errors(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32, knows_type: bool) {
        let point = self.point(h)
        let r = self.expr(&h, s, f, id, want)
        match self.pending {
            Some(e) => { if !knows_type && mistakes.may_follow(e.kind) { self.pending = None } }
            None => {}
        }
        let _ = self.settle(&h, point, r, self.node(f, id))
    }

    // Statement `id` failed because of an error in another declaration, which does not hide the moves of this body.
    fn leave_out(inout self, f: File, id: u32) {
        self.lacks_stmt = true
        let node = self.node(f, id)
        if !check_closures.is_assignment(node.kind) { return }
        // Its new value is gone, so an older move says nothing about it.
        var at = self.node(f, node.a)
        while at.kind == NodeKind.Field || at.kind == NodeKind.TupleField || at.kind == NodeKind.Index { at = self.node(f, at.a) }
        if at.kind == NodeKind.Name {
            match self.find_local(at.a) {
                Some(local) => self.left_out.push(local),
                None => {}
            }
        }
    }

    // A `Block` or `ValueBlock`.
    pub fn block(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[u32, Fail] {
        let block = self.node(f, id)
        let scope = self.scope()
        let (base, declared) = (self.waiting.len(), self.declared.len())
        let tail = if block.kind == NodeKind.ValueBlock { f.tree.number(self.part, block.a + block.b - 1) } else { NONE }
        let count = if tail == NONE { block.b } else { block.b - 1 }
        var (failed, ends) = (false, false)
        // The statement or value that never runs, because the one before it ends.
        var never_runs = NONE
        var (is_open, has_open) = (self.is_open, false)
        let lacked = self.lacks_stmt
        self.lacks_stmt = false
        for i in 0..count {
            let stmt = f.tree.number(self.part, block.a + i)
            let skips = self.skips_branch
            self.skips_branch = false
            let before = self.waiting.len()
            self.is_open = false
            let (errors, of_heads) = (self.errors.len(), h.error_count())
            if !self.stmt_or_recover(&h, s, f, stmt) {
                // An error in another declaration does not hide the moves of this body. What is around an inner block fails with it.
                if id == self.whole_block && !self.is_open && self.errors.len() == errors && !h.has_error(of_heads, self.body.row) { self.leave_out(f, stmt) } else { failed = true }
                if self.flags & IN_PEEK != 0 { break }
            }
            // Where a branch was left out, another instance may go on.
            if never_runs == NONE && !self.skips_branch {
                for made in self.waiting[checked before..] { if self.ends[checked made.to_usize()] { ends = true } }
                if ends && i + 1 < block.b { never_runs = f.tree.number(self.part, block.a + i + 1) }
            }
            if skips { self.skips_branch = true }
            // An error of its own would come first.
            if self.is_open && never_runs == stmt { has_open = true }
            is_open |= self.is_open
        }
        self.is_open = is_open
        // Whether this block lacks one.
        let lacks_own = self.lacks_stmt
        self.lacks_stmt |= lacked
        if never_runs != NONE && !has_open && self.pending.is_none() {
            let next = self.node(f, never_runs)
            let e = BodyError.new(Wrong.NeverRuns, next.first, next.last)
            if self.flags & IN_PEEK != 0 { self.pending = Some(e) } else { self.record(e, NONE, NONE) }
            failed = true
        }
        if failed {
            if tail != NONE && self.flags & IN_PEEK == 0 {
                let before = h.error_count()
                self.look_for_errors(&h, s, f, tail, want, true)
                if tail == never_runs { h.hide_errors(before, self.body.row, tail) }
            }
            self.leave(scope)
            self.waiting.truncate(base)
            self.declared.truncate(declared)
            return Err(Fail.Reported)
        }
        var value = NONE
        var ty = check_types.UNIT
        if tail != NONE {
            let point = self.point(h)
            let (errors, of_heads) = (self.errors.len(), h.error_count())
            let r = self.owned(&h, s, f, tail, want, mistakes.TYPE)
            if !self.settle(&h, point, r, self.node(f, tail)) {
                // An expression around it fails with it.
                if id == self.whole_block && !self.is_open && self.flags & IN_PEEK == 0 && self.errors.len() == errors && !h.has_error(of_heads, self.body.row) {
                    self.lacks_stmt = true
                    self.leave(scope)
                    self.declared.truncate(declared)
                    // What stands for it: nothing reads more than its type.
                    let value = self.add(Op.Unit, 0, 0, want, self.node(f, tail))
                    return Ok(self.end_block(base, value, want, block))
                }
                self.leave(scope)
                self.waiting.truncate(base)
                self.declared.truncate(declared)
                return Err(Fail.Reported)
            }
            value = r?
            ty = self.ty(value)
            if want == check_types.UNIT && ty != check_types.UNIT && !self.ends[checked value.to_usize()] && self.may_ignore(&h, s, value)? {
                let _ = self.ignore(&h, s, self.node(f, tail), value)?
                value = NONE
                ty = check_types.UNIT
            }
        } else if want != NONE {
            // A block that never reaches its end has whatever type is asked for.
            for made in self.waiting[checked base..] { if self.ends[checked made.to_usize()] { ty = want } }
        }
        self.leave(scope)
        // A statement that was left out may read them.
        let is_read = if lacks_own { Result[(), Fail].Ok(()) } else { self.check_read(&h, s, f, declared) }
        self.declared.truncate(declared)
        let _ = is_read?
        Ok(self.end_block(base, value, ty, block))
    }

    // An expression whose value goes somewhere: it is copied, or moves there.
    pub fn owned(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32, what: u32) -> Result[u32, Fail] {
        let made = self.expr(&h, s, f, id, want)?
        self.consume_for(&h, s, f, made, id, want, what)
    }

    // A `String` that cannot be moved here, where a `Str` is needed, does not have to be moved.
    pub fn consume_for(inout self, inout h: Heads, s: Sources, f: File, made: u32, id: u32, want: u32, what: u32) -> Result[u32, Fail] {
        let r = self.consume(&h, s, made)
        if r.is_ok() || want != check_types.STR { return r }
        let item = h.pool.item(self.ty(made))
        if item.kind != Kind.Declared || item.row() != self.std.string { return r }
        Err(self.mismatch(h, f, id, want, made, what))
    }

    // `made` is what the expression `id` became.
    pub fn mismatch(inout self, h: Heads, f: File, id: u32, want: u32, made: u32, what: u32) -> Fail {
        let at = self.node(f, id)
        let found = self.ty(made)
        var e = BodyError.new(Wrong.Mismatch, at.first, at.last)
        e.ty = want
        e.ty2 = found
        e.number = what
        e.node = id
        if h.pool.item(want).kind == Kind.SliceMut && at.kind == NodeKind.Slice {
            e.range_of = self.range_of(h, want, made)
            e.is_mutable = match self.local_of(f, at.a) {
                Some(local) => self.body.locals[checked local.to_usize()].flags & hir.IS_VAR != 0,
                None => false,
            }
        }
        self.fail(e)
    }

    pub fn is_place(self, id: u32) -> bool {
        match self.op(id) {
            Op.Local => true,
            Op.ExternGlobal => true,
            Op.Index => true,
            Op.Deref => true,
            Op.CallPlace => true,
            Op.Field => self.is_place(self.body.nodes[checked id.to_usize()].a),
            _ => false,
        }
    }

    // The value in a place moves out of it, if it is not `Copy`. What cannot move is an error of the check of moves.
    pub fn consume(inout self, inout h: Heads, s: Sources, id: u32) -> Result[u32, Fail] {
        let node = self.body.node(id)
        self.move_out(&h, s, id, moves.AS_VALUE, tree.Node(kind: NodeKind.Move, first: node.first, last: node.last, a: 0, b: 0))
    }

    // The same with the place that errors have, and whether the program says that it moves.
    pub fn move_out(inout self, inout h: Heads, s: Sources, id: u32, how: u32, place: tree.Node) -> Result[u32, Fail] {
        if !self.is_place(id) { return Ok(id) }
        let ty = self.ty(id)
        match h.is_copy(s, ty) {
            Answer.Yes => return Ok(id),
            Answer.Unknown => return Err(Fail.Open),
            // For a type parameter without the bound `Copy` it is a move, whatever its type is later.
            _ => {}
        }
        var at = id
        while self.op(at) == Op.Field {
            at = self.body.nodes[checked at.to_usize()].a
            if self.has_own_drop(h, self.ty(at)) { return Err(self.cannot_move(&h, s, id, how, place)?) }
        }
        if self.op(at) != Op.Local || !self.take(self.body.nodes[checked at.to_usize()].a) { return Err(self.cannot_move(&h, s, id, how, place)?) }
        self.check_stays(h, s, self.body.nodes[checked at.to_usize()].a, place)?
        Ok(self.add(Op.Move, id, if how == moves.AS_VALUE { hir.IS_UNMARKED } else { 0 }, ty, tree.Node(kind: NodeKind.Move, first: place.first, last: place.last, a: 0, b: 0)))
    }

    // Whether something can move out of the local. If it is a part of what a `match` is about, that takes its value then.
    pub fn take(inout self, local: u32) -> bool {
        if self.states[checked local.to_usize()] & BORROWED != 0 { return false }
        var at = local
        loop {
            let number = self.states[checked at.to_usize()] >> MATCH
            if number == 0 { return true }
            self.matches[checked number.to_usize() - 1].takes = true
            at = self.matches[checked number.to_usize() - 1].local
        }
    }

    pub fn has_own_drop(self, h: Heads, ty: u32) -> bool {
        let item = h.pool.item(ty)
        item.kind == Kind.Declared && h.impls.of_trait(h.decls.std_item(names.DROP), item.a) != NO_ROW
    }
}
