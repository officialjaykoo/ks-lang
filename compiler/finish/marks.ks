// Takes away the checks that proofs show to be needless.
//
// Only behind `Prover.check_unit`, and only if that found nothing wrong in the unit.

use finish.draft.Draft
use mir.mir_types
use mir.mir_types.Op
use parse.tree.NONE
use check.ty.check_types.Kind
use mir.mir_types.Lists
use mir.mir_types.Unit
use mir.lower_program.Program
use prove.locals
use prove.proofs.Why
use prove.prove_places
use prove.prover.Goal
use prove.prover.GoalKind
use prove.prover.Prover
use prove.terms

// Whether anything in the unit goes away.
pub fn is_needed(prover: Prover) -> bool {
    prover.wrongs.is_empty() && prover.goals.iter().any(fn(goal) => goal.is_proven && goal.kind != GoalKind.Call)
}

// `d` has the unit as the prover saw it.
pub fn write(p: Program, m: Lists, u: Unit, prover: Prover, inout d: Draft) {
    assert(prover.wrongs.is_empty())
    for goal in prover.goals {
        if !goal.is_proven { continue }
        let at = goal.ins.to_usize()
        match goal.kind {
            GoalKind.Index => {
                let (local, path) = prove_places.with_index(m, u, goal.ins, goal.number)
                let ty = locals.type_behind(p, m, u, m.path(u, path).before, prover.l.types[checked local.to_usize()])
                // LLVM finds out how often a loop runs from the compare with the length of an array, if it does not see that itself.
                if p.kind(ty) == Kind.Array && is_deep(prover, goal) { continue }
                d.mark_sure(goal.ins, goal.number)
            }
            GoalKind.Range => { d.m.ins[checked at].flags = d.m.ins[checked at].flags | mir_types.IS_SURE }
            GoalKind.Lanes => { d.m.ins[checked at].flags = d.m.ins[checked at].flags | mir_types.IS_SURE }
            GoalKind.Divisor => {
                let flags = if is_positive(prover, goal) { mir_types.IS_SURE | mir_types.IS_POSITIVE } else { mir_types.IS_SURE }
                d.m.ins[checked at].flags = d.m.ins[checked at].flags | flags
            }
            GoalKind.Check => {
                if p.check_proofs {
                    d.m.ins[checked at].flags = d.m.ins[checked at].flags | mir_types.IS_SURE
                } else {
                    let to = d.m.ins[checked at].b
                    d.m.ins[checked at].op = Op.Goto
                    d.m.ins[checked at].a = to
                    d.m.ins[checked at].b = NONE
                    d.m.ins[checked at].c = NONE
                }
            }
            // Nothing checks it when the program runs.
            GoalKind.Call => {}
        }
    }
}

// Whether the proof shows that the divisor is above zero, and not only that it is not zero.
fn is_positive(prover: Prover, goal: Goal) -> bool {
    let fact = prover.proofs[checked goal.first.to_usize()].fact
    let parts = prover.t.parts_of(fact.sum)
    fact.max < 0 && parts.len() == 1 && parts[checked 0].factor == -1 && prover.t.kind(parts[checked 0].term) != terms.IS_ZERO
}

// Whether the proof relies on arithmetic, on `requires` or on an index that passed its check.
fn is_deep(prover: Prover, goal: Goal) -> bool {
    has_deep(prover, prover.proofs[checked goal.first.to_usize()].reason)
}

fn has_deep(prover: Prover, reason: u32) -> bool {
    let of = prover.why.of(reason)
    match of.why {
        Why.Index => return true,
        Why.Computed => return true,
        Why.Requires => return true,
        Why.Outside => return true,
        Why.Sum => {}
        Why.Sign => {}
        _ => return false,
    }
    for i in of.first.to_usize()..of.first.to_usize() + of.count.to_usize() { if has_deep(prover, prover.why.steps[checked i].reason) { return true } }
    false
}
