//! Which locals an index may depend on, and which of them are compared.

use std::collections::{BTreeMap, BTreeSet};

use ks_sema::{Builtin, LenEffect, Ty};
use ks_syntax::{BinOp, UnaryOp};

use crate::passes::bounds::divisor;
use crate::passes::cfg::Cfg;
use crate::ir::*;

use super::arithmetic::{is_arithmetic, is_comparison};
use super::locals::{LocalSet, container, range, whole_local};
use super::state::State;
use super::Facts;

/// The places in `rv` whose indices are always checked.
pub(super) fn checked_places(rv: &Rvalue) -> Vec<&Place> {
    let ops = match rv {
        Rvalue::Use(op) | Rvalue::UnaryOp { operand: op, .. } | Rvalue::Cast { operand: op, .. } => vec![op],
        Rvalue::BinaryOp { lhs, rhs, .. } => vec![lhs, rhs],
        Rvalue::Ref { place, .. } => return vec![place],
        _ => return Vec::new(),
    };
    let mut places = Vec::new();
    for op in ops {
        if let Operand::Copy(p) | Operand::Move(p) = op {
            places.push(p);
        }
    }
    places
}

impl<'a> Facts<'a> {
    pub(super) fn find_used(&mut self, body: &MirBody) {
        for (_, m) in body.nests.iter().flat_map(|n| &n.largest) {
            self.used[m.0 as usize] = true;
        }
        if self.locals.cx.requires.contains_key(&body.fn_id) || !body.given.is_empty() {
            body.params.iter().for_each(|p| self.used[p.0 as usize] = true);
        }
        for b in &body.blocks {
            if let Some(TerminatorKind::Call { callee: MirCallee::Fn(f), args, .. }) = b.terminator.as_ref().map(|t| &t.kind)
                && (self.locals.cx.requires.contains_key(f)
                    || self.locals.cx.len_effects.get(f) == Some(&LenEffect::Filled))
            {
                args.iter().for_each(|a| {
                    if let MirArg::Operand(op) = a
                        && let Some(id) = whole_local(op)
                    {
                        self.used[id.0 as usize] = true;
                    }
                });
            }
            if let Some(TerminatorKind::Call { callee, args, .. }) = b.terminator.as_ref().map(|t| &t.kind) {
                let ops: Vec<&Operand> = match (callee, args.as_slice()) {
                    (MirCallee::ParFor { start, end, env_fields, .. }, _) => [start, end].into_iter().chain(env_fields).collect(),
                    (MirCallee::Builtin(Builtin::SliceFromParts(_) | Builtin::SliceMutFromParts(_)), [_, MirArg::Operand(n)]) => {
                        vec![n]
                    }
                    _ => Vec::new(),
                };
                let numbers = ops.into_iter().filter(|op| range(op.ty()).is_some()).filter_map(whole_local);
                numbers.for_each(|id| self.used[id.0 as usize] = true);
            }
            let mut index = |p: &Place| {
                for e in &p.projection {
                    if let PlaceElem::Index(i) | PlaceElem::IndexUnchecked(i, _) = e {
                        self.used[i.0 as usize] = true;
                    }
                }
            };
            for s in &b.statements {
                s.kind.each_place(&mut index);
            }
            for s in &b.statements {
                let ops: Vec<&Operand> = match &s.kind {
                    StatementKind::Assign(_, Rvalue::Slice { start, end, .. }) => start.iter().chain(end).collect(),
                    StatementKind::Assign(_, Rvalue::SimdLoad { idx, .. }) | StatementKind::SimdStore { idx, .. } => {
                        vec![idx]
                    }
                    s if divisor(s).is_some_and(|by| range(by.ty()).is_some()) => divisor(s).into_iter().collect(),
                    StatementKind::Assign(_, Rvalue::Aggregate { kind: AggregateKind::Struct(_) | AggregateKind::Closure(_) | AggregateKind::Tuple, operands, .. }) => {
                        operands.iter().filter(|op| *op.ty() == Ty::Usize).collect()
                    }
                    _ => Vec::new(),
                };
                ops.into_iter().filter_map(whole_local).for_each(|id| self.used[id.0 as usize] = true);
            }
            let Some(t) = &b.terminator else { continue };
            t.kind.each_place(&mut |p| {
                for e in &p.projection {
                    if let PlaceElem::Index(i) | PlaceElem::IndexUnchecked(i, _) = e {
                        self.used[i.0 as usize] = true;
                    }
                }
            });
            // Lengths can be compared with each other, so all of them count.
            if let TerminatorKind::Call { callee, args, destination: Some(d), .. } = &t.kind
                && d.projection.is_empty()
                && self.locals.len_of(callee, args).is_some()
            {
                self.used[d.local.0 as usize] = true;
            }
            let flag = match &t.kind {
                TerminatorKind::SwitchInt { discr, .. } => whole_local(discr),
                TerminatorKind::Call { callee: MirCallee::Builtin(Builtin::Assert), args, .. } => match args.first() {
                    Some(MirArg::Operand(op)) => whole_local(op),
                    _ => None,
                },
                _ => None,
            };
            if let Some(f) = flag {
                self.flags[f.0 as usize] = true;
            }
        }
        let groups = if self.locals.cx.level >= 13 { self.find_repeats(body) } else { Vec::new() };
        let mut changed = true;
        while changed {
            changed = false;
            for group in &groups {
                if group.iter().any(|id| self.used[id.0 as usize]) {
                    for id in group {
                        changed |= !std::mem::replace(&mut self.used[id.0 as usize], true);
                        self.repeats[id.0 as usize] = group.iter().copied().filter(|other| other != id).collect();
                    }
                }
            }
            let mut mark = |set: &mut Vec<bool>, op: &Operand| {
                if let Some(id) = whole_local(op) {
                    changed |= !std::mem::replace(&mut set[id.0 as usize], true);
                }
            };
            for t in body.blocks.iter().flat_map(|b| &b.terminator) {
                if let Some((dst, _, lhs, rhs)) = self.bit_op(&t.kind)
                    && self.used[dst.local.0 as usize]
                {
                    mark(&mut self.used, lhs);
                    mark(&mut self.used, rhs);
                }
            }
            for s in body.blocks.iter().flat_map(|b| &b.statements) {
                let StatementKind::Assign(dst, rv) = &s.kind else { continue };
                let d = dst.local.0 as usize;
                if !dst.projection.is_empty() {
                    if let (Rvalue::Use(op), Some(_)) = (rv, self.locals.field(dst)) {
                        mark(&mut self.used, op);
                    }
                    continue;
                }
                if body.call_checks.contains_key(&dst.local) {
                    rv.each_operand(&mut |op| mark(&mut self.used, op));
                }
                let is_used = |op: &Operand, used: &[bool]| whole_local(op).is_some_and(|l| used[l.0 as usize]);
                match rv {
                    Rvalue::BinaryOp { op, lhs, rhs, .. } if self.used[d] && is_arithmetic(*op) => {
                        mark(&mut self.used, lhs);
                        mark(&mut self.used, rhs);
                    }
                    // `i + 1` may be what a condition is about.
                    Rvalue::BinaryOp { op: BinOp::Add | BinOp::Sub, lhs, rhs, .. }
                        if self.locals.is_usize(dst.local)
                            && (is_used(lhs, &self.used) || is_used(rhs, &self.used)) =>
                    {
                        mark(&mut self.used, &Operand::Copy(dst.clone()));
                    }
                    Rvalue::UnaryOp { op: UnaryOp::Neg, operand, .. } if self.used[d] && dst.ty.is_signed_int() => {
                        mark(&mut self.used, operand);
                    }
                    Rvalue::Select { cond, on_true, on_false } if self.used[d] => {
                        mark(&mut self.flags, cond);
                        mark(&mut self.used, on_true);
                        mark(&mut self.used, on_false);
                    }
                    // Other numbers count for an index through a cast.
                    Rvalue::Cast { operand, .. }
                        if self.used[d] && [&dst.ty, operand.ty()].iter().all(|ty| range(ty).is_some()) =>
                    {
                        mark(&mut self.used, operand);
                    }
                    // A condition may be about either one.
                    Rvalue::Use(op) if whole_local(op).is_some_and(|l| self.used[l.0 as usize]) => {
                        mark(&mut self.used, &Operand::Copy(dst.clone()));
                    }
                    Rvalue::Use(op) if self.used[d] => mark(&mut self.used, op),
                    Rvalue::Use(op) if self.flags[d] => mark(&mut self.flags, op),
                    Rvalue::UnaryOp { op: UnaryOp::Not, operand, .. } if self.flags[d] => {
                        mark(&mut self.flags, operand);
                    }
                    Rvalue::BinaryOp { op: BinOp::BitAnd | BinOp::BitOr, lhs, rhs, .. } if self.flags[d] => {
                        mark(&mut self.flags, lhs);
                        mark(&mut self.flags, rhs);
                    }
                    Rvalue::BinaryOp { op, lhs, rhs, .. }
                        if self.flags[d]
                            && is_comparison(*op)
                            && [lhs, rhs].iter().any(|o| whole_local(o).is_some_and(|l| self.used[l.0 as usize])) =>
                    {
                        mark(&mut self.used, lhs);
                        mark(&mut self.used, rhs);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Pairs `x`, `y` where `x - y` may stay below what it is before a loop. The first round of a
    /// loop often knows it from two facts, `i = 0` and `len >= 0`, and the others only as one. A
    /// value that a loop changes is paired with those that it is compared with, and the length of
    /// a list that grows with the counters.
    pub(super) fn find_pairs(&mut self, body: &MirBody) {
        // What gives the locals with one value that value.
        let mut from: BTreeMap<LocalId, Vec<Term>> = BTreeMap::new();
        let mut compared = Vec::new();
        let mut counters = Vec::new();
        let mut grown = Vec::new();
        let is_var = |id: LocalId| self.varies[id.0 as usize] || (id.0 as usize) <= body.params.len();
        let terms = |op: &Operand| -> Vec<Term> {
            let (Operand::Copy(p) | Operand::Move(p)) = op else { return Vec::new() };
            self.term(p).filter(|_| self.locals.constant(p.local).is_none()).into_iter().collect()
        };
        for b in &body.blocks {
            for s in &b.statements {
                let StatementKind::Assign(dst, rv) = &s.kind else { continue };
                if !dst.projection.is_empty() {
                    continue;
                }
                match rv {
                    Rvalue::BinaryOp { op, lhs, rhs, .. } if is_comparison(*op) => {
                        // A check before a call may be gone, and the call still needs what it said.
                        if self.flags[dst.local.0 as usize] || body.call_checks.contains_key(&dst.local) {
                            compared.push((terms(lhs), terms(rhs)));
                        }
                    }
                    _ if self.local(dst.local).is_none() => {}
                    Rvalue::BinaryOp { op: BinOp::Add | BinOp::Sub, lhs, rhs, .. } => {
                        let used = [terms(lhs), terms(rhs)].concat();
                        counters.extend(used.iter().find(|t| t.as_local() == Some(dst.local)).cloned());
                        from.insert(dst.local, used);
                    }
                    Rvalue::Use(op) => {
                        from.insert(dst.local, terms(op));
                    }
                    Rvalue::ContainerLen(p) => {
                        let len = container(p.local, &p.projection).and_then(|c| self.len(c));
                        from.insert(dst.local, len.into_iter().collect());
                    }
                    _ => {}
                }
            }
            if let Some(TerminatorKind::Call { callee, args, destination, .. }) = b.terminator.as_ref().map(|t| &t.kind) {
                if let (Some(d), Some(len)) = (destination, self.locals.len_of(callee, args)) {
                    from.insert(d.local, Some(len).filter(|t| self.follows(t)).into_iter().collect());
                }
                if let (Some(LenEffect::Push), Some(MirArg::Inout(p))) = (self.locals.effect(callee), args.first()) {
                    grown.extend(self.place_len(p).and_then(|(len, _)| len));
                }
            }
        }
        let origins = |terms: Vec<Term>| {
            let mut now = terms;
            for _ in 0..4 {
                let step = |t: Term| match t.as_local() {
                    Some(id) if !is_var(id) => from.get(&id).cloned().unwrap_or_else(|| vec![t]),
                    _ => vec![t],
                };
                now = now.into_iter().flat_map(step).collect();
            }
            now
        };
        let varies = |t: &Term| t.as_local().is_some_and(|id| self.varies[id.0 as usize]);
        let mut pairs = Vec::new();
        for (a, b) in compared {
            // Both the names in the condition and what they stand for: the loop may know either.
            let (a, b) = ([origins(a.clone()), a].concat(), [origins(b.clone()), b].concat());
            for (x, y) in a.iter().flat_map(|x| b.iter().map(move |y| (x, y))) {
                pairs.extend([(x, y), (y, x)].into_iter().filter(|(x, _)| varies(x)).map(|(x, y)| (x.clone(), y.clone())));
            }
        }
        for (len, i) in grown.iter().flat_map(|len| counters.iter().map(move |i| (len, i))) {
            pairs.extend([(len.clone(), i.clone()), (i.clone(), len.clone())]);
        }
        let mut seen = BTreeSet::new();
        pairs.retain(|(x, y)| x != y && seen.insert((x.clone(), y.clone())));
        self.pairs = pairs;
    }

    /// Learns what the facts about one value say about the pairs.
    pub(super) fn learn_pairs(&self, live: &LocalSet, state: &mut State) {
        let lives = |t: &Term| t.roots().iter().all(|id| live.contains(*id));
        let bound = |t: &Term, sign: i64| {
            let terms = vec![(t.clone(), sign)];
            let (max, source) = state.facts.get(&terms)?;
            Some(Step { times: 1, fact: Fact { terms, max: *max }, source: source.clone() })
        };
        // `y` is a copy of something with a bound, often a length.
        let through = |y: &Term| {
            let steps = state.about(y).filter(|(terms, .., factor)| *factor == -1 && terms.len() == 2).filter_map(|(terms, max, source, _)| {
                let (z, _) = terms.iter().find(|(z, factor)| z != y && *factor == 1)?;
                let lower = bound(z, -1).filter(|s| s.fact.max < 0)?;
                Some([Step { times: 1, fact: Fact { terms: terms.clone(), max }, source: source.clone() }, lower])
            });
            steps.min_by_key(|[a, b]| a.fact.max + b.fact.max).filter(|[a, b]| a.fact.max + b.fact.max < 0)
        };
        let mut found = Vec::new();
        self.spend(self.pairs.len());
        for (x, y) in self.pairs.iter().filter(|(x, y)| lives(x) && lives(y)) {
            let Some(upper) = bound(x, 1) else { continue };
            let zero = || Step { times: 1, fact: Fact::new([(y.clone(), -1)], 0), source: Source::NonNegative };
            let lower = match bound(y, -1) {
                Some(lower) => vec![lower],
                None if y.is_signed() => continue,
                None => through(y).map_or_else(|| vec![zero()], Vec::from),
            };
            let steps: Vec<Step> = [upper].into_iter().chain(lower).collect();
            let sum = steps.iter().fold(Fact::new([], 0), |sum, s| sum.plus(1, &s.fact));
            found.push((sum, Source::Sum(steps.into())));
        }
        found.into_iter().for_each(|(fact, source)| state.learn(fact, source));
    }

    /// For each block, the locals that may be read before they get a new value.
    pub(super) fn live(&self, body: &MirBody, cfg: &Cfg) -> Vec<LocalSet> {
        let mut read = vec![LocalSet::new(body); body.blocks.len()];
        let mut set = read.clone();
        let tracked = |id: LocalId| self.tracked[id.0 as usize];
        // Proofs of a nest rely on these anywhere in it, and names read what they name.
        let nests = body.nests.iter().flat_map(|n| n.largest.iter().map(|(_, m)| *m));
        let names = self.locals.names.iter().flat_map(|(name, of)| [*name, of.local]);
        // Nothing reads what a copy in a product stands for.
        let roots = self.roots.of.iter().enumerate().filter(|(i, root)| *i != root.0 as usize).map(|(_, root)| *root);
        let always: Vec<LocalId> = nests.chain(names).chain(roots).filter(|id| tracked(*id)).collect();
        for (b, block) in body.blocks.iter().enumerate() {
            for s in &block.statements {
                let dst = match &s.kind {
                    StatementKind::Assign(p, _) if p.projection.is_empty() => Some(p.local),
                    _ => None,
                };
                // The destination is not read, unless the value reads it too.
                let mut own = 0;
                s.kind.each_place(&mut |p| {
                    p.each_local(&mut |id| {
                        own += usize::from(Some(id) == dst);
                        if (Some(id) != dst || own > 1) && tracked(id) && !set[b].contains(id) {
                            read[b].insert(id);
                        }
                    });
                });
                if let Some(d) = dst {
                    // It is compared with what the same expression was before.
                    for id in self.repeats[d.0 as usize].iter().filter(|id| !set[b].contains(**id)) {
                        read[b].insert(*id);
                    }
                    set[b].insert(d);
                }
            }
            if let Some(t) = &block.terminator {
                let dst = match &t.kind {
                    TerminatorKind::Call { destination: Some(p), .. } if p.projection.is_empty() => Some(p.local),
                    _ => None,
                };
                let mut own = 0;
                t.kind.each_place(&mut |p| {
                    p.each_local(&mut |id| {
                        own += usize::from(Some(id) == dst);
                        if (Some(id) != dst || own > 1) && tracked(id) && !set[b].contains(id) {
                            read[b].insert(id);
                        }
                    });
                });
                if let Some(d) = dst {
                    // It is compared with what the same expression was before.
                    for id in self.repeats[d.0 as usize].iter().filter(|id| !set[b].contains(**id)) {
                        read[b].insert(*id);
                    }
                    set[b].insert(d);
                }
            }
            always.iter().for_each(|id| read[b].insert(*id));
        }
        let mut live = read;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in cfg.order.iter().rev() {
                let Some(t) = &body.blocks[b].terminator else { continue };
                for next in t.kind.successors() {
                    let more = live[next.0 as usize].clone();
                    changed |= live[b].add(&more, &set[b]);
                }
            }
        }
        live
    }
}
