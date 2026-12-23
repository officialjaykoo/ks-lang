//! What is known about `usize` locals and lengths at each point of a body.
//!
//! A fact is a linear inequality (`Fact`). This analysis learns facts from conditions, `assert`s,
//! copies and lengths, and follows them along the control flow until something in them changes.
//! `bounds` proves goals with them. To teach the prover more, learn facts from more places here
//! (each with a `Source`), or add them up in more ways in `bounds`.
//!
//! It starts from "everything is known" and takes facts away until nothing changes, so what is
//! left holds on every path, whatever the shape of the graph.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use ks_sema::{Builtin, Ty};
use ks_syntax::{BinOp, UnaryOp};

use super::cfg::Cfg;
use super::{par, Cx};
use crate::ir::*;

type Terms = Vec<(Term, i64)>;

/// A block whose facts still get weaker after this many rounds only keeps those that do not.
const MAX_ROUNDS: usize = 8;
/// More sums than this are not worth it when a variable changes.
const MAX_SUMS: usize = 64;

/// What holds at one point.
#[derive(Debug, Default, Clone)]
pub struct State {
    /// The largest value that these terms add up to.
    facts: BTreeMap<Terms, (i128, Source)>,
    /// Facts that hold if a `bool` local has a value. Without a source, the local is the
    /// comparison that says so.
    when: BTreeMap<(LocalId, bool, Terms), (i128, Option<Source>)>,
    /// `bool` locals with a known value.
    known: BTreeMap<LocalId, bool>,
}

impl State {
    pub fn facts(&self) -> impl Iterator<Item = (Fact, &Source)> {
        self.facts.iter().map(|(terms, (max, source))| (Fact { terms: terms.clone(), max: *max }, source))
    }

    /// True if `fact`, or a stronger one, is known.
    pub fn has(&self, fact: &Fact) -> bool {
        self.facts.get(&fact.terms).is_some_and(|(max, _)| *max <= fact.max)
    }

    fn learn(&mut self, fact: Fact, source: Source) {
        if fact.terms.is_empty() {
            return;
        }
        let old = self.facts.get(&fact.terms);
        if old.is_none_or(|(max, _)| fact.max < *max) {
            self.facts.insert(fact.terms, (fact.max, source));
        }
    }

    fn forget(&mut self, change: &Change) {
        let gone: BTreeSet<Term> =
            self.facts.keys().flatten().map(|(t, _)| t).filter(|t| change.affects(t)).cloned().collect();
        for t in gone {
            let factor = |terms: &Terms| terms.iter().find(|(u, _)| *u == t).map_or(0, |(_, f)| *f);
            let (with, rest): (BTreeMap<_, _>, _) =
                std::mem::take(&mut self.facts).into_iter().partition(|(terms, _)| factor(terms) != 0);
            self.facts = rest;
            // `a <= t` and `t <= b` still say `a <= b`.
            let steps = |sign: i64| -> Vec<Step> {
                let some = with.iter().filter(|(terms, _)| factor(terms) == sign);
                some.map(|(terms, (max, source))| Step {
                    times: 1,
                    fact: Fact { terms: terms.clone(), max: *max },
                    source: source.clone(),
                })
                .collect()
            };
            let (above, below) = (steps(1), steps(-1));
            if above.len() * below.len() > MAX_SUMS {
                continue;
            }
            for a in &above {
                for b in &below {
                    self.learn(a.fact.plus(1, &b.fact), Source::Sum(vec![a.clone(), b.clone()]));
                }
            }
        }
        self.when.retain(|(flag, _, terms), _| {
            !change.is_local(*flag) && !terms.iter().any(|(t, _)| change.affects(t))
        });
        self.known.retain(|flag, _| !change.is_local(*flag));
    }

    /// `flag` turned out to be `value`.
    fn decide(&mut self, flag: LocalId, value: bool, source: Source) {
        let implied: Vec<(Fact, Option<Source>)> = (self.when.iter())
            .filter(|((f, v, _), _)| *f == flag && *v == value)
            .map(|((_, _, terms), (max, from))| (Fact { terms: terms.clone(), max: *max }, from.clone()))
            .collect();
        for (fact, from) in implied {
            self.learn(fact, from.unwrap_or_else(|| source.clone()));
        }
        self.known.insert(flag, value);
    }

    /// What holds after any one of `states`. Only the flags that are `live` can still say anything.
    fn join(states: &[Rc<State>], live: &BTreeSet<LocalId>) -> State {
        let [first, rest @ ..] = states else {
            return State::default();
        };
        if rest.is_empty() {
            let when = first.when.iter().filter(|((flag, ..), _)| live.contains(flag));
            let known = first.known.iter().filter(|(flag, _)| live.contains(flag));
            return State {
                facts: first.facts.clone(),
                when: when.map(|(k, v)| (k.clone(), v.clone())).collect(),
                known: known.map(|(k, v)| (*k, *v)).collect(),
            };
        }
        let mut out = State::default();
        for (terms, value) in &first.facts {
            let mut others = rest.iter().map(|s| s.facts.get(terms));
            let weakest = others.try_fold(value, |w, v| v.map(|v| if v.0 > w.0 { v } else { w }));
            if let Some(v) = weakest {
                out.facts.insert(terms.clone(), v.clone());
            }
        }
        for (flag, value) in &first.known {
            if live.contains(flag) && rest.iter().all(|s| s.known.get(flag) == Some(value)) {
                out.known.insert(*flag, *value);
            }
        }
        // Where the flag has the other value, everything holds "if it has this one".
        let mut maybe: BTreeSet<(LocalId, bool, Terms)> =
            states.iter().flat_map(|s| s.when.keys()).filter(|(flag, ..)| live.contains(flag)).cloned().collect();
        for (flag, value) in states.iter().flat_map(|s| &s.known).filter(|(flag, _)| live.contains(flag)) {
            if let Some(other) = states.iter().find(|o| o.known.get(flag) != Some(value)) {
                maybe.extend(other.facts.keys().map(|terms| (*flag, !value, terms.clone())));
            }
        }
        for key in maybe {
            let (flag, value, terms) = &key;
            if out.facts.contains_key(terms) {
                continue;
            }
            let mut weakest: Option<(i128, Option<Source>)> = None;
            let holds = states.iter().filter(|s| s.known.get(flag) != Some(&!value)).all(|s| {
                let v = match (s.when.get(&key), s.facts.get(terms)) {
                    (Some(v), _) => v.clone(),
                    (None, Some((max, source))) => (*max, Some(source.clone())),
                    (None, None) => return false,
                };
                if weakest.as_ref().is_none_or(|w| v.0 > w.0) {
                    weakest = Some(v);
                }
                true
            });
            if holds && let Some(v) = weakest {
                out.when.insert(key, v);
            }
        }
        out
    }

    /// Takes away from `self` what `new` does not say. True if anything changed.
    fn shrink(&mut self, new: &State, strict: bool) -> bool {
        let before = (self.facts.len(), self.when.len(), self.known.len());
        let mut weaker = false;
        let mut keep = |max: &mut i128, now: Option<i128>| match now {
            Some(now) if now > *max => {
                *max = now;
                weaker = true;
                !strict
            }
            now => now.is_some(),
        };
        self.facts.retain(|k, (max, _)| keep(max, new.facts.get(k).map(|v| v.0)));
        self.when.retain(|k, (max, _)| {
            keep(max, new.when.get(k).map(|v| v.0).or(new.facts.get(&k.2).map(|v| v.0)))
        });
        self.known.retain(|k, v| new.known.get(k) == Some(v));
        weaker || before != (self.facts.len(), self.when.len(), self.known.len())
    }
}

/// Something that got a new value.
#[derive(Debug, Clone)]
pub enum Change {
    /// The local, and everything in it.
    Local(LocalId),
    /// A field, which may be a list or have one in it.
    Field(Container),
}

impl Change {
    pub fn is_local(&self, id: LocalId) -> bool {
        matches!(self, Change::Local(l) if *l == id)
    }

    fn affects(&self, term: &Term) -> bool {
        match term {
            Term::Local(id) => self.is_local(*id),
            Term::Len(c) => self.resizes(c),
        }
    }

    /// True if the length of `c` may be another one now.
    pub fn resizes(&self, c: &Container) -> bool {
        match self {
            Change::Local(id) => c.local == *id,
            Change::Field(f) => f.local == c.local && f.fields.iter().zip(&c.fields).all(|(a, b)| a == b),
        }
    }
}

/// What does not depend on the point in the body: which locals can be followed, and what a
/// statement changes.
pub struct Locals<'a> {
    cx: Cx<'a>,
    is_usize: Vec<bool>,
    is_scalar: Vec<bool>,
    /// Something else may write the local through a pointer at any time, so nothing is known.
    shared: Vec<bool>,
    /// The locals that are another name of a place.
    names: Vec<(LocalId, Place)>,
    /// The value of the locals that always hold the same one.
    constants: Vec<Option<i128>>,
}

fn is_scalar(ty: &Ty) -> bool {
    ty.is_int() || matches!(ty, Ty::Bool | Ty::Char | Ty::F64 | Ty::F32)
}

fn is_index(e: &PlaceElem) -> bool {
    matches!(e, PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..))
}

/// The container that `local` with this projection is, if its length can be followed.
pub fn container(local: LocalId, projection: &[PlaceElem]) -> Option<Container> {
    let field = |e: &PlaceElem| match e {
        PlaceElem::Field(f) => Some(*f),
        _ => None,
    };
    Some(Container { local, fields: projection.iter().map(field).collect::<Option<_>>()? })
}

impl<'a> Locals<'a> {
    pub fn new(body: &MirBody, cx: Cx<'a>) -> Self {
        let mut shared = vec![false; body.locals.len()];
        let mut names = Vec::new();
        for s in body.blocks.iter().flat_map(|b| &b.statements) {
            match &s.kind {
                StatementKind::Assign(dst, Rvalue::Ref { place, .. })
                    if !place.projection.iter().any(is_index)
                        && !matches!(dst.ty, Ty::CapturePtr { mutable: false, .. }) =>
                {
                    shared[place.local.0 as usize] = true;
                }
                StatementKind::BindBorrow { local, place } => names.push((*local, place.clone())),
                _ => {}
            }
        }
        // A pointer to one name of a place writes the others.
        for _ in 0..names.len() {
            for (l, p) in &names {
                let any = shared[l.0 as usize] || shared[p.local.0 as usize];
                shared[l.0 as usize] = any;
                shared[p.local.0 as usize] = any;
            }
        }
        let constants = par::constants(body).into_iter().map(|c| match c {
            Some(MirConst::UInt { val, ty: Ty::Usize }) => i128::try_from(val).ok(),
            Some(MirConst::Int { val, ty: Ty::Usize }) if val >= 0 => Some(val),
            _ => None,
        });
        Self {
            cx,
            is_usize: body.locals.iter().map(|l| l.ty == Ty::Usize).collect(),
            is_scalar: body.locals.iter().map(|l| is_scalar(&l.ty)).collect(),
            shared,
            names,
            constants: constants.collect(),
        }
    }

    pub fn is_shared(&self, id: LocalId) -> bool {
        self.shared[id.0 as usize]
    }

    pub fn is_usize(&self, id: LocalId) -> bool {
        self.is_usize[id.0 as usize]
    }

    pub fn constant(&self, id: LocalId) -> Option<i128> {
        *self.constants.get(id.0 as usize)?
    }

    fn write(&self, p: &Place, depth: usize, out: &mut dyn FnMut(Change)) {
        let in_element = p.projection.iter().any(is_index);
        // An element is not part of the list, so no length of the list or around it changes.
        if !in_element {
            let fields = p.projection.iter().map_while(|e| match e {
                PlaceElem::Field(f) => Some(*f),
                _ => None,
            });
            out(if p.projection.is_empty() {
                Change::Local(p.local)
            } else {
                Change::Field(Container { local: p.local, fields: fields.collect() })
            });
        }
        for (name, of) in &self.names {
            if of.local == p.local && *name != p.local && (self.is_scalar[name.0 as usize] || !is_scalar(&p.ty)) {
                out(Change::Local(*name));
            }
            if *name == p.local && !in_element && !of.projection.iter().any(is_index) {
                if depth > 4 {
                    out(Change::Local(of.local));
                } else {
                    let mut whole = of.clone();
                    whole.projection.extend(p.projection.iter().cloned());
                    whole.ty = p.ty.clone();
                    self.write(&whole, depth + 1, out);
                }
            }
        }
    }

    pub fn statement_changes(&self, s: &StatementKind, out: &mut dyn FnMut(Change)) {
        match s {
            StatementKind::Assign(p, _) | StatementKind::SetDiscriminant { place: p, .. } => self.write(p, 0, out),
            StatementKind::SimdStore { dst, elem, .. } => {
                let mut to = dst.clone();
                to.projection.push(PlaceElem::Index(RETURN_PLACE));
                to.ty = elem.clone();
                self.write(&to, 0, out);
            }
            StatementKind::BindBorrow { local, .. } => out(Change::Local(*local)),
            StatementKind::StorageLive(_) | StatementKind::StorageDead(_) | StatementKind::Nop => {}
        }
    }

    /// The list or slice whose length this call returns.
    fn len_of(&self, callee: &MirCallee, args: &[MirArg]) -> Option<Container> {
        let is_len = match callee {
            MirCallee::Fn(f) => self.cx.len_fns.contains(f),
            MirCallee::Builtin(b) => matches!(b, Builtin::SliceLen(_) | Builtin::SliceMutLen(_)),
            _ => false,
        };
        match args {
            [MirArg::Inout(p) | MirArg::Operand(Operand::Copy(p) | Operand::Move(p))] if is_len => {
                container(p.local, &p.projection)
            }
            _ => None,
        }
    }

    pub fn terminator_changes(&self, t: &TerminatorKind, out: &mut dyn FnMut(Change)) {
        let TerminatorKind::Call { callee, args, destination, .. } = t else {
            return;
        };
        if self.len_of(callee, args).is_none() {
            for a in args {
                if let MirArg::Inout(p) = a {
                    self.write(p, 0, out);
                }
            }
        }
        match callee {
            MirCallee::RcAccess { rc: MirRcTarget::Place(p), .. } | MirCallee::ScopeSpawn { scope: p, .. } => {
                self.write(p, 0, out);
            }
            // A kernel may write what it captures.
            MirCallee::ParFor { env_fields, .. } => {
                for f in env_fields {
                    if let Operand::Copy(p) | Operand::Move(p) = f
                        && !is_scalar(&p.ty)
                    {
                        self.write(p, 0, out);
                    }
                }
            }
            _ => {}
        }
        if let Some(d) = destination {
            self.write(d, 0, out);
        }
    }
}

/// The local that `op` is, if it is a whole one.
pub fn whole_local(op: &Operand) -> Option<LocalId> {
    match op {
        Operand::Copy(p) | Operand::Move(p) if p.projection.is_empty() => Some(p.local),
        _ => None,
    }
}

fn is_comparison(op: BinOp) -> bool {
    matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne)
}

/// A local or a length plus a number, or just a number.
type Sum = (Option<Term>, i128);

/// `a - b <= by`
fn at_most(a: &Sum, b: &Sum, by: i128) -> Fact {
    let terms = a.0.iter().map(|t| (t.clone(), 1)).chain(b.0.iter().map(|t| (t.clone(), -1)));
    Fact::new(terms, by + b.1 - a.1)
}

/// The facts at the start of every block that can run.
pub struct Facts<'a> {
    pub locals: Locals<'a>,
    /// The locals that an index may depend on, and lengths; facts about others are not kept.
    used: Vec<bool>,
    /// The `bool` locals that decide a branch or an `assert`.
    flags: Vec<bool>,
    unnamed: Vec<bool>,
    /// The locals that facts can mention, or that are a container with a length.
    tracked: Vec<bool>,
    entry: Vec<Option<State>>,
}

impl<'a> Facts<'a> {
    pub fn new(body: &MirBody, cfg: &Cfg, cx: Cx<'a>) -> Self {
        let mut facts = Self {
            locals: Locals::new(body, cx),
            used: vec![false; body.locals.len()],
            flags: vec![false; body.locals.len()],
            unnamed: body.locals.iter().map(|l| l.name.is_none()).collect(),
            tracked: Vec::new(),
            entry: vec![None; body.blocks.len()],
        };
        facts.find_used(body);
        let is_list = |i: usize| !matches!(body.locals[i].ty, Ty::Tuple(_)) && !facts.locals.is_scalar[i];
        facts.tracked = (0..body.locals.len()).map(|i| facts.used[i] || facts.flags[i] || is_list(i)).collect();
        facts.solve(body, cfg);
        facts
    }

    fn find_used(&mut self, body: &MirBody) {
        for (_, m) in body.nests.iter().flat_map(|n| &n.largest) {
            self.used[m.0 as usize] = true;
        }
        for b in &body.blocks {
            let mut index = |p: &mut Place| {
                for e in &p.projection {
                    if let PlaceElem::Index(i) | PlaceElem::IndexUnchecked(i, _) = e {
                        self.used[i.0 as usize] = true;
                    }
                }
            };
            for s in &b.statements {
                s.kind.clone().for_each_place(&mut index);
            }
            let Some(t) = &b.terminator else { continue };
            t.kind.clone().for_each_place(&mut index);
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
        let mut changed = true;
        while changed {
            changed = false;
            let mut mark = |set: &mut Vec<bool>, op: &Operand| {
                if let Some(id) = whole_local(op) {
                    changed |= !std::mem::replace(&mut set[id.0 as usize], true);
                }
            };
            for s in body.blocks.iter().flat_map(|b| &b.statements) {
                let StatementKind::Assign(dst, rv) = &s.kind else { continue };
                let d = dst.local.0 as usize;
                if !dst.projection.is_empty() {
                    continue;
                }
                match rv {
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

    /// For each block, the flags that may be read before they get a new value.
    fn live_flags(&self, body: &MirBody, cfg: &Cfg) -> Vec<BTreeSet<LocalId>> {
        let mut read = vec![BTreeSet::new(); body.blocks.len()];
        let mut set = vec![BTreeSet::new(); body.blocks.len()];
        for (b, block) in body.blocks.iter().enumerate() {
            let mut visit = |id: LocalId, writes: bool| {
                if !self.flags[id.0 as usize] {
                } else if writes {
                    set[b].insert(id);
                } else if !set[b].contains(&id) {
                    read[b].insert(id);
                }
            };
            for s in &block.statements {
                let dst = match &s.kind {
                    StatementKind::Assign(p, _) if p.projection.is_empty() => Some(p.local),
                    _ => None,
                };
                // The destination is not read, unless the value reads it too.
                let mut own = 0;
                s.kind.clone().for_each_place(&mut |p| {
                    own += usize::from(Some(p.local) == dst);
                    if Some(p.local) != dst || own > 1 {
                        visit(p.local, false);
                    }
                });
                if let Some(d) = dst {
                    visit(d, true);
                }
            }
            if let Some(t) = &block.terminator {
                t.kind.clone().for_each_place(&mut |p| visit(p.local, false));
            }
        }
        let mut live = read;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in cfg.order.iter().rev() {
                let Some(t) = &body.blocks[b].terminator else { continue };
                for next in t.kind.successors() {
                    let more: Vec<LocalId> = live[next.0 as usize]
                        .iter()
                        .filter(|id| !set[b].contains(id) && !live[b].contains(id))
                        .copied()
                        .collect();
                    changed |= !more.is_empty();
                    live[b].extend(more);
                }
            }
        }
        live
    }

    fn solve(&mut self, body: &MirBody, cfg: &Cfg) {
        let live = self.live_flags(body, cfg);
        let mut out: Vec<Vec<(usize, Rc<State>)>> = vec![Vec::new(); body.blocks.len()];
        let mut rounds = vec![0; body.blocks.len()];
        let mut todo = vec![false; body.blocks.len()];
        todo[0] = true;
        while todo.contains(&true) {
            for &b in &cfg.order {
                if !std::mem::take(&mut todo[b]) {
                    continue;
                }
                // The function starts in the first block, where nothing is known.
                let new = if b == 0 {
                    State::default()
                } else {
                    let edges = cfg.preds[b].iter().flat_map(|&p| &out[p]).filter(|(t, _)| *t == b);
                    let mut edges: Vec<Rc<State>> = edges.map(|(_, s)| s.clone()).collect();
                    edges.dedup_by(|x, y| Rc::ptr_eq(x, y));
                    State::join(&edges, &live[b])
                };
                rounds[b] += 1;
                let changed = match &mut self.entry[b] {
                    Some(old) => old.shrink(&new, rounds[b] > MAX_ROUNDS),
                    old => {
                        *old = Some(new);
                        true
                    }
                };
                if !changed {
                    continue;
                }
                let mut state = self.entry[b].clone().expect("just set");
                for s in &body.blocks[b].statements {
                    self.statement(b, &s.kind, &mut state);
                }
                out[b] = match &body.blocks[b].terminator {
                    Some(t) => self.terminator(b, &t.kind, state),
                    None => Vec::new(),
                };
                for (t, _) in &out[b] {
                    todo[*t] = true;
                }
            }
        }
    }

    /// What holds at the start of `block`; `None` if it cannot run.
    pub fn at_entry(&self, block: usize) -> Option<State> {
        self.entry[block].clone()
    }

    fn number(&self, op: &Operand) -> Option<Sum> {
        match op {
            Operand::Const(MirConst::UInt { val, ty: Ty::Usize }) => Some((None, i128::try_from(*val).ok()?)),
            Operand::Const(MirConst::Int { val, ty: Ty::Usize }) if *val >= 0 => Some((None, *val)),
            Operand::Const(_) => None,
            _ => Some((Some(self.local(whole_local(op)?)?), 0)),
        }
    }

    fn local(&self, id: LocalId) -> Option<Term> {
        (self.used[id.0 as usize] && self.locals.is_usize(id) && !self.locals.is_shared(id)).then_some(Term::Local(id))
    }

    fn len(&self, c: Container) -> Option<Term> {
        (!self.locals.is_shared(c.local)).then_some(Term::Len(c))
    }

    fn learn_equal(&self, x: &Sum, y: &Sum, block: usize, state: &mut State) {
        let source = Source::Assign(BasicBlockId(block as u32));
        state.learn(at_most(x, y, 0), source.clone());
        state.learn(at_most(y, x, 0), source);
    }

    fn forget(&self, change: &Change, state: &mut State) {
        let (Change::Local(id) | Change::Field(Container { local: id, .. })) = change;
        if self.tracked[id.0 as usize] {
            state.forget(change);
        }
    }

    /// Goes on to what holds after `s`, a statement of `block`.
    pub fn statement(&self, block: usize, s: &StatementKind, state: &mut State) {
        self.locals.statement_changes(s, &mut |c| self.forget(&c, state));
        let StatementKind::Assign(dst, rv) = s else {
            return;
        };
        let d = dst.local;
        if !dst.projection.is_empty() || self.locals.is_shared(d) {
            return;
        }
        if let Some(x) = self.local(d) {
            let value = match rv {
                // `Source::Constant` says it wherever the local is used.
                _ if self.locals.constant(d).is_some() => None,
                Rvalue::Use(op) if whole_local(op) != Some(d) => self.number(op),
                Rvalue::ContainerLen(p) => {
                    container(p.local, &p.projection).and_then(|c| self.len(c)).map(|t| (Some(t), 0))
                }
                _ => None,
            };
            if let Some(y) = value {
                self.learn_equal(&(Some(x), 0), &y, block, state);
            }
        } else if self.flags[d.0 as usize] {
            self.flag(d, rv, state);
        }
    }

    /// What `flag = rv` says about other values.
    fn flag(&self, flag: LocalId, rv: &Rvalue, state: &mut State) {
        let learn = |value: bool, fact: Fact, source: Option<Source>, state: &mut State| {
            if !fact.terms.is_empty() {
                state.when.insert((flag, value, fact.terms), (fact.max, source));
            }
        };
        // `flag` is `now` only if `op` is `if_is`.
        let follow = |op: &Operand, if_is: bool, now: bool, state: &mut State| {
            let Some(from) = whole_local(op).filter(|f| *f != flag) else {
                return;
            };
            let same: Vec<_> = (state.when.iter())
                .filter(|((f, v, _), _)| *f == from && *v == if_is)
                .map(|((_, _, terms), (max, source))| (Fact { terms: terms.clone(), max: *max }, source.clone()))
                .collect();
            for (fact, source) in same {
                learn(now, fact, source, state);
            }
        };
        match rv {
            Rvalue::Use(Operand::Const(MirConst::Bool(b))) => {
                state.known.insert(flag, *b);
            }
            Rvalue::Use(op) => [true, false].into_iter().for_each(|v| follow(op, v, v, state)),
            Rvalue::UnaryOp { op: UnaryOp::Not, operand, .. } => {
                [true, false].into_iter().for_each(|v| follow(operand, !v, v, state));
            }
            Rvalue::BinaryOp { op: op @ (BinOp::BitAnd | BinOp::BitOr), lhs, rhs, .. } => {
                let v = *op == BinOp::BitAnd;
                follow(lhs, v, v, state);
                follow(rhs, v, v, state);
            }
            Rvalue::BinaryOp { op, lhs, rhs, .. } if is_comparison(*op) => {
                let (Some(a), Some(b)) = (self.number(lhs), self.number(rhs)) else {
                    return;
                };
                let (less, not_greater) = (at_most(&a, &b, -1), at_most(&a, &b, 0));
                let (greater, not_less) = (at_most(&b, &a, -1), at_most(&b, &a, 0));
                let (yes, no) = match op {
                    BinOp::Lt => (vec![less], vec![not_less]),
                    BinOp::Le => (vec![not_greater], vec![greater]),
                    BinOp::Gt => (vec![greater], vec![not_greater]),
                    BinOp::Ge => (vec![not_less], vec![less]),
                    BinOp::Eq => (vec![not_greater, not_less], vec![]),
                    _ => (vec![], vec![not_greater, not_less]),
                };
                yes.into_iter().for_each(|f| learn(true, f, None, state));
                no.into_iter().for_each(|f| learn(false, f, None, state));
            }
            _ => {}
        }
    }

    /// What holds on the way to each block after this one.
    fn terminator(&self, block: usize, t: &TerminatorKind, mut state: State) -> Vec<(usize, Rc<State>)> {
        let at = BasicBlockId(block as u32);
        if let TerminatorKind::SwitchInt { discr, targets, otherwise, .. } = t
            && let [(value, target)] = targets.as_slice()
            && let Some(flag) = whole_local(discr)
            && *discr.ty() == Ty::Bool
            && !self.locals.is_shared(flag)
        {
            let way = |target: &BasicBlockId, value: bool| {
                let mut state = state.clone();
                state.decide(flag, value, Source::Branch(at));
                // Nothing reads a temporary condition twice.
                if self.unnamed[flag.0 as usize] {
                    state.when.retain(|(f, ..), _| *f != flag);
                    state.known.remove(&flag);
                }
                (target.0 as usize, Rc::new(state))
            };
            return vec![way(target, *value != 0), way(otherwise, *value == 0)];
        }
        if let TerminatorKind::Call { callee, args, destination, .. } = t {
            self.locals.terminator_changes(t, &mut |c| self.forget(&c, &mut state));
            if let Some(d) = destination
                && d.projection.is_empty()
                && let Some(x) = self.local(d.local)
                && let Some(len) = self.locals.len_of(callee, args).and_then(|c| self.len(c))
            {
                self.learn_equal(&(Some(x), 0), &(Some(len), 0), block, &mut state);
            }
            if let (MirCallee::Builtin(Builtin::Assert), Some(MirArg::Operand(cond))) = (callee, args.first())
                && let Some(flag) = whole_local(cond).filter(|f| !self.locals.is_shared(*f))
            {
                state.decide(flag, true, Source::Assert(at));
            }
        }
        let state = Rc::new(state);
        t.successors().into_iter().map(|t| (t.0 as usize, state.clone())).collect()
    }
}
