//! What holds at one point: facts, how they follow a change, and where paths meet.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::ir::*;

use super::locals::{Change, LocalSet};
use super::products::{Roots, times};
use super::repeats::Expr;

pub(super) type Terms = Vec<(Term, i64)>;

/// How many facts are kept at one point, and how many of them may be other than `is_simple`.
pub(super) const MAX_FACTS: usize = 512;
const MAX_OTHERS: usize = 64;
/// How many facts depend on a flag, not counting what its condition says itself.
const MAX_WHEN: usize = 256;

/// True for `a - b <= c`, `a <= c` and `-b <= c` about numbers that are not products. `Prover::chain`
/// finds all that follows from these.
pub(in crate::passes) fn is_simple(terms: &[(Term, i64)]) -> bool {
    let is_product = |t: &Term| matches!(t, Term::Product(..));
    match terms {
        [(t, 1 | -1)] => !is_product(t),
        [(t, a), (u, b)] => a.abs() == 1 && a + b == 0 && !is_product(t) && !is_product(u),
        _ => false,
    }
}

/// More sums than this are not worth it when a variable changes.
pub(super) const MAX_SUMS: usize = 16;

/// Facts with more terms than this are not looked for where ways through the body meet.
pub(super) const MAX_MERGED_TERMS: usize = 3;
/// Facts with larger factors are not kept: nothing indexes with them.
pub(super) const MAX_FACTOR: i64 = 1 << 20;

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

/// Where a fact in `State::when` comes from.
#[derive(Debug, Clone)]
pub(super) enum Because {
    /// The local is the comparison that says so, together with these steps.
    Flag(Vec<Step>),
    Known(Source),
}

/// What holds at one point.
#[derive(Debug, Default, Clone)]
pub struct State {
    /// The largest value that these terms add up to. The states of a body share the terms.
    pub(super) facts: BTreeMap<Arc<Terms>, (i128, Source)>,
    /// Facts that hold if a `bool` local has a value.
    pub(super) when: BTreeMap<(LocalId, bool, Arc<Terms>), (i128, Because)>,
    /// `bool` locals with a known value.
    pub(super) known: BTreeMap<LocalId, bool>,
    /// Numbers that are a sum or a difference which may have wrapped.
    pub(super) open: BTreeMap<Term, Open>,
    /// What the locals of `Facts::repeats` were computed from.
    pub(super) same: BTreeMap<Term, Expr>,
}

/// `a + b`, or `a - b` if `minus`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Open {
    pub(super) a: Sum,
    pub(super) b: Sum,
    pub(super) minus: bool,
}

impl Open {
    /// What holds about `x`, which is this: always, and only if it did not wrap.
    pub(super) fn facts(&self, x: &Term) -> (Fact, Fact) {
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

    pub(in crate::passes) fn get(&self, terms: &Terms) -> Option<(i128, &Source)> {
        self.facts.get(terms).map(|(max, source)| (*max, source))
    }

    pub(in crate::passes) fn all(&self) -> impl Iterator<Item = (&Terms, i128, &Source)> {
        self.facts.iter().map(|(terms, (max, source))| (&**terms, *max, source))
    }

    pub(in crate::passes) fn simple(&self) -> impl Iterator<Item = (&Terms, i128, &Source)> {
        self.facts.iter().filter(|(terms, _)| is_simple(terms)).map(|(terms, (max, source))| (&**terms, *max, source))
    }

    /// True if there are facts other than the simple ones.
    pub(in crate::passes) fn has_others(&self) -> bool {
        self.facts.keys().any(|terms| !is_simple(terms))
    }

    pub(in crate::passes) fn size(&self) -> usize {
        1 + self.facts.len() + self.when.len()
    }

    /// Whether there is place for a fact about `terms`, which is not here yet. The others never take
    /// it away from the simple ones.
    fn has_room(&self, terms: &Terms) -> bool {
        self.facts.len() < MAX_FACTS && (is_simple(terms) || self.facts.keys().filter(|t| !is_simple(t)).count() < MAX_OTHERS)
    }

    /// The facts that mention `t`, with its factor in them.
    pub(in crate::passes) fn about<'a>(&'a self, t: &'a Term) -> impl Iterator<Item = (&'a Terms, i128, &'a Source, i64)> + 'a {
        self.facts.iter().filter_map(move |(terms, (max, source))| {
            let (_, factor) = terms.iter().find(|(u, _)| u == t)?;
            Some((&**terms, *max, source, *factor))
        })
    }

    pub(super) fn learn(&mut self, fact: Fact, source: Source) {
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
    pub(super) fn moved(&self, t: &Term, by: &Sum, minus: bool, exact: bool) -> Vec<(Fact, Source)> {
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
    pub(super) fn moved_products(&self, x: LocalId, by: i64, roots: &Roots) -> Vec<Fact> {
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

    pub(super) fn forget(&mut self, change: &Change, roots: &Roots) {
        self.same.retain(|x, expr| !change.affects(x) && ![&expr.a.0, &expr.b.0].into_iter().flatten().any(|t| change.affects(t)));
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
    pub(super) fn decide(&mut self, flag: LocalId, value: bool, source: Source) {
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
    pub(super) fn keep_live(&mut self, live: &LocalSet, roots: &Roots) {
        self.known.retain(|flag, _| live.contains(*flag));
        self.when.retain(|(flag, ..), _| live.contains(*flag));
        let terms = self.facts.keys().chain(self.when.keys().map(|(_, _, terms)| terms));
        let is_live = |t: &Term| t.roots().iter().all(|id| live.contains(*id));
        self.open.retain(|x, open| is_live(x) && [&open.a.0, &open.b.0].into_iter().flatten().all(is_live));
        self.same.retain(|x, expr| is_live(x) && [&expr.a.0, &expr.b.0].into_iter().flatten().all(is_live));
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
        out.same = first.same.clone();
        out.same.retain(|x, expr| rest.iter().all(|s| s.same.get(x) == Some(expr)));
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
    pub(super) fn implies(&self, other: &State) -> bool {
        let known = |terms: &Terms, most: i128| self.facts.get(terms).is_some_and(|(max, _)| *max <= most);
        other.facts.iter().all(|(terms, (max, _))| known(terms, *max))
            && other.known.iter().all(|(flag, value)| self.known.get(flag) == Some(value))
            && other.open.iter().all(|(x, open)| self.open.get(x) == Some(open))
            && other.same.iter().all(|(x, expr)| self.same.get(x) == Some(expr))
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
    pub(super) fn loosen(&mut self, steps: &[(Term, bool)], rings: &[Term]) {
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
    pub(super) fn shrink(&mut self, new: &State, strict: bool) -> bool {
        let size = |s: &Self| (s.facts.len(), s.when.len(), s.known.len(), s.open.len(), s.same.len());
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
        self.same.retain(|x, expr| new.same.get(x) == Some(expr));
        weaker || before != size(self)
    }
}

/// A local, a field or a length plus a number, or just a number.
pub type Sum = (Option<Term>, i128);

/// `a - b <= by`
pub fn at_most(a: &Sum, b: &Sum, by: i128) -> Fact {
    let terms = a.0.iter().map(|t| (t.clone(), 1)).chain(b.0.iter().map(|t| (t.clone(), -1)));
    Fact::new(terms, by + b.1 - a.1)
}
