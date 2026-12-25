use std::fmt;

use ks_sema::{parallel, Ty, TyTables};

use crate::ir::*;
use crate::lower::GRAIN;
use crate::passes::facts::State;
use crate::passes::par::Around;
use crate::passes::soa::whole_element;
use crate::passes::{alias, bounds, lengths, Cx};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError {
    pub fn_name: String,
    pub block: Option<BasicBlockId>,
    pub message: String,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(bb) = self.block {
            write!(f, "MIR verify error in `{}` (bb{}): {}", self.fn_name, bb.0, self.message)
        } else {
            write!(f, "MIR verify error in `{}`: {}", self.fn_name, self.message)
        }
    }
}

impl std::error::Error for VerifyError {}

pub fn verify_module(module: &MirModule) -> Result<(), Vec<VerifyError>> {
    let mut errors = Vec::new();
    let bodies = parallel::map(module.functions.len(), GRAIN, |f| verify_body(&module.functions[f].body));
    for (f, found) in module.functions.iter().zip(bodies) {
        if let Err(errs) = found {
            errors.extend(errs);
        }
        if f.params.len() != f.body.params.len() {
            errors.push(VerifyError {
                fn_name: f.name.clone(),
                block: None,
                message: format!("{} parameters, but the body has {}", f.params.len(), f.body.params.len()),
            });
        }
    }
    // The rest relies on blocks and locals that exist.
    if !errors.is_empty() {
        return Err(errors);
    }
    let cx = Cx {
        tables: module.tables(),
        has_soa: module.structs.iter().any(|s| s.soa_elem.is_some()),
        len_fns: &module.len_fns,
        requires: &module.requires,
        len_effects: &module.len_effects,
        bit_ops: &module.bit_ops,
        kept: None,
    };
    let kept = lengths::kept(module.functions.iter().map(|f| &f.body), cx);
    let cx = Cx { kept: Some(&kept), ..cx };
    let lists = alias::exclusive_lists(&module.functions, cx.tables);
    let written = alias::written_params(&module.functions, cx.tables);
    let found = parallel::map(module.functions.len(), GRAIN, |i| {
        let (f, lists, written) = (&module.functions[i], &lists[i], &written[i]);
        let mut around = Around::new();
        let mut errors: Vec<VerifyError> = verify_accesses(module, &f.body);
        let unproven = bounds::check(&f.body, &module.functions, cx, &mut around).into_iter().map(|(block, m)| (Some(block), m));
        let params = verify_params(f, written, cx.tables).into_iter().map(|m| (None, m));
        // Some of the lists that stay apart also stay apart from each other.
        let joined = f.body.exclusive_lists.iter().filter(|l| !lists.contains(l));
        let joined = joined.map(|l| (None, format!("list `{:?}` is not separate", l.root)));
        errors.extend(unproven.chain(params).chain(joined).map(|(block, message)| VerifyError {
            fn_name: f.name.clone(),
            block,
            message,
        }));
        (errors, around)
    });
    let mut around = Around::new();
    for (found, states) in found {
        errors.extend(found);
        for (k, states) in states {
            around.entry(k).or_default().extend(states);
        }
    }
    for (k, f) in module.functions.iter().enumerate().filter(|(_, f)| !f.body.given.is_empty()) {
        let found = State::join(around.get(&k).map_or(&[], Vec::as_slice));
        errors.extend(f.body.given.iter().filter(|fact| !found.has(fact)).map(|fact| VerifyError {
            fn_name: f.name.clone(),
            block: None,
            message: format!("`{fact}` does not hold around the loop"),
        }));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Checks `noalias` and `readonly` of the parameters.
fn verify_params(f: &MirFn, written: &[bool], tables: TyTables<'_>) -> Vec<String> {
    let mut errors = Vec::new();
    for (p, (noalias, readonly)) in f.params.iter().zip(alias::param_facts(f, written, tables)) {
        if p.noalias && !noalias {
            errors.push(format!("something else may reach `noalias` parameter `{}`", p.name));
        }
        if p.readonly && !readonly {
            errors.push(format!("`readonly` parameter `{}` may change", p.name));
        }
    }
    errors
}

/// Checks what code generation takes from MIR without a look at the types: every `@soa` access names
/// one array, SIMD accesses are aligned to elements, and a `par for` fits its kernel.
fn verify_accesses(module: &MirModule, body: &MirBody) -> Vec<VerifyError> {
    let mut errors = Vec::new();
    for (bi, block) in body.blocks.iter().enumerate() {
        let mut error = |message: String| {
            errors.push(VerifyError { fn_name: body.name.clone(), block: Some(BasicBlockId(bi as u32)), message });
        };
        let mut places: Vec<Place> = Vec::new();
        let mut aligned = |elem: &Ty, align: u32| {
            if align != simd_elem_align(elem) {
                error(format!("SIMD access to `{elem:?}` aligned to {align}"));
            }
        };
        for s in &block.statements {
            let mut kind = s.kind.clone();
            kind.for_each_operand(&mut |op| {
                if let Operand::Copy(p) | Operand::Move(p) = op {
                    places.push(p.clone());
                }
            });
            match &s.kind {
                StatementKind::Assign(dst, rv) => {
                    places.push(dst.clone());
                    match rv {
                        Rvalue::Ref { place, .. } => places.push(place.clone()),
                        Rvalue::SimdLoad { elem, align, .. } => aligned(elem, *align),
                        _ => {}
                    }
                }
                StatementKind::BindBorrow { place, .. } => places.push(place.clone()),
                StatementKind::SimdStore { elem, align, .. } => aligned(elem, *align),
                _ => {}
            }
        }
        match block.terminator.as_ref().map(|t| &t.kind) {
            Some(TerminatorKind::Call { callee, args, destination, .. }) => {
                if let MirCallee::ParFor { env_fields, kernel_fn_id, reduce, .. } = callee {
                    let params = module.functions[*kernel_fn_id].params.len();
                    let given = 2 + env_fields.len() + if reduce.is_some() { 2 } else { 0 };
                    if params != given {
                        error(format!("`par for` gives {given} values to a kernel with {params} parameters"));
                    }
                }
                places.extend(args.iter().filter_map(|a| match a {
                    MirArg::Inout(p) | MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) => Some(p.clone()),
                    MirArg::Operand(Operand::Const(_)) => None,
                }));
                places.extend(destination.clone());
            }
            Some(TerminatorKind::Drop { place, .. }) => places.push(place.clone()),
            _ => {}
        }
        for p in &places {
            if whole_element(p, &body.locals, module.tables()).is_some() {
                error(format!("whole `@soa` element `{p:?}` used as one place"));
            }
        }
    }
    errors
}

pub fn verify_body(body: &MirBody) -> Result<(), Vec<VerifyError>> {
    let mut errors = Vec::new();
    let num_locals = body.locals.len() as u32;
    let num_blocks = body.blocks.len() as u32;

    if body.locals.is_empty() {
        errors.push(VerifyError {
            fn_name: body.name.clone(),
            block: None,
            message: "missing return place `_0`".into(),
        });
    }
    if body.blocks.is_empty() {
        errors.push(VerifyError {
            fn_name: body.name.clone(),
            block: None,
            message: "function has no basic blocks (missing `bb0`)".into(),
        });
    }
    for &p in &body.params {
        if p.0 == 0 || p.0 >= num_locals {
            errors.push(VerifyError {
                fn_name: body.name.clone(),
                block: None,
                message: format!("invalid param local `_{}`", p.0),
            });
        }
    }

    let nest_blocks = body.nests.iter().flat_map(|n| n.loops.iter().flat_map(|l| [l.header, l.body]).chain([n.entry]));
    let nest_locals = body.nests.iter().flat_map(|n| n.largest.iter().map(|(_, m)| *m));
    if nest_blocks.into_iter().any(|b| b.0 >= num_blocks) || nest_locals.into_iter().any(|l| l.0 >= num_locals) {
        errors.push(VerifyError {
            fn_name: body.name.clone(),
            block: None,
            message: "a loop nest names blocks or locals that do not exist".into(),
        });
    }

    let check_local = |errors: &mut Vec<VerifyError>, bb: BasicBlockId, id: LocalId| {
        if id.0 >= num_locals {
            errors.push(VerifyError {
                fn_name: body.name.clone(),
                block: Some(bb),
                message: format!("local `_{}` out of bounds (len {num_locals})", id.0),
            });
        }
    };

    let check_block = |errors: &mut Vec<VerifyError>, bb: BasicBlockId, target: BasicBlockId| {
        if target.0 >= num_blocks {
            errors.push(VerifyError {
                fn_name: body.name.clone(),
                block: Some(bb),
                message: format!("target `bb{}` out of bounds (len {num_blocks})", target.0),
            });
        }
    };

    let check_place = |errors: &mut Vec<VerifyError>, bb: BasicBlockId, place: &Place| {
        check_local(errors, bb, place.local);
        for elem in &place.projection {
            if let PlaceElem::Index(idx) | PlaceElem::IndexUnchecked(idx, _) = elem {
                check_local(errors, bb, *idx);
            }
        }
    };

    let check_operand = |errors: &mut Vec<VerifyError>, bb: BasicBlockId, op: &Operand| {
        match op {
            Operand::Copy(p) | Operand::Move(p) => check_place(errors, bb, p),
            Operand::Const(_) => {}
        }
    };

    for (bi, bb_data) in body.blocks.iter().enumerate() {
        let bb = BasicBlockId(bi as u32);
        for stmt in &bb_data.statements {
            match &stmt.kind {
                StatementKind::Assign(dst, rv) => {
                    check_place(&mut errors, bb, dst);
                    match rv {
                        Rvalue::Use(op) => check_operand(&mut errors, bb, op),
                        Rvalue::BinaryOp { lhs, rhs, .. } => {
                            check_operand(&mut errors, bb, lhs);
                            check_operand(&mut errors, bb, rhs);
                        }
                        Rvalue::UnaryOp { operand, .. }
                        | Rvalue::Cast { operand, .. }
                        | Rvalue::TryCast { operand, .. }
                        | Rvalue::Repeat { operand, .. } => {
                            check_operand(&mut errors, bb, operand);
                        }
                        Rvalue::Slice { base, start, end, .. } => {
                            match base {
                                MirSliceBase::Place(p) => check_place(&mut errors, bb, p),
                                MirSliceBase::Operand(op) => check_operand(&mut errors, bb, op),
                            }
                            if let Some(s) = start {
                                check_operand(&mut errors, bb, s);
                            }
                            if let Some(e) = end {
                                check_operand(&mut errors, bb, e);
                            }
                        }
                        Rvalue::Ref { place, .. } | Rvalue::Discriminant(place) => {
                            check_place(&mut errors, bb, place);
                        }
                        Rvalue::BoxClosure { env, .. } => {
                            check_operand(&mut errors, bb, env);
                        }
                        Rvalue::SimdOp { args, .. } => {
                            for op in args {
                                check_operand(&mut errors, bb, op);
                            }
                        }
                        Rvalue::SimdLoad { src, idx, .. } => {
                            match src {
                                MirSliceBase::Place(p) => check_place(&mut errors, bb, p),
                                MirSliceBase::Operand(op) => check_operand(&mut errors, bb, op),
                            }
                            check_operand(&mut errors, bb, idx);
                        }
                        Rvalue::Aggregate { operands, .. } => {
                            for op in operands {
                                check_operand(&mut errors, bb, op);
                            }
                        }
                        Rvalue::CheckedU64Op { lhs, rhs, .. } => {
                            check_operand(&mut errors, bb, lhs);
                            check_operand(&mut errors, bb, rhs);
                        }
                        Rvalue::Select { cond, on_true, on_false } => {
                            for op in [cond, on_true, on_false] {
                                check_operand(&mut errors, bb, op);
                            }
                            let picks = match cond.ty() {
                                Ty::Bool => true,
                                Ty::Simd { elem, len } => {
                                    **elem == Ty::Bool && matches!(&dst.ty, Ty::Simd { len: n, .. } if n == len)
                                }
                                _ => false,
                            };
                            if !picks || *on_true.ty() != dst.ty || *on_false.ty() != dst.ty {
                                errors.push(VerifyError {
                                    fn_name: body.name.clone(),
                                    block: Some(bb),
                                    message: format!(
                                        "select by `{:?}` of `{:?}` and `{:?}` into `{:?}`",
                                        cond.ty(),
                                        on_true.ty(),
                                        on_false.ty(),
                                        dst.ty
                                    ),
                                });
                            }
                        }
                        Rvalue::AtMost { terms, .. } => {
                            terms.iter().for_each(|(op, _)| check_operand(&mut errors, bb, op));
                            if dst.ty != Ty::Bool || terms.iter().any(|(op, _)| *op.ty() != Ty::Usize) {
                                errors.push(VerifyError {
                                    fn_name: body.name.clone(),
                                    block: Some(bb),
                                    message: "a sum of something that is not `usize`".into(),
                                });
                            }
                        }
                        Rvalue::ContainerLen(place) => {
                            check_place(&mut errors, bb, place);
                        }
                    }
                }
                StatementKind::BindBorrow { local, place } => {
                    check_local(&mut errors, bb, *local);
                    check_place(&mut errors, bb, place);
                }
                StatementKind::SimdStore { vec, dst, idx, .. } => {
                    check_operand(&mut errors, bb, vec);
                    check_place(&mut errors, bb, dst);
                    check_operand(&mut errors, bb, idx);
                }
                StatementKind::StorageLive(l) | StatementKind::StorageDead(l) => {
                    check_local(&mut errors, bb, *l);
                }
                StatementKind::SetDiscriminant { place, .. } => {
                    check_place(&mut errors, bb, place);
                }
                StatementKind::Nop => {}
            }
        }

        let Some(ref term) = bb_data.terminator else {
            errors.push(VerifyError {
                fn_name: body.name.clone(),
                block: Some(bb),
                message: "basic block missing terminator".into(),
            });
            continue;
        };

        match &term.kind {
            TerminatorKind::Goto { target } => check_block(&mut errors, bb, *target),
            TerminatorKind::SwitchInt {
                discr,
                targets,
                otherwise,
                cold_targets,
            } => {
                check_operand(&mut errors, bb, discr);
                let discr_ty = discr.ty();
                if !matches!(discr_ty, Ty::Bool | Ty::Char) && !discr_ty.is_int() {
                    errors.push(VerifyError {
                        fn_name: body.name.clone(),
                        block: Some(bb),
                        message: format!("SwitchInt discriminant must be int/bool/char, found `{discr_ty:?}`"),
                    });
                }
                for &(_, t) in targets {
                    check_block(&mut errors, bb, t);
                }
                check_block(&mut errors, bb, *otherwise);
                for &ct in cold_targets {
                    check_block(&mut errors, bb, ct);
                }
            }
            TerminatorKind::Call {
                callee,
                args,
                destination,
                target,
                ..
            } => {
                match callee {
                    MirCallee::Fn(_) | MirCallee::ExternFn(_) | MirCallee::Builtin(_) => {}
                    MirCallee::BoxedFn(op) => check_operand(&mut errors, bb, op),
                    MirCallee::MutElemAccess { guard, env, .. } => {
                        check_operand(&mut errors, bb, guard);
                        check_operand(&mut errors, bb, env);
                    }
                    MirCallee::RcAccess { rc, env, .. } => {
                        match rc {
                            MirRcTarget::Operand(op) => check_operand(&mut errors, bb, op),
                            MirRcTarget::Place(p) => check_place(&mut errors, bb, p),
                        }
                        check_operand(&mut errors, bb, env);
                    }
                    MirCallee::AddrAccess { addr, env, .. } => {
                        check_operand(&mut errors, bb, addr);
                        check_operand(&mut errors, bb, env);
                    }
                    MirCallee::ThreadSpawn { env, .. } => {
                        check_operand(&mut errors, bb, env);
                    }
                    MirCallee::ScopeSpawn { scope, env, .. } => {
                        check_place(&mut errors, bb, scope);
                        check_operand(&mut errors, bb, env);
                    }
                    MirCallee::TaskGroupSpawn { group, env, .. } => {
                        check_operand(&mut errors, bb, group);
                        check_operand(&mut errors, bb, env);
                    }
                    MirCallee::ParFor {
                        start,
                        end,
                        grain,
                        env_fields,
                        reduce,
                        ..
                    } => {
                        check_operand(&mut errors, bb, start);
                        check_operand(&mut errors, bb, end);
                        check_operand(&mut errors, bb, grain);
                        for f in env_fields {
                            check_operand(&mut errors, bb, f);
                        }
                        if let Some(r) = reduce {
                            check_operand(&mut errors, bb, &r.init);
                        }
                    }
                }
                for a in args {
                    match a {
                        MirArg::Operand(op) => check_operand(&mut errors, bb, op),
                        MirArg::Inout(p) => check_place(&mut errors, bb, p),
                    }
                }
                if let Some(dst) = destination {
                    check_place(&mut errors, bb, dst);
                }
                if let Some(t) = target {
                    check_block(&mut errors, bb, *t);
                }
            }
            TerminatorKind::Drop { place, target } => {
                check_place(&mut errors, bb, place);
                check_block(&mut errors, bb, *target);
            }
            TerminatorKind::Return | TerminatorKind::Unreachable | TerminatorKind::Abort(_) => {}
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}
