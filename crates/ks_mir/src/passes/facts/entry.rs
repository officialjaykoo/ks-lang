//! What holds where a function or the kernel of a `par for` starts.

use std::collections::BTreeSet;

use ks_sema::{HirFact, HirTerm, Ty};
use ks_syntax::ParamConv;

use crate::passes::bounds::has_len;
use crate::passes::Cx;
use crate::ir::*;

use super::locals::{Change, Locals, container, range, reference};
use super::products::multiplies;
use super::state::{State, at_most};
use super::Facts;

/// Where a body starts the kernel of a `par for`, at the end of a block, or makes a closure.
#[derive(Debug, Clone, Copy)]
pub struct Start {
    pub block: usize,
    /// The statement that makes the closure.
    pub statement: Option<usize>,
}

/// Which of the `n` captures in `env`, the first parameter of a closure, the closure never changes.
fn fixed_fields(closure: &MirBody, env: LocalId, n: usize, cx: Cx<'_>) -> Vec<bool> {
    let locals = Locals::new(closure, cx);
    let mut fixed = vec![!locals.is_shared(env); n];
    let mut look = |change: Change| match change {
        Change::Field(c) if c.local == env => match c.fields.first() {
            Some(Part::Field(i) | Part::Tuple(i)) => fixed[*i] = false,
            None => fixed.fill(false),
        },
        Change::Local(id) | Change::Scalars(id) if id == env => fixed.fill(false),
        _ => {}
    };
    for b in &closure.blocks {
        b.statements.iter().for_each(|s| locals.statement_changes(&s.kind, &mut look));
        b.terminator.iter().for_each(|t| locals.terminator_changes(&t.kind, &mut look));
    }
    fixed
}

impl<'a> Facts<'a> {
    /// What the function requires of its callers.
    pub(super) fn required(&self, body: &MirBody) -> State {
        let param = |id: &LocalId| MirArg::Operand(Operand::Copy(Place::from_local(*id, self.decls[id.0 as usize].ty.clone())));
        let params: Vec<MirArg> = body.params.iter().map(param).collect();
        let mut state = State::default();
        for fact in self.locals.cx.requires.get(&body.fn_id).into_iter().flatten().flat_map(|r| &r.facts) {
            if let Some(fact) = self.about(fact, &params).filter(|f| !f.terms.is_empty()) {
                state.learn(fact, Source::Requires);
            }
        }
        state
    }

    /// Adds what the loop at the end of `block` says about the parameters of `kernel`.
    fn enter_kernel(
        &self,
        body: &MirBody,
        block: usize,
        kernel: &MirBody,
        from: &dyn Fn(&Operand) -> Option<(Container, Place)>,
        state: &mut State,
    ) -> Option<()> {
        let TerminatorKind::Call { callee: MirCallee::ParFor { start, end, env_fields, .. }, .. } =
            &body.blocks[block].terminator.as_ref()?.kind
        else {
            return None;
        };
        let first = body.locals.len() as u32;
        let inner = |id: LocalId| LocalId(first + id.0);
        let number = |p: LocalId| {
            let (low, _) = range(&kernel.locals[p.0 as usize].ty)?;
            Some((Some(if low < 0 { Term::Signed(inner(p)) } else { Term::Local(inner(p)) }), 0))
        };
        let [low, high, captures @ ..] = kernel.params.as_slice() else { return None };
        // The kernel gets a part of the loop, and never an empty one.
        if let (Some(low), Some(start)) = (number(*low), self.number(start)) {
            state.learn(at_most(&start, &low, 0), Source::Outside);
            if let Some(high) = number(*high) {
                state.learn(at_most(&low, &high, 0), Source::Outside);
                // It is a factor only if this is known about it alone.
                let zero = at_most(&(None, 0), &high, 0);
                if self.prove(&at_most(&(None, 0), &start, 0), state).is_some() {
                    state.learn(zero, Source::Outside);
                }
            }
        }
        if let (Some(high), Some(end)) = (number(*high), self.number(end)) {
            state.learn(at_most(&high, &end, 0), Source::Outside);
        }
        for (p, op) in captures.iter().zip(env_fields) {
            let decl = &kernel.locals[p.0 as usize];
            // The loop cannot change a length outside of it, but anything else that it writes.
            if decl.conv != Some(ParamConv::Let) && !has_len(&decl.ty, self.locals.cx.tables) {
                continue;
            }
            if let Some(x) = number(*p) {
                if let Some(y) = self.number(op) {
                    self.learn_equal(&x, &y, block, state);
                }
                continue;
            }
            if let Some((from, _)) = from(op) {
                let to = Container { local: inner(*p), fields: Vec::new() };
                self.learn_same_lengths(&to, &from, &decl.ty, block, state);
            }
        }
        Some(())
    }

    /// What holds where `body` starts `kernel` or makes it, a closure, about the parameters of
    /// the kernel. `None` if the block cannot run.
    pub fn around(&self, body: &MirBody, at: Start, kernel: &MirBody) -> Option<State> {
        let block = at.block;
        let statements = &body.blocks[block].statements;
        let mut state = self.at_entry(block)?.clone();
        statements[..at.statement.unwrap_or(statements.len())].iter().for_each(|s| self.statement(block, &s.kind, &mut state));
        state.when.clear();
        state.known.clear();
        state.open.clear();
        state.same.clear();
        // Without these there is more room for what the kernel may need.
        let mut read = Vec::new();
        let mut look = |p: &Place| p.each_local(&mut |id| read.push(id));
        match (at.statement, &body.blocks[block].terminator) {
            (Some(s), _) => statements[s].kind.each_place(&mut look),
            (None, Some(t)) => t.kind.each_place(&mut look),
            _ => {}
        }
        for id in (0..body.locals.len() as u32).map(LocalId) {
            if self.unnamed[id.0 as usize] && !self.repeats[id.0 as usize].is_empty() && !read.contains(&id) {
                state.forget(&Change::Local(id), &self.roots);
            }
        }
        // Behind the locals of this body come those of the kernel.
        let first = body.locals.len() as u32;
        let mut roots = self.roots.clone();
        if !roots.is_empty() {
            roots.of.extend((0..kernel.locals.len() as u32).map(|i| LocalId(first + i)));
            roots.signed.extend(kernel.locals.iter().map(|l| l.ty.is_signed_int()));
        }
        let inner = |id: LocalId| LocalId(first + id.0);
        // The list that a capture is, or points to.
        let from = |op: &Operand| {
            let (Operand::Copy(place) | Operand::Move(place)) = op else { return None };
            let place = if matches!(place.ty, Ty::CapturePtr { .. }) { reference(body, place.local)? } else { place };
            Some((container(place.local, &place.projection).filter(|c| !self.locals.is_shared(c.local))?, place.clone()))
        };
        if let Some(statement) = at.statement {
            let StatementKind::Assign(_, Rvalue::Aggregate { operands, .. }) = &statements[statement].kind else { return None };
            let env = *kernel.params.first()?;
            let fixed = fixed_fields(kernel, env, operands.len(), self.locals.cx);
            for (i, op) in operands.iter().enumerate().filter(|(i, _)| fixed[*i]) {
                let to = Container { local: inner(env), fields: vec![Part::Field(i)] };
                let ty = match op.ty() {
                    Ty::CapturePtr { mutable: true, .. } => continue,
                    Ty::CapturePtr { ty, .. } => ty,
                    ty => ty,
                };
                if *ty == Ty::Usize {
                    let number = match op.ty() {
                        Ty::Usize => self.number(op),
                        _ => from(op).and_then(|(_, place)| Some((Some(self.term(&place)?), 0))),
                    };
                    if let Some(y) = number {
                        self.learn_equal(&(Some(Term::Field(to)), 0), &y, block, &mut state);
                    }
                } else if let Some((from, _)) = from(op) {
                    self.learn_same_lengths(&to, &from, ty, block, &mut state);
                }
            }
        } else {
            self.enter_kernel(body, block, kernel, &from, &mut state)?;
        }
        let outer = |state: &State| -> BTreeSet<LocalId> {
            state.facts.keys().flat_map(|terms| terms.iter()).flat_map(|(t, _)| t.roots()).filter(|id| id.0 < first).collect()
        };
        // A product may come back with the root of a local that is gone.
        for _ in 0..3 {
            outer(&state).into_iter().for_each(|id| state.forget(&Change::Local(id), &roots));
        }
        state.facts.retain(|terms, _| terms.iter().all(|(t, _)| t.roots().iter().all(|id| id.0 >= first)));
        // A kernel that does not multiply needs a product only between a bound above and one below.
        while !multiplies(kernel) {
            let has_upper: BTreeSet<Term> =
                state.facts.keys().flat_map(|terms| terms.iter()).filter(|(_, factor)| *factor > 0).map(|(t, _)| t.clone()).collect();
            let old = state.facts.len();
            state.facts.retain(|terms, _| {
                !terms.iter().any(|(t, factor)| matches!(t, Term::Product(..)) && *factor < 0 && !has_upper.contains(t))
            });
            if state.facts.len() == old {
                break;
            }
        }
        let mut out = State::default();
        for (terms, (max, _)) in state.facts {
            let own = terms.to_vec().into_iter().map(|(mut t, factor)| {
                t.for_each_local(&mut |id| id.0 -= first);
                (t, factor)
            });
            out.learn(Fact::new(own, max), Source::Outside);
        }
        Some(out)
    }

    /// `fact`, which is about parameters, for a call with `args`. `None` if it is about something
    /// that cannot be followed.
    pub fn about(&self, fact: &HirFact, args: &[MirArg]) -> Option<Fact> {
        if let [(HirTerm { param, is_zero: true, .. }, _)] = fact.terms.as_slice() {
            let MirArg::Operand(n) = &args[*param] else { return None };
            return self.differs_from_zero(&self.number(n)?);
        }
        fact.terms.iter().try_fold(Fact::new([], fact.max), |sum, (term, factor)| {
            let place = match &args[term.param] {
                MirArg::Operand(op) if term.fields.is_empty() && !term.is_len => {
                    let (t, number) = self.number(op)?;
                    return Some(sum.plus(*factor, &Fact::new(t.map(|t| (t, 1)), -number)));
                }
                MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) | MirArg::Inout(p) => p,
                MirArg::Operand(Operand::Const(MirConst::Str(s))) if term.is_len => {
                    return Some(sum.plus(*factor, &Fact::new([], -(s.len() as i128))));
                }
                MirArg::Operand(Operand::Const(_)) => return None,
            };
            let mut place = place.clone();
            place.projection.extend(term.fields.iter().map(|f| PlaceElem::Field(*f)));
            let t = if term.is_len {
                self.len(container(place.local, &place.projection)?)?
            } else {
                place.ty = Ty::Usize;
                self.term(&place)?
            };
            Some(sum.plus(*factor, &Fact::new([(t, 1)], 0)))
        })
    }
}
