// The errors of a whole program that need MIR.
//
//     let found = errors.find(p, s, all, made, summaries, &prover)
//     let reports = if has_others { errors.in_rest(p, s, all, made, found, reports) } else { unproven.reports(found) }
//
// In a program with other errors, only functions count that reach none of them, as nothing is known about what those do.

use base.errors.Report
use base.names.Names
use check.BodyState
use check.decls.STD
use check.heads
use check.heads.Sources
use check.sizes.Size
use mir.form.Op
use mir.program.Made
use mir.program.Program
use mir.summaries.Summaries
use parse.tree.NONE
use prove.promises.Promises
use prove.prover.Prover
use prove.unproven
use prove.unproven.Missing
use prove.unproven.Words

// What nothing proves, also where the program says `checked`, in the order of the units. Std keeps its checks.
pub fn find(p: Program, s: Sources, all: Names, made: Made, summaries: Summaries, inout prover: Prover) -> List[Missing] {
    let promises = Promises.of(p, s, all)
    var words = Words.new()
    var found = List[Missing].new()
    prover.keeps_states = true
    prover.start_program(p, made.lists, made.units, summaries)
    for (i, u) in made.units.iter().enumerate() {
        // Kernels and closures need what holds in the functions around them, so all of them are proven.
        prover.prove_unit(p, s, made.lists, made.units, i.wrapping_to_u32(), summaries, promises)
        if u.body == NONE || module_of(p, u.body) == STD { continue }
        words.find(&prover, p, s, all, made.lists, u, i.wrapping_to_u32(), &found)
    }
    prover.keeps_states = false
    found
}

fn module_of(p: Program, body: u32) -> u32 {
    let row = p.checked_program.bodies.bodies[checked body.to_usize()].row
    p.checked_program.heads.decls.module(p.checked_program.heads.decls.rows[checked row.to_usize()])
}

// Whether all types are known. Without that nothing is lowered.
pub fn has_whole_types(p: Program) -> bool {
    if !p.checked_program.heads.all_declared { return false }
    for ty in 0..p.checked_program.heads.pool.len().wrapping_to_u32() { if p.checked_program.heads.size_of(ty) == Size.Broken { return false } }
    true
}

// For each unit: whether it reaches a function with an error.
fn find_unknown(made: Made, summaries: Summaries, p: Program) -> List[bool] {
    var unknown = List[bool].filled(made.units.len(), false)
    var has_changed = true
    while has_changed {
        has_changed = false
        for (i, u) in made.units.iter().enumerate() {
            if unknown[checked i] { continue }
            for k in 0..u.ins.count {
                let ins = made.lists.instruction(u, k)
                if ins.op != Op.Call { continue }
                let item = made.lists.function(u, ins.b)
                let callee = summaries.unit_of(item)
                if if callee == NONE { p.bodies.has_key(item) } else { unknown[checked callee.to_usize()] } {
                    unknown.set(checked i, true)
                    has_changed = true
                    break
                }
            }
        }
    }
    unknown
}

// `others` and what is found in the functions that reach none of them, in the order of the program.
pub fn in_rest(p: Program, s: Sources, all: Names, made: Made, summaries: Summaries, move found: List[Missing], move others: List[(usize, Report)]) -> List[(usize, Report)] {
    let unknown = find_unknown(made, summaries, p)
    // The functions of the program with an error in them, or in a closure or loop of them.
    var wrong = List[bool].filled(p.checked_program.heads.decls.rows.len(), false)
    for (row, state) in p.checked_program.bodies.states.iter().enumerate() { if state == BodyState.Wrong || state == BodyState.Open { wrong.set(checked row, true) } }
    for of in p.checked_program.bodies.instances.list { if of.number == NONE { wrong.set(checked of.row.to_usize(), true) } }
    for of in made.open { wrong.set(checked p.checked_program.bodies.bodies[checked of.work.body.to_usize()].row.to_usize(), true) }
    for (i, u) in made.units.iter().enumerate() { if unknown[checked i] && u.body != NONE { wrong.set(checked p.checked_program.bodies.bodies[checked u.body.to_usize()].row.to_usize(), true) } }
    var known = found
    known.retain(fn(of) => !unknown[checked of.unit.to_usize()])
    var rows = List[u32].new()
    for of in known { if !rows.iter().any(fn(row) => row == of.row) { rows.push(of.row) } }
    for row in rows {
        if wrong[checked row.to_usize()] { continue }
        let module = (p.checked_program.heads.decls.module(p.checked_program.heads.decls.rows[checked row.to_usize()]) - 1).to_usize()
        let span = p.checked_program.heads.span(s, row, NONE, all)
        if others.iter().any(fn(e) => e.0 == module && span.start <= e.1.span.start && e.1.span.end <= span.end) { wrong.set(checked row.to_usize(), true) }
    }
    known.retain(fn(of) => !wrong[checked of.row.to_usize()])
    var merged = others
    for of in unproven.reports(move known).into_iter() { merged.push(move of) }
    // Sorting is stable, so of two at one place the other one stays.
    merged.sort_by_key(fn(r) => (r.0, r.1.span.start, r.1.span.end))
    var kept = List[(usize, Report)].with_capacity(merged.len())
    var last = (!0usize, 0u32, 0u32)
    for (module, report) in merged.into_iter() {
        let key = (module, report.span.start, report.span.end)
        if key != last { kept.push((module, report)) }
        last = key
    }
    kept
}
