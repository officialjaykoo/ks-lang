// The errors of a whole program that need MIR.
//
//     let reports = if others.is_empty() { unproven.reports(found) } else { errors.in_rest(p, s, all, made, summaries, found, move others) }
//
// In a program with other errors, only functions count that reach none of them, as nothing is known about what those do.

use base.errors.Report
use base.ids.ModuleId
use base.ids.RowId
use base.names.Names
use check.body.check_bodies.BodyState
use check.decl.heads
use check.decl.heads.Sources
use check.ty.sizes.Size
use mir.mir_types.Op
use mir.lower_program.Made
use mir.lower_program.Program
use mir.summaries.Summaries
use parse.tree.NONE
use prove.unproven
use prove.unproven.Missing

pub fn module_of(p: Program, body: u32) -> ModuleId {
    let row = p.checked_program.bodies.bodies[checked body.to_usize()].row
    p.checked_program.heads.decls.module(p.checked_program.heads.decls.rows[checked row])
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
                let ins = made.lists(i).instruction(u, k)
                if ins.op != Op.Call { continue }
                let item = made.lists(i).function(u, ins.b)
                let callee = summaries.unit_of(item)
                if if callee == NONE { p.bodies.contains_key(item) } else { unknown[checked callee.to_usize()] } {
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
pub fn in_rest(p: Program, s: Sources, all: Names, made: Made, summaries: Summaries, found: List[Missing], move others: List[(usize, Report)]) -> List[(usize, Report)] {
    let unknown = find_unknown(made, summaries, p)
    // The functions of the program with an error in them, or in a closure or loop of them.
    var wrong = List[bool].filled(p.checked_program.heads.decls.rows.len(), false)
    for (row, state) in p.checked_program.bodies.states.iter().enumerate() { if state == BodyState.Wrong || state == BodyState.Open { wrong.set(checked row, true) } }
    for of in p.checked_program.bodies.instances.list { if of.number == NONE { wrong.set(checked of.row.index(), true) } }
    for of in made.open { wrong.set(checked p.checked_program.bodies.bodies[checked of.work.body.to_usize()].row.index(), true) }
    for (i, u) in made.units.iter().enumerate() { if unknown[checked i] && u.body != NONE { wrong.set(checked p.checked_program.bodies.bodies[checked u.body.to_usize()].row.index(), true) } }
    var rows = List[RowId].new()
    for of in found { if !unknown[checked of.unit.to_usize()] && !rows.iter().any(fn(row) => row == of.row) { rows.push(of.row.clone()) } }
    for row in rows {
        if wrong[checked row.index()] { continue }
        let module = p.checked_program.heads.decls.module(p.checked_program.heads.decls.rows[checked row]).place()
        let span = p.checked_program.heads.span(s, row, NONE, all)
        if others.iter().any(fn(e) => e.0 == module && span.start <= e.1.span.start && e.1.span.end <= span.end) { wrong.set(checked row.index(), true) }
    }
    var merged = others
    for of in unproven.reports_of(found, fn(of) => !unknown[checked of.unit.to_usize()] && !wrong[checked of.row.index()]).into_iter() { merged.push(move of) }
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
