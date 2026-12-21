//! Direct state-machine jumps pass (`loop { match state { ... } }`).
//!
//! Recognizes a pure state-dispatch header `H` (a `SwitchInt` chain over a single `Copy`
//! scalar or unit-`enum` local `S`) and rewrites any `Goto` back-edge (including through
//! empty trampoline blocks) whose block assigns a constant next state `S = C` into a
//! direct `Goto` to the matching arm body, bypassing the central dispatch switch.

use std::collections::{HashMap, HashSet};

use crate::ir::*;

struct DispatchHeader {
    header_bb: BasicBlockId,
    state_local: LocalId,
    is_enum: bool,
    /// Constant state value (or enum `variant_idx`) -> arm body block.
    arm_map: HashMap<u128, BasicBlockId>,
    /// Optional wildcard arm (`_ => ...`) target.
    default_arm: Option<BasicBlockId>,
    /// All blocks forming the dispatch chain itself (never rewritten as jump targets).
    chain_bbs: HashSet<BasicBlockId>,
}

/// Runs the direct state-machine jump transformation on `body`.
/// Returns the number of back-edges rewritten to direct arm jumps.
pub fn optimize_state_machines(body: &mut MirBody) -> usize {
    let headers = find_dispatch_headers(body);
    if headers.is_empty() {
        return 0;
    }

    let header_by_bb: HashMap<BasicBlockId, usize> = headers
        .iter()
        .enumerate()
        .map(|(idx, h)| (h.header_bb, idx))
        .collect();

    let mut rewrites: Vec<(usize, BasicBlockId)> = Vec::new();

    for (bb_idx, bb) in body.blocks.iter().enumerate() {
        let Some(Terminator {
            kind: TerminatorKind::Goto { target },
            ..
        }) = &bb.terminator
        else {
            continue;
        };

        let resolved = resolve_trampoline(&body.blocks, *target);
        let Some(&hdr_idx) = header_by_bb.get(&resolved) else {
            continue;
        };
        let hdr = &headers[hdr_idx];
        let this_bb = BasicBlockId(bb_idx as u32);
        if hdr.chain_bbs.contains(&this_bb) {
            continue;
        }

        let Some(next_val) = extract_const_state_assign(&bb.statements, hdr.state_local, hdr.is_enum)
        else {
            continue;
        };

        let Some(dest_arm) = hdr.arm_map.get(&next_val).copied().or(hdr.default_arm) else {
            continue;
        };
        if dest_arm == hdr.header_bb || hdr.chain_bbs.contains(&dest_arm) {
            continue;
        }

        rewrites.push((bb_idx, dest_arm));
    }

    for (bb_idx, dest_arm) in &rewrites {
        if let Some(ref mut term) = body.blocks[*bb_idx].terminator {
            term.kind = TerminatorKind::Goto { target: *dest_arm };
        }
    }

    rewrites.len()
}

/// Follows empty `Goto` trampoline blocks (only `Nop` statements) with cycle protection.
fn resolve_trampoline(blocks: &[BasicBlockData], mut bb: BasicBlockId) -> BasicBlockId {
    let mut visited = 0usize;
    let limit = blocks.len().min(32);
    while visited < limit {
        let data = &blocks[bb.0 as usize];
        let only_nops = data
            .statements
            .iter()
            .all(|s| matches!(s.kind, StatementKind::Nop));
        if !only_nops {
            break;
        }
        let Some(Terminator {
            kind: TerminatorKind::Goto { target },
            ..
        }) = &data.terminator
        else {
            break;
        };
        if *target == bb {
            break;
        }
        bb = *target;
        visited += 1;
    }
    bb
}

/// Finds all pure state-dispatch `SwitchInt` chains in `body`.
fn find_dispatch_headers(body: &MirBody) -> Vec<DispatchHeader> {
    let mut headers = Vec::new();
    let mut seen_chain_bbs: HashSet<BasicBlockId> = HashSet::new();

    for bb_idx in 0..body.blocks.len() {
        let start_bb = BasicBlockId(bb_idx as u32);
        if seen_chain_bbs.contains(&start_bb) {
            continue;
        }
        let Some((state_local, is_enum)) = match_dispatch_step(&body.blocks[bb_idx]) else {
            continue;
        };
        if body.locals[state_local.0 as usize].needs_drop {
            continue;
        }

        let mut cur = start_bb;
        let mut arm_map: HashMap<u128, BasicBlockId> = HashMap::new();
        let mut default_arm: Option<BasicBlockId> = None;
        let mut chain_bbs: HashSet<BasicBlockId> = HashSet::new();

        loop {
            if !chain_bbs.insert(cur) {
                break;
            }
            let data = &body.blocks[cur.0 as usize];
            if let Some((step_local, step_is_enum)) = match_dispatch_step(data) {
                if step_local != state_local || step_is_enum != is_enum {
                    break;
                }
                let Some(Terminator {
                    kind:
                        TerminatorKind::SwitchInt {
                            targets,
                            otherwise,
                            ..
                        },
                    ..
                }) = &data.terminator
                else {
                    break;
                };
                for &(val, tgt) in targets {
                    let arm_bb = resolve_trampoline(&body.blocks, tgt);
                    arm_map.entry(val).or_insert(arm_bb);
                }
                cur = *otherwise;
                continue;
            }

            // End of dispatch chain: wildcard `Goto` or exhaustive `Unreachable`.
            let only_nops = data
                .statements
                .iter()
                .all(|s| matches!(s.kind, StatementKind::Nop));
            if only_nops {
                match data.terminator.as_ref().map(|t| &t.kind) {
                    Some(TerminatorKind::Goto { target }) => {
                        default_arm = Some(resolve_trampoline(&body.blocks, *target));
                    }
                    Some(TerminatorKind::Unreachable) => {}
                    _ => {}
                }
            }
            break;
        }

        if arm_map.len() >= 2 {
            seen_chain_bbs.extend(chain_bbs.iter().copied());
            headers.push(DispatchHeader {
                header_bb: start_bb,
                state_local,
                is_enum,
                arm_map,
                default_arm,
                chain_bbs,
            });
        }
    }

    headers
}

/// Checks whether `bb` is a pure dispatch step testing a single local `S`:
/// - Scalar: 0 non-Nop statements + `SwitchInt { discr: Copy(S) | Move(S), .. }`
/// - Enum: `[Assign(tag, Discriminant(S))]` + `SwitchInt { discr: Copy(tag) | Move(tag), .. }`
fn match_dispatch_step(bb: &BasicBlockData) -> Option<(LocalId, bool)> {
    let Terminator {
        kind: TerminatorKind::SwitchInt { discr, targets, .. },
        ..
    } = bb.terminator.as_ref()?
    else {
        return None;
    };
    if targets.is_empty() {
        return None;
    }

    let discr_local = match discr {
        Operand::Copy(p) | Operand::Move(p) if p.projection.is_empty() => p.local,
        _ => return None,
    };

    let non_nops: Vec<&StatementKind> = bb
        .statements
        .iter()
        .map(|s| &s.kind)
        .filter(|k| !matches!(k, StatementKind::Nop))
        .collect();

    match non_nops.as_slice() {
        [] => Some((discr_local, false)),
        [StatementKind::Assign(dst, Rvalue::Discriminant(src))]
            if dst.projection.is_empty()
                && dst.local == discr_local
                && src.projection.is_empty() =>
        {
            Some((src.local, true))
        }
        _ => None,
    }
}

/// Walks `stmts` backward to find the constant value assigned to `state_local`
/// before the block's terminating `Goto`, bailing out on any intervening aliasing or write.
fn extract_const_state_assign(
    stmts: &[Statement],
    state_local: LocalId,
    is_enum: bool,
) -> Option<u128> {
    let mut tracked = state_local;
    let mut hops = 0usize;

    for stmt in stmts.iter().rev() {
        match &stmt.kind {
            StatementKind::Nop | StatementKind::StorageLive(_) | StatementKind::StorageDead(_) => {}
            StatementKind::BindBorrow { place, .. } if place.local == tracked => return None,
            StatementKind::SetDiscriminant { place, variant_idx }
                if is_enum && place.local == tracked && place.projection.is_empty() =>
            {
                return Some(*variant_idx as u128);
            }
            StatementKind::Assign(dst, rv) => {
                // Bail out if an address of `tracked` is taken after/around its assignment.
                if let Rvalue::Ref { place, .. } = rv
                    && place.local == tracked
                {
                    return None;
                }
                if dst.local != tracked {
                    continue;
                }
                if !dst.projection.is_empty() {
                    return None;
                }
                if let Some(val) = rvalue_const_state(rv, is_enum) {
                    return Some(val);
                }
                // Follow simple temp copy/move chains (`_t = Const/Enum; state = Move(_t)`).
                if let Rvalue::Use(Operand::Copy(src) | Operand::Move(src)) = rv
                    && src.projection.is_empty()
                    && hops < 4
                {
                    tracked = src.local;
                    hops += 1;
                    continue;
                }
                return None;
            }
            _ => {}
        }
    }
    None
}

fn rvalue_const_state(rv: &Rvalue, is_enum: bool) -> Option<u128> {
    if is_enum {
        match rv {
            Rvalue::Aggregate {
                kind: AggregateKind::Enum { variant_idx, .. },
                operands,
            } if operands.is_empty() => Some(*variant_idx as u128),
            _ => None,
        }
    } else {
        match rv {
            Rvalue::Use(Operand::Const(c)) => match c {
                MirConst::Int { val, ty } => {
                    let masked = match ty.int_bits() {
                        Some(8) => (*val as u8) as u128,
                        Some(16) => (*val as u16) as u128,
                        Some(32) => (*val as u32) as u128,
                        Some(128) => *val as u128,
                        _ => (*val as u64) as u128,
                    };
                    Some(masked)
                }
                MirConst::UInt { val, .. } => Some(*val),
                MirConst::Bool(b) => Some(u128::from(*b)),
                MirConst::Char(ch) => Some(*ch as u128),
                _ => None,
            },
            _ => None,
        }
    }
}
