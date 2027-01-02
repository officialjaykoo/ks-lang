// All checks of a program, in their order, and again after a change of its files.
//
//     var all = program.check_program(sources, names)
//     for (module, report) in all.reports { .. }
//     let (next, taken) = loader.load_again(io, root, changed, &before, &names)
//     program.check_again(move all, move before, taken, sources, names)       // the same as `check_program`, only faster

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.ids.RowId
use base.names.Names
use check.body.check_bodies
use check.body.check_bodies.Bodies
use check.body.check_bodies.BodyState
use check.body.check_calls.MarkedArg
use check.decl.coherence
use check.ty.check_copies
use check.decl.decls
use check.decl.decls.STD
use check.body.edits.Rows
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hidden
use check.diag.reports
use check.body.requires
use check.decl.signatures
use parse.loader.Program
use parse.tree.NONE

pub type Checked {
    pub heads: Heads,
    pub bodies: Bodies,
    // With the number of the module, in the order of the source.
    pub reports: List[(usize, Report)],
    // How many bodies are those of the check before.
    pub taken: usize,
    // Whether each type has the id that it had in the check before.
    pub keeps_types: bool,
}

// More ids than this for types that may be gone, and all is checked from the start.
comptime let MOST_TYPES: usize = 1_000_000

// The program has no error of the loader.
pub fn check_program(s: Sources, all: Names) -> Checked {
    let h = Heads.new(decls.enter(s.std, s.program))
    run(move h, s, all, None)
}

// Check a program with an LSP probe identifier recorded on first encounter.
pub fn check_program_probe(s: Sources, all: Names, probe_name: u32) -> Checked {
    var h = Heads.new(decls.enter(s.std, s.program))
    h.code.probe_name = probe_name
    run(move h, s, all, None)
}

// Check a program while recording the exact checker symbol index for `ksc lsp`.
pub fn check_program_with_syms(s: Sources, all: Names) -> Checked {
    var h = Heads.new(decls.enter(s.std, s.program))
    h.code.record_syms = true
    run(move h, s, all, None)
}

// What the check before is still good for.
type Before {
    checked: Checked,
    program: Program,
    rows: Rows,
}

// Checks a program that was changed. `before` has the files that are not the same, and `taken` says which are: see `loader.load_again`.
pub fn check_again(move last: Checked, move before: Program, taken: List[u32], s: Sources, all: Names) -> Checked {
    var old = last
    match Rows.changed_bodies(old.heads.decls, before, s, taken, all) {
        Some(changed) => if recheck_bodies(&old, changed[..], s) {
            old.taken = old.bodies.bodies.len() - changed.len()
            old.keeps_types = true
            hidden.take_back(&old.heads, &old.bodies)
            return old
        },
        None => {}
    }
    var h = Heads.new(decls.enter(s.std, s.program))
    if old.heads.pool.len() > MOST_TYPES { return run(move h, s, all, None) }
    let rows = Rows.find(old.heads.decls, before, h.decls, s, taken, all)
    var from = Before(checked: old, program: before, rows: rows)
    h.take_types(&from.checked.heads, from.rows)
    run(move h, s, all, Some(from))
}

// Checks the bodies of these functions again where they are, if nothing else can be another one then: the program was right, and they are again and
// call the same. If this gives `false`, all has to be looked at.
fn recheck_bodies(inout old: Checked, changed: Slice[RowId], s: Sources) -> bool {
    if !old.reports.is_empty() || old.heads.has_errors() || old.heads.pool.len() > MOST_TYPES { return false }
    for row in changed { if old.bodies.numbers[checked row] == NONE || !old.heads.is_alone(s, row) || old.heads.runs_early(row) { return false } }
    swap(&old.heads.code, &old.bodies)
    var is_right = true
    for row in changed { if is_right { is_right = check_body(&old.heads, s, row) } }
    swap(&old.heads.code, &old.bodies)
    is_right
}

// Checks std itself: a program that uses every function of it. See `std_bodies.ks`.
pub fn check_std(s: Sources, all: Names) -> Checked {
    var h = Heads.new(decls.enter(s.std, s.program))
    h.wants_std = true
    run(move h, s, all, None)
}

fn check_body(inout h: Heads, s: Sources, row: RowId) -> bool {
    let number = h.code.numbers[checked row].to_usize()
    h.closures.forget(row)
    h.code.states[checked row] = BodyState.Unchecked
    var c = h.checker()
    check_bodies.check_one(&c, &h, s, row)
    h.early.spare.push(move c)
    let count = h.code.bodies.len()
    if h.code.states[checked row] != BodyState.Right || h.code.numbers[checked row].to_usize() + 1 != count { return false }
    if !h.code.bodies[checked count - 1].is_settled || !h.code.bodies[checked number].is_settled || h.code.bodies[checked count - 1].called()[..] != h.code.bodies[checked number].called()[..] { return false }
    var marked = List[MarkedArg].new()
    swap(&marked, &h.code.marked)
    let last = h.code.bodies.pop().unwrap()
    h.code.bodies[checked number] = last
    h.code.numbers[checked row] = number.wrapping_to_u32()
    var found = Bodies.new(0)
    swap(&found, &h.code)
    let errors = found.errors.len()
    requires.check_marked(marked, h, s, &found)
    let is_right = found.errors.len() == errors && found.states[checked row] == BodyState.Right
    swap(&found, &h.code)
    h.code.wanted.clear()
    is_right
}

// What is not decided is never right, nor is a body with an error that nobody recorded. Without another error it is one that this compiler cannot check, which is a mistake of it.
fn push_open(h: Heads, of_bodies: Bodies, s: Sources, all: Names, inout found: List[(usize, Report)]) {
    var rows = List[RowId].new()
    for i in h.decls.rows.ids() {
        let row = h.decls.rows[checked i]
        if h.decls.module(row) != STD && (row.flags & decls.OPEN != 0 || of_bodies.states[checked i] == BodyState.Open || of_bodies.states[checked i] == BodyState.Wrong) { rows.push(move i) }
    }
    for of in of_bodies.instances.list { if of.number == NONE && !h.has_param(of.item) { rows.push(of.row.clone()) } }
    for row in rows {
        let of = h.decls.rows[checked row]
        let name = if of.name == NONE { "an `impl`".to_string() } else { f"`{all.name(of.name)}`".to_string() }
        let module = h.decls.module(of)
        let place = if module == STD { 0usize } else { module.place() }
        let text = f"this compiler cannot check {name} yet".to_string()
        found.push((place, Report.hinted(Code.E0006, text.as_str(), "this is a mistake of the compiler, not of the program", if module == STD { Span(start: 0, end: 0) } else { h.span(s, row, NONE, all) })))
    }
}

fn run(move heads: Heads, s: Sources, all: Names, move before: Option[Before]) -> Checked {
    var h = heads
    let of_impls = coherence.check(&h, s)
    var of_methods = signatures.check(&h, s, of_impls)
    check_copies.check(&h, s)
    h.start(s, all)
    of_methods.check_open(&h, s, of_impls)
    h.check(s, all)
    let keeps_types = before.is_some()
    var of_heads = of_impls.reports(h, s, all)
    of_methods.push_reports(h, s, all, &of_heads)
    match before {
        Some(from) => {
            var bodies = Bodies.new(0)
            var old = from
            swap(&bodies, &old.checked.bodies)
            h.keep(s, old.checked.heads, move bodies, old.program, old.rows, all)
        }
        None => {}
    }
    var of_bodies = check_bodies.check(&h, s, all)
    var in_bodies = List[(usize, Report)].new()
    reports.push_reports(&of_bodies, of_impls, h, s, all, &in_bodies)
    var found = h.reports(s, all, move of_heads, move in_bodies)
    if found.is_empty() { push_open(h, of_bodies, s, all, &found) }
    let taken = h.kept.taken
    Checked(heads: h, bodies: of_bodies, reports: found, taken: taken, keeps_types: keeps_types)
}
