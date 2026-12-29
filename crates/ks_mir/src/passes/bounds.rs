//! Drops bounds checks that known facts make unnecessary (SPEC §7).
//!
//! For each checked index, `drop_checks` looks for facts that add up to `index - len <= -1`, and
//! records them as a `Proof`. `check` is the other side: it adds up the steps of every proof and
//! makes sure that each of them holds at the access. It knows nothing about how they were found.
//!
//! What is always proven, and locked by `ksc/tests/proven_set.rs`: `a - b <= c`, where `a` and `b`
//! are numbers, lengths or zero, if it follows by adding up facts of this same kind that hold at
//! the access. They come from conditions, `assert`, `requires`, copies, `+` and `-` of a constant,
//! lengths, ranges and counters of loops, and accesses that have passed. So this has `i < len`, the
//! ends of a slice, and chains such as `i < a`, `a <= b`, `b <= len`. `Prover::chain` finds these
//! completely, so neither the order of the facts nor unrelated code matters. The limits are
//! `MAX_FACTS` at one point and `MAX_WORK` in one function (`facts.rs`), both far away from code
//! that people write. Everything else, such as products and sums of several numbers, is looked for
//! with a limited search and may be lost when other code changes.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::rc::Rc;

use ks_sema::{HirRequires, Ty, TyTables};
use ks_syntax::{BinOp, Span};

use super::cfg::Cfg;
use super::facts::{at_most, is_simple, container, times as multiply, whole_local, Change, Facts, State};
use super::par::{look_around, starts, values, Around};
use super::soa::type_after;
use super::versioning::View;
use super::Cx;
use crate::ir::*;

/// How many facts are tried for one index.
const FUEL: usize = 200;
/// The same where products have to be followed: a row starts at one, and ends at another.
const PRODUCT_FUEL: usize = 2000;
/// A sum with larger factors is given up, long before they overflow.
const MAX_FACTOR: i64 = 1 << 40;

/// True for lists and slices.
pub(super) fn has_len(ty: &Ty, tables: TyTables<'_>) -> bool {
    match ty {
        Ty::Slice(_) | Ty::SliceMut(_) => true,
        Ty::Struct(id) => {
            let s = &tables.structs[*id];
            s.lang == Some(ks_sema::LangItem::List) || s.soa_elem.is_some()
        }
        _ => false,
    }
}

/// `index < len`, for step `i` of the projection of `place`, and the container if it is not an
/// array. `None` if the index or the length cannot be followed.
pub(super) fn goal(
    place: &Place,
    i: usize,
    facts: &Facts<'_>,
    cx: Cx<'_>,
) -> Option<(LocalId, Fact, Option<Container>)> {
    let (PlaceElem::Index(index) | PlaceElem::IndexUnchecked(index, _)) = place.projection[i] else {
        return None;
    };
    if !facts.locals.is_usize(index) || facts.locals.is_shared(index) {
        return None;
    }
    let term = (Term::Local(index), 1);
    match type_after(place, i, &facts.decls, cx.tables)? {
        Ty::Array { len, .. } => Some((index, Fact::new([term], *len as i128 - 1), None)),
        ty => {
            let c = container(place.local, &place.projection[..i]).filter(|_| has_len(ty, cx.tables))?;
            if facts.locals.is_shared(c.local) {
                return None;
            }
            Some((index, Fact::new([term, (Term::Len(c.clone()), -1)], -1), Some(c)))
        }
    }
}

/// What has to hold for the range of a slice or the elements of a vector to be in the container.
/// `None` for the parts that cannot be followed. That a `Str` is not cut inside a character is not
/// among them: `ksc` always checks it when the program runs.
pub(super) fn range_goals(s: &StatementKind, facts: &Facts<'_>) -> Option<Vec<Option<Fact>>> {
    let (idx, width, len) = match s {
        StatementKind::Assign(_, Rvalue::Slice { base, start, end, .. }) => {
            let len = facts.base_len(base);
            let start = start.as_ref().map_or(Some((None, 0)), |op| facts.number(op));
            let end = end.as_ref().map_or(len.clone(), |op| facts.number(op));
            let within = |a: Option<&_>, b: Option<&_>| Some(at_most(a?, b?, 0));
            return Some(vec![within(start.as_ref(), end.as_ref()), within(end.as_ref(), len.as_ref())]);
        }
        StatementKind::Assign(_, Rvalue::SimdLoad { src, idx, len, .. }) => (idx, *len, facts.base_len(src)),
        StatementKind::SimdStore { dst, idx, len, .. } => (idx, *len, facts.place_len(dst)),
        _ => return None,
    };
    let goal = facts.number(idx).zip(len).map(|(idx, len)| at_most(&idx, &len, -(width as i128)));
    Some(vec![goal])
}

/// The reason why the range or the vector in `s` is not checked.
fn unchecked(s: &mut StatementKind) -> Option<&mut Option<Why>> {
    match s {
        StatementKind::Assign(_, Rvalue::Slice { unchecked, .. } | Rvalue::SimdLoad { unchecked, .. })
        | StatementKind::SimdStore { unchecked, .. } => Some(unchecked),
        _ => None,
    }
}

pub(super) fn why_unchecked(s: &StatementKind) -> Option<Option<Why>> {
    match s {
        StatementKind::Assign(_, Rvalue::Slice { unchecked, .. } | Rvalue::SimdLoad { unchecked, .. })
        | StatementKind::SimdStore { unchecked, .. } => Some(*unchecked),
        _ => None,
    }
}

/// Calls `f` for each range and vector access that can run: its block and statement, what has to
/// hold, and what does.
pub(super) fn for_each_range(
    body: &MirBody,
    facts: &Facts<'_>,
    f: &mut dyn FnMut((usize, usize), Vec<Option<Fact>>, &State),
) {
    for (b, block) in body.blocks.iter().enumerate() {
        let Some(last) = block.statements.iter().rposition(|s| range_goals(&s.kind, facts).is_some()) else {
            continue;
        };
        let Some(mut state) = facts.at_entry(b).cloned() else { continue };
        for (at, s) in block.statements[..=last].iter().enumerate() {
            if let Some(goals) = range_goals(&s.kind, facts) {
                f((b, at), goals, &state);
            }
            facts.statement(b, &s.kind, &mut state);
        }
    }
}

/// The divisor of an integer division, unless it is a number that is not 0.
pub(super) fn divisor(s: &StatementKind) -> Option<&Operand> {
    match s {
        StatementKind::Assign(_, Rvalue::BinaryOp { op: BinOp::Div | BinOp::Rem, rhs, .. }) if rhs.ty().is_int() => match rhs {
            Operand::Const(MirConst::Int { val, .. }) if *val != 0 => None,
            Operand::Const(MirConst::UInt { val, .. }) if *val != 0 => None,
            _ => Some(rhs),
        },
        _ => None,
    }
}

/// What a divisor has to be, where one of these is enough. That it is above zero is the first, as
/// the division is simpler then. Empty if it cannot be followed.
pub(super) fn divisor_goals(by: &Operand, facts: &Facts<'_>) -> Vec<Fact> {
    let Some(by) = facts.number(by) else { return Vec::new() };
    let mut goals = vec![at_most(&(None, 0), &by, -1)];
    match &by {
        (Some(t), 0) if t.is_signed() => goals.push(not_zero(t)),
        (None, ..0) => goals = vec![Fact::new([], 0)],
        _ => {}
    }
    goals
}

/// `t != 0`
pub(super) fn not_zero(t: &Term) -> Fact {
    match t {
        Term::Signed(id) => Fact::new([(Term::IsZero(*id), 1)], 0),
        t => Fact::new([(t.clone(), -1)], -1),
    }
}

fn why_nonzero(s: &StatementKind) -> Option<Why> {
    match s {
        StatementKind::Assign(_, Rvalue::BinaryOp { nonzero, .. }) => *nonzero,
        _ => None,
    }
}

fn has_divisor(body: &MirBody, proven: bool) -> bool {
    let mut all = body.blocks.iter().flat_map(|b| &b.statements);
    all.any(|s| divisor(&s.kind).is_some() && why_nonzero(&s.kind).is_some() == proven)
}

/// Calls `f` for each integer division that can run: its block and statement, the goals of which
/// one is enough, and what holds there.
pub(super) fn for_each_division(
    body: &MirBody,
    facts: &Facts<'_>,
    f: &mut dyn FnMut((usize, usize), Vec<Fact>, &State),
) {
    for (b, block) in body.blocks.iter().enumerate() {
        let Some(last) = block.statements.iter().rposition(|s| divisor(&s.kind).is_some()) else { continue };
        let Some(mut state) = facts.at_entry(b).cloned() else { continue };
        for (at, s) in block.statements[..=last].iter().enumerate() {
            if let Some(by) = divisor(&s.kind) {
                f((b, at), divisor_goals(by, facts), &state);
            }
            facts.statement(b, &s.kind, &mut state);
        }
    }
}

fn has_range(body: &MirBody, which: fn(Option<Why>) -> bool) -> bool {
    let mut all = body.blocks.iter().flat_map(|b| &b.statements);
    all.any(|s| why_unchecked(&s.kind).is_some_and(which))
}

/// Calls `f` for each step of a projection in the blocks that are `wanted` that is an index, with
/// what holds there and where it is: a block and a statement in it.
pub(super) fn for_each_index(
    body: &MirBody,
    facts: &Facts<'_>,
    wanted: &dyn Fn(usize) -> bool,
    f: &mut dyn FnMut((usize, usize), &Place, usize, &State),
) {
    let is_index = |e: &PlaceElem| matches!(e, PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..));
    for (b, block) in body.blocks.iter().enumerate().filter(|(b, _)| wanted(*b)) {
        let mut found = false;
        block.terminator.iter().for_each(|t| t.kind.each_place(&mut |p| found |= p.projection.iter().any(is_index)));
        // Nothing after the last index matters.
        let last = if found {
            block.statements.len()
        } else {
            let last = block.statements.iter().rposition(|s| {
                s.kind.each_place(&mut |p| found |= p.projection.iter().any(is_index));
                found
            });
            let Some(last) = last else { continue };
            last + 1
        };
        let Some(mut state) = facts.at_entry(b).cloned() else { continue };
        let mut visit = |at: usize, p: &Place, state: &State| {
            for i in 0..p.projection.len() {
                if is_index(&p.projection[i]) {
                    f((b, at), p, i, state);
                }
            }
        };
        for (at, s) in block.statements[..last].iter().enumerate() {
            let first = match &s.kind {
                StatementKind::Assign(_, Rvalue::BinaryOp { lhs: Operand::Copy(p) | Operand::Move(p), .. }) => Some(p),
                _ => None,
            };
            s.kind.each_place(&mut |p| {
                visit(at, p, &state);
                // The left side is checked before the right side is read.
                if first.is_some_and(|first| std::ptr::eq(first, p)) {
                    facts.passed(b, p, &mut state);
                }
            });
            facts.statement(b, &s.kind, &mut state);
        }
        if let Some(t) = &block.terminator {
            t.kind.each_place(&mut |p| visit(block.statements.len(), p, &state));
        }
    }
}

pub(super) struct Prover<'a> {
    pub(super) facts: &'a Facts<'a>,
    pub(super) state: &'a State,
    /// Facts about this access alone.
    pub(super) extra: Vec<Step>,
}

impl Prover<'_> {
    pub(super) fn prove(&self, goal: &Fact) -> Option<Vec<Step>> {
        self.prove_with(goal, PRODUCT_FUEL)
    }

    /// The shortest way from one number to the other through facts of the kind `a - b <= c`, where
    /// `a` or `b` may be zero. `goal` has to be of this kind too. This misses nothing that follows
    /// from such facts alone, in whatever order they are and whatever others there are.
    pub(super) fn chain(&self, goal: &Fact) -> Option<Vec<Step>> {
        enum Edge<'e> {
            Known(&'e Vec<(Term, i64)>, &'e Source),
            Extra(&'e Step),
            Constant,
            NonNegative,
            Largest,
        }
        /// The first number and the second one, zero for none.
        fn ends(terms: &[(Term, i64)]) -> [Option<&Term>; 2] {
            [1, -1].map(|sign| terms.iter().find(|(_, factor)| *factor == sign).map(|(t, _)| t))
        }
        if let Some((max, source)) = self.state.get(&goal.terms).filter(|(max, _)| *max <= goal.max) {
            let fact = Fact { terms: goal.terms.clone(), max };
            return Some(vec![Step { times: 1, fact, source: source.clone() }]);
        }
        let mut numbers: Vec<Option<&Term>> = vec![None];
        let mut edges: Vec<(usize, usize, i128, Edge<'_>)> = Vec::new();
        let place = |t: Option<&'_ Term>, numbers: &Vec<Option<&Term>>| numbers.iter().position(|u| *u == t);
        let [from, to] = ends(&goal.terms);
        let known = self.state.simple().map(|(terms, max, source)| (terms, max, Edge::Known(terms, source)));
        let extra = self.extra.iter().filter(|s| is_simple(&s.fact.terms)).map(|s| (&s.fact.terms, s.fact.max, Edge::Extra(s)));
        for t in [from, to] {
            if place(t, &numbers).is_none() {
                numbers.push(t);
            }
        }
        for (terms, max, edge) in known.chain(extra) {
            let [a, b] = ends(terms).map(|t| {
                place(t, &numbers).unwrap_or_else(|| {
                    numbers.push(t);
                    numbers.len() - 1
                })
            });
            edges.push((a, b, max, edge));
        }
        for (i, t) in numbers.iter().enumerate().filter_map(|(i, t)| Some((i, (*t)?))) {
            if let Some(c) = t.as_local().and_then(|id| self.facts.locals.constant(id)) {
                edges.extend([(i, 0, c, Edge::Constant), (0, i, -c, Edge::Constant)]);
            }
            if !t.is_signed() {
                edges.push((0, i, 0, Edge::NonNegative));
            }
            if let Some(most) = self.facts.largest(t) {
                edges.push((i, 0, most, Edge::Largest));
            }
        }
        let (from, to) = (place(from, &numbers)?, place(to, &numbers)?);
        // The number in `from` is at most the other one plus this, and the last edge on the way.
        let mut least: Vec<Option<(i128, usize)>> = vec![None; numbers.len()];
        least[from] = Some((0, usize::MAX));
        for _ in 0..numbers.len() {
            self.facts.spend(edges.len());
            let mut changed = false;
            for (e, (a, b, by, _)) in edges.iter().enumerate() {
                let Some((so_far, _)) = least[*a] else { continue };
                // Facts that cannot all be true, as on a way that never runs, lead in a circle.
                let is_circle = || {
                    let mut at = *a;
                    while at != from && at != *b {
                        at = edges[least[at].expect("a number on the way").1].0;
                    }
                    at == *b
                };
                if *b != from && least[*b].is_none_or(|(old, _)| so_far + by < old && !is_circle()) {
                    least[*b] = Some((so_far + by, e));
                    changed = true;
                }
            }
            if !changed || least[to].is_some_and(|(sum, _)| sum <= goal.max) {
                break;
            }
        }
        least[to].filter(|(sum, _)| *sum <= goal.max)?;
        let mut steps = Vec::new();
        let mut at = to;
        while at != from {
            let (a, b, max, edge) = &edges[least[at]?.1];
            let fact = || {
                let side = |i: usize, sign: i64| numbers[i].map(|t| (t.clone(), sign));
                Fact::new(side(*a, 1).into_iter().chain(side(*b, -1)), *max)
            };
            steps.push(match edge {
                Edge::Known(terms, source) => Step { times: 1, fact: Fact { terms: (*terms).clone(), max: *max }, source: (*source).clone() },
                Edge::Extra(step) => (*step).clone(),
                Edge::Constant => Step { times: 1, fact: fact(), source: Source::Constant },
                Edge::NonNegative => Step { times: 1, fact: fact(), source: Source::NonNegative },
                Edge::Largest => Step { times: 1, fact: fact(), source: Source::Largest },
            });
            at = *a;
        }
        Some(steps)
    }

    /// Steps to `t != 0` for a signed number: `chain` knows its sign.
    fn sign(&self, goal: &Fact) -> Option<Vec<Step>> {
        let [(Term::IsZero(id), 1)] = goal.terms.as_slice() else { return None };
        let steps = [-1, 1].into_iter().find_map(|sign| self.chain(&Fact::new([(Term::Signed(*id), sign)], -1)))?;
        (goal.max >= 0).then(|| vec![Step { times: 1, fact: not_zero(&Term::Signed(*id)), source: Source::Sign(steps.into()) }])
    }

    /// `prove`, with so much for the second try.
    fn prove_with(&self, goal: &Fact, fuel: usize) -> Option<Vec<Step>> {
        if is_simple(&goal.terms) {
            if let Some(steps) = self.chain(goal).or_else(|| self.sign(goal)) {
                return Some(steps);
            }
            // Nothing else can lead there.
            if self.facts.roots.is_empty() && !self.state.has_others() && self.extra.iter().all(|s| is_simple(&s.fact.terms)) {
                return None;
            }
        }
        // Temporary values come late, and lead to a product that the others are compared with.
        let again = || self.search(goal, true, fuel);
        let found = self.look(goal);
        if found.is_some() {
            return found;
        }
        // `h + i` with `i < h` is below `2 * h`, which `h` alone does not lead to: `i` has to go first.
        let doubles = || self.state.all().any(|(terms, ..)| terms.iter().any(|(_, factor)| factor.abs() > 1));
        match self.facts.roots.is_empty() {
            false => again(),
            true if doubles() => self.search(goal, true, FUEL),
            true => None,
        }
    }

    /// `prove` for whether a sum wraps, which is asked for every sum.
    pub(super) fn prove_fits(&self, goal: &Fact) -> Option<Vec<Step>> {
        self.prove_with(goal, FUEL)
    }

    /// `prove` with one try, for the many questions that come up on the way.
    pub(super) fn prove_once(&self, goal: &Fact) -> Option<Vec<Step>> {
        if is_simple(&goal.terms) {
            let chain = self.chain(goal).or_else(|| self.sign(goal));
            if chain.is_some() || self.facts.roots.is_empty() && !self.state.has_others() {
                return chain;
            }
        }
        self.look(goal)
    }

    fn look(&self, goal: &Fact) -> Option<Vec<Step>> {
        self.search(goal, false, FUEL)
    }

    /// Steps that add up to `goal`. Takes one term after the other, and uses a fact that has it.
    /// With `latest`, products first, and then the locals from the last to the first.
    fn search(&self, goal: &Fact, latest: bool, fuel: usize) -> Option<Vec<Step>> {
        if self.facts.locals.cx.level < 15 {
            return (goal.terms.is_empty() && goal.max >= 0).then(Vec::new);
        }
        // The passes ask for the same sums again and again.
        let key = (goal.terms.clone(), goal.max);
        if let Some(steps) = self.facts.found.borrow().get(&key).filter(|steps| steps.iter().all(|s| holds(s, self.facts, self.state))) {
            self.facts.spend(steps.len());
            return Some(steps.clone());
        }
        let mut about: Vec<Known<'_>> = (self.state.all())
            .flat_map(|(terms, max, source)| terms.iter().map(move |(term, factor)| Known { term, factor: *factor, terms, max, source }))
            .collect();
        about.sort_by(|a, b| a.term.cmp(b.term));
        let mut search = Search { prover: self, latest, about, multiplied: BTreeMap::new(), seen: Vec::new(), fuel };
        let mut steps = search.steps(goal)?;
        steps.reverse();
        if self.extra.is_empty() {
            self.facts.found.borrow_mut().insert(key, steps.clone());
        }
        Some(steps)
    }

    /// The facts about factors of `term`, which is a product, multiplied so that they are about it:
    /// `i < n` is `i * m + m <= n * m`.
    fn multiplied(&self, term: &Term, latest: bool, about: &[Known<'_>]) -> Vec<Multiplied> {
        let factors: &[(LocalId, LocalId)] = match term {
            Term::Product(a, b) if a == b => &[(*a, *b)],
            Term::Product(a, b) => &[(*a, *b), (*b, *a)],
            _ => &[],
        };
        let roots = &self.facts.roots;
        let multiplied = |x: LocalId, by: LocalId| {
            let of = known(about, &roots.term(x));
            of.iter().filter_map(move |k| {
                let fact = Fact { terms: k.terms.clone(), max: k.max };
                Some((multiply(&fact, by, roots, self.state)?, fact))
            }).collect::<Vec<_>>()
        };
        let mut out = Vec::new();
        for &(x, by) in factors {
            for (product, from) in multiplied(x, by) {
                let Some((_, factor)) = product.terms.iter().find(|(t, _)| t == term) else { continue };
                let factor = *factor;
                // The other products in it have to go away too, or lead to one that does, as
                // `rows <= len / width` does for `rows * width`.
                let others = product.terms.iter().map(|(t, _)| t).filter(|t| *t != term && matches!(t, Term::Product(..)));
                let others = others.filter(|t| known(about, t).is_empty());
                let leads = |t: &Term| {
                    let mut to = vec![t.clone()];
                    if latest {
                        let [a, b] = t.roots();
                        let next = multiplied(if a == by { b } else { a }, by);
                        to.extend(next.into_iter().flat_map(|(f, _)| f.terms).map(|(u, _)| u).filter(|u| u != t && matches!(u, Term::Product(..))));
                    }
                    to
                };
                let others = others.map(leads).filter(|to| to.iter().all(|u| known(about, u).is_empty())).collect();
                out.push(Multiplied { product, factor, others, from, by });
            }
        }
        out
    }
}

/// A fact of a state that has `term` in it.
struct Known<'s> {
    term: &'s Term,
    factor: i64,
    terms: &'s Vec<(Term, i64)>,
    max: i128,
    source: &'s Source,
}

/// Those about `t`; `about` is sorted by the term.
fn known<'k, 's>(about: &'k [Known<'s>], t: &Term) -> &'k [Known<'s>] {
    let first = about.partition_point(|k| k.term < t);
    let count = about[first..].partition_point(|k| k.term == t);
    &about[first..first + count]
}

/// See `Prover::multiplied`.
struct Multiplied {
    product: Fact,
    /// That of the term in it.
    factor: i64,
    /// It is only of use for a goal that has one of each of these.
    others: Vec<Vec<Term>>,
    from: Fact,
    by: LocalId,
}

/// One run of `Prover::search`.
struct Search<'p, 's> {
    prover: &'p Prover<'s>,
    latest: bool,
    about: Vec<Known<'s>>,
    multiplied: BTreeMap<Term, Rc<Vec<Multiplied>>>,
    /// The terms that are being replaced, with their signs.
    seen: Vec<(Term, i64)>,
    fuel: usize,
}

impl Search<'_, '_> {
    /// The steps to `goal`, the last one first.
    fn steps(&mut self, goal: &Fact) -> Option<Vec<Step>> {
        if goal.max >= 0 && goal.terms.iter().all(|(t, factor)| *factor < 0 && !t.is_signed()) {
            let below_zero = |(t, factor): &(Term, i64)| Step {
                times: -factor,
                fact: Fact::new([(t.clone(), -1)], 0),
                source: Source::NonNegative,
            };
            return Some(goal.terms.iter().rev().map(below_zero).collect());
        }
        let (facts, state) = (self.prover.facts, self.prover.state);
        let mut above = goal.terms.iter().filter(|(_, factor)| *factor > 0);
        let is_last = self.latest && !matches!(goal.terms.first(), Some((Term::Product(..), 1..)));
        let first = if is_last { above.next_back() } else { above.next() };
        let (term, factor) = first.or(goal.terms.iter().find(|(t, _)| t.is_signed())).or(goal.terms.first())?;
        let sign = factor.signum();
        let too_large = goal.terms.iter().any(|(_, f)| f.abs() > MAX_FACTOR);
        let is_seen = self.seen.iter().any(|(t, s)| *s == sign && t == term);
        if is_seen || self.fuel == 0 || too_large || facts.is_exhausted() {
            return None;
        }
        self.fuel -= 1;
        facts.spend(state.size());
        self.seen.push((term.clone(), sign));
        let found = self.step(goal, term, *factor);
        self.seen.pop();
        found
    }

    /// `steps`, where the first one takes `term` away.
    fn step(&mut self, goal: &Fact, term: &Term, factor: i64) -> Option<Vec<Step>> {
        let facts = self.prover.facts;
        let sign = factor.signum();
        // How often a fact takes the term away.
        let times = |f: i64| (f.signum() == sign && factor % f == 0).then(|| factor / f);
        if let Some(c) = term.as_local().and_then(|id| facts.locals.constant(id)) {
            let fact = Fact::new([(term.clone(), sign)], i128::from(sign) * c);
            if let Some(found) = self.with(goal, factor.abs(), &fact, || Source::Constant) {
                return Some(found);
            }
        }
        // What is left of the goal is no use unless it allows for the largest number.
        if let Some(most) = facts.largest(term).filter(|most| sign > 0 && goal.max >= i128::from(factor) * most) {
            let fact = Fact::new([(term.clone(), 1)], most);
            if let Some(found) = self.with(goal, factor, &fact, || Source::Largest) {
                return Some(found);
            }
        }
        let prover = self.prover;
        for step in &prover.extra {
            let Some((_, f)) = step.fact.terms.iter().find(|(t, _)| t == term) else { continue };
            let Some(times) = times(*f) else { continue };
            if let Some(found) = self.with(goal, times, &step.fact, || step.source.clone()) {
                return Some(found);
            }
        }
        let first = self.about.partition_point(|k| k.term < term);
        for i in first..self.about.len() {
            let Known { term: t, factor: f, terms, max, source } = self.about[i];
            if t != term {
                break;
            }
            let Some(times) = times(f) else { continue };
            let rest = less(goal, times, terms, max);
            if let Some(mut found) = self.steps(&rest) {
                found.push(Step { times, fact: Fact { terms: terms.clone(), max }, source: source.clone() });
                return Some(found);
            }
        }
        if !matches!(term, Term::Product(..)) {
            return None;
        }
        if !self.multiplied.contains_key(term) {
            let all = prover.multiplied(term, self.latest, &self.about);
            self.multiplied.insert(term.clone(), Rc::new(all));
        }
        for m in self.multiplied[term].clone().iter() {
            let Some(times) = times(m.factor) else { continue };
            if !m.others.iter().all(|to| to.iter().any(|t| goal.terms.iter().any(|(u, _)| u == t))) {
                continue;
            }
            if let Some(found) = self.with(goal, times, &m.product, || Source::Times(m.by, Box::new(m.from.clone()))) {
                return Some(found);
            }
        }
        None
    }

    /// `steps`, where the first one is `times * fact`.
    fn with(&mut self, goal: &Fact, times: i64, fact: &Fact, source: impl FnOnce() -> Source) -> Option<Vec<Step>> {
        let mut found = self.steps(&less(goal, times, &fact.terms, fact.max))?;
        found.push(Step { times, fact: fact.clone(), source: source() });
        Some(found)
    }
}

/// `goal - times * (terms <= max)`
fn less(goal: &Fact, times: i64, terms: &[(Term, i64)], max: i128) -> Fact {
    let mut out = Vec::with_capacity(goal.terms.len() + terms.len());
    let (mut a, mut b) = (goal.terms.iter().peekable(), terms.iter().peekable());
    loop {
        let order = match (a.peek(), b.peek()) {
            (Some((x, _)), Some((y, _))) => x.cmp(y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => break,
        };
        let x = if order.is_le() { a.next() } else { None };
        let y = if order.is_ge() { b.next() } else { None };
        let factor = x.map_or(0, |(_, f)| *f) - times * y.map_or(0, |(_, f)| *f);
        if factor != 0 {
            out.push((x.or(y).expect("one of them").0.clone(), factor));
        }
    }
    Fact { terms: out, max: goal.max - i128::from(times) * max }
}

/// The nests of `body`, as `View`s of their blocks.
fn views<'a>(body: &'a MirBody, cfg: &'a Cfg, facts: &'a Facts<'a>) -> Vec<View<'a>> {
    let view = |n: &Nest| {
        let entry = n.entry.0 as usize;
        let blocks = (0..body.blocks.len()).filter(|&b| cfg.dominates(entry, b)).collect();
        View::new(body, cfg, &facts.locals, blocks, n.loops.clone())
    };
    body.nests.iter().map(view).collect()
}

/// The facts that nest guards give about `index`: it is at most the largest value.
fn largest<'a>(
    body: &'a MirBody,
    views: &'a [View<'_>],
    index: LocalId,
    at: (usize, usize),
) -> impl Iterator<Item = (Fact, Source)> + 'a {
    let in_nest = views.iter().enumerate().filter(move |(_, v)| v.blocks.contains(&at.0));
    in_nest.flat_map(move |(n, view)| {
        let expr = view.local(index, at);
        let same = body.nests[n].largest.iter().filter(move |(e, _)| expr.as_ref() == Some(e));
        same.map(move |(_, m)| {
            let fact = Fact::new([(Term::Local(index), 1), (Term::Local(*m), -1)], 0);
            (fact, Source::Nest(n))
        })
    })
}

fn has_index(body: &MirBody, which: fn(&PlaceElem) -> bool) -> bool {
    let mut found = false;
    let mut visit = |p: &Place| found |= p.projection.iter().any(which);
    for b in &body.blocks {
        b.statements.iter().for_each(|s| s.kind.each_place(&mut visit));
        b.terminator.iter().for_each(|t| t.kind.each_place(&mut visit));
    }
    found
}

/// A call whose callee requires something that no facts prove.
pub struct Unproven<'a> {
    pub requires: &'a HirRequires,
    pub span: Span,
}

/// What the callee of `t` requires.
fn required<'a>(t: &TerminatorKind, cx: Cx<'a>) -> Option<&'a [HirRequires]> {
    match t {
        TerminatorKind::Call { callee: MirCallee::Fn(f), .. } => Some(cx.requires.get(f)?),
        _ => None,
    }
}

pub(super) fn has_required(body: &MirBody, cx: Cx<'_>) -> bool {
    !cx.requires.is_empty() && body.blocks.iter().flat_map(|b| &b.terminator).any(|t| required(&t.kind, cx).is_some())
}

/// The check at the end of `block`: where its condition is, and the block that it leads to.
fn check_at(body: &MirBody, block: usize) -> Option<(CallCheck, usize, usize)> {
    let TerminatorKind::SwitchInt { discr, targets, .. } = &body.blocks[block].terminator.as_ref()?.kind else {
        return None;
    };
    let flag = whole_local(discr)?;
    let check = *body.call_checks.get(&flag)?;
    let sets = |s: &Statement| matches!(&s.kind, StatementKind::Assign(p, _) if p.local == flag);
    let at = body.blocks[block].statements.iter().rposition(sets)?;
    let [(1, next)] = targets.as_slice() else { return None };
    Some((check, at, next.0 as usize))
}

/// Calls `f` for each check before a call that can run: its block, what it checks, the condition,
/// what has to hold, and what does.
pub(super) fn for_each_call_check(
    body: &MirBody,
    facts: &Facts<'_>,
    f: &mut dyn FnMut(usize, CallCheck, &Statement, Option<Fact>, &State),
) {
    if body.call_checks.is_empty() {
        return;
    }
    for (b, block) in body.blocks.iter().enumerate() {
        let Some((check, at, _)) = check_at(body, b) else { continue };
        let Some(mut state) = facts.at_entry(b).cloned() else { continue };
        block.statements[..at].iter().for_each(|s| facts.statement(b, &s.kind, &mut state));
        let s = &block.statements[at];
        f(b, check, s, facts.compared(&s.kind), &state);
    }
}

/// Drops the checks before calls whose conditions always hold. The calls have to prove them then.
fn drop_call_checks(body: &mut MirBody, cx: Cx<'_>) {
    if body.call_checks.is_empty() {
        return;
    }
    let mut proven = Vec::new();
    {
        let cfg = Cfg::new(body);
        let facts = Facts::new(body, &cfg, cx, true);
        for_each_call_check(body, &facts, &mut |b, _, _, goal, state| {
            if goal.is_some_and(|goal| facts.prove(&goal, state).is_some()) {
                proven.push(b);
            }
        });
        body.known = Some(facts.known());
    }
    for b in proven {
        let (_, _, next) = check_at(body, b).expect("the check that was proven");
        let t = body.blocks[b].terminator.as_mut().expect("a branch");
        t.kind = TerminatorKind::Goto { target: BasicBlockId(next as u32) };
        body.known = None;
    }
}

/// The checks that always run right before the call at the end of `block`. No other call is in
/// between, so all of them are for this one.
fn checks_before(body: &MirBody, preds: &[Vec<usize>], callee: usize, block: usize) -> Vec<CallCheck> {
    let mut found = Vec::new();
    let mut at = block;
    while let [before] = preds[at].as_slice() {
        match (check_at(body, *before), body.blocks[*before].terminator.as_ref().map(|t| &t.kind)) {
            (Some((check, _, next)), _) if check.callee == callee && next == at && !found.contains(&check) => found.push(check),
            // It was dropped.
            (None, Some(TerminatorKind::Goto { .. })) if *before != block => {}
            _ => break,
        }
        at = *before;
    }
    found
}

/// Calls `f` for each call that has to prove something, with its goals and what holds there. No
/// goal if it is about something that cannot be followed. What a check before the call makes sure
/// of is not among them.
pub(super) fn for_each_call<'a>(
    body: &MirBody,
    facts: &Facts<'_>,
    cx: Cx<'a>,
    f: &mut dyn FnMut(usize, Span, &'a HirRequires, Vec<Option<Fact>>, &State),
) {
    let preds = if body.call_checks.is_empty() { Vec::new() } else { Cfg::new(body).preds };
    for (b, block) in body.blocks.iter().enumerate() {
        let Some(t) = &block.terminator else { continue };
        let (Some(requires), TerminatorKind::Call { args, callee: MirCallee::Fn(callee), .. }) = (required(&t.kind, cx), &t.kind) else {
            continue;
        };
        let Some(mut state) = facts.at_entry(b).cloned() else { continue };
        block.statements.iter().for_each(|s| facts.statement(b, &s.kind, &mut state));
        let checks = if preds.is_empty() { Vec::new() } else { checks_before(body, &preds, *callee, b) };
        for (i, r) in requires.iter().enumerate() {
            let is_checked = |k: usize| checks.iter().any(|c| (c.requires, c.fact) == (i, k));
            let goals = r.facts.iter().enumerate().filter(|(k, _)| !is_checked(*k));
            f(b, t.span, r, goals.map(|(_, fact)| facts.about(fact, args)).collect(), &state);
        }
    }
}

/// Proves what the calls in `body` have to, and returns those where it cannot.
fn prove_calls<'a>(body: &mut MirBody, facts: &Facts<'_>, cx: Cx<'a>) -> Vec<Unproven<'a>> {
    let mut calls: Vec<(BasicBlockId, Vec<Proof>)> = Vec::new();
    let mut unproven = Vec::new();
    for_each_call(body, facts, cx, &mut |b, span, requires, goals, state| {
        let prover = Prover { facts, state, extra: Vec::new() };
        let prove = |goal: Option<Fact>| {
            let goal = goal?;
            Some(Proof { steps: prover.prove(&goal)?, goal })
        };
        let Some(proofs) = goals.into_iter().map(prove).collect::<Option<Vec<Proof>>>() else {
            unproven.push(Unproven { requires, span });
            return;
        };
        let block = BasicBlockId(b as u32);
        match calls.last_mut() {
            Some((last, all)) if *last == block => all.extend(proofs),
            _ => calls.push((block, proofs)),
        }
    });
    body.calls = calls;
    unproven
}

/// True if there is anything in `body` to prove.
pub(super) fn has_goals(body: &MirBody, cx: Cx<'_>) -> bool {
    has_required(body, cx) || has_range(body, |why| why.is_none()) || has_divisor(body, false) || has_index(body, |e| matches!(e, PlaceElem::Index(_)))
}

/// Drops the checks that facts prove, and records the proofs. Returns the calls that lack what
/// their callee requires.
pub fn drop_checks<'a>(body: &mut MirBody, cx: Cx<'a>) -> Vec<Unproven<'a>> {
    if cx.level >= 16 {
        drop_call_checks(body, cx);
    }
    let has_calls = cx.level >= 16 && has_required(body, cx);
    let has_ranges = has_range(body, |why| why.is_none());
    let has_divisors = has_divisor(body, false);
    if !has_calls && !has_ranges && !has_divisors && !has_index(body, |e| matches!(e, PlaceElem::Index(_))) {
        return Vec::new();
    }
    let cfg = Cfg::new(body);
    let facts = Facts::new(body, &cfg, cx, true);
    // One entry for each checked index that can run, in the order of `for_each_index`.
    let mut proofs = Vec::new();
    {
        let views = if cx.level > 16 { views(body, &cfg, &facts) } else { Vec::new() };
        for_each_index(body, &facts, &|_| true, &mut |at, place, i, state| {
            if !matches!(place.projection[i], PlaceElem::Index(_)) {
                return;
            }
            proofs.push(goal(place, i, &facts, cx).and_then(|(index, goal, _)| {
                let extra = largest(body, &views, index, at);
                let extra = extra.map(|(fact, source)| Step { times: 1, fact, source }).collect();
                let steps = Prover { facts: &facts, state, extra }.prove(&goal)?;
                Some(Proof { goal, steps })
            }));
        });
    }
    let mut ranges = Vec::new();
    if has_ranges {
        for_each_range(body, &facts, &mut |at, goals, state| {
            let prover = Prover { facts: &facts, state, extra: Vec::new() };
            let prove = |goal: Option<Fact>| {
                let goal = goal?;
                Some(Proof { steps: prover.prove(&goal)?, goal })
            };
            if let Some(proofs) = goals.into_iter().map(prove).collect::<Option<Vec<_>>>() {
                ranges.push((at, proofs));
            }
        });
    }
    let mut divisors = Vec::new();
    if has_divisors {
        for_each_division(body, &facts, &mut |at, goals, state| {
            let prover = Prover { facts: &facts, state, extra: Vec::new() };
            divisors.extend(goals.into_iter().find_map(|goal| Some((at, Proof { steps: prover.prove(&goal)?, goal }))));
        });
    }
    let unproven = if has_calls { prove_calls(body, &facts, cx) } else { Vec::new() };
    let mut proofs = proofs.into_iter();
    for (b, block) in body.blocks.iter_mut().enumerate() {
        if facts.at_entry(b).is_none() {
            continue;
        }
        let mut visit = |p: &mut Place| {
            for e in &mut p.projection {
                if let PlaceElem::Index(i) = *e
                    && let Some(proof) = proofs.next().expect("the same places")
                {
                    *e = PlaceElem::IndexUnchecked(i, Why::Proof(body.proofs.len()));
                    body.proofs.push(proof);
                }
            }
        };
        block.statements.iter_mut().for_each(|s| s.kind.for_each_place(&mut visit));
        block.terminator.iter_mut().for_each(|t| t.kind.for_each_place(&mut visit));
    }
    for ((b, at), proofs) in ranges {
        let why = unchecked(&mut body.blocks[b].statements[at].kind).expect("a range or a vector");
        if why.is_none() {
            *why = Some(Why::Proof(body.proofs.len()));
            body.proofs.extend(proofs);
        }
    }
    for ((b, at), proof) in divisors {
        if let StatementKind::Assign(_, Rvalue::BinaryOp { nonzero: why @ None, .. }) = &mut body.blocks[b].statements[at].kind {
            *why = Some(Why::Proof(body.proofs.len()));
            body.proofs.push(proof);
        }
    }
    body.known = Some(facts.known());
    unproven
}

/// Loops with more rounds than this are not unrolled anyway.
const MAX_ROUNDS: usize = 16;

/// A loop where `low` counts up from zero and `high` down until they meet, and `high` is an index
/// that a proof shows to be in an array. So `low` is always less than `rounds`.
pub struct Meeting {
    /// The first block of a round.
    pub body: BasicBlockId,
    pub low: LocalId,
    pub rounds: u64,
}

/// The loops of this kind, where both numbers take their step once in each round. LLVM cannot count
/// their rounds. It only saw that there are few from the checks that a proof takes away.
pub fn meeting_loops(body: &MirBody) -> Vec<Meeting> {
    let step = |s: &Statement| match &s.kind {
        StatementKind::Assign(dst, Rvalue::BinaryOp { op: op @ (BinOp::Add | BinOp::Sub), lhs, rhs, .. })
            if dst.projection.is_empty() && whole_local(lhs) == Some(dst.local) =>
        {
            let one = matches!(rhs, Operand::Const(MirConst::UInt { val: 1, .. } | MirConst::Int { val: 1, .. }));
            one.then_some((dst.local, *op))
        }
        _ => None,
    };
    let goes_down = |s: &Statement| matches!(step(s), Some((_, BinOp::Sub)));
    if body.proofs.is_empty() || !body.blocks.iter().flat_map(|b| &b.statements).any(goes_down) {
        return Vec::new();
    }
    let cfg = Cfg::new(body);
    let (writes, _) = values(body);
    let sets = |s: &Statement, id: LocalId| matches!(&s.kind, StatementKind::Assign(p, _) if p.local == id);
    // Nothing else changes it, such as a call or a pointer.
    let is_plain = |id: LocalId| {
        let all = body.blocks.iter().flat_map(|b| &b.statements).filter(|s| sets(s, id)).count();
        writes[id.0 as usize] == all + usize::from(body.params.contains(&id)) && body.locals[id.0 as usize].ty == Ty::Usize
    };
    let loops = cfg.loops();
    let find = |(header, blocks): &(usize, Vec<usize>)| {
        let header = *header;
        let (inside, outside): (Vec<usize>, Vec<usize>) = cfg.preds[header].iter().partition(|p| blocks.contains(p));
        let (&[back], &[before]) = (inside.as_slice(), outside.as_slice()) else { return None };
        let (flag, low, high) = body.blocks[header].statements.iter().find_map(|s| match &s.kind {
            StatementKind::Assign(flag, Rvalue::BinaryOp { op: BinOp::Lt, lhs, rhs, .. }) => {
                Some((flag.local, whole_local(lhs)?, whole_local(rhs)?))
            }
            _ => None,
        })?;
        let TerminatorKind::SwitchInt { discr, targets, .. } = &body.blocks[header].terminator.as_ref()?.kind else { return None };
        let [(1, first)] = targets.as_slice() else { return None };
        // Where the only change in the loop is.
        let only = |id: LocalId, op: BinOp| {
            let mut all = blocks.iter().flat_map(|b| body.blocks[*b].statements.iter().enumerate().map(move |(i, s)| ((*b, i), s)));
            let (at, s) = all.find(|(_, s)| sets(s, id))?;
            (step(s) == Some((id, op)) && !all.any(|(_, s)| sets(s, id))).then_some(at)
        };
        let (up, down) = (only(low, BinOp::Add)?, only(high, BinOp::Sub)?);
        let start = body.blocks[before].statements.iter().rfind(|s| sets(s, low))?;
        let zero = matches!(
            &start.kind,
            StatementKind::Assign(_, Rvalue::Use(Operand::Const(MirConst::UInt { val: 0, .. } | MirConst::Int { val: 0, .. })))
        );
        let every_round = [first.0 as usize, up.0, down.0].iter().all(|b| cfg.dominates(*b, back));
        if whole_local(discr) != Some(flag) || !zero || !every_round || !is_plain(low) || !is_plain(high) || low == high {
            return None;
        }
        // A step in a loop inside this one can come many times in a round.
        let is_inner = |(other, inside): &(usize, Vec<usize>)| *other != header && blocks.contains(other) && [up.0, down.0].iter().any(|b| inside.contains(b));
        if loops.iter().any(is_inner) {
            return None;
        }
        // An access with `high` before it goes down, in every round.
        let mut len: Option<usize> = None;
        for b in blocks.iter().copied().filter(|b| cfg.dominates(*b, down.0)) {
            let end = if b == down.0 { down.1 } else { body.blocks[b].statements.len() };
            body.blocks[b].statements[..end].iter().for_each(|s| {
                s.kind.each_place(&mut |p| {
                    if let Some(PlaceElem::IndexUnchecked(at, Why::Proof(_))) = p.projection.first()
                        && *at == high
                        && let Ty::Array { len: n, .. } = &body.locals[p.local.0 as usize].ty
                    {
                        len = Some(len.map_or(*n, |len| len.min(*n)));
                    }
                });
            });
        }
        // In round `r` from zero, `r < high - r` and `high < len`.
        let rounds = len?.div_ceil(2);
        (rounds <= MAX_ROUNDS).then_some(Meeting { body: *first, low, rounds: rounds as u64 })
    };
    loops.iter().filter_map(find).collect()
}

/// An access that is in bounds from here on: the container, the index, and the number of elements.
struct Seen {
    container: Place,
    index: Operand,
    width: usize,
}

impl Seen {
    fn new(local: LocalId, projection: &[PlaceElem], index: Operand, width: usize) -> Self {
        let plain = |e: &PlaceElem| match e {
            PlaceElem::IndexUnchecked(i, _) => PlaceElem::Index(*i),
            e => e.clone(),
        };
        let projection = projection.iter().map(plain).collect();
        Self { container: Place { local, projection, ty: Ty::Unit }, index, width }
    }

    fn uses(&self, id: LocalId) -> bool {
        let mut used = whole_local(&self.index) == Some(id);
        self.container.each_local(&mut |l| used |= l == id);
        used
    }

    /// True if the list is in memory that a write to some element may change.
    fn is_inside(&self) -> bool {
        self.container.projection.iter().any(|e| Part::of(e).is_none())
    }

    /// True if `place` is in an element of the list. A write there leaves the list itself as it is.
    fn is_around(&self, place: &Place) -> bool {
        let around = &self.container;
        let plain = Seen::new(place.local, &place.projection, self.index.clone(), 1).container;
        around.local == plain.local && plain.projection.len() > around.projection.len() && plain.projection.starts_with(&around.projection)
    }
}

/// True if `step`, which is not from a nest guard, holds at a point with `state`.
fn holds(step: &Step, facts: &Facts<'_>, state: &State) -> bool {
    match (&step.source, step.fact.terms.as_slice()) {
        (Source::NonNegative, [(t, factor)]) => *factor < 0 && step.fact.max >= 0 && !t.is_signed(),
        (Source::Largest, [(t, factor)]) => {
            *factor > 0 && facts.largest(t).is_some_and(|most| step.fact.max >= i128::from(*factor) * most)
        }
        (Source::Constant, [(Term::Local(l) | Term::Signed(l), factor)]) => {
            facts.locals.constant(*l).is_some_and(|c| i128::from(*factor) * c <= step.fact.max)
        }
        (Source::Sign(steps), [(Term::IsZero(id), 1)]) => {
            let sum = steps.iter().fold(Fact::new([], 0), |sum, s| sum.plus(s.times, &s.fact));
            let has_sign = matches!(sum.terms.as_slice(), [(Term::Signed(of), 1 | -1)] if of == id) && sum.max < 0;
            step.fact.max >= 0 && has_sign && steps.iter().all(|s| s.times >= 1 && holds(s, facts, state))
        }
        (Source::Times(by, fact), _) => {
            state.has(fact) && multiply(fact, *by, &facts.roots, state).as_ref() == Some(&step.fact)
        }
        _ => state.has(&step.fact),
    }
}

/// Why `proof` does not show `goal` at a point with `state`. `at_nest`: whether a fact of a nest
/// guard holds there.
fn wrong(
    proof: &Proof,
    goal: Option<Fact>,
    facts: &Facts<'_>,
    state: &State,
    at_nest: &dyn Fn(&Step) -> bool,
) -> Option<String> {
    if goal.is_none_or(|goal| goal != proof.goal) {
        return Some("is about something else".into());
    }
    let sum = proof.steps.iter().fold(Fact::new([], 0), |sum, s| sum.plus(s.times, &s.fact));
    if sum.terms != proof.goal.terms || sum.max > proof.goal.max || proof.steps.iter().any(|s| s.times < 1) {
        return Some("has steps that do not add up".into());
    }
    let is_true = |s: &Step| if matches!(s.source, Source::Nest(_)) { at_nest(s) } else { holds(s, facts, state) };
    let step = proof.steps.iter().find(|s| !is_true(s))?;
    Some(format!("relies on `{}`, which does not hold here", step.fact))
}

/// Accesses that are not checked although nothing shows that they are in bounds, and calls that
/// nothing shows to have what the callee requires. Adds to `around` what holds around the kernels
/// in `functions` that rely on it.
pub fn check(body: &MirBody, functions: &[MirFn], cx: Cx<'_>, around: &mut Around) -> Vec<(BasicBlockId, String)> {
    let mut errors = check_same_index(body, cx);
    if body.is_finished {
        return errors;
    }
    let has_calls = has_required(body, cx);
    let has_ranges = has_range(body, |why| matches!(why, Some(Why::Proof(_))));
    let relies = |k: usize| !functions[k].body.given.is_empty();
    let has_kernels = starts(body, cx.tables).any(|(_, k)| relies(k));
    let has_indices = has_index(body, |e| matches!(e, PlaceElem::IndexUnchecked(_, Why::Proof(_))));
    let has_divisors = has_divisor(body, true);
    if !has_calls && !has_ranges && !has_kernels && !has_indices && !has_divisors {
        return errors;
    }
    let cfg = Cfg::new(body);
    let facts = Facts::new(body, &cfg, cx, false);
    look_around(body, &facts, &|k| &functions[k].body, &relies, around);
    let views = views(body, &cfg, &facts);
    for_each_index(body, &facts, &|_| true, &mut |at, place, i, state| {
        let PlaceElem::IndexUnchecked(index, Why::Proof(id)) = place.projection[i] else {
            return;
        };
        let at_nest = |step: &Step| largest(body, &views, index, at).any(|f| f == (step.fact.clone(), step.source.clone()));
        let error = match body.proofs.get(id) {
            Some(proof) => wrong(proof, goal(place, i, &facts, cx).map(|g| g.1), &facts, state, &at_nest),
            None => Some("does not exist".into()),
        };
        if let Some(e) = error {
            errors.push((BasicBlockId(at.0 as u32), format!("index _{}: proof {id} {e}", index.0)));
        }
    });
    if has_ranges {
        for_each_range(body, &facts, &mut |(b, at), goals, state| {
            let Some(Some(Why::Proof(first))) = why_unchecked(&body.blocks[b].statements[at].kind) else { return };
            for (id, goal) in (first..).zip(goals) {
                let error = match body.proofs.get(id) {
                    Some(proof) => wrong(proof, goal, &facts, state, &|_| false),
                    None => Some("does not exist".into()),
                };
                if let Some(e) = error {
                    errors.push((BasicBlockId(b as u32), format!("range: proof {id} {e}")));
                }
            }
        });
    }
    if has_divisors {
        for_each_division(body, &facts, &mut |(b, at), goals, state| {
            let Some(Why::Proof(id)) = why_nonzero(&body.blocks[b].statements[at].kind) else { return };
            let error = match body.proofs.get(id) {
                Some(proof) => wrong(proof, goals.into_iter().find(|goal| *goal == proof.goal), &facts, state, &|_| false),
                None => Some("does not exist".into()),
            };
            if let Some(e) = error {
                errors.push((BasicBlockId(b as u32), format!("divisor: proof {id} {e}")));
            }
        });
    }
    if has_calls {
        let mut used = 0;
        let mut last = None;
        for_each_call(body, &facts, cx, &mut |b, _, requires, goals, state| {
            let block = BasicBlockId(b as u32);
            if last.replace(b) != Some(b) {
                used = 0;
            }
            let proofs = body.calls.iter().find(|(at, _)| *at == block).map_or(&[][..], |(_, p)| p);
            for goal in goals {
                let error = match proofs.get(used) {
                    Some(proof) => wrong(proof, goal, &facts, state, &|_| false),
                    None => Some("does not exist".into()),
                };
                if let Some(e) = error {
                    errors.push((block, format!("the callee requires `{}`: the proof {e}", requires.text)));
                }
                used += 1;
            }
        });
    }
    errors
}

/// The part of `check` for `Why::SameIndex`.
fn check_same_index(body: &MirBody, cx: Cx<'_>) -> Vec<(BasicBlockId, String)> {
    let mut errors = Vec::new();
    let locals = super::facts::Locals::new(body, cx);
    for (b, block) in body.blocks.iter().enumerate() {
        let mut seen: Vec<Seen> = Vec::new();
        let mut access = |seen: &mut Vec<Seen>, (new, why): (Seen, Option<Why>)| {
            let covers = |s: &Seen| s.container == new.container && s.index == new.index && s.width >= new.width;
            if why == Some(Why::SameIndex) && !seen.iter().any(covers) {
                errors.push((BasicBlockId(b as u32), "no access to the same index before this one".into()));
            }
            seen.push(new);
        };
        let find = |p: &Place, out: &mut Vec<(Seen, Option<Why>)>| {
            for (i, e) in p.projection.iter().enumerate() {
                let (index, why) = match e {
                    PlaceElem::Index(i) => (*i, None),
                    PlaceElem::IndexUnchecked(i, why) => (*i, Some(*why)),
                    _ => continue,
                };
                let index = Operand::Copy(Place::from_local(index, body.locals[index.0 as usize].ty.clone()));
                out.push((Seen::new(p.local, &p.projection[..i], index, 1), why));
            }
        };
        for s in &block.statements {
            let mut accesses = Vec::new();
            s.kind.each_place(&mut |p| find(p, &mut accesses));
            match &s.kind {
                StatementKind::Assign(_, Rvalue::SimdLoad { src: MirSliceBase::Place(p), idx, unchecked, len, .. })
                | StatementKind::SimdStore { dst: p, idx, unchecked, len, .. } => {
                    accesses.push((Seen::new(p.local, &p.projection, idx.clone(), *len), *unchecked));
                }
                _ => {}
            }
            accesses.into_iter().for_each(|a| access(&mut seen, a));
            locals.statement_changes(&s.kind, &mut |change| match change {
                Change::Local(id) => seen.retain(|s| !s.uses(id)),
                Change::Field(Container { local, .. }) | Change::Scalars(local) => {
                    seen.retain(|s| s.container.local != local);
                }
            });
            if let StatementKind::Assign(dst, _) = &s.kind
                && !dst.projection.is_empty()
                && !dst.ty.is_int()
                && !matches!(dst.ty, Ty::F64 | Ty::F32 | Ty::Bool | Ty::Char)
            {
                seen.retain(|s| !s.is_inside() || s.is_around(dst));
            }
        }
        if let Some(t) = &block.terminator {
            let mut accesses = Vec::new();
            t.kind.each_place(&mut |p| find(p, &mut accesses));
            accesses.into_iter().for_each(|a| access(&mut seen, a));
        }
    }
    errors
}
