//! Follows the facts through the blocks of a body until nothing changes.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::passes::cfg::Cfg;
use crate::ir::*;

use super::locals::LocalSet;
use super::state::{MAX_MERGED_TERMS, MAX_SUMS, State, Terms, is_simple};
use super::Facts;

impl<'a> Facts<'a> {
    /// For each block after a branch, the numbers that got their value on the ways to it.
    fn merged(&self, body: &MirBody, cfg: &Cfg, live: &[LocalSet]) -> Vec<Vec<Term>> {
        let find = |b: usize| {
            let mut found = Vec::new();
            if cfg.preds[b].len() < 2 {
                return found;
            }
            for s in cfg.preds[b].iter().flat_map(|&p| &body.blocks[p].statements) {
                if let StatementKind::Assign(dst, _) = &s.kind
                    && dst.projection.is_empty()
                    && self.varies[dst.local.0 as usize]
                    && live[b].contains(dst.local)
                    && let Some(t) = self.local(dst.local)
                    && !found.contains(&t)
                {
                    found.extend(t.is_signed().then_some(Term::IsZero(dst.local)));
                    found.push(t);
                }
            }
            found
        };
        (0..body.blocks.len()).map(find).collect()
    }

    /// Where `states` meet, only what all of them say stays. If one says something about a number
    /// in `merged` that follows from the facts of another, the other learns it.
    fn agree(&self, merged: &[Term], states: &mut [Arc<State>]) {
        let mut said: BTreeMap<Terms, i128> = BTreeMap::new();
        for (terms, max, ..) in merged.iter().flat_map(|t| states.iter().flat_map(move |s| s.about(t))) {
            if terms.len() <= MAX_MERGED_TERMS && !states.iter().all(|s| s.facts.contains_key(terms)) {
                said.entry(terms.clone()).and_modify(|m| *m = max.max(*m)).or_insert(max);
            }
        }
        for state in states {
            let mut new = Vec::new();
            // The simple ones are all looked for, so that no other fact takes the place of one.
            let mut others = 0;
            for (terms, max) in said.iter().filter(|(terms, _)| !state.facts.contains_key(*terms)) {
                others += usize::from(!is_simple(terms));
                if others > MAX_SUMS && !is_simple(terms) {
                    continue;
                }
                // Often it is only known to be less, or not more. The weakest first: most fail there.
                // An upper bound is mostly there to show that a sum with it does not wrap.
                let is_bound = matches!(terms.as_slice(), [(t, 1)] if !t.is_signed());
                let goals = is_bound.then_some(i64::MAX.into()).into_iter().chain([0, -1]).filter(|m| m > max).chain([*max]);
                let goals = goals.map(|max| Fact { terms: terms.clone(), max });
                new.extend(goals.map_while(|goal| Some((self.prove(&goal, state)?, goal))).last());
            }
            if !new.is_empty() {
                let state = Arc::make_mut(state);
                new.into_iter().for_each(|(steps, goal)| state.learn(goal, Source::Sum(steps.into())));
            }
        }
    }

    /// Finds `entry`. False if that takes too much work.
    pub(super) fn solve(&mut self, body: &MirBody, cfg: &Cfg) -> bool {
        let live = self.live(body, cfg);
        let merged = self.merged(body, cfg, &live);
        let mut out: Vec<Vec<(usize, Arc<State>)>> = vec![Vec::new(); body.blocks.len()];
        let level = self.locals.cx.level;
        let steps = if level >= 14 { self.steps(body, cfg) } else { vec![Vec::new(); body.blocks.len()] };
        let rings = self.rings(body, cfg, &steps);
        // Every cycle has a block that is entered from one that comes later, or from itself.
        let mut place = vec![0; body.blocks.len()];
        cfg.order.iter().enumerate().for_each(|(i, &b)| place[b] = i);
        let is_start = |b: usize| cfg.preds[b].iter().any(|&p| place[p] >= place[b]);
        let mut todo = vec![false; body.blocks.len()];
        todo[0] = true;
        let start = Arc::new(self.start.clone());
        let this = &*self;
        let mut at_entry: Vec<Option<Arc<State>>> = vec![None; body.blocks.len()];
        // What `entry` found the last time.
        let mut came = at_entry.clone();
        let entry = |b: usize, out: &[Vec<(usize, Arc<State>)>]| {
            if b == 0 {
                return start.clone();
            }
            let edges = cfg.preds[b].iter().flat_map(|&p| &out[p]).filter(|(t, _)| *t == b);
            let mut edges: Vec<Arc<State>> = edges.map(|(_, s)| s.clone()).collect();
            edges.dedup_by(|x, y| Arc::ptr_eq(x, y));
            if is_start(b) && !this.pairs.is_empty() {
                edges.iter_mut().for_each(|s| this.learn_pairs(&live[b], Arc::make_mut(s)));
            }
            if this.sums.contains_key(&b) {
                edges.iter_mut().for_each(|s| this.learn_sums(b, Arc::make_mut(s)));
            }
            if edges.len() > 1 && !is_start(b) && !merged[b].is_empty() {
                this.agree(&merged[b], &mut edges);
            }
            State::join(&edges)
        };
        // The first one that is left, so that a loop is done before the blocks after it.
        while let Some(&b) = cfg.order.iter().find(|&&b| todo[b]) {
            if self.is_exhausted() {
                return false;
            }
            todo[b] = false;
            let new = entry(b, &out);
            came[b] = Some(new.clone());
            let changed = match &mut at_entry[b] {
                Some(old) => Arc::make_mut(old).shrink(&new, is_start(b)),
                old => {
                    let mut new = new;
                    if !steps[b].is_empty() {
                        Arc::make_mut(&mut new).loosen(&steps[b], &rings[b]);
                    }
                    *old = Some(new);
                    true
                }
            };
            if !changed {
                continue;
            }
            let state = at_entry[b].as_ref().expect("a block that can run");
            out[b] = this.leave(body, b, state, &live);
            out[b].iter().for_each(|(t, _)| todo[*t] = true);
        }
        // What was dropped to get here may follow from what is left. All of that holds, so anything
        // that it says about the next block does too.
        let mut again = vec![false; body.blocks.len()];
        for &b in cfg.order.iter().filter(|_| level >= 14) {
            let Some(state) = &mut at_entry[b] else { continue };
            // The blocks before it mostly still say the same.
            let is_new = b != 0 && cfg.preds[b].iter().any(|&p| again[p]);
            let new = if is_new { entry(b, &out) } else { came[b].take().expect("a block that was entered") };
            if !state.implies(&new) {
                *state = new;
                out[b] = this.leave(body, b, state, &live);
                again[b] = true;
            }
        }
        self.entry = Arc::new(at_entry);
        !self.is_exhausted()
    }

    /// True if `entry` holds at the start of each block: it does in the first one, and if it does
    /// in a block, then also in those after it. Looks at each block once.
    pub(super) fn holds(&self, body: &MirBody, cfg: &Cfg, entry: &[Option<Arc<State>>]) -> bool {
        let live = self.live(body, cfg);
        let is_first = matches!(entry.first(), Some(Some(first)) if self.start.implies(first));
        is_first
            && entry.len() == body.blocks.len()
            && cfg.order.iter().all(|&b| {
                let Some(state) = &entry[b] else { return true };
                self.leave(body, b, state, &live).into_iter().all(|(next, mut state)| {
                    let Some(said) = &entry[next] else { return false };
                    state.implies(said) || {
                        self.learn_pairs(&live[next], Arc::make_mut(&mut state));
                        // Or it follows, see `agree`.
                        let missing: Vec<Fact> = said.facts().map(|(fact, _)| fact).filter(|fact| !state.has(fact)).collect();
                        for goal in missing {
                            let Some(steps) = self.prove(&goal, &state) else { return false };
                            Arc::make_mut(&mut state).learn(goal, Source::Sum(steps.into()));
                        }
                        state.implies(said)
                    }
                })
            })
    }

    /// What holds on the way out of block `b`, which starts with `entry`, to each block after it.
    fn leave(
        &self,
        body: &MirBody,
        b: usize,
        entry: &State,
        live: &[LocalSet],
    ) -> Vec<(usize, Arc<State>)> {
        let mut state = entry.clone();
        for s in &body.blocks[b].statements {
            self.spend(state.size());
            self.statement(b, &s.kind, &mut state);
        }
        self.spend(state.size());
        let Some(t) = &body.blocks[b].terminator else {
            return Vec::new();
        };
        let mut out = self.terminator(b, &t.kind, state);
        // Before states meet: each of them may know the same thing through another local.
        for (t, state) in &mut out {
            Arc::make_mut(state).keep_live(&live[*t], &self.roots);
        }
        out
    }
}
