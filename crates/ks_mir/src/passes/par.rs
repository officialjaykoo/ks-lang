//! Constants in the kernels of `par for`.
//!
//! A kernel is called by the thread pool, so LLVM cannot follow a captured value into it. A
//! capture that is the same constant at every start of the loop is set to it in the kernel, which
//! gives inner loops a known number of steps.

use ks_sema::Ty;
use ks_syntax::ParamConv;

use crate::ir::*;

/// The constant that each local always holds, if there is one.
pub(super) fn constants(body: &MirBody) -> Vec<Option<MirConst>> {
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
fn spread(bodies: &mut [MirFnBody], f: usize) {
    let MirFnBody::Mir(body) = &bodies[f] else {
        return;
    };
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
        if let MirFnBody::Mir(body) = &mut bodies[*kernel] {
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
        }
        spread(bodies, *kernel);
    }
}

pub fn spread_constant_captures(bodies: &mut [MirFnBody]) {
    let mut kernels = vec![false; bodies.len()];
    for b in &*bodies {
        let MirFnBody::Mir(body) = b else { continue };
        for bb in &body.blocks {
            if let Some(TerminatorKind::Call { callee: MirCallee::ParFor { kernel_fn_id, .. }, .. }) =
                bb.terminator.as_ref().map(|t| &t.kind)
            {
                kernels[*kernel_fn_id] = true;
            }
        }
    }
    // `spread` goes on to the kernels inside a kernel once its own captures are set.
    for f in (0..bodies.len()).filter(|&f| !kernels[f]) {
        spread(bodies, f);
    }
}
