//! Facts about products: what stands for a local in one, and which are worth following.

use std::collections::BTreeMap;

use ks_sema::{LenEffect, Ty};
use ks_syntax::BinOp;

use crate::passes::cfg::Cfg;
use crate::passes::par;
use crate::ir::*;

use super::locals::whole_local;
use super::state::{MAX_FACTOR, MAX_SUMS, State};
use super::Facts;

/// What stands for each local in a product, see `Facts::find_roots`. Others stand for themselves.
#[derive(Debug, Default, Clone)]
pub(in crate::passes) struct Roots {
    pub(super) of: Vec<LocalId>,
    /// The locals with a signed type. A product has one only if it is not below zero.
    pub(super) signed: Vec<bool>,
}

impl Roots {
    /// True if there are no products to follow.
    pub(in crate::passes) fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// The value of a factor.
    pub(in crate::passes) fn term(&self, id: LocalId) -> Term {
        if self.signed.get(id.0 as usize) == Some(&true) { Term::Signed(id) } else { Term::Local(id) }
    }
}

pub(super) fn product(a: LocalId, b: LocalId, roots: &Roots) -> Term {
    let [a, b] = [a, b].map(|id| roots.of.get(id.0 as usize).copied().unwrap_or(id));
    Term::Product(a.min(b), a.max(b))
}

/// `fact` multiplied with `by`, which is not below zero. Only for facts about locals.
pub(in crate::passes) fn times(fact: &Fact, by: LocalId, roots: &Roots, state: &State) -> Option<Fact> {
    let is_natural = |id: LocalId| {
        let root = roots.of.get(id.0 as usize).copied().unwrap_or(id);
        !roots.term(id).is_signed() || [id, root].iter().any(|id| state.has(&Fact::new([(roots.term(*id), -1)], 0)))
    };
    if !is_natural(by) {
        return None;
    }
    let max = i64::try_from(fact.max).ok().filter(|max| max.abs() <= MAX_FACTOR)?;
    let terms = fact.terms.iter().map(|(t, factor)| match t {
        Term::Local(id) | Term::Signed(id) if is_natural(*id) => Some((product(*id, by, roots), *factor)),
        _ => None,
    });
    let terms: Vec<(Term, i64)> = terms.collect::<Option<_>>()?;
    Some(Fact::new(terms, 0).plus(-1, &Fact::new((max != 0).then_some((roots.term(by), max)), 0)))
}

/// True if `body` has a product of two numbers that vary, or may have one in a quotient.
pub(super) fn multiplies(body: &MirBody) -> bool {
    let varies = |op: &Operand| !matches!(op, Operand::Const(_));
    body.blocks.iter().flat_map(|b| &b.statements).any(|s| {
        matches!(&s.kind, StatementKind::Assign(_, Rvalue::BinaryOp { op: BinOp::Mul | BinOp::Div, rhs, .. })
            if varies(rhs) && matches!(rhs.ty(), Ty::Usize | Ty::U64))
    })
}

impl<'a> Facts<'a> {
    /// If the body multiplies two numbers, finds what stands for each local in a product: the one
    /// that it is a copy of, as long as that one gets its value once and outside of all loops. Then
    /// both always hold the same.
    pub(super) fn find_roots(&mut self, body: &MirBody, cfg: &Cfg) {
        let number = |op: &Operand| whole_local(op).filter(|id| self.local(*id).is_some_and(|t| !t.is_signed()) && self.locals.constant(*id).is_none());
        let multiplies = |s: &Statement| match &s.kind {
            StatementKind::Assign(dst, Rvalue::BinaryOp { op: BinOp::Mul | BinOp::Div, lhs, rhs, .. }) => {
                self.local(dst.local).is_some() && number(rhs).is_some() && (number(lhs).is_some() || self.number(lhs).is_some())
            }
            _ => false,
        };
        let given = body.given.iter().flat_map(|f| &f.terms).any(|(t, _)| matches!(t, Term::Product(..)));
        if !given && !body.blocks.iter().flat_map(|b| &b.statements).any(multiplies) {
            return;
        }
        let (writes, values) = par::values(body);
        let mut again = vec![false; body.blocks.len()];
        cfg.loops().into_iter().flat_map(|(_, blocks)| blocks).for_each(|b| again[b] = true);
        // Is there a way back that is not one of these loops?
        let mut place = vec![usize::MAX; body.blocks.len()];
        cfg.order.iter().enumerate().for_each(|(i, &b)| place[b] = i);
        let is_plain = |b: usize| cfg.preds[b].iter().all(|&p| place[p] < place[b] || cfg.dominates(b, p));
        if !cfg.order.iter().all(|&b| is_plain(b)) {
            again.fill(true);
        }
        let mut once = vec![false; body.locals.len()];
        body.params.iter().for_each(|p| once[p.0 as usize] = writes[p.0 as usize] == 1);
        for (_, b) in body.blocks.iter().enumerate().filter(|(b, _)| !again[*b]) {
            let assigned = b.statements.iter().filter_map(|s| match &s.kind {
                StatementKind::Assign(dst, _) if dst.projection.is_empty() => Some(dst.local),
                _ => None,
            });
            let returned = b.terminator.iter().filter_map(|t| match &t.kind {
                TerminatorKind::Call { destination: Some(d), .. } if d.projection.is_empty() => Some(d.local),
                _ => None,
            });
            assigned.chain(returned).for_each(|id| once[id.0 as usize] = writes[id.0 as usize] == 1);
        }
        let root = |i: usize| {
            let mut id = LocalId(i as u32);
            for _ in 0..body.locals.len() {
                let from = values[id.0 as usize].as_ref().and_then(whole_local).filter(|_| writes[id.0 as usize] == 1);
                match from.filter(|f| once[f.0 as usize] && self.local(*f).is_some() && body.locals[f.0 as usize].ty == body.locals[i].ty) {
                    Some(from) => id = from,
                    None => break,
                }
            }
            id
        };
        let roots = (0..body.locals.len()).map(|i| if self.locals.ranges[i].is_some() { root(i) } else { LocalId(i as u32) });
        self.roots = Roots { of: roots.collect(), signed: body.locals.iter().map(|l| l.ty.is_signed_int()).collect() };
    }

    /// True if something here may say that a product is not too large. If all there is is one row times
    /// the width, no fact leads from it to a length, and following it only takes time.
    pub(super) fn needs_products(&self, body: &MirBody) -> bool {
        let is_given = |f: &Fact| f.terms.iter().any(|(t, _)| matches!(t, Term::Product(..)));
        if self.roots.is_empty() || !self.sums.is_empty() || body.given.iter().any(is_given) {
            return !self.roots.is_empty();
        }
        let factor = |op: &Operand| match self.number(op) {
            Some((Some(Term::Local(id)), 0)) => Some(id),
            _ => None,
        };
        let mut found: Vec<[LocalId; 2]> = Vec::new();
        for s in body.blocks.iter().flat_map(|b| &b.statements) {
            let StatementKind::Assign(dst, Rvalue::BinaryOp { op: op @ (BinOp::Mul | BinOp::Div), lhs, rhs, .. }) = &s.kind else { continue };
            if self.local(dst.local).is_none() {
                continue;
            }
            match (op, factor(lhs), factor(rhs)) {
                // `a / b * b <= a`
                (BinOp::Div, _, Some(_)) => return true,
                (BinOp::Mul, Some(a), Some(b)) => found.push(product(a, b, &self.roots).roots()),
                _ => {}
            }
        }
        let shares = |a: &[LocalId; 2], b: &[LocalId; 2]| a != b && a.iter().any(|id| b.contains(id));
        found.iter().enumerate().any(|(i, a)| found[..i].iter().any(|b| shares(a, b)))
    }

    /// A list that gets an element in each round of two loops is as long as the rounds of the outer
    /// one times those of the inner one. `solve` asks if that holds.
    pub(super) fn find_sums(&mut self, body: &MirBody, cfg: &Cfg) {
        if self.roots.is_empty() {
            return;
        }
        let mut loops = cfg.loops();
        loops.sort_by_key(|(_, blocks)| blocks.len());
        let counters = |blocks: &[usize]| {
            let mut found = Vec::new();
            for s in blocks.iter().flat_map(|b| &body.blocks[*b].statements) {
                if let StatementKind::Assign(dst, Rvalue::BinaryOp { op: BinOp::Add, lhs, rhs, .. }) = &s.kind
                    && whole_local(lhs) == Some(dst.local)
                    && dst.projection.is_empty()
                    && self.number(rhs) == Some((None, 1))
                    && let Some(Term::Local(id)) = self.local(dst.local)
                    && !found.contains(&id)
                {
                    found.push(id);
                }
            }
            found
        };
        let mut sums: BTreeMap<usize, Vec<Fact>> = BTreeMap::new();
        for (b, block) in body.blocks.iter().enumerate() {
            let Some(TerminatorKind::Call { callee, args, .. }) = block.terminator.as_ref().map(|t| &t.kind) else { continue };
            let (Some(LenEffect::Push), Some(MirArg::Inout(p))) = (self.locals.effect(callee), args.first()) else { continue };
            let Some((Some(len), _)) = self.place_len(p) else { continue };
            let mut around = loops.iter().filter(|(_, blocks)| blocks.contains(&b));
            let (Some((inner, inside)), Some((outer, outside))) = (around.next(), around.next()) else { continue };
            // How often the inner loop runs.
            let ends = body.blocks[*inner].statements.iter().filter_map(|s| match &s.kind {
                StatementKind::Assign(_, Rvalue::BinaryOp { op: BinOp::Lt, lhs, rhs, .. }) => {
                    Some((whole_local(lhs)?, whole_local(rhs).filter(|id| self.local(*id).is_some())?))
                }
                _ => None,
            });
            let ends: Vec<(LocalId, LocalId)> = ends.collect();
            for j in counters(inside) {
                for (_, end) in ends.iter().filter(|(c, _)| *c == j) {
                    for i in counters(outside).into_iter().filter(|i| *i != j).take(2) {
                        let at_outer = Fact::new([(len.clone(), 1), (product(i, *end, &self.roots), -1)], 0);
                        let at_inner = at_outer.plus(-1, &Fact::new([(Term::Local(j), 1)], 0));
                        for (at, fact) in [(*outer, at_outer), (*inner, at_inner)] {
                            let all = sums.entry(at).or_default();
                            let other = Fact::new([], 0).plus(-1, &fact);
                            if all.len() < MAX_SUMS && !all.contains(&fact) {
                                all.extend([fact, other]);
                            }
                        }
                    }
                }
            }
        }
        self.sums = sums;
    }

    /// Learns those of `find_sums` that hold on the way to `block`.
    pub(super) fn learn_sums(&self, block: usize, state: &mut State) {
        for fact in self.sums.get(&block).into_iter().flatten().filter(|f| f.terms.iter().all(|(t, _)| self.follows(t))) {
            if !state.has(fact)
                && let Some(steps) = self.prove(fact, state)
            {
                state.learn(fact.clone(), Source::Sum(steps.into()));
            }
        }
    }
}
