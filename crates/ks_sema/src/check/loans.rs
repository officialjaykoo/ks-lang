//! The loan check: rejects uses of a view after its source changed, moved or went out of scope,
//! and calls that change a value one of their other arguments views.
//!
//! Runs over the access list of a function (`crate::access`). A value that holds views carries
//! *loans*: the paths it borrows. An access that conflicts with a loan ends it, and using a value
//! with an ended loan is an error (E0041). Views stored in a value merge into the value's loans.
//!
//! Signatures stand in for callee bodies: a result, or an `inout` argument, may borrow from every
//! argument whose type can supply such a view. Closures are the exception. Their type names their
//! body, so a call runs the body against the caller's own state.
//!
//! Not checked here yet: strict exclusivity of `SliceMut`, `with_mut`-style accesses that reach
//! their own container, and `par for`.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use ks_syntax::{ParamConv, Span};

use crate::access::{
    access_list, AccessArg, AccessCx, AccessKind, AccessOp, Base, CaptureSource, Path, Step, Val,
};
use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::moves::CaptureRoot;
use super::{FnChecker, SemaError};

/// Longer paths are cut here, so recursive types cannot grow them forever. A cut path covers
/// more storage, never less.
const MAX_STEPS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Root {
    Var(CaptureRoot),
    /// A temporary of body `.0` holding value `.1`.
    Temp(usize, Val),
}

/// Storage named the same way in every closure body.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    root: Root,
    steps: Vec<Step>,
}

impl Place {
    fn join(&self, rest: &[Step]) -> Place {
        let steps = self.steps.iter().chain(rest).take(MAX_STEPS).copied().collect();
        Place { root: self.root, steps }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LoanKind {
    View,
    /// A by-reference capture: the closure sees later changes, but needs the value to exist.
    Capture { mutable: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Loan {
    place: Place,
    kind: LoanKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Changed,
    Moved,
    Dropped,
}

/// Why a loan ended.
#[derive(Debug, Clone)]
struct Ended {
    source: Rc<str>,
    how: How,
}

type Loans = BTreeMap<Loan, Option<Ended>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Holder {
    Var(CaptureRoot),
    Val(usize, Val),
}

#[derive(Clone, Default)]
struct State {
    live: bool,
    held: BTreeMap<Holder, Loans>,
}

impl State {
    /// Merges `other` into `self`; returns true if `self` gained a loan or an ended loan.
    fn join(&mut self, other: &State) -> bool {
        if !other.live {
            return false;
        }
        if !self.live {
            *self = other.clone();
            return true;
        }
        let mut grew = false;
        for (holder, loans) in &other.held {
            grew |= join_loans(self.held.entry(*holder).or_default(), loans);
        }
        grew
    }
}

fn join_loans(into: &mut Loans, from: &Loans) -> bool {
    let mut grew = false;
    for (loan, ended) in from {
        match into.get_mut(loan) {
            None => {
                into.insert(loan.clone(), ended.clone());
                grew = true;
            }
            Some(have) if have.is_none() && ended.is_some() => {
                *have = ended.clone();
                grew = true;
            }
            Some(_) => {}
        }
    }
    grew
}

/// A place an access reaches. `weak`: reached through a view, so only views of what lies inside
/// the place end; other views of the same container stay in bounds.
struct Target {
    place: Place,
    weak: bool,
    ended: Option<Ended>,
}

impl Target {
    fn conflicts(&self, loan: &Place) -> bool {
        if loan.root != self.place.root {
            return false;
        }
        let shared = loan.steps.iter().zip(&self.place.steps).all(|(a, b)| a == b);
        let inside = loan.steps.get(self.place.steps.len()..);
        // What a view points at does not change with the variable holding the view.
        shared && inside.map_or(!self.weak, |rest| !rest.contains(&Step::Deref))
    }
}

/// A local that is a pointer to other storage.
#[derive(Clone)]
enum Alias {
    /// Points at whatever the local's own loans name.
    Held,
    /// A closure parameter bound to exactly these places.
    Exact(Loans),
    /// A closure parameter that receives some element of one of these places.
    Element(Loans),
}

struct Body<'c> {
    locals: &'c [HirLocal],
    ops: Rc<Vec<AccessOp>>,
}

struct Frame {
    body: usize,
    /// `inout` parameters whose stored views the caller sees after the return.
    inout_params: Vec<usize>,
    exits: State,
    ret: Loans,
}

struct LoopExits {
    breaks: State,
    continues: State,
}

/// The views a type can hold: element types of the storage they point into.
#[derive(Default)]
struct Kinds {
    any: bool,
    elems: Vec<Ty>,
}

struct LoanCheck<'c, 'a, 'm> {
    ck: &'c FnChecker<'a, 'm>,
    st: State,
    frames: Vec<Frame>,
    loops: Vec<LoopExits>,
    bodies: HashMap<usize, Body<'c>>,
    alias: HashMap<Root, Alias>,
    /// Closures created by this function, by the id of their call function.
    closures: HashMap<usize, usize>,
    kinds: RefCell<HashMap<Ty, Rc<Kinds>>>,
}

/// What the parameters of a closure call receive.
struct ParamLoans {
    alias: Option<Alias>,
    held: Loans,
}

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_loans(
        &self,
        params: &[HirParam],
        body: &HirBlock,
        span: Span,
    ) -> Result<(), SemaError> {
        let ops = self.accesses(&self.locals, params, body, span);
        if !self.mentions_views(&ops) {
            return Ok(());
        }
        let mut check = LoanCheck {
            ck: self,
            st: State { live: true, held: BTreeMap::new() },
            frames: Vec::new(),
            loops: Vec::new(),
            bodies: HashMap::new(),
            alias: HashMap::new(),
            closures: HashMap::new(),
            kinds: RefCell::new(HashMap::new()),
        };
        check.bodies.insert(self.body_id, Body { locals: &self.locals, ops: Rc::new(ops) });
        check.bind_own_params(self.body_id, params);
        check.run_body(self.body_id, params)?;
        Ok(())
    }

    fn accesses(
        &self,
        locals: &[HirLocal],
        params: &[HirParam],
        body: &HirBlock,
        span: Span,
    ) -> Vec<AccessOp> {
        let cx = AccessCx {
            enums: &self.mono.enums,
            is_copy: &|t| self.mono.ty_is_copy(t),
            param_conv: &|f, i| self.mono.fn_sigs[f].params[i].0,
        };
        access_list(&cx, locals, params, body, span)
    }

    fn mentions_views(&self, ops: &[AccessOp]) -> bool {
        let mut seen: HashMap<Ty, bool> = HashMap::new();
        for l in &self.locals {
            seen.entry(l.ty.clone()).or_insert_with(|| self.mono.ty_holds_view(&l.ty));
        }
        fn walk(ck: &FnChecker<'_, '_>, ops: &[AccessOp], seen: &mut HashMap<Ty, bool>) {
            for op in ops {
                match op {
                    AccessOp::Call { ret: ty, .. } | AccessOp::Derive { ty: Some(ty), .. }
                        if !seen.contains_key(ty) =>
                    {
                        seen.insert(ty.clone(), ck.mono.ty_holds_view(ty));
                    }
                    AccessOp::Branch(arms) => arms.iter().for_each(|a| walk(ck, a, seen)),
                    AccessOp::Loop(body) => walk(ck, body, seen),
                    _ => {}
                }
            }
        }
        walk(self, ops, &mut seen);
        seen.values().any(|v| *v)
    }
}

impl<'c> LoanCheck<'c, '_, '_> {
    // ---- types ----

    fn holds_view(&self, ty: &Ty) -> bool {
        let k = self.kinds(ty);
        k.any || !k.elems.is_empty()
    }

    fn kinds(&self, ty: &Ty) -> Rc<Kinds> {
        if let Some(k) = self.kinds.borrow().get(ty) {
            return k.clone();
        }
        let mut k = Kinds::default();
        if self.ck.mono.ty_holds_view(ty) {
            self.collect_kinds(ty, &mut k, &mut HashSet::new());
            // A view type with no visible element type, e.g. a guard.
            k.any |= k.elems.is_empty();
        }
        let k = Rc::new(k);
        self.kinds.borrow_mut().insert(ty.clone(), k.clone());
        k
    }

    fn collect_kinds(&self, ty: &Ty, out: &mut Kinds, seen: &mut HashSet<Ty>) {
        match ty {
            Ty::Str => out.elems.push(Ty::U8),
            Ty::Slice(e) | Ty::SliceMut(e) => {
                out.elems.push((**e).clone());
                self.collect_kinds(e, out, seen);
            }
            Ty::Closure(_) | Ty::FnSig { .. } | Ty::CapturePtr { .. } => out.any = true,
            Ty::Struct(id) if seen.insert(ty.clone()) => {
                if self.is_view_struct(ty) {
                    self.view_struct_kinds(ty, out);
                }
                for t in self.ck.mono.struct_origin[*id].2.iter() {
                    self.collect_kinds(t, out, seen);
                }
                for (_, t) in &self.ck.mono.structs[*id].fields {
                    self.collect_kinds(t, out, seen);
                }
            }
            Ty::Enum(id) if seen.insert(ty.clone()) => {
                for (_, t) in self.ck.mono.enums[*id].variants.iter().flat_map(|v| &v.fields) {
                    self.collect_kinds(t, out, seen);
                }
            }
            Ty::Tuple(ts) => ts.iter().for_each(|t| self.collect_kinds(t, out, seen)),
            Ty::Array { elem, .. } => self.collect_kinds(elem, out, seen),
            _ => {}
        }
    }

    /// What a std view struct points into. Its type arguments name the elements it views.
    fn view_struct_kinds(&self, ty: &Ty, out: &mut Kinds) {
        let targs = match ty {
            Ty::Struct(id) => &self.ck.mono.struct_origin[*id].2,
            _ => return,
        };
        match self.std_name(ty) {
            Some("Chars" | "Lines" | "Split") => out.elems.push(Ty::U8),
            // The region does not show the types allocated in it.
            Some("RegionBox") => out.any = true,
            _ if targs.is_empty() => out.any = true,
            _ => out.elems.extend(targs.iter().cloned()),
        }
    }

    fn std_name(&self, ty: &Ty) -> Option<&str> {
        let Ty::Struct(id) = ty else {
            return None;
        };
        let (module, name, _) = &self.ck.mono.struct_origin[*id];
        (*module == PRELUDE_MOD).then_some(name.as_str())
    }

    /// A std struct that is a view itself (iterators, guards, scopes), rather than one holding
    /// views in its fields or type arguments.
    fn is_view_struct(&self, ty: &Ty) -> bool {
        let Ty::Struct(id) = ty else {
            return false;
        };
        let (module, _, targs) = &self.ck.mono.struct_origin[*id];
        let second_class = |t: &Ty| self.ck.mono.ty_is_second_class(t);
        *module == PRELUDE_MOD
            && second_class(ty)
            && !targs.iter().any(second_class)
            && !self.ck.mono.structs[*id].fields.iter().any(|(_, t)| second_class(t))
    }

    /// True if a value of type `ty` owns storage that a view of one of `kinds` could point into.
    fn owns(&self, ty: &Ty, kinds: &Kinds) -> bool {
        if kinds.any {
            return match self.std_name(ty) {
                // Allocating more never moves what a region holds, and its views cannot leave the
                // region block (E0035). The other two are ids, not storage.
                Some("Region" | "RegionId" | "Handle") => false,
                _ => {
                    ty.is_aggregate() && !self.is_view_struct(ty) && !matches!(ty, Ty::Closure(_))
                }
            };
        }
        kinds.elems.iter().any(|e| self.owns_elem(ty, e, &mut HashSet::new()))
    }

    fn owns_elem(&self, ty: &Ty, elem: &Ty, seen: &mut HashSet<Ty>) -> bool {
        let mut buffer = |t: &Ty| t == elem || self.owns_elem(t, elem, seen);
        match ty {
            Ty::Ptr(t) | Ty::Array { elem: t, .. } => buffer(t),
            Ty::BoxedFn { .. } => true,
            Ty::Struct(id) => {
                if self.is_view_struct(ty) || !seen.insert(ty.clone()) {
                    return false;
                }
                // Some std containers keep their buffer as an address, so its element type only
                // shows in the type arguments.
                let (module, _, targs) = &self.ck.mono.struct_origin[*id];
                let targs = if *module == PRELUDE_MOD { targs.as_slice() } else { &[] };
                targs.iter().any(|t| t == elem || self.owns_elem(t, elem, seen))
                    || self.ck.mono.structs[*id]
                        .fields
                        .iter()
                        .any(|(_, t)| self.owns_elem(t, elem, seen))
            }
            Ty::Closure(id) => {
                let env = Ty::Struct(self.ck.mono.closures[*id].env_struct_id);
                self.owns_elem(&env, elem, seen)
            }
            Ty::Enum(id) => {
                seen.insert(ty.clone())
                    && self.ck.mono.enums[*id]
                        .variants
                        .iter()
                        .flat_map(|v| &v.fields)
                        .any(|(_, t)| self.owns_elem(t, elem, seen))
            }
            Ty::Tuple(ts) => ts.iter().any(|t| self.owns_elem(t, elem, seen)),
            _ => false,
        }
    }

    /// True if a view held by a `from` value can end up in a value holding `to` views.
    fn flows(&self, from: &Ty, to: &Kinds) -> bool {
        let from = self.kinds(from);
        let holds = |k: &Kinds| k.any || !k.elems.is_empty();
        if from.any || to.any {
            return holds(&from) && holds(to);
        }
        from.elems.iter().any(|f| {
            to.elems.iter().any(|t| f == t || self.owns_elem(f, t, &mut HashSet::new()))
        })
    }

    /// True if dropping a `ty` runs code that looks through a view it holds. Containers only
    /// free their buffer and drop their elements.
    fn drop_uses_view(&self, ty: &Ty, seen: &mut HashSet<Ty>) -> bool {
        if !self.holds_view(ty) || !seen.insert(ty.clone()) {
            return false;
        }
        let own_drop = self.ck.mono.ty_has_own_drop(ty);
        match ty {
            Ty::Struct(id) => {
                let (module, _, targs) = &self.ck.mono.struct_origin[*id];
                let fields = &self.ck.mono.structs[*id].fields;
                if own_drop {
                    *module != PRELUDE_MOD
                        // A region only frees its chunks: what it holds has no `drop`.
                        || self.is_view_struct(ty) && self.std_name(ty) != Some("Region")
                        || targs.iter().any(|t| self.drop_uses_view(t, seen))
                } else {
                    fields.iter().any(|(_, t)| self.drop_uses_view(t, seen))
                }
            }
            Ty::Enum(id) => {
                own_drop
                    || self.ck.mono.enums[*id]
                        .variants
                        .iter()
                        .flat_map(|v| &v.fields)
                        .any(|(_, t)| self.drop_uses_view(t, seen))
            }
            Ty::Closure(id) => {
                let env = Ty::Struct(self.ck.mono.closures[*id].env_struct_id);
                self.drop_uses_view(&env, seen)
            }
            Ty::Tuple(ts) => ts.iter().any(|t| self.drop_uses_view(t, seen)),
            Ty::Array { elem, .. } => self.drop_uses_view(elem, seen),
            _ => false,
        }
    }

    /// True if a callee can write through a value of type `ty` that it received by value.
    fn is_exclusive_view(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::SliceMut(_))
            || matches!(self.std_name(ty), Some("MutElem" | "SliceMutIter" | "MapIterMut"))
    }

    fn closures_in(&self, ty: &Ty, seen: &mut HashSet<Ty>, out: &mut Vec<usize>) {
        match ty {
            Ty::Closure(id) => {
                if self.bodies.contains_key(&(id + 1)) && !out.contains(id) {
                    out.push(*id);
                }
            }
            Ty::Struct(id) if seen.insert(ty.clone()) => {
                for (_, t) in &self.ck.mono.structs[*id].fields {
                    self.closures_in(t, seen, out);
                }
            }
            Ty::Enum(id) if seen.insert(ty.clone()) => {
                for (_, t) in self.ck.mono.enums[*id].variants.iter().flat_map(|v| &v.fields) {
                    self.closures_in(t, seen, out);
                }
            }
            Ty::Tuple(ts) => ts.iter().for_each(|t| self.closures_in(t, seen, out)),
            Ty::Array { elem, .. } => self.closures_in(elem, seen, out),
            _ => {}
        }
    }

    // ---- names and errors ----

    fn source_name(&self, root: Root) -> Rc<str> {
        match root {
            Root::Temp(..) => "a temporary value".into(),
            Root::Var(v) => match self.var_name(v) {
                Some(n) if n.starts_with("__") => "a temporary value".into(),
                Some(n) => format!("`{n}`").into(),
                None => "a captured value".into(),
            },
        }
    }

    fn var_name(&self, root: CaptureRoot) -> Option<&str> {
        match root {
            CaptureRoot::Local { body, id } => {
                self.bodies.get(&body).map(|b| b.locals[id].name.as_str())
            }
            CaptureRoot::EnvField { body, field } => {
                self.ck.mono.closure_captures[body - 1].get(field).map(|(n, _)| n.as_str())
            }
        }
    }

    fn error(code: &'static str, message: String, hint: &str, span: Span) -> SemaError {
        SemaError { code, message, hint: Some(hint.into()), span, fixes: Vec::new() }
    }

    fn stale(&self, user: Option<CaptureRoot>, ended: &Ended, span: Span) -> SemaError {
        let Ended { source, how } = ended;
        let what = match how {
            How::Changed => "changed",
            How::Moved => "was moved",
            How::Dropped => "was dropped",
        };
        let name = user.and_then(|r| self.var_name(r));
        let message = match name {
            Some(n) if n.starts_with("__") => {
                format!("this loop iterates over a view of {source}, but {source} {what} during the loop")
            }
            Some(n) => format!("use of `{n}` after {source} {what}: it borrows from {source}"),
            None => format!("use of a view after {source} {what}: it borrows from {source}"),
        };
        let hint = match how {
            How::Dropped => "keep the value it borrows from in a variable that lives longer, or copy the data out",
            _ => "make the view again after the change, finish using it before the change, or copy the data out first",
        };
        Self::error("E0041", message, hint, span)
    }

    fn check_live(
        &self,
        user: Option<CaptureRoot>,
        loans: &Loans,
        span: Span,
    ) -> Result<(), SemaError> {
        match loans.values().flatten().next() {
            Some(ended) => Err(self.stale(user, ended, span)),
            None => Ok(()),
        }
    }

    // ---- places ----

    fn body(&self) -> usize {
        self.frames.last().map_or(self.ck.body_id, |f| f.body)
    }

    fn val(&self, v: Val) -> Loans {
        self.st.held.get(&Holder::Val(self.body(), v)).cloned().unwrap_or_default()
    }

    fn set(&mut self, holder: Holder, loans: Loans) {
        if loans.is_empty() {
            self.st.held.remove(&holder);
        } else {
            self.st.held.insert(holder, loans);
        }
    }

    fn set_val(&mut self, v: Val, loans: Loans) {
        self.set(Holder::Val(self.body(), v), loans);
    }

    /// The variable `path` starts at, looking through closure environments.
    fn root<'p>(&self, path: &'p Path) -> (Root, &'p [Step]) {
        let body = self.body();
        let id = match path.base {
            Base::Temp(v) => return (Root::Temp(body, v), &path.steps),
            Base::Local(id) => id,
        };
        let is_closure = body != self.ck.body_id;
        if is_closure
            && id == 0
            && let [Step::Field(f), rest @ ..] = path.steps.as_slice()
            && let Some((_, root)) = self.ck.mono.closure_captures[body - 1].get(*f)
        {
            return (Root::Var(*root), rest);
        }
        (Root::Var(CaptureRoot::Local { body, id }), &path.steps)
    }

    /// Everything the value in `root` may borrow from, including views stored in it by others.
    fn loans_of(&self, root: Root) -> Loans {
        let Root::Var(var) = root else {
            return Loans::new();
        };
        let mut out = self.st.held.get(&Holder::Var(var)).cloned().unwrap_or_default();
        if let Some(Alias::Exact(to) | Alias::Element(to)) = self.alias.get(&root) {
            for loan in to.keys().filter(|l| l.place.root != root) {
                join_loans(&mut out, &self.loans_of(loan.place.root));
            }
        }
        out
    }

    /// The storage an access to `path` reaches.
    fn targets(&self, path: &Path) -> Vec<Target> {
        let (root, steps) = self.root(path);
        let through = |loans: &Loans, first: Option<Step>, rest: &[Step], weak: bool| {
            loans
                .iter()
                .filter(|(l, _)| l.kind == LoanKind::View)
                .map(|(l, ended)| Target {
                    place: l.place.join(first.as_slice()).join(rest),
                    weak,
                    ended: ended.clone(),
                })
                .collect::<Vec<_>>()
        };
        if let Some(at) = steps.iter().rposition(|s| *s == Step::Deref) {
            return through(&self.loans_of(root), None, &steps[at + 1..], true);
        }
        match self.alias.get(&root) {
            Some(Alias::Held) => through(&self.loans_of(root), None, steps, true),
            Some(Alias::Exact(to)) => through(to, None, steps, false),
            Some(Alias::Element(to)) => through(to, Some(Step::Index), steps, true),
            None => {
                let place = Place { root, steps: Vec::new() }.join(steps);
                vec![Target { place, weak: false, ended: None }]
            }
        }
    }

    fn view_of(&self, path: &Path) -> Loans {
        let loan = |t: Target| (Loan { place: t.place, kind: LoanKind::View }, t.ended);
        self.targets(path).into_iter().map(loan).collect()
    }

    /// Ends every loan that `target` conflicts with.
    fn end(&mut self, target: &Target, how: How) {
        let source = self.source_name(target.place.root);
        for loans in self.st.held.values_mut() {
            for (loan, ended) in loans.iter_mut() {
                let affected = loan.kind == LoanKind::View || how != How::Changed;
                if ended.is_none() && affected && target.conflicts(&loan.place) {
                    *ended = Some(Ended { source: source.clone(), how });
                }
            }
        }
    }

    /// The value of type `ty` in `root` dies or moves away, along with closures it owns.
    fn end_value(&mut self, root: Root, ty: &Ty, how: How) {
        self.end(&Target { place: Place { root, steps: Vec::new() }, weak: false, ended: None }, how);
        let mut owned = Vec::new();
        self.closures_in(ty, &mut HashSet::new(), &mut owned);
        for id in owned {
            for field in 0..self.ck.mono.closure_captures[id].len() {
                let root = Root::Var(CaptureRoot::EnvField { body: id + 1, field });
                self.end(&Target { place: Place { root, steps: Vec::new() }, weak: false, ended: None }, how);
            }
        }
    }

    /// Adds `loans` to every value that `path` may store into.
    fn store_into(&mut self, path: &Path, loans: &Loans) {
        if loans.is_empty() {
            return;
        }
        let mut roots = vec![self.root(path).0];
        roots.extend(self.targets(path).iter().map(|t| t.place.root));
        for root in roots {
            if let Root::Var(v) = root {
                join_loans(self.st.held.entry(Holder::Var(v)).or_default(), loans);
            }
        }
    }

    // ---- running access lists ----

    fn run_body(&mut self, body: usize, params: &[HirParam]) -> Result<Loans, SemaError> {
        let ops = self.bodies[&body].ops.clone();
        let inout_params = params
            .iter()
            .filter(|p| p.conv == ParamConv::Inout && body == self.ck.body_id)
            .map(|p| p.local_id)
            .collect();
        self.frames.push(Frame { body, inout_params, exits: State::default(), ret: Loans::new() });
        let result = self.run(&ops);
        let frame = self.frames.pop().unwrap();
        result?;
        self.st = frame.exits;
        // Nothing outside can name the values of this body.
        self.st.held.retain(|h, _| match h {
            Holder::Val(b, _) | Holder::Var(CaptureRoot::Local { body: b, .. }) => *b != body,
            Holder::Var(CaptureRoot::EnvField { .. }) => true,
        });
        Ok(frame.ret)
    }

    fn run(&mut self, ops: &[AccessOp]) -> Result<(), SemaError> {
        for op in ops {
            if !self.st.live {
                return Ok(());
            }
            self.op(op)?;
        }
        Ok(())
    }

    fn op(&mut self, op: &AccessOp) -> Result<(), SemaError> {
        match op {
            AccessOp::Access { kind, path, ty, out, span } => {
                let loans = self.access(*kind, path, ty, *span)?;
                if let Some(out) = out {
                    self.set_val(*out, loans);
                }
            }
            AccessOp::Borrow { path, out } => {
                let loans = self.view_of(path);
                self.set_val(*out, loans);
            }
            AccessOp::Derive { out, from, ty } => {
                let keep = ty.as_ref().is_none_or(|t| self.tracks(t));
                let mut loans = Loans::new();
                if keep {
                    for v in from {
                        join_loans(&mut loans, &self.val(*v));
                    }
                }
                self.set_val(*out, loans);
            }
            AccessOp::Bind { local, val, by_ref } => {
                let var = CaptureRoot::Local { body: self.body(), id: *local };
                if *by_ref {
                    self.alias.insert(Root::Var(var), Alias::Held);
                }
                let loans = self.val(*val);
                self.set(Holder::Var(var), loans);
            }
            AccessOp::Store { path, val } => {
                let loans = self.val(*val);
                let (root, steps) = self.root(path);
                match root {
                    Root::Var(v) if steps.is_empty() && !self.alias.contains_key(&root) => {
                        self.set(Holder::Var(v), loans);
                    }
                    _ => self.store_into(path, &loans),
                }
            }
            AccessOp::Closure { id, captures, out, span } => {
                self.closure(*id, captures, *out, *span)?;
            }
            AccessOp::Call { callee, args, ret, out, span } => {
                let loans = self.call(*callee, args, ret, *span)?;
                self.set_val(*out, loans);
            }
            AccessOp::InPlace { container, base, base_ty, closure, closure_id, ret, out, span } => {
                let mut held = self.val(*base);
                self.check_live(None, &held, *span)?;
                self.check_live(None, &self.val(*closure), *span)?;
                if let Some(path) = container {
                    let mut storage = path.clone();
                    storage.steps.push(Step::Index);
                    let kinds = self.kinds(ret);
                    let contents = self.view_of(&storage);
                    if self.owns(base_ty, &kinds) {
                        join_loans(&mut held, &contents);
                    }
                    let param = ParamLoans { alias: Some(Alias::Exact(contents)), held: held.clone() };
                    self.run_maybe(*closure_id, vec![param], &mut held)?;
                } else {
                    let param = ParamLoans { alias: None, held: held.clone() };
                    self.run_maybe(*closure_id, vec![param], &mut held)?;
                }
                let loans = if self.holds_view(ret) { held } else { Loans::new() };
                self.set_val(*out, loans);
            }
            AccessOp::Branch(arms) => {
                let entry = self.st.clone();
                let mut end = State::default();
                for arm in arms {
                    self.st = entry.clone();
                    self.run(arm)?;
                    end.join(&self.st);
                }
                self.st = end;
            }
            AccessOp::Loop(body) => loop {
                let mut head = self.st.clone();
                self.loops.push(LoopExits { breaks: State::default(), continues: State::default() });
                let result = self.run(body);
                let exits = self.loops.pop().unwrap();
                result?;
                self.st.join(&exits.continues);
                if !head.join(&self.st) {
                    self.st = exits.breaks;
                    break;
                }
                self.st = head;
            },
            AccessOp::Break | AccessOp::Continue => {
                let st = std::mem::take(&mut self.st);
                let exits = self.loops.last_mut().expect("break outside a loop");
                match op {
                    AccessOp::Break => exits.breaks.join(&st),
                    _ => exits.continues.join(&st),
                };
            }
            AccessOp::End { local, span } => {
                let var = CaptureRoot::Local { body: self.body(), id: *local };
                let local = &self.bodies[&self.body()].locals[*local];
                if local.needs_drop && self.drop_uses_view(&local.ty, &mut HashSet::new()) {
                    self.check_dropped(Root::Var(var), *span)?;
                }
                self.end_value(Root::Var(var), &local.ty, How::Dropped);
                self.st.held.remove(&Holder::Var(var));
            }
            AccessOp::EndTemps { from, keep } => {
                let body = self.body();
                let dies = |v: Val| v >= *from;
                let source: Rc<str> = "a temporary value".into();
                self.st.held.retain(|h, _| match h {
                    Holder::Val(b, v) => *b != body || !dies(*v) || Some(*v) == *keep,
                    Holder::Var(_) => true,
                });
                for (loan, ended) in self.st.held.values_mut().flatten() {
                    if matches!(loan.place.root, Root::Temp(b, v) if b == body && dies(v))
                        && ended.is_none()
                    {
                        *ended = Some(Ended { source: source.clone(), how: How::Dropped });
                    }
                }
            }
            AccessOp::Exit { val, ty, span } => self.exit(*val, ty, *span)?,
        }
        Ok(())
    }

    /// Loans follow views, and the element pointers of a `for` loop.
    fn tracks(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Ptr(_)) || self.holds_view(ty)
    }

    fn access(
        &mut self,
        kind: AccessKind,
        path: &Path,
        ty: &Ty,
        span: Span,
    ) -> Result<Loans, SemaError> {
        let (root, steps) = self.root(path);
        let whole = steps.is_empty();
        let indirect = path.through_view() || matches!(self.alias.get(&root), Some(Alias::Held));
        let reads_view = kind != AccessKind::Modify && self.tracks(ty);
        let mut out = Loans::new();
        if indirect || reads_view {
            let loans = self.loans_of(root);
            let user = match root {
                Root::Var(v) => Some(v),
                Root::Temp(..) => None,
            };
            self.check_live(user, &loans, span)?;
            if reads_view {
                out = loans;
            }
        }
        match kind {
            AccessKind::Read => {}
            AccessKind::Modify => {
                // Replacing a value drops the old one.
                if self.drop_uses_view(ty, &mut HashSet::new()) {
                    self.check_dropped(root, span)?;
                }
                for t in self.targets(path) {
                    self.end(&t, How::Changed);
                }
            }
            AccessKind::Consume => {
                if whole {
                    self.end_value(root, ty, How::Moved);
                    if let Root::Var(v) = root {
                        self.st.held.remove(&Holder::Var(v));
                    }
                } else {
                    for t in self.targets(path) {
                        self.end(&t, How::Moved);
                    }
                }
            }
        }
        Ok(out)
    }

    /// The value in `root` is dropped, and its `drop` looks through the views it holds.
    fn check_dropped(&self, root: Root, span: Span) -> Result<(), SemaError> {
        let loans = self.loans_of(root);
        let Some(ended) = loans.values().flatten().next() else {
            return Ok(());
        };
        let name = self.source_name(root);
        let source = &ended.source;
        let what = match ended.how {
            How::Changed => "changed",
            How::Moved => "was moved",
            How::Dropped => "was dropped",
        };
        Err(Self::error(
            "E0041",
            format!("{name} is dropped after {source} {what}: it borrows from {source}, and its `drop` uses it"),
            "declare the value it borrows from first, so that it is dropped last",
            span,
        ))
    }

    fn exit(&mut self, val: Option<Val>, ty: &Ty, span: Span) -> Result<(), SemaError> {
        let mut returned = Loans::new();
        if let Some(v) = val
            && self.holds_view(ty)
        {
            returned = self.val(v);
            self.check_returned(None, &returned, span)?;
        }
        let body = self.body();
        for id in self.frames.last().unwrap().inout_params.clone() {
            let var = CaptureRoot::Local { body, id };
            self.check_returned(Some(var), &self.loans_of(Root::Var(var)), span)?;
        }
        let st = std::mem::take(&mut self.st);
        let frame = self.frames.last_mut().unwrap();
        frame.exits.join(&st);
        let own = |r: Root| {
            matches!(r, Root::Temp(b, _) | Root::Var(CaptureRoot::Local { body: b, .. }) if b == body)
        };
        returned.retain(|l, _| !own(l.place.root));
        join_loans(&mut frame.ret, &returned);
        Ok(())
    }

    /// A view that leaves the function may only borrow from what outlives the call.
    fn check_returned(
        &self,
        out: Option<CaptureRoot>,
        loans: &Loans,
        span: Span,
    ) -> Result<(), SemaError> {
        let Some(ended) = loans.values().flatten().next() else {
            return Ok(());
        };
        if ended.how != How::Dropped {
            return Err(self.stale(out, ended, span));
        }
        let source = &ended.source;
        let what = match out.and_then(|r| self.var_name(r)) {
            Some(n) => format!("cannot leave a second-class view of {source} in `{n}`"),
            None => format!("cannot return a second-class view of {source}"),
        };
        Err(Self::error(
            "E0024",
            format!("{what}: {source} is dropped when the function returns"),
            "return an owned value such as `String` or `List[T]`, or borrow from a parameter",
            span,
        ))
    }

    // ---- closures ----

    /// Values of a function's own parameters: a view parameter borrows from unknown storage that
    /// outlives the call, written `*param`.
    fn bind_own_params(&mut self, body: usize, params: &[HirParam]) {
        for p in params {
            let var = CaptureRoot::Local { body, id: p.local_id };
            if self.holds_view(&p.ty) {
                let place = Place { root: Root::Var(var), steps: vec![Step::Deref] };
                let loan = Loan { place, kind: LoanKind::View };
                self.set(Holder::Var(var), Loans::from([(loan, None)]));
            }
        }
    }

    fn closure_fn(&self, id: usize) -> &'c HirFn {
        let call_fn = self.ck.mono.closures[id].call_fn_id;
        self.ck.mono.functions[call_fn].as_ref().expect("closure body is checked at its literal")
    }

    fn closure(
        &mut self,
        id: usize,
        captures: &[CaptureSource],
        out: Val,
        span: Span,
    ) -> Result<(), SemaError> {
        let body = id + 1;
        let mut loans = Loans::new();
        for (field, c) in captures.iter().enumerate() {
            match c {
                CaptureSource::Ref { path, mutable } => {
                    let (root, _) = self.root(path);
                    if let Root::Var(v) = root {
                        self.check_live(Some(v), &self.loans_of(root), span)?;
                    }
                    let kind = LoanKind::Capture { mutable: *mutable };
                    loans.insert(Loan { place: Place { root, steps: Vec::new() }, kind }, None);
                }
                CaptureSource::Value(v) => {
                    let held = self.val(*v);
                    join_loans(&mut loans, &held);
                    self.set(Holder::Var(CaptureRoot::EnvField { body, field }), held);
                }
            }
        }
        self.set_val(out, loans);
        if self.bodies.contains_key(&body) {
            return Ok(());
        }
        let f = self.closure_fn(id);
        let ops = Rc::new(self.ck.accesses(&f.locals, &f.params, &f.body, f.span));
        self.bodies.insert(body, Body { locals: &f.locals, ops });
        self.closures.insert(self.ck.mono.closures[id].call_fn_id, id);
        // Check the body once on its own, so a closure that never runs is checked too.
        let saved = self.st.clone();
        self.bind_own_params(body, &f.params[1..]);
        self.run_body(body, &f.params)?;
        self.st = saved;
        Ok(())
    }

    fn run_closure(&mut self, id: usize, params: &[ParamLoans]) -> Result<Loans, SemaError> {
        let body = id + 1;
        let f = self.closure_fn(id);
        if self.frames.iter().any(|fr| fr.body == body) {
            return Ok(Loans::new());
        }
        for (p, given) in f.params[1..].iter().zip(params) {
            let var = CaptureRoot::Local { body, id: p.local_id };
            match &given.alias {
                Some(a) if p.conv == ParamConv::Inout || p.ty.is_aggregate() => {
                    self.alias.insert(Root::Var(var), a.clone());
                }
                _ => {
                    self.alias.remove(&Root::Var(var));
                }
            }
            let held = if self.holds_view(&p.ty) { given.held.clone() } else { Loans::new() };
            self.set(Holder::Var(var), held);
        }
        let ret = self.run_body(body, &f.params);
        for p in &f.params[1..] {
            self.alias.remove(&Root::Var(CaptureRoot::Local { body, id: p.local_id }));
        }
        ret
    }

    /// Runs a closure that the callee may skip. Views it returns are added to `ret`.
    fn run_maybe(
        &mut self,
        id: usize,
        params: Vec<ParamLoans>,
        ret: &mut Loans,
    ) -> Result<(), SemaError> {
        if !self.bodies.contains_key(&(id + 1)) {
            return Ok(());
        }
        let skipped = self.st.clone();
        join_loans(ret, &self.run_closure(id, &params)?);
        self.st.join(&skipped);
        Ok(())
    }

    // ---- calls ----

    fn call(
        &mut self,
        callee: Option<usize>,
        args: &[AccessArg],
        ret: &Ty,
        span: Span,
    ) -> Result<Loans, SemaError> {
        let direct = callee.and_then(|f| self.closures.get(&f).copied());
        for a in args {
            self.check_live(None, &self.val(a.val), a.span)?;
            if let Some(ptr) = a.ptr {
                self.check_live(None, &self.val(ptr), a.span)?;
            }
        }
        // The environment of a closure called directly is not an argument: its body runs below.
        let passed = if direct.is_some() { &args[1..] } else { args };
        self.check_exclusive_args(passed)?;

        for a in passed {
            if let Some(place) = &a.place {
                for t in self.targets(place) {
                    self.end(&t, How::Changed);
                }
            }
            self.write_through_arg(callee, a, ret);
        }

        if let Some(id) = direct {
            let params: Vec<ParamLoans> = passed
                .iter()
                .map(|a| ParamLoans {
                    alias: a.ptr.map(|p| Alias::Exact(self.val(p))),
                    held: self.val(a.val),
                })
                .collect();
            return self.run_closure(id, &params);
        }

        let mut returned = Loans::new();
        let mut ran = Vec::new();
        for a in args {
            self.closures_in(&a.ty, &mut HashSet::new(), &mut ran);
        }
        for id in ran {
            self.run_repeatedly(id, args, &mut returned)?;
        }

        for (i, a) in args.iter().enumerate() {
            if let Some(place) = &a.place
                && self.holds_view(&a.ty)
                // Views allocated in a region are only reachable through the box or id returned.
                && self.std_name(&a.ty) != Some("Region")
            {
                let kinds = self.kinds(&a.ty);
                let mut stored = self.lent_by(args.iter().enumerate().filter(|(j, _)| *j != i), &kinds);
                stored.retain(|l, _| kinds.any || l.kind == LoanKind::View);
                self.store_into(place, &stored);
            }
        }
        if !self.holds_view(ret) {
            return Ok(Loans::new());
        }
        let kinds = self.kinds(ret);
        let mut out = self.lent_by(args.iter().enumerate(), &kinds);
        join_loans(&mut out, &returned);
        self.check_live(None, &out, span)?;
        Ok(out)
    }

    /// What `args` can lend to a value that holds views of `kinds`.
    fn lent_by<'x>(
        &self,
        args: impl Iterator<Item = (usize, &'x AccessArg)>,
        kinds: &Kinds,
    ) -> Loans {
        let mut out = Loans::new();
        for (_, a) in args {
            if self.flows(&a.ty, kinds) {
                let held = match &a.place {
                    // Views may have been stored in it during the call.
                    Some(p) => self.loans_of(self.root(p).0),
                    None => self.val(a.val),
                };
                join_loans(&mut out, &held);
            }
            if let Some(ptr) = a.ptr
                && self.owns(&a.ty, kinds)
            {
                // Remade: the call's own `inout` access has just ended the old one.
                let mut view = self.val(ptr);
                if a.place.is_some() {
                    view.values_mut().for_each(|ended| *ended = None);
                }
                join_loans(&mut out, &view);
            }
        }
        out
    }

    /// No argument may reach what an `inout` argument, or a `&` capture, can change.
    fn check_exclusive_args(&self, args: &[AccessArg]) -> Result<(), SemaError> {
        for (i, a) in args.iter().enumerate() {
            let targets = a.place.as_ref().map(|p| self.targets(p)).unwrap_or_default();
            let captured: Vec<Target> = self
                .val(a.val)
                .into_keys()
                .filter(|l| l.kind == LoanKind::Capture { mutable: true })
                .map(|l| Target { place: l.place, weak: false, ended: None })
                .collect();
            for (j, b) in args.iter().enumerate() {
                let held = self.val(b.val);
                let own = if i == j { Loans::new() } else { b.ptr.map_or(Loans::new(), |p| self.val(p)) };
                let clash = |t: &Target, l: &Loan| t.conflicts(&l.place);
                if i != j
                    && let Some(t) = targets.iter().find(|t| {
                        held.keys().chain(own.keys()).any(|l| clash(t, l))
                    })
                {
                    let by_closure = held.keys().any(|l| l.kind != LoanKind::View && clash(t, l));
                    return Err(self.exclusivity_error(t.place.root, by_closure, a.span.merge(b.span)));
                }
                // Two closures may capture the same value: only one of them runs at a time.
                let views = held.keys().filter(|l| l.kind == LoanKind::View).chain(own.keys());
                if let Some(l) = views.into_iter().find(|l| captured.iter().any(|t| clash(t, l))) {
                    return Err(self.exclusivity_error(l.place.root, true, a.span.merge(b.span)));
                }
            }
        }
        Ok(())
    }

    fn exclusivity_error(&self, root: Root, by_closure: bool, span: Span) -> SemaError {
        let source = self.source_name(root);
        if by_closure {
            return Self::error(
                "E0040",
                format!("exclusivity violation: {source} is used by an argument of this call and also captured by a closure this call can run"),
                "use the value through the closure or through the argument, not both",
                span,
            );
        }
        Self::error(
            "E0010",
            format!("exclusivity violation: {source} is changed by one argument of this call (`&`) and used or viewed by another"),
            "make two separate calls, or copy the viewed data out first",
            span,
        )
    }

    /// A callee that receives a `SliceMut` can replace elements, ending views into them.
    fn write_through_arg(&mut self, callee: Option<usize>, a: &AccessArg, ret: &Ty) {
        if !self.is_exclusive_view(&a.ty) {
            return;
        }
        // Std methods that take the view by value and return something only read it (`len`).
        let reads_only = a.place.is_none()
            && *ret != Ty::Unit
            && callee.is_some_and(|f| self.ck.mono.fn_in_prelude(f));
        if reads_only {
            return;
        }
        for loan in self.val(a.val).into_keys().filter(|l| l.kind == LoanKind::View) {
            let place = loan.place.join(&[Step::Index]);
            self.end(&Target { place, weak: true, ended: None }, How::Changed);
        }
    }

    /// The callee may run closure `id` any number of times, on values from any argument.
    fn run_repeatedly(
        &mut self,
        id: usize,
        args: &[AccessArg],
        ret: &mut Loans,
    ) -> Result<(), SemaError> {
        let mut reachable = Loans::new();
        for a in args {
            join_loans(&mut reachable, &self.val(a.val));
            if let Some(ptr) = a.ptr
                && a.conv == ParamConv::Let
            {
                join_loans(&mut reachable, &self.val(ptr));
            }
        }
        reachable.retain(|l, _| l.kind == LoanKind::View);
        let params: Vec<ParamLoans> = self.closure_fn(id).params[1..]
            .iter()
            .map(|p| ParamLoans {
                alias: (!reachable.is_empty()).then(|| Alias::Element(reachable.clone())),
                held: self.lent_by(args.iter().enumerate(), &self.kinds(&p.ty)),
            })
            .collect();
        loop {
            let mut head = self.st.clone();
            join_loans(ret, &self.run_closure(id, &params)?);
            if !head.join(&self.st) {
                return Ok(());
            }
            self.st = head;
        }
    }
}
