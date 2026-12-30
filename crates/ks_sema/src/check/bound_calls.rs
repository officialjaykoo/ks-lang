//! In a generic body, `t.go()` on a `T: Q` is the `go` of `Q`, whatever else the type has that the body
//! is used with.
//!
//! Each copy of a generic body is checked with the real types, where a method of the type itself, a
//! field with a function or another trait could win. The check with stand-ins (`generic_bodies`) sees
//! only the bounds. So it notes the trait of each such call, and a copy notes what it called. If they
//! differ, which is rare, the program is checked again with the traits given.
//!
//! A `T: SimdElem` has no stand-in: its body is checked once with each type. There a value is a `T` if its type
//! is that of `T` each time and `T` was more than one type.

use std::collections::HashMap;

use ks_syntax::{Expr, Span};

use crate::hir::Ty;

use super::methods::has_callable_field;
use super::modules::{TargetKey, OF_STD, PRELUDE_MOD};
use super::mono::MonoContext;
use super::FnChecker;

/// The module, the place and the name of the method.
type Call = (usize, usize, usize, String);
pub(super) type TraitKey = (usize, String);

/// The type for a `T: SimdElem` in one check of a body, and the traits of its bounds.
pub(super) type Elem = (Ty, Vec<TraitKey>);

#[derive(Default)]
pub(super) struct BoundCalls {
    /// The trait of each call that a copy got wrong in the first check.
    given: HashMap<Call, TraitKey>,
    /// The call that is checked, if it is one of `given`: the type before the dot, the method and the trait.
    inside: Option<Inside>,
    /// What the bounds of the body mean.
    of_bounds: HashMap<Call, TraitKey>,
    /// What copies called. `None` is a method of the type, a field, or more than one trait.
    of_copies: HashMap<Call, Vec<Option<TraitKey>>>,
    /// The generic body that is checked with stand-ins for its own type parameters.
    pub(super) body: Option<(usize, Span)>,
    /// Those of that body with `SimdElem`, with only the traits that matter for the method in `of_elems`.
    pub(super) elems: Vec<Elem>,
    /// Each check of a call in such a body: the type before the dot, and `elems`.
    of_elems: HashMap<Call, Vec<(Ty, Vec<Elem>)>>,
}

pub(super) struct Inside {
    target: TargetKey,
    method: String,
    of: TraitKey,
}

impl BoundCalls {
    pub(super) fn with(given: HashMap<Call, TraitKey>) -> Self {
        Self { given, ..Self::default() }
    }

    /// The calls to check again, with their traits.
    pub(super) fn wrong(&self) -> HashMap<Call, TraitKey> {
        let is_wrong = |(call, of): &(&Call, &TraitKey)| {
            self.of_copies.get(*call).is_some_and(|found| found.iter().any(|f| f.as_ref() != Some(*of)))
        };
        let of_elems: HashMap<Call, TraitKey> =
            self.of_elems.iter().filter_map(|(call, checks)| Some((call.clone(), trait_of_elem(checks)?))).collect();
        self.of_bounds.iter().chain(&of_elems).filter(is_wrong).map(|(call, of)| (call.clone(), of.clone())).collect()
    }

    /// Goes to another call and returns the one before.
    pub(super) fn enter(&mut self, call: Option<Inside>) -> Option<Inside> {
        std::mem::replace(&mut self.inside, call)
    }

    pub(super) fn is_inside(&self, method: &str) -> bool {
        self.inside.as_ref().is_some_and(|i| i.method == method)
    }

    /// True if a copy of `body`, which failed, could be right with the traits of the bounds.
    pub(super) fn is_open(&self, (module, body): (usize, Span)) -> bool {
        self.of_copies.keys().any(|(m, start, end, _)| *m == module && body.start <= *start && *end <= body.end)
    }
}

/// The trait of the only bound with the method, if the value is a `T` in all these checks.
fn trait_of_elem(checks: &[(Ty, Vec<Elem>)]) -> Option<TraitKey> {
    let (first, elems) = checks.first()?;
    let is_elem = |k: &usize| {
        checks.iter().all(|(ty, elems)| elems[*k].0 == *ty) && checks.iter().any(|(ty, _)| ty != first)
    };
    let mut traits: Vec<&TraitKey> = (0..elems.len()).filter(is_elem).flat_map(|k| &elems[k].1).collect();
    traits.dedup();
    if let [of] = traits[..] { Some(of.clone()) } else { None }
}

impl MonoContext<'_> {
    /// The trait that has to have the method, for a call that a bound decides.
    pub(super) fn trait_of_call(&self, from_mod: usize, target: &TargetKey, method: &str) -> Option<&TraitKey> {
        let i = self.bound_calls.inside.as_ref()?;
        (from_mod != PRELUDE_MOD && i.method == method && i.target == *target).then_some(&i.of)
    }
}

impl FnChecker<'_, '_> {
    /// The call `base.method(..)`, if a bound decides its trait.
    pub(super) fn call_of_bound(&mut self, base: &Expr, method: &str, span: Span) -> Option<Inside> {
        if self.mono.bound_calls.given.is_empty() || method.starts_with(OF_STD) {
            return None;
        }
        let call = (self.mod_id, span.start, span.end, method.to_string());
        let of = self.mono.bound_calls.given.get(&call)?.clone();
        let ty = self.peek_expr_type(base).ok()?;
        Some(Inside { target: TargetKey::from_ty(&ty, self.mono)?, method: call.3, of })
    }

    /// Notes which trait has the method of a call in a generic body.
    pub(super) fn note_call(&mut self, recv_ty: &Ty, method: &str, span: Span) {
        if !self.varies || self.mod_id == PRELUDE_MOD || !self.mono.bound_calls.given.is_empty() {
            return;
        }
        let call = (self.mod_id, span.start, span.end, method.to_string());
        let own_body = (self.mono.bound_calls.body)
            .is_some_and(|(m, body)| m == self.mod_id && body.start <= span.start && span.end <= body.end);
        let traits = self.mono.traits_with_method(self.mod_id, recv_ty, method);
        let one = if let [of] = &traits[..] { Some(of.clone()) } else { None };
        if own_body {
            if let Some(of) = one.filter(|_| self.mono.is_stand_in(recv_ty)) {
                self.mono.bound_calls.of_bounds.entry(call).or_insert(of);
            } else if self.mono.bound_calls.elems.iter().any(|(ty, _)| ty == recv_ty) || self.mono.bound_calls.of_elems.contains_key(&call) {
                let mut elems = self.mono.bound_calls.elems.clone();
                for (_, traits) in &mut elems {
                    traits.retain(|of| self.mono.trait_defs[of].1.methods.iter().any(|m| m.name == method));
                }
                self.mono.bound_calls.of_elems.entry(call).or_default().push((recv_ty.clone(), elems));
            }
            return;
        }
        let is_own = has_callable_field(self.mono, recv_ty, method)
            || TargetKey::from_ty(recv_ty, self.mono)
                .is_some_and(|tk| self.mono.impls.with_method(&tk, method).iter().any(|(m, _)| *m != PRELUDE_MOD));
        if !is_own && traits.is_empty() {
            return;
        }
        let found = self.mono.bound_calls.of_copies.entry(call).or_default();
        let one = one.filter(|_| !is_own);
        if !found.contains(&one) {
            found.push(one);
        }
    }
}
