//! Constants in the kernels of `par for`.
//!
//! A kernel is called by the thread pool, so LLVM cannot follow a captured value into it. A
//! capture that is the same constant at every start of the loop is set to it in the kernel, which
//! gives inner loops a known number of steps. The bounds prover gets what else holds around the loop
//! (`look_around`).

use std::collections::HashMap;
use std::sync::Arc;

use ks_sema::{parallel, Ty, TyTables};
use ks_syntax::ParamConv;

use super::bounds::has_goals;
use super::cfg::Cfg;
use super::facts::{Facts, Start, State};
use super::Cx;
use crate::ir::*;
use crate::lower::GRAIN;

/// How often each local gets a value, and the one from an assignment, if there is one.
pub(super) fn values(body: &MirBody) -> (Vec<usize>, Vec<Option<Operand>>) {
    let mut writes = vec![0usize; body.locals.len()];
    let mut value: Vec<Option<Operand>> = vec![None; body.locals.len()];
    // What a parameter comes with is a write, unless the body starts with setting it.
    let is_set = |p: &LocalId| {
        let sets = body.blocks[START_BLOCK.0 as usize].statements.iter().map_while(|s| match &s.kind {
            StatementKind::Assign(dst, Rvalue::Use(Operand::Const(_))) if dst.projection.is_empty() => Some(dst.local),
            _ => None,
        });
        sets.into_iter().any(|l| l == *p)
    };
    for p in body.params.iter().filter(|p| !is_set(p)) {
        writes[p.0 as usize] += 1;
    }
    let mut write = |p: &Place| writes[p.local.0 as usize] += 1;
    for bb in &body.blocks {
        for s in &bb.statements {
            match &s.kind {
                StatementKind::Assign(dst, rv) => {
                    write(dst);
                    match rv {
                        Rvalue::Use(op) if dst.projection.is_empty() => value[dst.local.0 as usize] = Some(op.clone()),
                        // Only a read-only capture cannot write through the address.
                        Rvalue::Ref { place, .. } if !matches!(dst.ty, Ty::CapturePtr { mutable: false, .. }) => {
                            write(place);
                        }
                        Rvalue::Slice { base: MirSliceBase::Place(p), .. } => write(p),
                        _ => {}
                    }
                }
                StatementKind::BindBorrow { local, place } => {
                    write(&Place::from_local(*local, place.ty.clone()));
                    write(place);
                }
                StatementKind::SimdStore { dst: p, .. } | StatementKind::SetDiscriminant { place: p, .. } => write(p),
                StatementKind::StorageLive(_) | StatementKind::StorageDead(_) | StatementKind::Nop => {}
            }
        }
        if let Some(Terminator { kind: TerminatorKind::Call { callee, args, destination, .. }, .. }) = &bb.terminator {
            for a in args {
                if let MirArg::Inout(p) = a {
                    write(p);
                }
            }
            match callee {
                MirCallee::RcAccess { rc: MirRcTarget::Place(p), .. } | MirCallee::ScopeSpawn { scope: p, .. } => write(p),
                _ => {}
            }
            if let Some(d) = destination {
                write(d);
            }
        }
    }
    (writes, value)
}

/// The constant that each local always holds, if there is one.
pub(super) fn constants(body: &MirBody) -> Vec<Option<MirConst>> {
    let (writes, value) = values(body);
    let known = |mut local: LocalId| {
        // No chain of copies is longer than this.
        for _ in 0..body.locals.len() {
            let i = local.0 as usize;
            if writes[i] != 1 {
                return None;
            }
            match value[i].as_ref()? {
                Operand::Const(c) => {
                    let scalar = matches!(
                        c,
                        MirConst::Int { .. }
                            | MirConst::UInt { .. }
                            | MirConst::Float { .. }
                            | MirConst::Bool(_)
                            | MirConst::Char(_)
                    );
                    return scalar.then(|| c.clone());
                }
                Operand::Copy(p) | Operand::Move(p) if p.projection.is_empty() => local = p.local,
                _ => return None,
            }
        }
        None
    };
    (0..body.locals.len()).map(|i| known(LocalId(i as u32))).collect()
}

/// Sets the constant captures of the kernels that `bodies[f]` starts, then of those they start.
fn spread(bodies: &mut [MirBody], f: usize) {
    let body = &bodies[f];
    let starts: Vec<(usize, Vec<Operand>)> = (body.blocks.iter())
        .filter_map(|bb| match &bb.terminator.as_ref()?.kind {
            TerminatorKind::Call { callee: MirCallee::ParFor { kernel_fn_id, env_fields, .. }, .. } => {
                Some((*kernel_fn_id, env_fields.clone()))
            }
            _ => None,
        })
        .collect();
    if starts.is_empty() {
        return;
    }
    let known = constants(body);
    for (k, (kernel, captures)) in starts.iter().enumerate() {
        // A `defer` block is lowered once for each exit, with one kernel for all of them.
        if starts[..k].iter().any(|(id, _)| id == kernel) {
            continue;
        }
        let same: Vec<&Vec<Operand>> = starts.iter().filter(|(id, _)| id == kernel).map(|(_, c)| c).collect();
        let constant = |i: usize| {
            let mut found = same.iter().map(|c| match &c[i] {
                Operand::Const(c) => Some(c.clone()),
                Operand::Copy(p) | Operand::Move(p) if p.projection.is_empty() => known[p.local.0 as usize].clone(),
                _ => None,
            });
            let first = found.next()??;
            found.all(|c| c.as_ref() == Some(&first)).then_some(first)
        };
        let set: Vec<(usize, MirConst)> = (0..captures.len()).filter_map(|i| Some((i, constant(i)?))).collect();
        let body = &mut bodies[*kernel];
        let sets = set.into_iter().filter_map(|(i, c)| {
            // The kernel starts with the bounds of its part of the loop.
            let param = body.params[i + 2];
            let decl = &body.locals[param.0 as usize];
            (decl.conv == Some(ParamConv::Let) && decl.ty == *Operand::Const(c.clone()).ty()).then(|| Statement {
                kind: StatementKind::Assign(Place::from_local(param, decl.ty.clone()), Rvalue::Use(Operand::Const(c))),
                span: decl.span,
            })
        });
        let sets: Vec<Statement> = sets.collect();
        body.blocks[START_BLOCK.0 as usize].statements.splice(0..0, sets);
        spread(bodies, *kernel);
    }
}

/// The kernels that `body` starts and the closures that it makes, and where it does.
pub(super) fn starts<'a>(body: &'a MirBody, tables: TyTables<'a>) -> impl Iterator<Item = (Start, usize)> + 'a {
    body.blocks.iter().enumerate().flat_map(move |(block, b)| {
        let kernel = b.terminator.as_ref().and_then(|t| match &t.kind {
            TerminatorKind::Call { callee: MirCallee::ParFor { kernel_fn_id, .. }, .. } => {
                Some((Start { block, statement: None }, *kernel_fn_id))
            }
            _ => None,
        });
        let closures = b.statements.iter().enumerate().filter_map(move |(i, s)| match &s.kind {
            StatementKind::Assign(_, Rvalue::Aggregate { kind: AggregateKind::Closure(id), .. }) => {
                Some((Start { block, statement: Some(i) }, tables.closures[*id].call_fn_id))
            }
            _ => None,
        });
        closures.chain(kernel)
    })
}

pub fn spread_constant_captures(bodies: &mut [MirBody]) {
    let mut kernels = vec![false; bodies.len()];
    for b in bodies.iter().flat_map(|b| &b.blocks) {
        if let Some(TerminatorKind::Call { callee: MirCallee::ParFor { kernel_fn_id, .. }, .. }) = b.terminator.as_ref().map(|t| &t.kind) {
            kernels[*kernel_fn_id] = true;
        }
    }
    // `spread` goes on to the kernels inside a kernel once its own captures are set.
    for f in (0..bodies.len()).filter(|&f| !kernels[f]) {
        spread(bodies, f);
    }
}

/// What holds around the loops that start a kernel, one state for each of them.
pub type Around = HashMap<usize, Vec<Arc<State>>>;

/// Adds what `facts` say about the parameters of each kernel that `body` starts and `wanted` picks.
pub(super) fn look_around<'b>(
    body: &MirBody,
    facts: &Facts<'_>,
    kernel: &dyn Fn(usize) -> &'b MirBody,
    wanted: &dyn Fn(usize) -> bool,
    out: &mut Around,
) {
    for (at, k) in starts(body, facts.locals.tables()).filter(|(_, k)| wanted(*k)) {
        out.entry(k).or_default().extend(facts.around(body, at, kernel(k)).map(Arc::new));
    }
}

/// Calls `visit` for each body, a kernel after those that start it, with `given` set. What it returns
/// is in this order.
pub fn visit_in_order<T: Send, E: Send>(
    bodies: &mut [MirBody],
    cx: Cx<'_>,
    visit: &(dyn Fn(&mut MirBody) -> Result<T, E> + Sync),
) -> Result<Vec<T>, E> {
    let inside: Vec<Vec<usize>> = bodies.iter().map(|b| starts(b, cx.tables).map(|(_, k)| k).collect()).collect();
    let mut waits = vec![0usize; bodies.len()];
    inside.iter().flatten().for_each(|&k| waits[k] += 1);
    // Those of a wave start none of each other.
    let mut waves: Vec<Vec<usize>> = Vec::new();
    let mut wave: Vec<usize> = (0..bodies.len()).filter(|&f| waits[f] == 0).collect();
    while !wave.is_empty() {
        let mut next = Vec::new();
        for &k in wave.iter().flat_map(|&f| &inside[f]) {
            waits[k] -= 1;
            if waits[k] == 0 {
                next.push(k);
            }
        }
        waves.push(std::mem::replace(&mut wave, next));
    }
    assert_eq!(waves.iter().map(Vec::len).sum::<usize>(), bodies.len(), "no kernel starts itself");
    // Kernels that have something to prove, or start one that does.
    let mut wanted: Vec<bool> = parallel::map(bodies.len(), GRAIN, |f| !bodies[f].is_finished && has_goals(&bodies[f], cx));
    for &f in waves.iter().rev().flatten() {
        wanted[f] |= inside[f].iter().any(|&k| wanted[k]);
    }
    let mut around = Around::new();
    let mut all = Vec::with_capacity(bodies.len());
    for wave in waves {
        let mut open: Vec<(usize, MirBody)> = wave.iter().map(|&f| (f, std::mem::take(&mut bodies[f]))).collect();
        for (f, body) in &mut open {
            if let Some(states) = around.remove(f) {
                body.given = State::join(&states).facts().map(|(fact, _)| fact).collect();
            }
        }
        let rest = &*bodies;
        let done = parallel::map_mut(&mut open, GRAIN, |(f, body)| {
            let out = visit(body)?;
            let mut around = Around::new();
            if inside[*f].iter().any(|&k| wanted[k]) {
                let cfg = Cfg::new(body);
                let facts = Facts::new(body, &cfg, cx, true);
                look_around(body, &facts, &|k| &rest[k], &|k| wanted[k], &mut around);
                let known = facts.known();
                body.known = Some(known);
            }
            Ok((out, around))
        });
        for (f, body) in open {
            bodies[f] = body;
        }
        for one in done {
            let (out, states) = one?;
            all.push(out);
            for (k, states) in states {
                around.entry(k).or_default().extend(states);
            }
        }
    }
    Ok(all)
}
