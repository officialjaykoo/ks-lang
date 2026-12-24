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

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use ks_sema::{Builtin, HirFact, HirTerm, LangItem, LenEffect, Ty, TyTables};
use ks_syntax::{BinOp, ParamConv, UnaryOp};

use super::bounds::{divisor, divisor_goals, goal, has_len, not_zero, range_goals, Prover};
use super::cfg::Cfg;
use super::soa::type_after;
use super::{par, Cx};
use crate::ir::*;

type Terms = Vec<(Term, i64)>;

/// What the analysis of one body may cost, about one for each fact that it looks at. The largest
/// functions of the benches and examples need less than a tenth. With more, products are not
/// followed, and with more again, nothing is known.
const MAX_WORK: usize = 4_000_000;
/// How many facts are kept at one point, and how many of them may be other than `is_simple`.
const MAX_FACTS: usize = 512;
const MAX_OTHERS: usize = 64;
/// How many facts depend on a flag, not counting what its condition says itself.
const MAX_WHEN: usize = 256;

/// True for `a - b <= c`, `a <= c` and `-b <= c` about numbers that are not products. `Prover::chain`
/// finds all that follows from these.
pub(super) fn is_simple(terms: &[(Term, i64)]) -> bool {
    let is_product = |t: &Term| matches!(t, Term::Product(..));
    match terms {
        [(t, 1 | -1)] => !is_product(t),
        [(t, a), (u, b)] => a.abs() == 1 && a + b == 0 && !is_product(t) && !is_product(u),
        _ => false,
    }
}

/// More sums than this are not worth it when a variable changes.
const MAX_SUMS: usize = 16;

/// Facts with more terms than this are not looked for where ways through the body meet.
const MAX_MERGED_TERMS: usize = 3;
/// Facts with larger factors are not kept: nothing indexes with them.
const MAX_FACTOR: i64 = 1 << 20;
/// Products follow a variable that takes steps up to this one.
const MAX_STEP: i128 = 1 << 20;

/// The sum of `a` and `b`, each as often as it takes for the term with these factors to go away.
/// One factor is above zero and the other one below.
fn cancel(a: &Step, fa: i64, b: &Step, fb: i64) -> Option<(Fact, [Step; 2])> {
    let (mut gcd, mut rest) = (fa.abs(), fb.abs());
    while rest != 0 {
        (gcd, rest) = (rest, gcd % rest);
    }
    let times = |s: &Step, by: i64| Step { times: s.times * by, ..s.clone() };
    let (a, b) = (times(a, fb.abs() / gcd), times(b, fa.abs() / gcd));
    let sum = Fact::new([], 0).plus(a.times, &a.fact).plus(b.times, &b.fact);
    sum.terms.iter().all(|(_, f)| f.abs() <= MAX_FACTOR).then_some((sum, [a, b]))
}

/// What stands for each local in a product, see `Facts::find_roots`. Others stand for themselves.
#[derive(Debug, Default, Clone)]
pub(super) struct Roots {
    of: Vec<LocalId>,
    /// The locals with a signed type. A product has one only if it is not below zero.
    signed: Vec<bool>,
}

impl Roots {
    /// True if there are no products to follow.
    pub(super) fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// The value of a factor.
    pub(super) fn term(&self, id: LocalId) -> Term {
        if self.signed.get(id.0 as usize) == Some(&true) { Term::Signed(id) } else { Term::Local(id) }
    }
}

fn product(a: LocalId, b: LocalId, roots: &Roots) -> Term {
    let [a, b] = [a, b].map(|id| roots.of.get(id.0 as usize).copied().unwrap_or(id));
    Term::Product(a.min(b), a.max(b))
}

/// `fact` multiplied with `by`, which is not below zero. Only for facts about locals.
pub(super) fn times(fact: &Fact, by: LocalId, roots: &Roots, state: &State) -> Option<Fact> {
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

/// Where a fact in `State::when` comes from.
#[derive(Debug, Clone)]
enum Because {
    /// The local is the comparison that says so, together with these steps.
    Flag(Vec<Step>),
    Known(Source),
}

/// What holds at one point.
#[derive(Debug, Default, Clone)]
pub struct State {
    /// The largest value that these terms add up to. The states of a body share the terms.
    facts: BTreeMap<Arc<Terms>, (i128, Source)>,
    /// Facts that hold if a `bool` local has a value.
    when: BTreeMap<(LocalId, bool, Arc<Terms>), (i128, Because)>,
    /// `bool` locals with a known value.
    known: BTreeMap<LocalId, bool>,
    /// Numbers that are a sum or a difference which may have wrapped.
    open: BTreeMap<Term, Open>,
}

/// `a + b`, or `a - b` if `minus`.
#[derive(Debug, Clone, PartialEq)]
struct Open {
    a: Sum,
    b: Sum,
    minus: bool,
}

impl Open {
    /// What holds about `x`, which is this: always, and only if it did not wrap.
    fn facts(&self, x: &Term) -> (Fact, Fact) {
        let Self { a, b, minus } = self;
        let b_terms = b.0.iter().map(|t| (t.clone(), if *minus { 1 } else { -1 }));
        // `x <= a + b` or `x <= a - b`
        let upper = at_most(&(Some(x.clone()), 0), a, if *minus { -b.1 } else { b.1 }).plus(1, &Fact::new(b_terms, 0));
        let lower = Fact::new(upper.terms.iter().map(|(t, factor)| (t.clone(), -factor)), -upper.max);
        if *minus { (lower, upper) } else { (upper, lower) }
    }

    fn affected(&self, change: &Change) -> bool {
        [&self.a.0, &self.b.0].into_iter().flatten().any(|t| change.affects(t))
    }
}

impl State {
    pub fn facts(&self) -> impl Iterator<Item = (Fact, &Source)> {
        self.facts.iter().map(|(terms, (max, source))| (Fact { terms: terms.to_vec(), max: *max }, source))
    }

    /// The facts that hold if a `bool` local has a value.
    pub fn conditional(&self) -> impl Iterator<Item = (LocalId, bool, Fact)> {
        self.when.iter().map(|((flag, value, terms), (max, _))| (*flag, *value, Fact { terms: terms.to_vec(), max: *max }))
    }

    /// True if `fact`, or a stronger one, is known.
    pub fn has(&self, fact: &Fact) -> bool {
        self.facts.get(&fact.terms).is_some_and(|(max, _)| *max <= fact.max)
    }

    pub(super) fn get(&self, terms: &Terms) -> Option<(i128, &Source)> {
        self.facts.get(terms).map(|(max, source)| (*max, source))
    }

    pub(super) fn all(&self) -> impl Iterator<Item = (&Terms, i128, &Source)> {
        self.facts.iter().map(|(terms, (max, source))| (&**terms, *max, source))
    }

    pub(super) fn simple(&self) -> impl Iterator<Item = (&Terms, i128, &Source)> {
        self.facts.iter().filter(|(terms, _)| is_simple(terms)).map(|(terms, (max, source))| (&**terms, *max, source))
    }

    /// True if there are facts other than the simple ones.
    pub(super) fn has_others(&self) -> bool {
        self.facts.keys().any(|terms| !is_simple(terms))
    }

    pub(super) fn size(&self) -> usize {
        1 + self.facts.len() + self.when.len()
    }

    /// Whether there is place for a fact about `terms`, which is not here yet. The others never take
    /// it away from the simple ones.
    fn has_room(&self, terms: &Terms) -> bool {
        self.facts.len() < MAX_FACTS && (is_simple(terms) || self.facts.keys().filter(|t| !is_simple(t)).count() < MAX_OTHERS)
    }

    /// The facts that mention `t`, with its factor in them.
    pub(super) fn about<'a>(&'a self, t: &'a Term) -> impl Iterator<Item = (&'a Terms, i128, &'a Source, i64)> + 'a {
        self.facts.iter().filter_map(move |(terms, (max, source))| {
            let (_, factor) = terms.iter().find(|(u, _)| u == t)?;
            Some((&**terms, *max, source, *factor))
        })
    }

    fn learn(&mut self, fact: Fact, source: Source) {
        // True of all numbers that are not below zero.
        if fact.max >= 0 && fact.terms.iter().all(|(t, factor)| *factor < 0 && !t.is_signed()) {
            return;
        }
        let old = self.facts.get(&fact.terms);
        if old.map_or_else(|| self.has_room(&fact.terms), |(max, _)| fact.max < *max) {
            self.facts.insert(Arc::new(fact.terms), (fact.max, source));
        }
    }

    /// `t` got the value that it had plus `by`, or minus it if `minus`, and nothing else changed.
    /// Without `exact` the result may have wrapped, and is then smaller, or larger for a minus.
    fn moved(&self, t: &Term, by: &Sum, minus: bool, exact: bool) -> Vec<(Fact, Source)> {
        let sign = if minus { -1 } else { 1 };
        let old = Fact::new([(t.clone(), 1)].into_iter().chain(by.0.clone().map(|b| (b, -sign))), 0);
        let not_below_zero = vec![(t.clone(), -1)];
        self.about(t)
            .chain((!t.is_signed()).then_some((&not_below_zero, 0, &Source::NonNegative, -1)))
            .filter(|(.., factor)| exact || (*factor > 0) != minus)
            .map(|(terms, max, source, factor)| {
                let fact = Fact { terms: terms.clone(), max };
                let rest = fact.plus(-factor, &Fact::new([(t.clone(), 1)], 0));
                let mut now = rest.plus(factor, &old);
                now.max += i128::from(factor * sign) * by.1;
                (now, source.clone())
            })
            .collect()
    }

    /// What is left of the facts about products with `x` after it stepped up by `by`, without
    /// overflow, and nothing else changed.
    fn moved_products(&self, x: LocalId, by: i64, roots: &Roots) -> Vec<Fact> {
        let with = |t: &Term| match t {
            Term::Product(a, b) if (*a == x) != (*b == x) => Some(if *a == x { *b } else { *a }),
            _ => None,
        };
        let squared = Term::Product(x, x);
        let facts = self.facts().map(|(fact, _)| fact).filter(|f| f.terms.iter().any(|(t, _)| with(t).is_some()));
        let facts = facts.filter(|f| !f.terms.iter().any(|(t, _)| *t == squared));
        let moved = facts.map(|fact| {
            // `x * y` was `x * y - by * y`, and `x` was `x - by`.
            let mut now = fact.clone();
            for (t, factor) in &fact.terms {
                if let Some(y) = with(t) {
                    now = now.plus(-factor * by, &Fact::new([(roots.term(y), 1)], 0));
                } else if *t == Term::Local(x) {
                    now.max += i128::from(factor * by);
                }
            }
            now
        });
        moved.filter(|f| f.terms.iter().all(|(_, factor)| factor.abs() <= MAX_FACTOR)).collect()
    }

    /// Learns what the facts about `x` say about its products, before `x` is forgotten.
    fn learn_products(&mut self, x: LocalId, roots: &Roots) {
        let all = self.facts.keys().chain(self.when.keys().map(|(_, _, terms)| terms));
        let products: BTreeSet<LocalId> = (all.flat_map(|terms| terms.iter()))
            .filter_map(|(t, _)| match t {
                Term::Product(a, b) if *a == x && *b != x => Some(*b),
                Term::Product(a, b) if *b == x && *a != x => Some(*a),
                _ => None,
            })
            .collect();
        if products.is_empty() {
            return;
        }
        let is_short = |(terms, ..): &(&Terms, i128, &Source, i64)| terms.len() <= 2;
        let about: Vec<Fact> = (self.about(&roots.term(x)).filter(is_short))
            .map(|(terms, max, ..)| Fact { terms: terms.clone(), max })
            .take(MAX_SUMS)
            .collect();
        for (by, fact) in products.iter().flat_map(|by| about.iter().map(move |f| (*by, f))) {
            if let Some(product) = times(fact, by, roots, self) {
                let step = Step { times: 1, fact: product.clone(), source: Source::Times(by, Box::new(fact.clone())) };
                self.learn(product, Source::Sum([step].into()));
            }
        }
        let has = |terms: &Terms| terms.len() <= 2 && terms.iter().any(|(t, _)| *t == roots.term(x));
        let maybe: Vec<_> = (self.when.iter().filter(|((.., terms), _)| has(terms)).take(MAX_SUMS))
            .map(|((flag, value, terms), (max, _))| (*flag, *value, Fact { terms: terms.to_vec(), max: *max }))
            .collect();
        for (by, (flag, value, fact)) in products.iter().flat_map(|by| maybe.iter().map(move |m| (*by, m))) {
            let Some(product) = times(fact, by, roots, self) else { continue };
            let step = Step { times: 1, fact: product.clone(), source: Source::Times(by, Box::new(fact.clone())) };
            let key = (*flag, *value, Arc::new(product.terms));
            if !key.2.is_empty() && self.when.get(&key).map_or(self.when.len() < MAX_WHEN, |(max, _)| product.max < *max) {
                self.when.insert(key, (product.max, Because::Known(Source::Sum([step].into()))));
            }
        }
    }

    fn forget(&mut self, change: &Change, roots: &Roots) {
        // Most locals are in no fact.
        let is_there = |terms: &Terms| terms.iter().any(|(t, _)| change.affects(t));
        if !self.facts.keys().chain(self.when.keys().map(|(_, _, terms)| terms)).any(|terms| is_there(terms)) {
            self.open.retain(|x, open| !change.affects(x) && !open.affected(change));
            self.when.retain(|(flag, ..), _| !change.is_local(*flag));
            self.known.retain(|flag, _| !change.is_local(*flag));
            return;
        }
        if let Change::Local(id) = change {
            self.learn_products(*id, roots);
        }
        self.open.retain(|x, open| !change.affects(x) && !open.affected(change));
        let affected = self.facts.keys().flat_map(|terms| terms.iter()).map(|(t, _)| t).filter(|t| change.affects(t));
        let mut gone: Vec<Term> = affected.cloned().collect();
        gone.sort_unstable();
        gone.dedup();
        self.when.retain(|(flag, ..), _| !change.is_local(*flag));
        for t in gone {
            let factor = |terms: &Terms| terms.iter().find(|(u, _)| *u == t).map_or(0, |(_, f)| *f);
            let with: Vec<Arc<Terms>> = self.facts.keys().filter(|terms| factor(terms) != 0).cloned().collect();
            // `a <= t` and `t <= b` still say `a <= b`.
            let (mut above, mut below) = (Vec::new(), Vec::new());
            for terms in with {
                let (max, source) = self.facts.remove(&terms).expect("a fact from the map");
                let side = if factor(&terms) > 0 { &mut above } else { &mut below };
                side.push(Step { times: 1, fact: Fact { terms: terms.to_vec(), max }, source });
            }
            if !t.is_signed() {
                let fact = Fact::new([(t.clone(), -1)], 0);
                below.push(Step { times: 1, fact, source: Source::NonNegative });
            }
            let mut conditional = Vec::new();
            for ((flag, value, terms), (max, from)) in &self.when {
                let others = match factor(terms) {
                    0 => continue,
                    f if f > 0 => &below,
                    _ => &above,
                };
                if others.len() > MAX_SUMS / 2 {
                    continue;
                }
                let source = match from {
                    Because::Known(source) => source.clone(),
                    Because::Flag(_) => Source::Constant,
                };
                let this = Step { times: 1, fact: Fact { terms: terms.to_vec(), max: *max }, source };
                for o in others {
                    let Some((sum, [this, o])) = cancel(&this, factor(terms), o, factor(&o.fact.terms)) else {
                        continue;
                    };
                    let from = match from {
                        // What the flag says is in the sum once.
                        Because::Flag(_) if this.times != 1 => continue,
                        Because::Flag(steps) => Because::Flag(steps.iter().chain([&o]).cloned().collect()),
                        Because::Known(_) => Because::Known(Source::Sum([this, o].into())),
                    };
                    if !sum.terms.is_empty() {
                        conditional.push(((*flag, *value, Arc::new(sum.terms)), (sum.max, from)));
                    }
                }
            }
            for (key, new) in conditional {
                if self.when.get(&key).map_or(self.when.len() < MAX_WHEN, |old| new.0 < old.0) {
                    self.when.insert(key, new);
                }
            }
            // With many facts, only sums about two others. What says how long a list is after two loops
            // has three terms, so there are more of those with products.
            let pairs = above.len() * below.len();
            let few = pairs <= MAX_SUMS;
            let is_product = |s: &Step| matches!(s.fact.terms[0].0, Term::Product(..));
            for a in &above {
                for b in &below {
                    let most = if pairs <= 8 * MAX_SUMS && (is_product(a) || is_product(b)) { 6 } else { 4 };
                    if !few && a.fact.terms.len() + b.fact.terms.len() > most {
                        continue;
                    }
                    if let Some((sum, steps)) = cancel(a, factor(&a.fact.terms), b, factor(&b.fact.terms)) {
                        self.learn(sum, Source::Sum(steps.into()));
                    }
                }
            }
        }
        self.when.retain(|(_, _, terms), _| !terms.iter().any(|(t, _)| change.affects(t)));
        self.known.retain(|flag, _| !change.is_local(*flag));
    }

    /// `flag` turned out to be `value`.
    fn decide(&mut self, flag: LocalId, value: bool, source: Source) {
        let implied: Vec<(Fact, Because)> = (self.when.iter())
            .filter(|((f, v, _), _)| *f == flag && *v == value)
            .map(|((_, _, terms), (max, from))| (Fact { terms: terms.to_vec(), max: *max }, from.clone()))
            .collect();
        for (fact, from) in implied {
            let source = match from {
                Because::Known(source) => source,
                Because::Flag(steps) if steps.is_empty() => source.clone(),
                Because::Flag(mut steps) => {
                    let said = steps.iter().fold(fact.clone(), |f, s| f.plus(-s.times, &s.fact));
                    steps.insert(0, Step { times: 1, fact: said, source: source.clone() });
                    Source::Sum(steps.into())
                }
            };
            self.learn(fact, source);
        }
        self.known.insert(flag, value);
    }

    /// Forgets the locals that are not `live`. What two others have to do with one of them stays.
    fn keep_live(&mut self, live: &LocalSet, roots: &Roots) {
        self.known.retain(|flag, _| live.contains(*flag));
        self.when.retain(|(flag, ..), _| live.contains(*flag));
        let terms = self.facts.keys().chain(self.when.keys().map(|(_, _, terms)| terms));
        let is_live = |t: &Term| t.roots().iter().all(|id| live.contains(*id));
        self.open.retain(|x, open| is_live(x) && [&open.a.0, &open.b.0].into_iter().flatten().all(is_live));
        let mut dead: Vec<LocalId> = terms.flat_map(|terms| terms.iter()).flat_map(|(t, _)| t.roots()).filter(|id| !live.contains(*id)).collect();
        dead.sort_unstable();
        dead.dedup();
        dead.into_iter().for_each(|id| self.forget(&Change::Local(id), roots));
    }

    /// What holds after any one of `states`.
    pub fn join(states: &[Arc<State>]) -> Arc<State> {
        let [first, rest @ ..] = states else {
            return Arc::default();
        };
        if rest.is_empty() {
            return first.clone();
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
            if rest.iter().all(|s| s.known.get(flag) == Some(value)) {
                out.known.insert(*flag, *value);
            }
        }
        out.open = first.open.clone();
        out.open.retain(|x, open| rest.iter().all(|s| s.open.get(x) == Some(open)));
        // Where the flag has the other value, everything holds "if it has this one".
        let mut maybe: BTreeSet<(LocalId, bool, Arc<Terms>)> =
            states.iter().flat_map(|s| s.when.keys().cloned()).collect();
        for (flag, value) in states.iter().flat_map(|s| &s.known) {
            if let Some(other) = states.iter().find(|o| o.known.get(flag) != Some(value)) {
                maybe.extend(other.facts.keys().map(|terms| (*flag, !value, terms.clone())));
            }
        }
        for key in maybe {
            let (flag, value, terms) = &key;
            let mut weakest: Option<(i128, Because)> = None;
            let holds = states.iter().filter(|s| s.known.get(flag) != Some(&!value)).all(|s| {
                let v = match (s.when.get(&key), s.facts.get(terms)) {
                    (Some(v), fact) if fact.is_none_or(|(max, _)| v.0 < *max) => v.clone(),
                    (_, Some((max, source))) => (*max, Because::Known(source.clone())),
                    (_, None) => return false,
                };
                if weakest.as_ref().is_none_or(|w| v.0 > w.0) {
                    weakest = Some(v);
                }
                true
            });
            let always = out.facts.get(terms).map(|(max, _)| *max);
            if holds && out.when.len() < MAX_WHEN && let Some(v) = weakest.filter(|v| always.is_none_or(|max| v.0 < max)) {
                out.when.insert(key, v);
            }
        }
        Arc::new(out)
    }

    /// True if everything that `other` says holds here.
    fn implies(&self, other: &State) -> bool {
        let known = |terms: &Terms, most: i128| self.facts.get(terms).is_some_and(|(max, _)| *max <= most);
        other.facts.iter().all(|(terms, (max, _))| known(terms, *max))
            && other.known.iter().all(|(flag, value)| self.known.get(flag) == Some(value))
            && other.open.iter().all(|(x, open)| self.open.get(x) == Some(open))
            && other.when.iter().all(|(key, (max, _))| {
                self.known.get(&key.0) == Some(&!key.1)
                    || self.when.get(key).is_some_and(|(have, _)| have <= max)
                    || known(&key.2, *max)
            })
    }

    /// Weakens what a loop with these `steps`, up (`true`) or down, cannot keep: it would only get
    /// weaker round by round. What still holds then comes back in the last sweep of `Facts::solve`.
    /// A fact with a number that steps the other way can hold in every round, as `i < len` does when
    /// each round pushes.
    fn loosen(&mut self, steps: &[(Term, bool)], rings: &[Term]) {
        self.facts.retain(|terms, (max, _)| {
            let is = |t: &Term, u: &Term| match (t, u) {
                (Term::Product(a, b), Term::Local(id)) => a == id || b == id,
                _ => t == u,
            };
            let has = |raises: bool| terms.iter().any(|(t, factor)| steps.iter().any(|(u, up)| is(t, u) && ((*factor > 0) == *up) == raises));
            if !has(true) || has(false) {
                return true;
            }
            if terms.len() > 1 {
                // A number that goes back to the start may stay below the end, as in a ring.
                let is_ring = terms.iter().any(|(t, _)| rings.contains(t));
                *max = (*max).max(if is_ring { -1 } else { 0 });
            }
            terms.len() > 1 || (terms[0].1 < 0 && *max >= 0)
        });
    }

    /// Takes away from `self` what `new` does not say. True if anything changed. With `strict`, a
    /// fact that gets weaker goes, unless it still says that something is at most something else.
    fn shrink(&mut self, new: &State, strict: bool) -> bool {
        let size = |s: &Self| (s.facts.len(), s.when.len(), s.known.len(), s.open.len());
        let before = size(self);
        let mut weaker = false;
        let mut keep = |max: &mut i128, now: Option<i128>| match now {
            Some(now) if now > *max => {
                let limit = [-1, 0].into_iter().find(|m| now <= *m);
                *max = if strict { limit.unwrap_or(now) } else { now };
                weaker = true;
                !strict || limit.is_some()
            }
            now => now.is_some(),
        };
        self.facts.retain(|k, (max, _)| keep(max, new.facts.get(k).map(|v| v.0)));
        self.when.retain(|k, (max, _)| {
            let both = [new.when.get(k).map(|v| v.0), new.facts.get(&k.2).map(|v| v.0)];
            keep(max, both.into_iter().flatten().min())
        });
        self.known.retain(|k, v| new.known.get(k) == Some(v));
        self.open.retain(|x, open| new.open.get(x) == Some(open));
        weaker || before != size(self)
    }
}

/// Some of the locals of a body.
#[derive(Clone)]
struct LocalSet(Vec<u64>);

impl LocalSet {
    fn new(body: &MirBody) -> Self {
        Self(vec![0; body.locals.len().div_ceil(64)])
    }

    fn contains(&self, id: LocalId) -> bool {
        self.0[id.0 as usize / 64] >> (id.0 % 64) & 1 != 0
    }

    fn insert(&mut self, id: LocalId) {
        self.0[id.0 as usize / 64] |= 1 << (id.0 % 64);
    }

    /// Adds those of `other` that are not in `without`. True if any was missing.
    fn add(&mut self, other: &LocalSet, without: &LocalSet) -> bool {
        let mut changed = false;
        for ((have, more), without) in self.0.iter_mut().zip(&other.0).zip(&without.0) {
            let new = *have | (more & !without);
            changed |= new != *have;
            *have = new;
        }
        changed
    }
}

/// Something that got a new value.
#[derive(Debug, Clone)]
pub enum Change {
    /// The local, and everything in it.
    Local(LocalId),
    /// A field, which may be a list or have one in it.
    Field(Container),
    /// A number somewhere in the local. No length changed.
    Scalars(LocalId),
}

impl Change {
    pub fn is_local(&self, id: LocalId) -> bool {
        matches!(self, Change::Local(l) if *l == id)
    }

    fn affects(&self, term: &Term) -> bool {
        match term {
            Term::Product(a, b) => self.is_local(*a) || self.is_local(*b),
            Term::Local(id) | Term::Signed(id) | Term::IsZero(id) => self.is_local(*id),
            Term::Len(c) => self.resizes(c),
            Term::Field(c) => self.resizes(c) || matches!(self, Change::Scalars(l) if *l == c.local),
        }
    }

    /// True if the length of `c` may be another one now.
    pub fn resizes(&self, c: &Container) -> bool {
        match self {
            Change::Local(id) => c.local == *id,
            Change::Field(f) => f.local == c.local && f.fields.iter().zip(&c.fields).all(|(a, b)| a == b),
            Change::Scalars(_) => false,
        }
    }
}

/// What does not depend on the point in the body: which locals can be followed, and what a
/// statement changes.
pub struct Locals<'a> {
    cx: Cx<'a>,
    /// `usize` or `u64`.
    is_usize: Vec<bool>,
    /// The smallest and the largest number in the local, if it is one that can be followed.
    ranges: Vec<Option<(i128, i128)>>,
    is_scalar: Vec<bool>,
    /// Something else may write the local through a pointer at any time, so nothing is known.
    shared: Vec<bool>,
    /// The locals that are another name of a place.
    names: Vec<(LocalId, Place)>,
    /// The pointers that only a `par for` gets, and what they point to.
    captured: BTreeMap<LocalId, Place>,
    /// The value of the locals that always hold the same one.
    constants: Vec<Option<i128>>,
}

/// The pointers to variables that a `par for` captures, if nothing else reads them.
fn captured(body: &MirBody) -> BTreeMap<LocalId, Place> {
    let mut found = BTreeMap::new();
    for s in body.blocks.iter().flat_map(|b| &b.statements) {
        if let StatementKind::Assign(dst, Rvalue::Ref { place, .. }) = &s.kind
            && matches!(dst.ty, Ty::CapturePtr { mutable: true, .. })
            && dst.projection.is_empty()
        {
            found.insert(dst.local, (place.clone(), 0));
        }
    }
    if found.is_empty() {
        return BTreeMap::new();
    }
    // The assignment is one, and each capture is one more and takes one away.
    let mut count = |p: &Place, by: i32| p.each_local(&mut |id| found.get_mut(&id).into_iter().for_each(|(_, n)| *n += by));
    for b in &body.blocks {
        b.statements.iter().for_each(|s| s.kind.each_place(&mut |p| count(p, 1)));
        let Some(t) = &b.terminator else { continue };
        t.kind.each_place(&mut |p| count(p, 1));
        if let TerminatorKind::Call { callee: MirCallee::ParFor { env_fields, .. }, .. } = &t.kind {
            for op in env_fields {
                if let Operand::Copy(p) | Operand::Move(p) = op {
                    count(p, -1);
                }
            }
        }
    }
    found.into_iter().filter(|(_, (_, n))| *n == 1).map(|(id, (place, _))| (id, place)).collect()
}

/// The smallest and the largest number of a type that facts can be about.
fn range(ty: &Ty) -> Option<(i128, i128)> {
    let bits = ty.int_bits().filter(|bits| ty.is_int() && *bits <= 64)?;
    Some(if ty.is_signed_int() { (-(1 << (bits - 1)), (1 << (bits - 1)) - 1) } else { (0, (1 << bits) - 1) })
}

/// The value of a number that can be followed.
fn constant(c: &MirConst) -> Option<i128> {
    let (val, ty) = match c {
        MirConst::UInt { val, ty } => (i128::try_from(*val).ok()?, ty),
        MirConst::Int { val, ty } => (*val, ty),
        _ => return None,
    };
    let (low, high) = range(ty)?;
    (low..=high).contains(&val).then_some(val)
}

fn is_scalar(ty: &Ty) -> bool {
    ty.is_int() || matches!(ty, Ty::Bool | Ty::Char | Ty::F64 | Ty::F32)
}

fn is_index(e: &PlaceElem) -> bool {
    matches!(e, PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..))
}

/// False if `a` and `b` are different fields of something.
fn may_overlap(a: &[PlaceElem], b: &[PlaceElem]) -> bool {
    for (a, b) in a.iter().zip(b) {
        match (a, b) {
            (PlaceElem::Field(a), PlaceElem::Field(b)) if a != b => return false,
            _ if a == b || (is_index(a) && is_index(b)) => {}
            _ => return true,
        }
    }
    true
}

/// The container that `local` with this projection is, if its length can be followed.
pub fn container(local: LocalId, projection: &[PlaceElem]) -> Option<Container> {
    // What a closure captured counts as a field of what it gets.
    let is_capture = |(i, e): &(usize, &PlaceElem)| *i > 0 && **e == PlaceElem::DerefCapture;
    let field = |(_, e): (usize, &PlaceElem)| match e {
        PlaceElem::Field(f) => Some(*f),
        _ => None,
    };
    let fields = projection.iter().enumerate().filter(|e| !is_capture(e)).map(field);
    Some(Container { local, fields: fields.collect::<Option<_>>()? })
}

impl<'a> Locals<'a> {
    pub fn new(body: &MirBody, cx: Cx<'a>) -> Self {
        let mut shared = vec![false; body.locals.len()];
        let mut names = Vec::new();
        let captured = captured(body);
        for s in body.blocks.iter().flat_map(|b| &b.statements) {
            match &s.kind {
                StatementKind::Assign(dst, Rvalue::Ref { place, .. })
                    if !place.projection.iter().any(is_index)
                        && !matches!(dst.ty, Ty::CapturePtr { mutable: false, .. })
                        && !captured.contains_key(&dst.local) =>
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
        let constants = par::constants(body).into_iter().map(|c| constant(&c?));
        Self {
            cx,
            is_usize: body.locals.iter().map(|l| matches!(l.ty, Ty::Usize | Ty::U64)).collect(),
            ranges: body.locals.iter().map(|l| range(&l.ty)).collect(),
            is_scalar: body.locals.iter().map(|l| is_scalar(&l.ty)).collect(),
            shared,
            names,
            captured,
            constants: constants.collect(),
        }
    }

    pub(super) fn tables(&self) -> TyTables<'a> {
        self.cx.tables
    }

    pub fn is_shared(&self, id: LocalId) -> bool {
        self.shared[id.0 as usize]
    }

    /// The value of the `usize` field `p`, if nothing can change it unseen.
    fn field(&self, p: &Place) -> Option<Term> {
        let far = |(name, of): &(LocalId, Place)| *name == p.local && container(of.local, &of.projection).is_none();
        if p.ty != Ty::Usize || p.projection.is_empty() || self.is_shared(p.local) || self.names.iter().any(far) {
            return None;
        }
        container(p.local, &p.projection).map(Term::Field)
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
            if of.local == p.local && *name != p.local {
                if self.is_scalar[name.0 as usize] || !is_scalar(&p.ty) {
                    out(Change::Local(*name));
                } else if may_overlap(&of.projection, &p.projection) {
                    out(Change::Scalars(*name));
                }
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

    /// Something in `p` got a new value, but no length did.
    fn write_inside(&self, p: &Place, out: &mut dyn FnMut(Change)) {
        if has_len(&p.ty, self.cx.tables) || matches!(p.ty, Ty::Array { .. }) {
            let mut element = p.clone();
            element.projection.push(PlaceElem::Index(RETURN_PLACE));
            element.ty = Ty::Unit;
            self.write(&element, 0, out);
        } else if is_scalar(&p.ty) || p.projection.iter().any(is_index) {
            self.write(p, 0, out);
        } else {
            self.write_numbers(p.local, 0, out);
        }
    }

    /// Any number in the local got a new value.
    fn write_numbers(&self, local: LocalId, depth: usize, out: &mut dyn FnMut(Change)) {
        out(Change::Scalars(local));
        for (name, of) in &self.names {
            if of.local == local && *name != local {
                let is_number = self.is_scalar[name.0 as usize];
                out(if is_number { Change::Local(*name) } else { Change::Scalars(*name) });
            }
            if *name == local && depth <= self.names.len() {
                self.write_numbers(of.local, depth + 1, out);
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

    /// The length, or the field with one, that this call returns.
    fn len_of(&self, callee: &MirCallee, args: &[MirArg]) -> Option<Term> {
        self.measured(callee, args).filter(|(_, is_empty)| !is_empty).map(|(len, _)| len)
    }

    /// The length that this call looks at, and if it only says whether that is zero.
    fn measured(&self, callee: &MirCallee, args: &[MirArg]) -> Option<(Term, bool)> {
        let (fields, is_len, is_empty) = match callee {
            MirCallee::Fn(f) => self.cx.len_fns.get(f).map(|len| (len.fields.as_slice(), len.is_len, len.is_empty))?,
            MirCallee::Builtin(Builtin::SliceLen(_) | Builtin::SliceMutLen(_)) => (&[][..], true, false),
            _ => return None,
        };
        let [MirArg::Inout(p) | MirArg::Operand(Operand::Copy(p) | Operand::Move(p))] = args else { return None };
        let mut p = p.clone();
        p.projection.extend(fields.iter().map(|f| PlaceElem::Field(*f)));
        if is_len {
            return container(p.local, &p.projection).map(|c| (Term::Len(c), is_empty));
        }
        p.ty = Ty::Usize;
        self.field(&p).map(|t| (t, is_empty))
    }

    fn effect(&self, callee: &MirCallee) -> Option<LenEffect> {
        match callee {
            MirCallee::Fn(f) => self.cx.len_effects.get(f).copied(),
            _ => None,
        }
    }

    pub fn terminator_changes(&self, t: &TerminatorKind, out: &mut dyn FnMut(Change)) {
        self.call_changes(t, self.cx.kept, out);
    }

    /// What a call changes if the functions in `kept` keep the lengths, see `lengths::kept`.
    pub fn call_changes(&self, t: &TerminatorKind, kept: Option<&HashSet<(usize, usize)>>, out: &mut dyn FnMut(Change)) {
        let TerminatorKind::Call { callee, args, destination, .. } = t else {
            // A list is empty after this.
            if let TerminatorKind::Drop { place, .. } = t {
                self.write(place, 0, out);
            }
            return;
        };
        // A view changes neither the list nor its length.
        if self.measured(callee, args).is_none() && self.effect(callee) != Some(LenEffect::View) {
            for (i, a) in args.iter().enumerate() {
                let MirArg::Inout(p) = a else { continue };
                if i == 0 && self.effect(callee) == Some(LenEffect::Keep) {
                    self.write_inside(p, out);
                } else if let MirCallee::Fn(f) = callee
                    && kept.is_some_and(|kept| kept.contains(&(*f, i)))
                {
                    self.write_inside(p, out);
                } else {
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
                    let (Operand::Copy(p) | Operand::Move(p)) = f else { continue };
                    let p = self.captured.get(&p.local).unwrap_or(p);
                    // The loop cannot change the length of what it captures.
                    if has_len(&p.ty, self.cx.tables) {
                        self.write_inside(p, out);
                    } else if !is_scalar(&p.ty) {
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
            Some(i) => fixed[*i] = false,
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

/// The local that `op` is, if it is a whole one.
pub fn whole_local(op: &Operand) -> Option<LocalId> {
    match op {
        Operand::Copy(p) | Operand::Move(p) if p.projection.is_empty() => Some(p.local),
        _ => None,
    }
}

/// True if a value of this type surely takes memory.
fn has_size(ty: &Ty, tables: TyTables<'_>) -> bool {
    match ty {
        Ty::Struct(id) => tables.structs[*id].fields.iter().any(|(_, ty)| has_size(ty, tables)),
        Ty::Ptr(_) | Ty::Slice(_) | Ty::SliceMut(_) | Ty::Str => true,
        ty => is_scalar(ty),
    }
}

/// The place that `pointer` points to, if it is always the same one.
fn reference(body: &MirBody, pointer: LocalId) -> Option<&Place> {
    let mut found = None;
    for s in body.blocks.iter().flat_map(|b| &b.statements) {
        if let StatementKind::Assign(dst, rv) = &s.kind
            && dst.local == pointer
        {
            match rv {
                Rvalue::Ref { place, .. } if found.is_none() => found = Some(place),
                _ => return None,
            }
        }
    }
    found
}

/// What `op by` multiplies with, or divides by, if facts can have it as a factor.
fn factor(op: BinOp, by: i128) -> Option<i64> {
    let by = match op {
        BinOp::Shl | BinOp::Shr => 1i64.checked_shl(u32::try_from(by).ok()?)?,
        _ => i64::try_from(by).ok()?,
    };
    (1..=MAX_FACTOR).contains(&by).then_some(by)
}

fn is_comparison(op: BinOp) -> bool {
    matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne)
}

fn is_arithmetic(op: BinOp) -> bool {
    use BinOp::*;
    matches!(op, Add | Sub | Mul | Div | Rem | Shl | Shr | BitAnd)
}

/// The places in `rv` whose indices are always checked.
fn checked_places(rv: &Rvalue) -> Vec<&Place> {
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

/// A local, a field or a length plus a number, or just a number.
pub type Sum = (Option<Term>, i128);

/// True if `body` has a product of two numbers that vary, or may have one in a quotient.
fn multiplies(body: &MirBody) -> bool {
    let varies = |op: &Operand| !matches!(op, Operand::Const(_));
    body.blocks.iter().flat_map(|b| &b.statements).any(|s| {
        matches!(&s.kind, StatementKind::Assign(_, Rvalue::BinaryOp { op: BinOp::Mul | BinOp::Div, rhs, .. })
            if varies(rhs) && matches!(rhs.ty(), Ty::Usize | Ty::U64))
    })
}

/// `a - b <= by`
pub fn at_most(a: &Sum, b: &Sum, by: i128) -> Fact {
    let terms = a.0.iter().map(|t| (t.clone(), 1)).chain(b.0.iter().map(|t| (t.clone(), -1)));
    Fact::new(terms, by + b.1 - a.1)
}

/// The main loop of a `vector for`, which goes from `start` to `split` in steps of `width`:
/// `split = start + (max(end - start, 0) & -width)`. In a round `split - counter` is above zero and
/// a multiple of `width`, and `split` is not after `end`, so `counter + width <= end`.
struct Stride {
    header: usize,
    counter: LocalId,
    split: LocalId,
    end: Operand,
    width: i128,
}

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
    /// See `find_pairs`.
    pairs: Vec<(Term, Term)>,
    strides: Vec<Stride>,
    /// Empty if there are no products to follow.
    pub(super) roots: Roots,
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
    pub(super) found: RefCell<BTreeMap<(Terms, i128), Vec<Step>>>,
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
        facts.find_pairs(body);
        facts.strides = facts.find_strides(body, cfg);
        facts.find_roots(body, cfg);
        facts.find_sums(body, cfg);
        if !facts.needs_products(body) {
            facts.roots = Roots::default();
        }
        let is_list = |i: usize| !matches!(body.locals[i].ty, Ty::Tuple(_)) && !facts.locals.is_scalar[i];
        facts.tracked = (0..body.locals.len()).map(|i| facts.used[i] || facts.flags[i] || is_list(i)).collect();
        // A loop may come back to the first block.
        if cfg.preds[0].is_empty() {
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

    pub(super) fn spend(&self, work: usize) {
        self.work.set(self.work.get().saturating_sub(work));
    }

    /// True if the body takes more than it may. Nothing more is proven then.
    pub(super) fn is_exhausted(&self) -> bool {
        self.work.get() == 0
    }

    /// True if something at a point with this state may be unproven only because of the limits.
    pub(super) fn hit_limit(&self, state: &State) -> bool {
        self.gave_up || self.is_exhausted() || state.facts.len() >= MAX_FACTS
    }

    /// Everything that is known at the start of the blocks, for `MirBody::known`.
    pub fn known(&self) -> Arc<Vec<Option<Arc<State>>>> {
        self.entry.clone()
    }

    /// What the function requires of its callers.
    fn required(&self, body: &MirBody) -> State {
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
                let to = Container { local: inner(env), fields: vec![i] };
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

    fn find_used(&mut self, body: &MirBody) {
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
                    StatementKind::Assign(_, Rvalue::Aggregate { kind: AggregateKind::Struct(_) | AggregateKind::Closure(_), operands, .. }) => {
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
        let mut changed = true;
        while changed {
            changed = false;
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

    /// The operator that this call is, with where the result goes and what it is about.
    fn bit_op<'t>(&self, t: &'t TerminatorKind) -> Option<(&'t Place, BinOp, &'t Operand, &'t Operand)> {
        let TerminatorKind::Call { callee: MirCallee::Fn(f), args, destination: Some(dst), .. } = t else { return None };
        let [MirArg::Operand(lhs), MirArg::Operand(rhs)] = args.as_slice() else { return None };
        let op = *self.locals.cx.bit_ops.get(f)?;
        dst.projection.is_empty().then_some((dst, op, lhs, rhs))
    }

    /// Pairs `x`, `y` where `x - y` may stay below what it is before a loop. The first round of a
    /// loop often knows it from two facts, `i = 0` and `len >= 0`, and the others only as one. A
    /// value that a loop changes is paired with those that it is compared with, and the length of
    /// a list that grows with the counters.
    fn find_pairs(&mut self, body: &MirBody) {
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
                        if self.flags[dst.local.0 as usize] {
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

    /// If the body multiplies two numbers, finds what stands for each local in a product: the one
    /// that it is a copy of, as long as that one gets its value once and outside of all loops. Then
    /// both always hold the same.
    fn find_roots(&mut self, body: &MirBody, cfg: &Cfg) {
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
    fn needs_products(&self, body: &MirBody) -> bool {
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
    fn find_sums(&mut self, body: &MirBody, cfg: &Cfg) {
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
    fn learn_sums(&self, block: usize, state: &mut State) {
        for fact in self.sums.get(&block).into_iter().flatten().filter(|f| f.terms.iter().all(|(t, _)| self.follows(t))) {
            if !state.has(fact)
                && let Some(steps) = self.prove(fact, state)
            {
                state.learn(fact.clone(), Source::Sum(steps.into()));
            }
        }
    }

    fn find_strides(&self, body: &MirBody, cfg: &Cfg) -> Vec<Stride> {
        let is_and = |s: &Statement| matches!(&s.kind, StatementKind::Assign(_, Rvalue::BinaryOp { op: BinOp::BitAnd, .. }));
        if !body.blocks.iter().flat_map(|b| &b.statements).any(is_and) {
            return Vec::new();
        }
        cfg.loops().into_iter().filter_map(|(header, blocks)| self.stride(body, cfg, header, &blocks)).collect()
    }

    /// What `Stride` says, if the loop with these `blocks` is one. All of it is read off the
    /// statements: those before the loop have to be the ones that `vector for` starts with.
    fn stride(&self, body: &MirBody, cfg: &Cfg, header: usize, blocks: &[usize]) -> Option<Stride> {
        let mut outside = cfg.preds[header].iter().filter(|p| !blocks.contains(p));
        let (Some(&before), None) = (outside.next(), outside.next()) else { return None };
        if !matches!(body.blocks[before].terminator.as_ref()?.kind, TerminatorKind::Goto { .. }) {
            return None;
        }
        let first = body.blocks[before].statements.len().checked_sub(6)?;
        let [runs, len, some, whole, split, counter] = &body.blocks[before].statements[first..] else { return None };
        let assigned = |s: &Statement| match &s.kind {
            StatementKind::Assign(dst, _) if dst.projection.is_empty() && !self.locals.is_shared(dst.local) => Some(dst.local),
            _ => None,
        };
        let all = [assigned(runs)?, assigned(len)?, assigned(some)?, assigned(whole)?, assigned(split)?, assigned(counter)?];
        let [is_running, all_len, some_len, whole_len, split_id, counter_id] = all;
        let is = |op: &Operand, id: LocalId| whole_local(op) == Some(id);
        let value = |s: &'_ Statement| match &s.kind {
            StatementKind::Assign(_, rv) => Some(rv.clone()),
            _ => None,
        };
        let binary = |s: &Statement, wanted: BinOp| match value(s)? {
            Rvalue::BinaryOp { op, lhs, rhs, .. } if op == wanted => Some((lhs, rhs)),
            _ => None,
        };
        let (start, end) = binary(runs, BinOp::Lt)?;
        // They keep their values while the six run.
        let is_apart = |op: &Operand| match op {
            Operand::Const(_) => true,
            op => whole_local(op).is_some_and(|id| !all.contains(&id) && !self.locals.is_shared(id)),
        };
        let is_number = |ty: &Ty| matches!(ty, Ty::Usize | Ty::I64);
        if !is_apart(&start) || !is_apart(&end) || !is_number(start.ty()) || (1..6).any(|i| all[..i].contains(&all[i])) {
            return None;
        }
        let same = |a: &Operand, b: &Operand| match (whole_local(a), whole_local(b)) {
            (None, None) => a == b,
            (a, b) => a == b,
        };
        let (a, b) = binary(len, BinOp::Sub)?;
        let zero = |op: &Operand| self.number(op) == Some((None, 0));
        let is_len = matches!(value(some)?, Rvalue::Select { cond, on_true, on_false }
            if is(&cond, is_running) && is(&on_true, all_len) && zero(&on_false));
        if !same(&a, &end) || !same(&b, &start) || !is_len {
            return None;
        }
        let (a, mask) = binary(whole, BinOp::BitAnd)?;
        let width = match mask {
            Operand::Const(MirConst::UInt { val, ty: Ty::Usize }) => (1i128 << 64) - i128::try_from(val).ok()?,
            Operand::Const(MirConst::Int { val, ty: Ty::I64 }) => -val,
            _ => return None,
        };
        let (from, more) = binary(split, BinOp::Add)?;
        let starts = matches!(value(counter)?, Rvalue::Use(op) if same(&op, &start));
        let is_power = (1..=1 << 20).contains(&width) && width & (width - 1) == 0;
        if !is(&a, some_len) || !same(&from, &start) || !is(&more, whole_len) || !starts || !is_power {
            return None;
        }
        // In the loop only the counter changes, by one step in one place.
        let mut steps = 0;
        let mut others = false;
        let fixed = [Some(split_id), Some(counter_id), whole_local(&end)];
        let mut look = |change: Change| others |= fixed.iter().flatten().any(|id| change.is_local(*id));
        for block in blocks.iter().map(|b| &body.blocks[*b]) {
            for s in &block.statements {
                let is_step = assigned(s) == Some(counter_id)
                    && binary(s, BinOp::Add).is_some_and(|(a, by)| is(&a, counter_id) && self.number(&by) == Some((None, width)));
                if is_step {
                    steps += 1;
                    // Other names of the counter are not locals that may be `fixed`.
                    continue;
                }
                self.locals.statement_changes(&s.kind, &mut look);
            }
            block.terminator.iter().for_each(|t| self.locals.terminator_changes(&t.kind, &mut look));
        }
        let named = self.locals.names.iter().any(|(name, of)| [*name, of.local].iter().any(|l| fixed.contains(&Some(*l))));
        (steps == 1 && !others && !named).then_some(Stride { header, counter: counter_id, split: split_id, end, width })
    }

    /// Learns what the facts about one value say about the pairs.
    fn learn_pairs(&self, live: &LocalSet, state: &mut State) {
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

    /// For the first block of each loop, the numbers that the loop steps up (`true`) or down.
    fn steps(&self, body: &MirBody, cfg: &Cfg) -> Vec<Vec<(Term, bool)>> {
        let mut steps = vec![Vec::new(); body.blocks.len()];
        for (header, blocks) in cfg.loops() {
            for block in blocks.into_iter().map(|b| &body.blocks[b]) {
                for s in &block.statements {
                    if let StatementKind::Assign(dst, Rvalue::BinaryOp { op: op @ (BinOp::Add | BinOp::Sub), lhs, .. }) = &s.kind
                        && matches!(lhs, Operand::Copy(p) | Operand::Move(p) if p == dst)
                        && let Some(t) = self.term(dst)
                    {
                        steps[header].push((t, *op == BinOp::Add));
                    }
                }
                if let Some(TerminatorKind::Call { callee, args, .. }) = block.terminator.as_ref().map(|t| &t.kind)
                    && let (Some(effect @ (LenEffect::Push | LenEffect::Remove | LenEffect::Pop)), Some(MirArg::Inout(p))) =
                        (self.locals.effect(callee), args.first())
                    && let Some((Some(len), _)) = self.place_len(p)
                {
                    steps[header].push((len, effect == LenEffect::Push));
                }
            }
        }
        steps
    }

    /// For the first block of each loop, the numbers in `steps` that it also sets to a constant.
    fn rings(&self, body: &MirBody, cfg: &Cfg, steps: &[Vec<(Term, bool)>]) -> Vec<Vec<Term>> {
        let mut rings = vec![Vec::new(); body.blocks.len()];
        for (header, blocks) in cfg.loops() {
            for s in blocks.iter().flat_map(|b| &body.blocks[*b].statements) {
                if let StatementKind::Assign(dst, Rvalue::Use(Operand::Const(_))) = &s.kind
                    && let Some(t) = self.term(dst)
                    && steps[header].contains(&(t.clone(), true))
                {
                    rings[header].push(t);
                }
            }
        }
        rings
    }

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

    /// For each block, the locals that may be read before they get a new value.
    fn live(&self, body: &MirBody, cfg: &Cfg) -> Vec<LocalSet> {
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
                dst.into_iter().for_each(|d| set[b].insert(d));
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
                dst.into_iter().for_each(|d| set[b].insert(d));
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

    /// Finds `entry`. False if that takes too much work.
    fn solve(&mut self, body: &MirBody, cfg: &Cfg) -> bool {
        let live = self.live(body, cfg);
        let merged = self.merged(body, cfg, &live);
        let mut out: Vec<Vec<(usize, Arc<State>)>> = vec![Vec::new(); body.blocks.len()];
        let steps = self.steps(body, cfg);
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
        for &b in &cfg.order {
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
    fn holds(&self, body: &MirBody, cfg: &Cfg, entry: &[Option<Arc<State>>]) -> bool {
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

    /// What holds at the start of `block`; `None` if it cannot run.
    pub fn at_entry(&self, block: usize) -> Option<&State> {
        self.entry[block].as_deref()
    }

    pub fn number(&self, op: &Operand) -> Option<Sum> {
        match op {
            Operand::Const(c) => Some((None, constant(c)?)),
            Operand::Copy(p) | Operand::Move(p) => {
                let t = self.term(p)?;
                match t.as_local().and_then(|id| self.locals.constant(id)) {
                    Some(c) => Some((None, c)),
                    None => Some((Some(t), 0)),
                }
            }
        }
    }

    fn term(&self, p: &Place) -> Option<Term> {
        if p.projection.is_empty() { self.local(p.local) } else { self.locals.field(p) }
    }

    fn local(&self, id: LocalId) -> Option<Term> {
        if !self.used[id.0 as usize] || self.locals.is_shared(id) {
            return None;
        }
        let (low, _) = self.locals.ranges[id.0 as usize]?;
        Some(if low < 0 { Term::Signed(id) } else { Term::Local(id) })
    }

    /// The smallest and the largest value of the type that `t` has. A local of a kernel, which is not
    /// one of this body (see `around`), counts as one with 64 bits.
    fn range(&self, t: &Term) -> (i128, i128) {
        let wide = if t.is_signed() { (i64::MIN.into(), i64::MAX.into()) } else { (0, u64::MAX.into()) };
        t.as_local().and_then(|id| *self.locals.ranges.get(id.0 as usize)?).unwrap_or(wide)
    }

    /// `n != 0`
    fn differs_from_zero(&self, n: &Sum) -> Option<Fact> {
        match n {
            (Some(t), 0) => Some(not_zero(t)),
            (None, n) => Some(Fact::new([], if *n == 0 { -1 } else { 0 })),
            _ => None,
        }
    }

    fn follows(&self, t: &Term) -> bool {
        match t {
            Term::Product(..) | Term::Local(_) | Term::Signed(_) | Term::IsZero(_) => t.roots().iter().all(|id| self.local(*id).is_some()),
            Term::Len(c) | Term::Field(c) => !self.locals.is_shared(c.local),
        }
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
        let (Change::Local(id) | Change::Field(Container { local: id, .. }) | Change::Scalars(id)) = change;
        if self.tracked[id.0 as usize] {
            state.forget(change, &self.roots);
        }
    }

    /// Goes on to what holds after `s`, a statement of `block`.
    pub fn statement(&self, block: usize, s: &StatementKind, state: &mut State) {
        if let StatementKind::Assign(dst, rv) = s {
            for p in checked_places(rv).into_iter().chain([dst]) {
                self.passed(block, p, state);
            }
        }
        for goal in range_goals(s, self).into_iter().flatten().flatten().filter(|g| !g.terms.is_empty()) {
            state.learn(goal, Source::Index(BasicBlockId(block as u32)));
            self.settle(block, state);
        }
        // A signed divisor may still be below zero, which the last goal says.
        if let Some(goal) = divisor(s).and_then(|by| divisor_goals(by, self).pop())
            && !goal.terms.is_empty()
        {
            state.learn(goal, Source::Index(BasicBlockId(block as u32)));
        }
        let next = self.next_value(block, s, state);
        self.locals.statement_changes(s, &mut |c| self.forget(&c, state));
        for (fact, source) in next {
            state.learn(fact, source);
        }
        let (dst, rv) = match s {
            StatementKind::Assign(dst, rv) => (dst, rv),
            StatementKind::BindBorrow { local, place } => {
                let to = Container { local: *local, fields: Vec::new() };
                if let Some(from) = container(place.local, &place.projection) {
                    self.same_lengths(&to, &from, &place.ty, block, state);
                }
                return;
            }
            _ => return,
        };
        if self.locals.is_shared(dst.local) {
            return;
        }
        if let Some(to) = container(dst.local, &dst.projection) {
            self.lengths(&to, rv, block, state);
        }
        if let Some(x) = self.term(dst) {
            let same = |op: &Operand| matches!(op, Operand::Copy(p) | Operand::Move(p) if p == dst);
            let value = match rv {
                // `Source::Constant` says it wherever the local is used.
                _ if dst.projection.is_empty() && self.locals.constant(dst.local).is_some() => None,
                Rvalue::Use(op) if !same(op) => {
                    let value = self.number(op);
                    if let Some((Some(y), 0)) = &value {
                        self.copy_facts(dst, &x, y, state);
                    }
                    value
                }
                Rvalue::ContainerLen(p) => {
                    container(p.local, &p.projection).and_then(|c| self.len(c)).map(|t| (Some(t), 0))
                }
                // If the condition is known, it is one of the two.
                Rvalue::Select { cond, on_true, on_false } => {
                    let never = |value: bool| whole_local(cond).is_some_and(|flag| self.never(flag, value, state));
                    let value = if never(true) { Some(on_false) } else { never(false).then_some(on_true) };
                    value.filter(|op| !same(op)).and_then(|op| self.number(op))
                }
                Rvalue::BinaryOp { lhs, rhs, .. } if same(lhs) || same(rhs) => None,
                Rvalue::BinaryOp { op, lhs, rhs, .. } => {
                    self.computed(&x, *op, lhs, rhs, block, state);
                    None
                }
                Rvalue::UnaryOp { op: UnaryOp::Neg, operand, .. } if !same(operand) => {
                    let zero = Operand::Const(MirConst::Int { val: 0, ty: Ty::I64 });
                    self.computed(&x, BinOp::Sub, &zero, operand, block, state);
                    None
                }
                Rvalue::Cast { operand, .. } if same(operand) => None,
                Rvalue::Cast { operand, .. } => {
                    if self.number(operand).is_some() {
                        self.converted(&x, operand, block, state);
                    } else if let Some((0, max)) = range(operand.ty())
                        && max < self.range(&x).1
                    {
                        let source = Source::Computed(BasicBlockId(block as u32), Arc::new([]));
                        state.learn(Fact::new([(x.clone(), 1)], max), source);
                    }
                    None
                }
                _ => None,
            };
            if let Some(y) = value {
                let is_not_zero = match &y {
                    (Some(t), 0) => state.has(&not_zero(t)),
                    // Where ways meet, others may only know this.
                    (None, n) => *n != 0 && dst.projection.is_empty() && self.varies[dst.local.0 as usize],
                    _ => false,
                };
                if x.is_signed() && is_not_zero {
                    state.learn(not_zero(&x), Source::Assign(BasicBlockId(block as u32)));
                }
                self.learn_equal(&(Some(x), 0), &y, block, state);
            }
        } else if dst.projection.is_empty() && self.flags[dst.local.0 as usize] {
            self.flag(dst.local, rv, block, state);
        }
    }

    /// Says about `x`, which is `y` now, what is known about `y`. Only if `x` may be something else
    /// on another way: where they meet, both have to say the same.
    fn copy_facts(&self, dst: &Place, x: &Term, y: &Term, state: &mut State) {
        if !dst.projection.is_empty() || !self.varies[dst.local.0 as usize] {
            return;
        }
        let swap = Fact::new([(y.clone(), 1), (x.clone(), -1)], 0);
        let about = |(terms, max, source, factor): (&Terms, i128, &Source, i64)| {
            (Fact { terms: terms.clone(), max }.plus(-factor, &swap), source.clone())
        };
        let facts: Vec<(Fact, Source)> = state.about(y).map(about).collect();
        if facts.len() <= MAX_SUMS {
            facts.into_iter().for_each(|(fact, source)| state.learn(fact, source));
        }
    }

    /// The lengths and `usize` fields in `to`, which has the type `ty`, are those in `from`.
    fn same_lengths(&self, to: &Container, from: &Container, ty: &Ty, block: usize, state: &mut State) {
        if to.local != from.local && !self.locals.is_shared(to.local) && !self.locals.is_shared(from.local) {
            self.learn_same_lengths(to, from, ty, block, state);
        }
    }

    fn learn_same_lengths(&self, to: &Container, from: &Container, ty: &Ty, block: usize, state: &mut State) {
        if has_len(ty, self.locals.cx.tables) || *ty == Ty::Str {
            let [x, y] = [to, from].map(|c| (Some(Term::Len(c.clone())), 0));
            self.learn_equal(&x, &y, block, state);
        } else if matches!(ty, Ty::Struct(_)) {
            let is_inside = |t: &&Term| match t {
                Term::Len(c) | Term::Field(c) => c.local == from.local && c.fields.starts_with(&from.fields),
                Term::Product(..) | Term::Local(_) | Term::Signed(_) | Term::IsZero(_) => false,
            };
            let inside: BTreeSet<Term> =
                state.facts.keys().flat_map(|terms| terms.iter()).map(|(t, _)| t).filter(is_inside).cloned().collect();
            for y in inside {
                let moved = |c: &Container| {
                    let rest = &c.fields[from.fields.len()..];
                    Container { local: to.local, fields: [&to.fields, rest].concat() }
                };
                let x = match &y {
                    Term::Len(c) => Term::Len(moved(c)),
                    Term::Field(c) => Term::Field(moved(c)),
                    Term::Product(..) | Term::Local(_) | Term::Signed(_) | Term::IsZero(_) => continue,
                };
                self.learn_equal(&(Some(x), 0), &(Some(y), 0), block, state);
            }
        }
    }

    /// The lengths in `to` after it got the value `rv`.
    fn lengths(&self, to: &Container, rv: &Rvalue, block: usize, state: &mut State) {
        let from = |op: &Operand| match op {
            Operand::Copy(p) | Operand::Move(p) => container(p.local, &p.projection),
            Operand::Const(_) => None,
        };
        // Numbers from before `to` had a new value. If they were in it, they are gone.
        let other = |v: &Sum| match &v.0 {
            Some(t) => !t.roots().contains(&to.local),
            None => true,
        };
        match rv {
            Rvalue::Use(Operand::Const(MirConst::Str(s))) => {
                self.learn_equal(&(Some(Term::Len(to.clone())), 0), &(None, s.len() as i128), block, state);
            }
            Rvalue::Use(op) => {
                if let Some(from) = from(op) {
                    self.same_lengths(to, &from, op.ty(), block, state);
                }
            }
            Rvalue::Aggregate { kind: AggregateKind::Struct(_), operands, .. } => {
                for (i, op) in operands.iter().enumerate() {
                    let mut to = to.clone();
                    to.fields.push(i);
                    if *op.ty() == Ty::Usize {
                        if let Some(y) = self.number(op).filter(other) {
                            self.learn_equal(&(Some(Term::Field(to)), 0), &y, block, state);
                        }
                    } else if let Some(from) = from(op) {
                        self.same_lengths(&to, &from, op.ty(), block, state);
                    }
                }
            }
            // The range is in the container, so nothing here wraps.
            Rvalue::Slice { base, start, end, .. } => {
                let start = start.as_ref().map_or(Some((None, 0)), |op| self.number(op)).filter(other);
                let end = end.as_ref().map_or_else(|| self.base_len(base), |op| self.number(op)).filter(other);
                if let (Some(start), Some(end)) = (start, end) {
                    // `len + start - end` is zero.
                    let len = at_most(&(Some(Term::Len(to.clone())), 0), &end, 0);
                    let sum = len.plus(1, &at_most(&start, &(None, 0), 0));
                    let source = Source::Assign(BasicBlockId(block as u32));
                    state.learn(Fact::new([], 0).plus(-1, &sum), source.clone());
                    state.learn(sum, source);
                }
            }
            _ => {}
        }
    }

    /// The number of elements of what a slice or a vector is taken from.
    pub fn base_len(&self, base: &MirSliceBase) -> Option<Sum> {
        match base {
            MirSliceBase::Place(p) | MirSliceBase::Operand(Operand::Copy(p) | Operand::Move(p)) => self.place_len(p),
            MirSliceBase::Operand(Operand::Const(_)) => None,
        }
    }

    pub fn place_len(&self, p: &Place) -> Option<Sum> {
        match &p.ty {
            // The list in it.
            Ty::Struct(id) if self.locals.cx.tables.structs[*id].lang == Some(LangItem::Bytes) => {
                let mut list = container(p.local, &p.projection)?;
                list.fields.push(0);
                Some((Some(self.len(list)?), 0))
            }
            Ty::Array { len, .. } => Some((None, *len as i128)),
            Ty::Str => Some((Some(self.len(container(p.local, &p.projection)?)?), 0)),
            Ty::Struct(id) if self.locals.cx.tables.structs[*id].lang == Some(LangItem::Deque) => {
                let len = self.locals.cx.tables.structs[*id].fields.iter().position(|(name, _)| name == "len")?;
                let mut p = p.clone();
                p.projection.push(PlaceElem::Field(len));
                p.ty = Ty::Usize;
                Some((Some(self.locals.field(&p)?), 0))
            }
            ty if has_len(ty, self.locals.cx.tables) => {
                Some((Some(self.len(container(p.local, &p.projection)?)?), 0))
            }
            _ => None,
        }
    }

    /// The largest value that `t` can have. No list takes more than half of the address space.
    /// `None` for a product, which is above what any goal allows for.
    pub fn largest(&self, t: &Term) -> Option<i128> {
        let c = match t {
            Term::Product(..) => return None,
            Term::Len(c) => c,
            Term::IsZero(_) => return Some(1),
            Term::Signed(_) | Term::Local(_) | Term::Field(_) => return Some(self.range(t).1),
        };
        let mut p = Place::from_local(c.local, Ty::Unit);
        p.projection = c.fields.iter().map(|f| PlaceElem::Field(*f)).collect();
        p.projection.push(PlaceElem::Index(RETURN_PLACE));
        let size = match type_after(&p, p.projection.len(), &self.decls, self.locals.cx.tables) {
            Some(Ty::U8 | Ty::I8 | Ty::Bool) => 1,
            Some(Ty::U16 | Ty::I16) => 2,
            Some(Ty::U32 | Ty::I32 | Ty::F32 | Ty::Char) => 4,
            Some(Ty::U64 | Ty::I64 | Ty::F64 | Ty::Usize) => 8,
            Some(ty) if has_size(ty, self.locals.cx.tables) => 1,
            // It may have no size.
            _ => return Some(u64::MAX.into()),
        };
        Some(i128::from(i64::MAX) / size)
    }

    /// The program goes on after an access to `p`, so its indices were in bounds.
    pub fn passed(&self, block: usize, p: &Place, state: &mut State) {
        // Nothing is read or written, so nothing is checked.
        if p.ty == Ty::Unit {
            return;
        }
        let before = state.facts.len();
        for i in 0..p.projection.len() {
            if let Some((index, fact, _)) = goal(p, i, self, self.locals.cx) {
                let fact = match self.locals.constant(index) {
                    Some(c) => fact.plus(-1, &Fact::new([(Term::Local(index), 1)], c)),
                    None => fact,
                };
                if fact.max < 0 || fact.terms.iter().any(|(_, factor)| *factor > 0) {
                    state.learn(fact, Source::Index(BasicBlockId(block as u32)));
                }
            }
        }
        if state.facts.len() != before {
            self.settle(block, state);
        }
    }

    /// Learns what sums and differences are now that something shows that they did not wrap.
    fn settle(&self, block: usize, state: &mut State) {
        if state.open.is_empty() {
            return;
        }
        for (x, open) in state.open.clone() {
            let (_, unwrapped) = open.facts(&x);
            if state.has(&unwrapped) {
                continue;
            }
            let steps = if open.minus {
                self.exact(&open.a, &open.b, true, &x, state)
            } else {
                // A sum that wrapped is less than each of its parts.
                let sum = (Some(x), 0);
                [&open.a, &open.b].into_iter().find_map(|part| self.prove(&at_most(part, &sum, 0), state))
            };
            if let Some(steps) = steps {
                state.learn(unwrapped, Source::Computed(BasicBlockId(block as u32), steps.into()));
            }
        }
    }

    /// What holds after `x = x + y` or `x = x - y`.
    fn next_value(&self, block: usize, s: &StatementKind, state: &State) -> Vec<(Fact, Source)> {
        let StatementKind::Assign(dst, Rvalue::BinaryOp { op: op @ (BinOp::Add | BinOp::Sub), lhs, rhs, .. }) = s else {
            return Vec::new();
        };
        let Some(x) = self.term(dst) else {
            return Vec::new();
        };
        let is_x = |v: &Option<Sum>| matches!(v, Some((Some(t), _)) if *t == x);
        let by = match (self.number(lhs), self.number(rhs)) {
            (a, Some(by)) if is_x(&a) => by,
            (Some(by), b) if is_x(&b) && *op == BinOp::Add => by,
            _ => return Vec::new(),
        };
        if by.0.as_ref() == Some(&x) {
            return Vec::new();
        }
        let minus = *op == BinOp::Sub;
        let exact = self.exact(&(Some(x.clone()), 0), &by, minus, &x, state);
        // It may be anything, and not only smaller or larger.
        if x.is_signed() && exact.is_none() {
            return Vec::new();
        }
        let mut next = state.moved(&x, &by, minus, exact.is_some());
        let at = BasicBlockId(block as u32);
        let is_exact = exact.is_some();
        let steps: Arc<[Step]> = exact.unwrap_or_default().into();
        let exact_source = is_exact.then(|| Source::Computed(at, steps.clone()));
        next.iter_mut().for_each(|(_, source)| *source = Source::Computed(at, steps.clone()));
        // Another name of `x` has a new value too.
        self.locals.statement_changes(s, &mut |c| {
            next.retain(|(fact, _)| !fact.terms.iter().any(|(t, _)| *t != x && c.affects(t)));
        });
        if let (Term::Local(id), (None, by @ 1..=MAX_STEP), false, false) = (&x, by, minus, self.roots.is_empty())
            && let Some(source) = exact_source
        {
            let mut is_alone = true;
            self.locals.statement_changes(s, &mut |c| is_alone &= c.is_local(*id));
            if is_alone {
                next.extend(state.moved_products(*id, by as i64, &self.roots).into_iter().map(|fact| (fact, source.clone())));
            }
        }
        next
    }

    /// What holds if the condition `s` is true, for the ones that `CallCheck` is about.
    pub fn compared(&self, s: &StatementKind) -> Option<Fact> {
        let (op, lhs, rhs) = match s {
            StatementKind::Assign(_, Rvalue::BinaryOp { op, lhs, rhs, .. }) => (op, lhs, rhs),
            StatementKind::Assign(_, Rvalue::AtMost { terms, max }) => return self.sum_at_most(terms, *max),
            _ => return None,
        };
        let (a, b) = (self.number(lhs)?, self.number(rhs)?);
        match op {
            BinOp::Lt => Some(at_most(&a, &b, -1)),
            BinOp::Le => Some(at_most(&a, &b, 0)),
            BinOp::Ge => Some(at_most(&b, &a, 0)),
            BinOp::Ne if b == (None, 0) => self.differs_from_zero(&a),
            _ => None,
        }
    }

    fn sum_at_most(&self, terms: &[(Operand, i64)], max: i128) -> Option<Fact> {
        terms.iter().try_fold(Fact::new([], max), |sum, (op, factor)| {
            let (t, number) = self.number(op)?;
            Some(sum.plus(*factor, &Fact::new(t.map(|t| (t, 1)), -number)))
        })
    }

    pub fn prove(&self, goal: &Fact, state: &State) -> Option<Vec<Step>> {
        if goal.terms.is_empty() {
            return (goal.max >= 0).then(Vec::new);
        }
        Prover { facts: self, state, extra: Vec::new() }.prove_once(goal)
    }

    /// True if `goal` can be proven, with all that the prover may try.
    pub(super) fn prove_all(&self, goal: &Fact, state: &State) -> bool {
        Prover { facts: self, state, extra: Vec::new() }.prove(goal).is_some()
    }

    /// Steps that show that `a + b`, or `a - b` if `minus`, does not wrap. `x`, the
    /// result, has the same type.
    fn exact(&self, a: &Sum, b: &Sum, minus: bool, x: &Term, state: &State) -> Option<Vec<Step>> {
        let (smallest, largest) = self.range(x);
        if x.is_signed() {
            let zero = (None, 0);
            let value = at_most(a, &zero, 0).plus(if minus { -1 } else { 1 }, &at_most(b, &zero, 0));
            // `at_most` has the number on the other side.
            let change = if minus { -b.1 } else { b.1 };
            let upper = Fact { max: value.max + largest, ..value.clone() };
            let below = Fact::new([], 0).plus(-1, &value);
            let lower = Fact { max: below.max - smallest, ..below };
            // A step up cannot get too small, nor one down too large.
            let mut steps = Vec::new();
            if b.0.is_some() || change > 0 {
                steps = self.prove(&upper, state)?;
            }
            if b.0.is_some() || change < 0 {
                steps.extend(self.prove(&lower, state)?);
            }
            return Some(steps);
        }
        let goal = if minus {
            at_most(b, a, 0)
        } else {
            let terms = a.0.iter().chain(&b.0).map(|t| (t.clone(), 1));
            Fact::new(terms, largest - a.1 - b.1)
        };
        // The start of a row is a product, and may take both searches to see that the row fits.
        if goal.terms.len() < 2 || minus {
            return self.prove(&goal, state);
        }
        Prover { facts: self, state, extra: Vec::new() }.prove_fits(&goal)
    }

    /// What `x = value as T` says about `x`.
    fn converted(&self, x: &Term, value: &Operand, block: usize, state: &mut State) {
        let (Some(y), Some((from_low, from_high))) = (self.number(value), range(value.ty())) else { return };
        let (low, high) = self.range(x);
        let (zero, x_sum) = ((None, 0), (Some(x.clone()), 0));
        let from_signed = from_low < 0;
        let at = BasicBlockId(block as u32);
        let too_small = (from_low < low).then(|| at_most(&zero, &y, -low));
        let too_large = (from_high > high).then(|| at_most(&y, &zero, high));
        let steps = [too_small, too_large].into_iter().flatten().try_fold(Vec::new(), |mut steps, fits| {
            steps.extend(self.prove(&fits, state)?);
            Some(steps)
        });
        // Bits that are cut off, or that become the sign, only make a number smaller. One below zero
        // gets larger if its type loses the sign and no bits.
        let is_wide = high - low >= from_high - from_low;
        let is_less = !from_signed || steps.is_some();
        let is_more = from_signed && low == 0 && is_wide || steps.is_some();
        let is_exact = steps.is_some();
        let steps: Arc<[Step]> = steps.unwrap_or_default().into();
        for (fact, holds) in [(at_most(&x_sum, &y, 0), is_less), (at_most(&y, &x_sum, 0), is_more)] {
            if holds {
                state.learn(fact, Source::Computed(at, steps.clone()));
            }
        }
        // No other number has the same bits.
        if let (Some(t), 0) = &y
            && is_wide
            && let Some(steps) = self.prove(&not_zero(t), state)
        {
            state.learn(not_zero(x), Source::Computed(at, steps.into()));
        }
        if is_exact {
            // It is a factor only if this is known about it alone.
            if x.is_signed() && !from_signed && !self.roots.is_empty() {
                state.learn(at_most(&zero, &x_sum, 0), Source::Computed(at, steps));
            }
        }
    }

    /// What `x = lhs op rhs` says about `x`, which is none of the operands.
    fn computed(&self, x: &Term, op: BinOp, lhs: &Operand, rhs: &Operand, block: usize, state: &mut State) {
        let (a, b) = (self.number(lhs), self.number(rhs));
        let signed = x.is_signed();
        let (_, largest) = self.range(x);
        let bits = i128::BITS - largest.leading_zeros();
        if signed && !matches!(op, BinOp::Add | BinOp::Sub) {
            return;
        }
        let x = (Some(x.clone()), 0);
        let mut learn = |fact: Fact, steps: Vec<Step>| {
            state.learn(fact, Source::Computed(BasicBlockId(block as u32), steps.into()));
        };
        // The number of bits may have another type.
        let b = match (op, rhs) {
            (BinOp::Shl | BinOp::Shr, Operand::Const(MirConst::Int { val, .. })) => Some((None, *val)),
            _ => b,
        };
        // Only the lower bits of the number of bits count, so with more than there are it is another one.
        let b = b.filter(|b| !matches!(op, BinOp::Shl | BinOp::Shr) || b.0.is_none() && (0..bits.into()).contains(&b.1));
        // The upper bits of any number.
        let learn_top = |learn: &mut dyn FnMut(Fact, Vec<Step>)| {
            if let (BinOp::Shr, Some((None, by))) = (op, &b) {
                learn(at_most(&x, &(None, 0), largest >> by), Vec::new());
            }
        };
        match (op, &a, &b) {
            (BinOp::Add | BinOp::Sub, Some(a), Some(b)) => {
                let minus = op == BinOp::Sub;
                let open = Open { a: a.clone(), b: b.clone(), minus };
                let x = x.0.as_ref().expect("a term");
                let (always, unwrapped) = open.facts(x);
                let exact = self.exact(a, b, minus, x, state);
                if !signed {
                    state.learn(always.clone(), Source::Computed(BasicBlockId(block as u32), Arc::new([])));
                }
                if let Some(steps) = exact {
                    if signed {
                        state.learn(always, Source::Computed(BasicBlockId(block as u32), steps.clone().into()));
                    }
                    state.learn(unwrapped, Source::Computed(BasicBlockId(block as u32), steps.into()));
                } else if !signed {
                    // The same sum has the same value.
                    let same = state.open.iter().find(|(_, o)| **o == open).map(|(y, _)| y.clone());
                    if let Some(y) = same {
                        self.learn_equal(&(Some(x.clone()), 0), &(Some(y), 0), block, state);
                    }
                    state.open.insert(x.clone(), open);
                }
            }
            (BinOp::Rem, a, b) => {
                a.iter().for_each(|a| learn(at_most(&x, a, 0), Vec::new()));
                // Zero as the divisor traps.
                b.iter().for_each(|b| learn(at_most(&x, b, -1), Vec::new()));
            }
            (BinOp::Mul | BinOp::Shl, Some(a), Some((None, by))) | (BinOp::Mul, Some((None, by)), Some(a)) => {
                let Some(by) = factor(op, *by) else { return };
                let zero = (None, 0);
                // `by * a <= 0`, and then `by * a <= largest`
                let times = Fact::new([], 0).plus(by, &at_most(a, &zero, 0));
                let goal = Fact { max: times.max + largest, terms: times.terms.clone() };
                if let Some(steps) = self.prove(&goal, state) {
                    let steps: Arc<[Step]> = steps.into();
                    let upper = at_most(&x, &zero, 0).plus(-1, &times);
                    let lower = Fact::new([], 0).plus(-1, &upper);
                    for fact in [upper, lower] {
                        state.learn(fact, Source::Computed(BasicBlockId(block as u32), steps.clone()));
                    }
                }
            }
            (BinOp::Mul, Some((Some(Term::Local(a)), 0)), Some((Some(Term::Local(b)), 0))) if !self.roots.is_empty() && bits == 64 => {
                let all = Fact::new([(product(*a, *b, &self.roots), 1)], 0);
                learn(at_most(&x, &(None, 0), 0).plus(-1, &all), Vec::new());
                let fits = Fact { max: u64::MAX.into(), ..all.clone() };
                if let Some(steps) = (Prover { facts: self, state, extra: Vec::new() }).prove_fits(&fits) {
                    let at = BasicBlockId(block as u32);
                    state.learn(all.plus(-1, &at_most(&x, &(None, 0), 0)), Source::Computed(at, steps.into()));
                }
            }
            (BinOp::Div | BinOp::Shr, Some(a), b) => {
                if let Some(by) = b.as_ref().filter(|b| b.0.is_none()).and_then(|b| factor(op, b.1)) {
                    // `by * x <= a <= by * x + by - 1`
                    let zero = (None, 0);
                    let lower = at_most(&zero, a, 0).plus(by, &at_most(&x, &zero, 0));
                    learn(Fact::new([], i128::from(by) - 1).plus(-1, &lower), Vec::new());
                    learn(lower, Vec::new());
                }
                if let (BinOp::Div, Some((Some(Term::Local(b)), 0)), Some(Term::Local(q)), false) = (op, b, &x.0, self.roots.is_empty()) {
                    learn(at_most(&(Some(product(*q, *b, &self.roots)), 0), a, 0), Vec::new());
                }
                learn(at_most(&x, a, 0), Vec::new());
                learn_top(&mut learn);
            }
            (BinOp::Shr, None, _) => learn_top(&mut learn),
            (BinOp::BitAnd, a, b) => {
                a.iter().chain(b).for_each(|v| learn(at_most(&x, v, 0), Vec::new()));
            }
            _ => {}
        }
    }

    /// True if `flag` cannot be `value`: that would say something that is known to be wrong.
    fn never(&self, flag: LocalId, value: bool, state: &State) -> bool {
        let said = state.when.iter().filter(|((f, v, _), _)| *f == flag && *v == value);
        let opposite = |(terms, max): (&Terms, i128)| Fact::new(terms.iter().map(|(t, factor)| (t.clone(), -factor)), -max - 1);
        said.map(|((.., terms), (max, _))| opposite((terms, *max))).any(|fact| self.prove(&fact, state).is_some())
    }

    /// What `flag = rv` says about other values.
    fn flag(&self, flag: LocalId, rv: &Rvalue, block: usize, state: &mut State) {
        let learn = |value: bool, fact: Fact, source: Because, state: &mut State| {
            if !fact.terms.is_empty() {
                state.when.insert((flag, value, Arc::new(fact.terms)), (fact.max, source));
            }
        };
        // `flag` is `now` only if `op` is `if_is`.
        let follow = |op: &Operand, if_is: bool, now: bool, state: &mut State| {
            let Some(from) = whole_local(op).filter(|f| *f != flag) else {
                return;
            };
            let same: Vec<_> = (state.when.iter())
                .filter(|((f, v, _), _)| *f == from && *v == if_is)
                .map(|((_, _, terms), (max, source))| (Fact { terms: terms.to_vec(), max: *max }, source.clone()))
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
            Rvalue::AtMost { terms, max } => {
                let Some(yes) = self.sum_at_most(terms, *max) else { return };
                let no = Fact::new(yes.terms.iter().map(|(t, factor)| (t.clone(), -factor)), -yes.max - 1);
                learn(true, yes, Because::Flag(Vec::new()), state);
                learn(false, no, Because::Flag(Vec::new()), state);
            }
            Rvalue::BinaryOp { op, lhs, rhs, .. } if is_comparison(*op) => {
                let (Some(a), Some(b)) = (self.number(lhs), self.number(rhs)) else {
                    return;
                };
                let (less, not_greater) = (at_most(&a, &b, -1), at_most(&a, &b, 0));
                let (greater, not_less) = (at_most(&b, &a, -1), at_most(&b, &a, 0));
                // If one is known not to be more than the other, and they differ, it is less.
                let differ = || {
                    let sides = [(&not_greater, &less), (&not_less, &greater)];
                    let known = sides.into_iter().filter(|(f, _)| self.prove(f, state).is_some()).map(|(_, f)| f.clone());
                    // A signed number may be on either side of zero.
                    let signed = match (&a, &b) {
                        ((Some(t), 0), (None, 0)) | ((None, 0), (Some(t), 0)) if t.is_signed() => Some(not_zero(t)),
                        _ => None,
                    };
                    known.chain(signed).collect()
                };
                let (yes, no) = match op {
                    BinOp::Lt => {
                        let is = |op: &Operand, id: LocalId| whole_local(op) == Some(id);
                        let stride = self.strides.iter().find(|s| s.header == block && is(lhs, s.counter) && is(rhs, s.split));
                        let end = stride.and_then(|s| Some(at_most(&a, &self.number(&s.end)?, -s.width)));
                        ([less].into_iter().chain(end).collect(), vec![not_less])
                    }
                    BinOp::Le => (vec![not_greater], vec![greater]),
                    BinOp::Gt => (vec![greater], vec![not_greater]),
                    BinOp::Ge => (vec![not_less], vec![less]),
                    BinOp::Eq => {
                        let no: Vec<Fact> = differ();
                        (vec![not_greater, not_less], no)
                    }
                    _ => {
                        let yes: Vec<Fact> = differ();
                        (yes, vec![not_greater, not_less])
                    }
                };
                yes.into_iter().for_each(|f| learn(true, f, Because::Flag(Vec::new()), state));
                no.into_iter().for_each(|f| learn(false, f, Because::Flag(Vec::new()), state));
            }
            _ => {}
        }
    }

    /// What holds after a list got one element more or less.
    fn resized(&self, block: usize, t: &TerminatorKind, state: &State) -> Vec<(Fact, Source)> {
        let TerminatorKind::Call { callee, args, .. } = t else { return Vec::new() };
        let (Some(effect), Some(MirArg::Inout(p))) = (self.locals.effect(callee), args.first()) else { return Vec::new() };
        if !matches!(effect, LenEffect::Push | LenEffect::Remove | LenEffect::Pop) {
            return Vec::new();
        }
        let Some((Some(len), _)) = self.place_len(p) else { return Vec::new() };
        let at = BasicBlockId(block as u32);
        // No list has as many elements as there are numbers, and what gets removed was there.
        let (exact, source) = match effect {
            LenEffect::Pop => match self.prove(&Fact::new([(len.clone(), -1)], -1), state) {
                Some(steps) => (true, Source::Computed(at, steps.into())),
                None => (false, Source::Assign(at)),
            },
            _ => (true, Source::Assign(at)),
        };
        let mut next = state.moved(&len, &(None, 1), effect != LenEffect::Push, exact);
        if !exact {
            // An empty list stays empty, and none gets longer.
            let upper = state.about(&len).filter(|(.., factor)| *factor > 0);
            next.extend(upper.map(|(terms, max, source, _)| (Fact { terms: terms.clone(), max }, source.clone())));
        }
        next.iter_mut().for_each(|(_, from)| *from = source.clone());
        self.locals.terminator_changes(t, &mut |c| {
            next.retain(|(fact, _)| !fact.terms.iter().any(|(t, _)| *t != len && c.affects(t)));
        });
        next
    }

    /// The lengths that a function of `List` leaves.
    fn call_lengths(&self, callee: &MirCallee, args: &[MirArg], to: Option<&Place>, block: usize, state: &mut State) {
        if let (MirCallee::Builtin(Builtin::SliceFromParts(_) | Builtin::SliceMutFromParts(_)), [_, MirArg::Operand(n)]) =
            (callee, args)
        {
            if let (Some(len), Some(n)) = (to.and_then(|p| self.place_len(p)), self.number(n)) {
                self.learn_equal(&len, &n, block, state);
            }
            return;
        }
        let Some(effect) = self.locals.effect(callee) else { return };
        let first = args.first().and_then(|a| match a {
            MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) | MirArg::Inout(p) => self.place_len(p),
            MirArg::Operand(Operand::Const(MirConst::Str(s))) => Some((None, s.len() as i128)),
            MirArg::Operand(Operand::Const(_)) => None,
        });
        let result = to.and_then(|p| self.place_len(p));
        let (len, now) = match effect {
            LenEffect::View => (result, first),
            LenEffect::Empty => (result, Some((None, 0))),
            LenEffect::Filled => match args.first() {
                Some(MirArg::Operand(n)) => (result, self.number(n)),
                _ => return,
            },
            LenEffect::Clear => (first, Some((None, 0))),
            LenEffect::Push | LenEffect::Remove | LenEffect::Pop | LenEffect::Keep => return,
        };
        if let (Some(len), Some(now)) = (len, now) {
            self.learn_equal(&len, &now, block, state);
        }
    }

    /// What holds on the way to each block after this one.
    fn terminator(&self, block: usize, t: &TerminatorKind, mut state: State) -> Vec<(usize, Arc<State>)> {
        let at = BasicBlockId(block as u32);
        if let TerminatorKind::SwitchInt { discr, targets, otherwise, .. } = t
            && let [(value, target)] = targets.as_slice()
            && let Some(flag) = whole_local(discr)
            && *discr.ty() == Ty::Bool
            && !self.locals.is_shared(flag)
        {
            let way = |mut state: State, target: &BasicBlockId, value: bool| {
                state.decide(flag, value, Source::Branch(at));
                // Nothing reads a temporary condition twice.
                if self.unnamed[flag.0 as usize] {
                    state.when.retain(|(f, ..), _| *f != flag);
                    state.known.remove(&flag);
                }
                (target.0 as usize, Arc::new(state))
            };
            return vec![way(state.clone(), target, *value != 0), way(state, otherwise, *value == 0)];
        }
        if let TerminatorKind::Drop { .. } = t {
            self.locals.terminator_changes(t, &mut |c| self.forget(&c, &mut state));
        }
        if let TerminatorKind::Call { callee, args, destination, .. } = t {
            for a in args {
                if let (MirCallee::Fn(_), MirArg::Inout(p) | MirArg::Operand(Operand::Copy(p) | Operand::Move(p))) = (callee, a) {
                    self.passed(block, p, &mut state);
                }
            }
            let resized = self.resized(block, t, &state);
            self.locals.terminator_changes(t, &mut |c| self.forget(&c, &mut state));
            resized.into_iter().for_each(|(fact, source)| state.learn(fact, source));
            self.call_lengths(callee, args, destination.as_ref(), block, &mut state);
            if let Some(d) = destination
                && d.projection.is_empty()
                && let Some(x) = self.local(d.local)
                && let Some(len) = self.locals.len_of(callee, args).filter(|t| self.follows(t))
            {
                self.learn_equal(&(Some(x), 0), &(Some(len), 0), block, &mut state);
            }
            if let Some((d, op, lhs, rhs)) = self.bit_op(t)
                && let Some(x) = self.local(d.local)
                && [lhs, rhs].iter().all(|op| whole_local(op) != Some(d.local))
            {
                self.computed(&x, op, lhs, rhs, block, &mut state);
            }
            if let Some(d) = destination
                && d.projection.is_empty()
                && self.flags[d.local.0 as usize]
                && !self.locals.is_shared(d.local)
                && let Some((len, true)) = self.locals.measured(callee, args).filter(|(t, _)| self.follows(t))
            {
                for (is_empty, fact) in [(true, Fact::new([(len.clone(), 1)], 0)), (false, Fact::new([(len, -1)], -1))] {
                    state.when.insert((d.local, is_empty, Arc::new(fact.terms)), (fact.max, Because::Flag(Vec::new())));
                }
            }
            if let (MirCallee::Builtin(Builtin::Assert), Some(MirArg::Operand(cond))) = (callee, args.first())
                && let Some(flag) = whole_local(cond).filter(|f| !self.locals.is_shared(*f))
            {
                state.decide(flag, true, Source::Assert(at));
            }
        }
        let state = Arc::new(state);
        t.successors().into_iter().map(|t| (t.0 as usize, state.clone())).collect()
    }
}
