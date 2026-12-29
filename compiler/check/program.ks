// All checks of a program, in their order, and again after a change of its files.
//
//     var all = program.check_program(sources, names)
//     for (module, report) in all.reports { .. }
//     let (next, taken) = loader.load_again(io, root, changed, &before, &names)
//     program.check_again(move all, move before, taken, sources, names)       // the same as `check_program`, only faster

use base.errors.Report
use base.names.Names
use check
use check.Bodies
use check.BodyState
use check.calls.MarkedArg
use check.coherence
use check.copies
use check.decls
use check.edits.Rows
use check.heads.Heads
use check.heads.Sources
use check.hidden
use check.reports
use check.requires
use check.signatures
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
        Some(changed) => if check_bodies(&old, changed[..], s) {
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
fn check_bodies(inout old: Checked, changed: Slice[u32], s: Sources) -> bool {
    if !old.reports.is_empty() || old.heads.has_errors() || old.heads.pool.len() > MOST_TYPES { return false }
    for row in changed { if old.bodies.numbers[checked row.to_usize()] == NONE || !old.heads.is_alone(s, row) || old.heads.runs_early(row) { return false } }
    swap(&old.heads.code, &old.bodies)
    var is_right = true
    for row in changed { if is_right { is_right = check_body(&old.heads, s, row) } }
    swap(&old.heads.code, &old.bodies)
    is_right
}

fn check_body(inout h: Heads, s: Sources, row: u32) -> bool {
    let number = h.code.numbers[checked row.to_usize()].to_usize()
    h.closures.forget(row)
    h.code.states[checked row.to_usize()] = BodyState.Unchecked
    var c = h.checker()
    check.check_one(&c, &h, s, row)
    h.early.spare.push(move c)
    let count = h.code.bodies.len()
    if h.code.states[checked row.to_usize()] != BodyState.Right || h.code.numbers[checked row.to_usize()].to_usize() + 1 != count { return false }
    if !h.code.bodies[checked count - 1].is_settled || !h.code.bodies[checked number].is_settled || h.code.bodies[checked count - 1].called()[..] != h.code.bodies[checked number].called()[..] { return false }
    var marked = List[MarkedArg].new()
    swap(&marked, &h.code.marked)
    let last = h.code.bodies.pop().unwrap()
    h.code.bodies[checked number] = last
    h.code.numbers[checked row.to_usize()] = number.wrapping_to_u32()
    var found = Bodies.new(0)
    swap(&found, &h.code)
    let errors = found.errors.len()
    requires.check_marked(marked, h, s, &found)
    let is_right = found.errors.len() == errors && found.states[checked row.to_usize()] == BodyState.Right
    swap(&found, &h.code)
    h.code.wanted.clear()
    is_right
}

fn run(move heads: Heads, s: Sources, all: Names, move before: Option[Before]) -> Checked {
    var h = heads
    let of_impls = coherence.check(&h, s)
    let of_methods = signatures.check(&h, s, of_impls)
    copies.check(&h, s)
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
    var of_bodies = check.check(&h, s, all)
    var in_bodies = List[(usize, Report)].new()
    reports.push_reports(&of_bodies, of_impls, h, s, all, &in_bodies)
    let found = h.reports(s, all, move of_heads, move in_bodies)
    let taken = h.kept.taken
    Checked(heads: h, bodies: of_bodies, reports: found, taken: taken, keeps_types: keeps_types)
}
