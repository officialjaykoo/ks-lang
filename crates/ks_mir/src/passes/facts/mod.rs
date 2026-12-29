//! What is known about `usize` locals and lengths at each point of a body.
//!
//! A fact is a linear inequality (`Fact`). This analysis learns facts from conditions, `assert`s,
//! copies, lengths, arithmetic and indices that passed their check, and follows them along the
//! control flow until something in them changes.
//! `bounds` proves goals with them. To teach the prover more, learn facts from more places here
//! (each with a `Source`), or add them up in more ways in `bounds`.
//!
//! It starts from "everything is known" and takes facts away until nothing changes, so what is
//! left holds on every path, whatever the shape of the graph.

mod arithmetic;
mod entry;
mod locals;
mod loops;
mod products;
mod repeats;
mod sizes;
mod solve;
mod state;
mod transfer;
mod used;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Arc;

use super::cfg::Cfg;
use super::Cx;
use crate::ir::*;

use loops::Stride;
use products::Roots;
use state::{MAX_FACTS, Terms};

pub use entry::Start;
pub use locals::{container, whole_local, Change, Locals};
pub use state::{at_most, State, Sum};
pub(super) use products::times;
pub(super) use state::is_simple;

/// What the analysis of one body may cost, about one for each fact that it looks at. The largest
/// functions of the benches and examples need less than a tenth. With more, products are not
/// followed, and with more again, nothing is known.
const MAX_WORK: usize = 4_000_000;

/// The facts at the start of every block that can run.
pub struct Facts<'a> {
    pub locals: Locals<'a>,
    pub decls: Vec<LocalDecl>,
    /// The locals that an index may depend on, and lengths; facts about others are not kept.
    used: Vec<bool>,
    /// The `bool` locals that decide a branch or an `assert`.
    flags: Vec<bool>,
    unnamed: Vec<bool>,
    /// The locals that get a value in more than one place.
    varies: Vec<bool>,
    /// For each local, the others in its group of `find_repeats`.
    repeats: Vec<Vec<LocalId>>,
    /// See `find_pairs`.
    pairs: Vec<(Term, Term)>,
    strides: Vec<Stride>,
    /// Empty if there are no products to follow.
    pub(in crate::passes) roots: Roots,
    /// For the first block of a loop, what may hold there about products, see `find_sums`.
    sums: BTreeMap<usize, Vec<Fact>>,
    /// The locals that facts can mention, or that are a container with a length.
    tracked: Vec<bool>,
    entry: Arc<Vec<Option<Arc<State>>>>,
    /// What holds when the function starts.
    start: State,
    /// What is left of `MAX_WORK`.
    work: Cell<usize>,
    /// Steps that led to a goal at some point, for `Prover::search`.
    pub(in crate::passes) found: RefCell<BTreeMap<(Terms, i128), Vec<Step>>>,
    /// True if products, or all facts, were given up because of `MAX_WORK`.
    gave_up: bool,
}

impl<'a> Facts<'a> {
    /// With `trust`, what `body.known` says is not checked.
    pub fn new(body: &MirBody, cfg: &Cfg, cx: Cx<'a>, trust: bool) -> Self {
        let mut facts = Self {
            locals: Locals::new(body, cx),
            decls: body.locals.clone(),
            used: vec![false; body.locals.len()],
            flags: vec![false; body.locals.len()],
            unnamed: body.locals.iter().map(|l| l.name.is_none()).collect(),
            varies: vec![false; body.locals.len()],
            repeats: vec![Vec::new(); body.locals.len()],
            pairs: Vec::new(),
            strides: Vec::new(),
            roots: Roots::default(),
            sums: BTreeMap::new(),
            tracked: Vec::new(),
            entry: Arc::default(),
            start: State::default(),
            // Checking what is known looks at each block once.
            work: Cell::new(if trust { MAX_WORK } else { usize::MAX }),
            found: RefCell::default(),
            gave_up: false,
        };
        facts.find_used(body);
        let mut assigned = vec![false; body.locals.len()];
        for s in body.blocks.iter().flat_map(|b| &b.statements) {
            if let StatementKind::Assign(p, _) = &s.kind {
                let l = p.local.0 as usize;
                facts.varies[l] |= std::mem::replace(&mut assigned[l], true);
            }
        }
        if cx.level >= 14 {
            facts.find_pairs(body);
            facts.strides = facts.find_strides(body, cfg);
        }
        if cx.level >= 15 {
            facts.find_roots(body, cfg);
            facts.find_sums(body, cfg);
        }
        if !facts.needs_products(body) {
            facts.roots = Roots::default();
        }
        facts.tracked = (0..body.locals.len()).map(|i| facts.used[i] || facts.flags[i] || !facts.locals.is_scalar[i]).collect();
        // A loop may come back to the first block.
        if cfg.preds[0].is_empty() && cx.level >= 16 {
            facts.start = facts.required(body);
            for fact in &body.given {
                if fact.terms.iter().all(|(t, _)| facts.follows(t)) {
                    facts.start.learn(fact.clone(), Source::Outside);
                }
            }
        }
        match &body.known {
            Some(known) if trust || facts.holds(body, cfg, known) => facts.entry = known.clone(),
            _ => {
                if !facts.solve(body, cfg) {
                    facts.gave_up = true;
                    facts.roots = Roots::default();
                    facts.sums.clear();
                    facts.start.facts.retain(|terms, _| is_simple(terms));
                    facts.work.set(MAX_WORK);
                    if !facts.solve(body, cfg) {
                        let mut entry = vec![None; body.blocks.len()];
                        cfg.order.iter().for_each(|&b| entry[b] = Some(Arc::default()));
                        facts.entry = Arc::new(entry);
                    }
                }
            }
        }
        facts
    }

    pub(in crate::passes) fn spend(&self, work: usize) {
        self.work.set(self.work.get().saturating_sub(work));
    }

    /// True if the body takes more than it may. Nothing more is proven then.
    pub(in crate::passes) fn is_exhausted(&self) -> bool {
        self.work.get() == 0
    }

    /// True if something at a point with this state may be unproven only because of the limits.
    pub(in crate::passes) fn hit_limit(&self, state: &State) -> bool {
        self.gave_up || self.is_exhausted() || state.facts.len() >= MAX_FACTS
    }

    /// Everything that is known at the start of the blocks, for `MirBody::known`.
    pub fn known(&self) -> Arc<Vec<Option<Arc<State>>>> {
        self.entry.clone()
    }
}
