//! One switch for a `match` with many arms.
//!
//! Lowering tests one arm after the other. LLVM folds such a chain into switches of at most 64
//! cases, each with its own jump table and a compare in front of it, so an arm far down pays for
//! all the tables before it. Chains longer than that become one `SwitchInt` here.
//!
//! This runs after the passes that prove things, which see one test at a time.

use std::collections::{HashMap, HashSet};

use crate::ir::*;
use crate::passes::cfg::Cfg;

/// The longest chain that LLVM turns into one switch by itself.
const FOLDED_BY_LLVM: usize = 64;

pub fn merge_switches(body: &mut MirBody) {
    let switches = |b: &BasicBlockData| matches!(b.terminator, Some(Terminator { kind: TerminatorKind::SwitchInt { .. }, .. }));
    if body.blocks.iter().filter(|b| switches(b)).count() <= FOLDED_BY_LLVM {
        return;
    }
    let cfg = Cfg::new(body);
    let uses = count_uses(body);
    let mut merged = vec![false; body.blocks.len()];
    // A block comes before the ones it leads to, so a chain is found at its first test.
    for &first in &cfg.order {
        if merged[first] {
            continue;
        }
        let Some((tested, _)) = test_of(&body.blocks[first]) else { continue };
        let mut steps = vec![first];
        loop {
            let next = otherwise_of(&body.blocks[steps[steps.len() - 1]]);
            let is_step = cfg.preds[next].len() == 1
                && next != first
                && test_of(&body.blocks[next]).is_some_and(|(place, only_test)| only_test && same_place(place, tested))
                && tag_is_local(&body.blocks[next], &uses);
            if !is_step {
                break;
            }
            steps.push(next);
        }
        if steps.len() <= FOLDED_BY_LLVM {
            continue;
        }
        let mut seen = HashSet::new();
        let (mut all, mut cold) = (Vec::new(), Vec::new());
        let mut last = BasicBlockId(0);
        for &step in &steps {
            merged[step] = true;
            let Some(TerminatorKind::SwitchInt { targets, otherwise, cold_targets, .. }) = body.blocks[step].terminator.as_ref().map(|t| &t.kind) else {
                unreachable!()
            };
            // The first arm for a value is the one that runs.
            all.extend(targets.iter().filter(|(value, _)| seen.insert(*value)));
            cold.extend(cold_targets);
            last = *otherwise;
        }
        cold.retain(|&c| c == last || all.iter().any(|&(_, t)| t == c));
        if let Some(TerminatorKind::SwitchInt { targets, otherwise, cold_targets, .. }) = body.blocks[first].terminator.as_mut().map(|t| &mut t.kind) {
            (*targets, *otherwise, *cold_targets) = (all, last, cold);
        }
    }
}

fn otherwise_of(block: &BasicBlockData) -> usize {
    match &block.terminator {
        Some(Terminator { kind: TerminatorKind::SwitchInt { otherwise, .. }, .. }) => otherwise.0 as usize,
        _ => unreachable!("only asked for a block that ends in a switch"),
    }
}

/// What the switch at the end of `block` looks at: a place, or the enum whose tag was just read
/// from it, with `true` if the block does nothing else.
fn test_of(block: &BasicBlockData) -> Option<((&Place, bool), bool)> {
    let Some(Terminator { kind: TerminatorKind::SwitchInt { discr: Operand::Copy(place) | Operand::Move(place), .. }, .. }) = &block.terminator
    else {
        return None;
    };
    let mut rest = block.statements.iter().map(|s| &s.kind).filter(|k| !matches!(k, StatementKind::Nop)).rev();
    match rest.next() {
        None => Some(((place, false), true)),
        Some(StatementKind::Assign(tag, Rvalue::Discriminant(of))) if same(tag, place) => Some(((of, true), rest.next().is_none())),
        Some(_) => Some(((place, false), false)),
    }
}

fn same_place(a: (&Place, bool), b: (&Place, bool)) -> bool {
    a.1 == b.1 && same(a.0, b.0)
}

/// Whether both are the same place. Each access has its own proof that its index is in range.
fn same(a: &Place, b: &Place) -> bool {
    let elem = |(x, y): (&PlaceElem, &PlaceElem)| match (x, y) {
        (PlaceElem::IndexUnchecked(x, _), PlaceElem::IndexUnchecked(y, _)) => x == y,
        _ => x == y,
    };
    a.local == b.local && a.projection.len() == b.projection.len() && a.projection.iter().zip(&b.projection).all(elem)
}

/// How often each local is named.
fn count_uses(body: &MirBody) -> HashMap<LocalId, usize> {
    let mut uses = HashMap::new();
    let mut see = |p: &Place| *uses.entry(p.local).or_insert(0) += 1;
    for b in &body.blocks {
        b.statements.iter().for_each(|s| s.kind.each_place(&mut see));
        b.terminator.iter().for_each(|t| t.kind.each_place(&mut see));
    }
    uses
}

/// Whether the tag that `block` reads, if it reads one, is used only by its switch.
fn tag_is_local(block: &BasicBlockData, uses: &HashMap<LocalId, usize>) -> bool {
    block.statements.iter().all(|s| match &s.kind {
        StatementKind::Assign(tag, Rvalue::Discriminant(_)) => uses[&tag.local] == 2,
        _ => true,
    })
}
