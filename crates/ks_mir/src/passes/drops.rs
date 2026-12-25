//! Which `drop` functions the end of a value calls, and which of the drops in a body can run at all.
//! Lowering ends every value with a drop behind a flag, also those that were moved out on every way.

use std::collections::{HashMap, HashSet};

use ks_sema::Ty;

use crate::ir::*;

/// The `drop` functions that the end of a value of type `ty` calls, itself or in its parts. `boxed` are
/// the closures that may lie in a `Box[fn]`: its type does not tell which.
pub fn drop_fns(mir: &MirModule, ty: &Ty, boxed: &HashSet<usize>) -> Vec<usize> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut work = vec![ty.clone()];
    while let Some(ty) = work.pop() {
        if !seen.insert(ty.clone()) {
            continue;
        }
        match ty {
            Ty::BoxedFn { .. } => work.extend(boxed.iter().map(|&c| Ty::Closure(c))),
            Ty::Closure(c) => work.push(Ty::Struct(mir.closures[c].env_struct_id)),
            Ty::Struct(s) => {
                out.extend(mir.struct_drops[s]);
                work.extend(mir.structs[s].fields.iter().map(|(_, t)| t.clone()));
            }
            Ty::Enum(e) => {
                out.extend(mir.enum_drops[e]);
                work.extend(mir.enums[e].variants.iter().flat_map(|v| &v.fields).map(|(_, t)| t.clone()));
            }
            Ty::Tuple(ts) => work.extend(ts),
            Ty::Array { elem, .. } => work.push(*elem),
            _ => {}
        }
    }
    out
}

/// For each block that ends with a drop: false if it never runs, or only for the iterator of a `for` that
/// has given away all it had, or for the `None` that it returned last.
///
/// For each `bool` that is only set to constants, each such iterator and each such result, this follows the
/// values it may have: bit 0 for `false`, bit 1 for `true`, and for the others bit 1 if there may be
/// something in it.
pub fn live_drops(mir: &MirModule, body: &MirBody, pinned: &[bool]) -> Vec<bool> {
    let mut slots: HashMap<LocalId, usize> = HashMap::new();
    let mut is_flag: Vec<bool> = body.locals.iter().enumerate().map(|(l, d)| d.ty == Ty::Bool && !pinned[l]).collect();
    for p in &body.params {
        is_flag[p.0 as usize] = false;
    }
    // Where the result of `next` of such an iterator lies, and who reads its discriminant.
    let mut results: HashMap<LocalId, LocalId> = HashMap::new();
    let mut tags: HashMap<LocalId, ([LocalId; 2], usize)> = HashMap::new();
    for block in &body.blocks {
        for s in &block.statements {
            if let StatementKind::Assign(dst, r) = &s.kind
                && !matches!(r, Rvalue::Use(Operand::Const(MirConst::Bool(_))))
            {
                is_flag[dst.local.0 as usize] = false;
            }
        }
        if let Some(TerminatorKind::Call { destination: Some(d), args, .. }) = block.terminator.as_ref().map(|t| &t.kind) {
            is_flag[d.local.0 as usize] = false;
            if let [MirArg::Inout(p)] = &args[..]
                && p.projection.is_empty()
                && d.projection.is_empty()
                && ends_empty(mir, body, p.local)
            {
                results.insert(d.local, p.local);
            }
        }
    }
    for block in &body.blocks {
        for s in &block.statements {
            if let StatementKind::Assign(dst, Rvalue::Discriminant(of)) = &s.kind
                && let (Some(&it), Ty::Enum(e)) = (results.get(&of.local), &of.ty)
                && of.projection.is_empty()
                && let Some(none) = mir.enums[*e].variants.iter().position(|v| v.fields.is_empty())
            {
                tags.insert(dst.local, ([it, of.local], none));
            }
        }
    }
    for l in (0..body.locals.len()).filter(|&l| is_flag[l]).map(|l| LocalId(l as u32)).chain(results.iter().flat_map(|(&r, &it)| [r, it])) {
        let n = slots.len();
        slots.entry(l).or_insert(n);
    }

    // `None`: nothing leads to the block.
    let mut at: Vec<Option<Vec<u8>>> = vec![None; body.blocks.len()];
    at[START_BLOCK.0 as usize] = Some(vec![3; slots.len()]);
    let mut work = vec![START_BLOCK];
    while let Some(b) = work.pop() {
        let block = &body.blocks[b.0 as usize];
        let mut now = at[b.0 as usize].clone().expect("reached");
        for s in &block.statements {
            if let StatementKind::Assign(dst, r) = &s.kind
                && let Some(&i) = slots.get(&dst.local)
            {
                now[i] = match r {
                    Rvalue::Use(Operand::Const(MirConst::Bool(v))) if dst.projection.is_empty() => 1 << u8::from(*v),
                    _ => 3,
                };
            }
        }
        let Some(t) = &block.terminator else { continue };
        let mut go = |to: BasicBlockId, state: Vec<u8>| {
            let known = &mut at[to.0 as usize];
            let next: Vec<u8> = match known {
                Some(k) => k.iter().zip(&state).map(|(a, b)| a | b).collect(),
                None => state,
            };
            if known.as_ref() != Some(&next) {
                *known = Some(next);
                work.push(to);
            }
        };
        if let TerminatorKind::SwitchInt { discr: Operand::Copy(p) | Operand::Move(p), targets, otherwise, .. } = &t.kind
            && p.projection.is_empty()
        {
            // What this value of the switch tells.
            let flag = slots.get(&p.local).copied().filter(|_| is_flag[p.local.0 as usize]);
            let tag = tags.get(&p.local).copied();
            let mut left = 3u8;
            for (v, to) in targets {
                let mut state = now.clone();
                if let Some(i) = flag {
                    let bit = 1u8 << (*v as u8 & 1);
                    left &= !bit;
                    state[i] &= bit;
                    if state[i] == 0 {
                        continue;
                    }
                }
                if let Some((empty, none)) = tag {
                    left &= !(1 << (*v as u8 & 1));
                    if *v == none as u128 {
                        empty.iter().for_each(|l| state[slots[l]] = 1);
                    }
                }
                go(*to, state);
            }
            let mut state = now;
            if let Some(i) = flag {
                state[i] &= left;
                if state[i] == 0 {
                    continue;
                }
            }
            if let Some((empty, none)) = tag
                && left == 1 << none
            {
                empty.iter().for_each(|l| state[slots[l]] = 1);
            }
            go(*otherwise, state);
            continue;
        }
        if let TerminatorKind::Call { args, destination, .. } = &t.kind {
            if let Some(&i) = destination.as_ref().and_then(|d| slots.get(&d.local)) {
                now[i] = 3;
            }
            for a in args {
                if let MirArg::Inout(p) = a
                    && let Some(&i) = slots.get(&p.local)
                {
                    now[i] = 3;
                }
            }
        }
        for to in t.kind.successors() {
            go(to, now.clone());
        }
    }
    body.blocks
        .iter()
        .zip(&at)
        .map(|(block, state)| match (block.terminator.as_ref().map(|t| &t.kind), state) {
            (Some(TerminatorKind::Drop { place, .. }), Some(state)) => {
                let slot = slots.get(&place.local).filter(|_| place.projection.is_empty());
                slot.is_none_or(|&i| state[i] & 2 != 0)
            }
            _ => false,
        })
        .collect()
}

/// True for the iterator of a `for` whose `next` returns `None` only when nothing is left in it. Only the
/// `for` itself uses it.
fn ends_empty(mir: &MirModule, body: &MirBody, l: LocalId) -> bool {
    let decl = &body.locals[l.0 as usize];
    let of_std = |name: &str| ["ListIntoIter[", "MapIntoIter["].iter().any(|s| name.starts_with(s));
    decl.name.as_deref() == Some("__for_iter") && matches!(&decl.ty, Ty::Struct(s) if of_std(&mir.structs[*s].shown)
            && mir.struct_drops[*s].is_some_and(|d| mir.functions[d].mod_idx.is_none()))
}
