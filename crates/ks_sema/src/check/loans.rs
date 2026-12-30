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
//! What a function gives to a closure it got may die or change right after, and its signature does
//! not say so. So a closure that is passed on may not store a view of its parameters in anything it
//! captured (E0026), and calling a closure parameter leaves no loan in it.
//!
//! Views are shared or exclusive (`SliceMut`, `iter_mut()`, `RegionBox`). Reading a value ends the
//! exclusive loans on it; changing it ends all of them. A view made from a view `v` also borrows
//! from `v`, written `*v`: using an exclusive `v` again ends it.
//!
//! A call that gets an `Io` may wait, so no guard of a `Mutex` or `RwLock` may be alive during it (E0043).
//!
//! A thread scope or task group holds the views its tasks captured until the tasks are joined.
//!
//! In-place accesses (`with_mut`, `with_ref`, ...) hold their container until the closure returns,
//! so the closure may not reach it another way (E0040).
//!
//! A `par for` is a call that runs its body on the values it captures, so they may not overlap if
//! the body writes one of them. Checking the body itself also logs what it does to those values;
//! `par::races` compares the log across iterations (E0034).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use ks_syntax::{ParamConv, Span};

use crate::access::{
    access_list, par_access_list, AccessArg, AccessCx, AccessKind, AccessOp, Base, CaptureSource,
    Elem, Path, Step, Val, RECEIVER_LOCAL,
};
use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::moves::CaptureRoot;
use super::places::PLACE_LOCAL;
use super::{err, FnChecker, SemaError, PAR_KERNEL_BODY};

const CAPTURE_HINT: &str = "make the closure again after the change, let this closure make the change itself, or pass the value to it as a parameter instead of capturing it";

/// Longer paths are cut here, so recursive types cannot grow them forever. A cut path covers
/// more storage, never less.
const MAX_STEPS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Root {
    Var(CaptureRoot),
    /// A temporary of body `.0` holding value `.1`.
    Temp(usize, Val),
    /// Whatever a parameter points at when the function is called. Nothing in the function ends
    /// it, so this only marks a view as not made here.
    Caller,
    /// Whatever this parameter of a closure points at, while the body is checked on its own.
    Behind(CaptureRoot),
}

/// Storage named the same way in every closure body.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    root: Root,
    steps: Vec<Step>,
}

impl Root {
    fn is_in(self, id: usize) -> bool {
        matches!(self, Root::Temp(b, _) | Root::Var(CaptureRoot::Local { body: b, .. }) if b == id)
    }
}

impl Place {
    fn join(&self, rest: &[Step]) -> Place {
        let steps = self.steps.iter().chain(rest).take(MAX_STEPS).copied().collect();
        Place { root: self.root, steps }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LoanKind {
    Shared,
    Exclusive,
    /// A by-reference capture of closure `by`. Only that closure may change the value as long as it
    /// may still be called: what was known about the value when it was made has to stay true.
    Capture { mutable: bool, by: usize, of: Captured },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Captured {
    Reference,
    /// The same, to a value that `[move x]` would copy.
    ToCopy,
    /// The closure has a copy, but was not told to keep it: a change ends the loan, and nothing else does.
    Copied,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Loan {
    place: Place,
    kind: LoanKind,
}

impl Loan {
    fn is_view(&self) -> bool {
        !matches!(self.kind, LoanKind::Capture { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// Read, or lent out again. Only ends exclusive views and views made from them.
    Used,
    Changed,
    /// Changed by something other than the closure that captured it.
    ChangedOutside,
    /// The same, for a value that `[move x]` would copy.
    ChangedCopy,
    Moved,
    Dropped,
}

impl How {
    fn text(self) -> &'static str {
        match self {
            How::Used => "was used again",
            How::Changed | How::ChangedOutside | How::ChangedCopy => "changed",
            How::Moved => "was moved",
            How::Dropped => "was dropped",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            How::Used => "a mutable view is exclusive: finish using it before using what it borrows from, or make it again afterwards",
            How::ChangedOutside | How::ChangedCopy => CAPTURE_HINT,
            How::Dropped => "keep the value it borrows from in a variable that lives longer, or copy the data out",
            _ => "make the view again after the change, finish using it before the change, or copy the data out first",
        }
    }
}

/// Why a loan ended.
#[derive(Debug, Clone)]
struct Ended {
    source: Rc<str>,
    how: How,
    span: Span,
}

impl Ended {
    fn hint(&self) -> String {
        // Only a name can stand in a capture list.
        match self.source.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
            Some(name) if self.how == How::ChangedCopy => format!(
                "write `[move {name}]` in front of the parameters of the closure to keep the old value; for the new one, make the closure again after the change, or pass the value to it as a parameter"
            ),
            _ => self.how.hint().into(),
        }
    }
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
    /// The parts of variables that were moved out, by where, and whether this function may still
    /// return an error.
    moved: BTreeMap<(CaptureRoot, Vec<Step>), (Span, bool)>,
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
        for (part, &(span, may_fail)) in &other.moved {
            let have = self.moved.entry(part.clone()).or_insert_with(|| {
                grew = true;
                (span, may_fail)
            });
            grew |= may_fail && !have.1;
            have.1 |= may_fail;
        }
        grew
    }
}

fn with_kind(loans: Loans, from: LoanKind, to: LoanKind) -> Loans {
    map_kinds(loans, |kind| if kind == from { to } else { kind })
}

fn map_kinds(loans: Loans, to: impl Fn(LoanKind) -> LoanKind) -> Loans {
    let mut out = Loans::new();
    for (mut loan, ended) in loans {
        loan.kind = to(loan.kind);
        join_loans(&mut out, &Loans::from([(loan, ended)]));
    }
    out
}

/// Unlike a closure called later, a running task must not see its captures change. What it has a copy of may change: it is not
/// called again.
fn seen_by_tasks(mut loans: Loans) -> Loans {
    loans.retain(|l, _| !matches!(l.kind, LoanKind::Capture { of: Captured::Copied, .. }));
    map_kinds(loans, |kind| if matches!(kind, LoanKind::Capture { .. }) { LoanKind::Shared } else { kind })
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
    fn conflicts(&self, loan: &Loan) -> bool {
        if loan.place.root != self.place.root
            || matches!(loan.place.root, Root::Caller | Root::Behind(_))
        {
            return false;
        }
        let (a, b) = (&loan.place.steps, &self.place.steps);
        let same = a.iter().zip(b).take_while(|(x, y)| x.may_equal(**y)).count();
        match (&a[same..], &b[same..]) {
            // What a view points at does not change with the variable holding the view.
            (inside, []) => !inside.contains(&Step::Deref),
            ([], inside) => !self.weak && (!loan.is_view() || !inside.contains(&Step::Deref)),
            // `*v` stands for everything the views in `v` point at.
            ([Step::Deref], rest) | (rest, [Step::Deref]) => {
                !self.weak && rest.contains(&Step::Deref)
            }
            _ => false,
        }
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
    /// The parameter of an in-place access. It is a place of its own while the closure runs;
    /// loans on it that leave the closure become loans on these places.
    Contents(Loans),
}

/// An in-place access whose closure is running.
struct Scope {
    places: Vec<Place>,
    mutable: bool,
    param: Root,
    /// What the container held when the access started.
    held: Loans,
}

struct Body<'c> {
    locals: &'c [HirLocal],
    ops: Rc<Vec<AccessOp>>,
}

struct Frame {
    body: usize,
    /// `inout` parameters and exclusive views, whose stored views the caller sees after the return.
    inout_params: Vec<usize>,
    /// Parameters whose tasks may still run after the return.
    task_params: Vec<usize>,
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
    /// The result of a `-> let T` or `-> inout T` call, which may point at any argument itself.
    place: bool,
    elems: Vec<Ty>,
}

struct LoanCheck<'c, 'a, 'm> {
    ck: &'c FnChecker<'a, 'm>,
    st: State,
    frames: Vec<Frame>,
    loops: Vec<LoopExits>,
    bodies: HashMap<usize, Body<'c>>,
    alias: HashMap<Root, Alias>,
    scopes: Vec<Scope>,
    /// Closures created by this function, by the id of their call function.
    closures: HashMap<usize, usize>,
    /// Closures whose body stores a view from elsewhere into their environment.
    keeps_views: HashSet<usize>,
    /// What each closure has a copy of, without a capture list.
    copied: HashMap<usize, Vec<Root>>,
    /// Closures whose body stores a view of a parameter in something they captured.
    keeps_params: HashMap<usize, KeptParam>,
    /// The closure body that is checked on its own.
    alone: Option<usize>,
    /// Closures whose result can be a view of a value they own.
    lends_captures: HashSet<usize>,
    kinds: RefCell<HashMap<Ty, Rc<Kinds>>>,
    /// Uses of captured values, while checking the body of a `par for`.
    log: Option<Vec<ParAccess>>,
    /// Temporaries that are the guard of a lock, or own one.
    lock_temps: HashMap<(usize, Val), &'static str>,
    /// Closure bodies from this frame on run at some other time: the locks of the frames before it
    /// say nothing about them.
    lock_frame: usize,
    /// The body in which each closure was made.
    made_in: HashMap<usize, usize>,
    /// The latest access.
    at: Span,
    /// The call being checked is a `par for`.
    par_call: bool,
    /// The block of a `defer` runs, or of an `errdefer` if true.
    deferred: Option<bool>,
}

/// One use of a captured value by a `par for` body.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ParAccess {
    /// The kernel local that holds the captured value.
    pub(super) local: usize,
    pub(super) steps: Vec<Step>,
    pub(super) write: bool,
    pub(super) span: Span,
}

/// What a `par for` body does to the values it captures.
pub(super) struct ParLog {
    pub(super) accesses: Vec<ParAccess>,
    /// The strides that `Elem::Own` steps refer to.
    pub(super) strides: Vec<HirExpr>,
}

/// A view of the parameter `param` that a closure stores in the captured value `into`.
struct KeptParam {
    param: Rc<str>,
    into: Rc<str>,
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
        self.check_regions(&ops)?;
        self.run_loan_check(params, ops, None)?;
        Ok(())
    }

    /// Checks the kernel of a `par for` and lists what it does to the captured values, which are
    /// the locals in `outer`. `iter` counts the iterations.
    pub(super) fn check_par_loans(
        &self,
        params: &[HirParam],
        body: &HirBlock,
        span: Span,
        iter: usize,
        outer: HashSet<usize>,
    ) -> Result<ParLog, SemaError> {
        let (ops, strides) = self.with_access_cx(|cx| {
            par_access_list(cx, &self.locals, params, body, span, iter, outer.clone())
        });
        self.check_regions(&ops)?;
        let mut accesses = self.run_loan_check(params, ops, Some(Vec::new()))?.unwrap_or_default();
        accesses.retain(|a| outer.contains(&a.local));
        Ok(ParLog { accesses, strides })
    }

    fn run_loan_check(
        &self,
        params: &[HirParam],
        ops: Vec<AccessOp>,
        log: Option<Vec<ParAccess>>,
    ) -> Result<Option<Vec<ParAccess>>, SemaError> {
        let mut check = LoanCheck {
            ck: self,
            st: State { live: true, ..State::default() },
            frames: Vec::new(),
            loops: Vec::new(),
            bodies: HashMap::new(),
            alias: HashMap::new(),
            scopes: Vec::new(),
            closures: HashMap::new(),
            keeps_views: HashSet::new(),
            copied: HashMap::new(),
            keeps_params: HashMap::new(),
            alone: None,
            lends_captures: HashSet::new(),
            kinds: RefCell::new(HashMap::new()),
            log,
            lock_temps: HashMap::new(),
            lock_frame: 0,
            made_in: HashMap::new(),
            at: Span::new(0, 0),
            par_call: false,
            deferred: None,
        };
        check.bodies.insert(self.body_id, Body { locals: &self.locals, ops: Rc::new(ops) });
        if self.mono.closures_hold_str {
            check.mark_params(self.body_id, params, |_| Root::Caller);
        }
        check.run_body(self.body_id, params)?;
        Ok(check.log)
    }

    pub(super) fn accesses(
        &self,
        locals: &[HirLocal],
        params: &[HirParam],
        body: &HirBlock,
        span: Span,
    ) -> Vec<AccessOp> {
        self.with_access_cx(|cx| access_list(cx, locals, params, body, span))
    }

    fn with_access_cx<T>(&self, f: impl FnOnce(&AccessCx<'_>) -> T) -> T {
        f(&AccessCx {
            enums: &self.mono.enums,
            is_copy: &|t| self.mono.ty_is_copy(t),
            param_conv: &|f, i| self.mono.fn_sigs[f].params[i].0,
            is_exclusive: &|t| self.is_exclusive(t),
            is_direct: &|t| {
                matches!(t, Ty::SliceMut(_))
                    || matches!(self.std_item(t), Some(LangItem::MutElem | LangItem::RegionBox))
            },
            is_std: &|f| self.mono.fn_in_prelude(f),
            clears: &|f| self.mono.std_clear_fns.contains(&f),
            reads_len: &|f| self.mono.std_len_fns.contains(&f),
        })
    }

    pub(super) fn std_item(&self, ty: &Ty) -> Option<LangItem> {
        match ty {
            Ty::Struct(id) => self.mono.structs[*id].lang,
            _ => None,
        }
    }

    /// True if a value of type `ty` holds a view that can be written through.
    pub(super) fn is_exclusive(&self, ty: &Ty) -> bool {
        // Only as the result of a `-> inout T` call: captures by reference have their own loans.
        if let Ty::CapturePtr { mutable, .. } = ty {
            return *mutable;
        }
        self.mono.ty_is_second_class(ty) && self.holds_exclusive(ty, &mut HashSet::new())
    }

    fn holds_exclusive(&self, ty: &Ty, seen: &mut HashSet<Ty>) -> bool {
        match ty {
            Ty::SliceMut(_) => true,
            Ty::Struct(id) => {
                let std = self.std_item(ty);
                if matches!(
                    std,
                    Some(
                        LangItem::MutElem
                            | LangItem::SliceMutIter
                            | LangItem::MapIterMut
                            | LangItem::RegionBox
                    )
                ) {
                    return true;
                }
                seen.insert(ty.clone())
                    && (self.mono.struct_origin[*id].2.iter())
                        .chain(self.mono.structs[*id].fields.iter().map(|(_, t)| t))
                        .any(|t| self.holds_exclusive(t, seen))
            }
            Ty::Enum(id) => {
                seen.insert(ty.clone())
                    && (self.mono.enums[*id].variants.iter().flat_map(|v| &v.fields))
                        .any(|(_, t)| self.holds_exclusive(t, seen))
            }
            Ty::Closure(id) => {
                let env = Ty::Struct(self.mono.closures[*id].env_struct_id);
                self.holds_exclusive(&env, seen)
            }
            Ty::Tuple(ts) => ts.iter().any(|t| self.holds_exclusive(t, seen)),
            Ty::Array { elem, .. } => self.holds_exclusive(elem, seen),
            _ => false,
        }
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
        let mut k = Kinds { place: matches!(ty, Ty::CapturePtr { .. }), ..Kinds::default() };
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
        match self.std_item(ty) {
            Some(LangItem::Chars | LangItem::Lines | LangItem::Split) => out.elems.push(Ty::U8),
            // The region does not show the types allocated in it.
            Some(LangItem::RegionBox) => out.any = true,
            _ if targs.is_empty() => out.any = true,
            _ => out.elems.extend(targs.iter().cloned()),
        }
    }

    /// The views that can be stored through an exclusive view of type `ty`.
    fn behind_kinds(&self, ty: &Ty) -> Kinds {
        let mut out = Kinds::default();
        if self.ck.is_exclusive(ty) {
            self.collect_behind(ty, &mut out);
        }
        out
    }

    fn collect_behind(&self, ty: &Ty, out: &mut Kinds) {
        let mut add = |t: &Ty| {
            let k = self.kinds(t);
            out.any |= k.any;
            out.elems.extend(k.elems.iter().cloned());
        };
        match ty {
            Ty::SliceMut(e) => add(e),
            Ty::Struct(id) => self.ck.mono.struct_origin[*id].2.iter().for_each(add),
            Ty::Tuple(ts) => ts.iter().for_each(|t| self.collect_behind(t, out)),
            Ty::Enum(id) => {
                for (_, t) in self.ck.mono.enums[*id].variants.iter().flat_map(|v| &v.fields) {
                    self.collect_behind(t, out);
                }
            }
            _ => {}
        }
    }

    fn stores_views(&self, ty: &Ty) -> bool {
        let k = self.behind_kinds(ty);
        k.any || !k.elems.is_empty()
    }

    fn std_item(&self, ty: &Ty) -> Option<LangItem> {
        self.ck.std_item(ty)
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
        if kinds.place {
            return true;
        }
        if kinds.any {
            return match self.std_item(ty) {
                // Allocating more never moves what a region holds, and its views cannot leave the
                // region block (E0035). The other two are ids, not storage.
                Some(LangItem::Region | LangItem::RegionId | LangItem::Handle) => false,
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
                        || self.is_view_struct(ty) && self.std_item(ty) != Some(LangItem::Region)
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
            Root::Caller | Root::Behind(_) => "a parameter".into(),
            Root::Var(v) => match self.var_name(v) {
                Some(n) if n.starts_with(PLACE_LOCAL) => {
                    format!("the place that `{}` returned", &n[PLACE_LOCAL.len()..]).into()
                }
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
        let Ended { source, how, .. } = ended;
        let what = how.text();
        let name = user.and_then(|r| self.var_name(r));
        let message = match name {
            Some(n) if n.starts_with(PLACE_LOCAL) => {
                let n = &n[PLACE_LOCAL.len()..];
                format!("use of the place that `{n}` returned after {source} {what}: it borrows from {source}")
            }
            Some(RECEIVER_LOCAL) => format!("use of a temporary value after {source} {what}: it borrows from {source}"),
            Some(n) if n.starts_with("__") => return self.changed_in_loop(ended, span),
            Some(n) => format!("use of `{n}` after {source} {what}: it borrows from {source}"),
            None => format!("use of a view after {source} {what}: it borrows from {source}"),
        };
        Self::error("E0041", message, &ended.hint(), span)
    }

    fn changed_in_loop(&self, ended: &Ended, span: Span) -> SemaError {
        let Ended { source, how, .. } = ended;
        let what = how.text();
        let message = format!("this loop iterates over a view of {source}, but {source} {what} during the loop");
        Self::error("E0041", message, &ended.hint(), span)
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

    /// The storage an access to `path` reaches: its own place, then what shared views at the last
    /// step point into. Storage behind an exclusive view needs no second name, as nothing else
    /// may use it.
    fn targets(&self, path: &Path) -> Vec<Target> {
        let mut out = self.reach(path, |l| l.kind == LoanKind::Shared);
        // The same holds for an `inout` place result. Its shared loans are what its container
        // borrows from, such as the mutex of a guard, and it never writes through those.
        if self.is_inout_place(self.root(path).0) {
            out.retain(|t| !t.weak);
        }
        out
    }

    /// True for the hidden local that holds the result of a `-> inout T` call.
    fn is_inout_place(&self, root: Root) -> bool {
        let Root::Var(CaptureRoot::Local { body, id }) = root else {
            return false;
        };
        self.bodies.get(&body).is_some_and(|b| {
            let local = &b.locals[id];
            local.mutable && local.name.starts_with(PLACE_LOCAL)
        })
    }

    fn reach(&self, path: &Path, follow: impl Fn(&Loan) -> bool) -> Vec<Target> {
        let (root, steps) = self.root(path);
        let through = |loans: &Loans, first: Option<Step>, rest: &[Step], weak: bool| {
            let mut rest = rest.to_vec();
            if weak {
                // Element `i` of a view need not be element `i` of what it points into.
                for step in rest.iter_mut().filter(|s| matches!(s, Step::Index(_))) {
                    *step = Step::Index(Elem::Any);
                }
            }
            loans
                .iter()
                .filter(|(l, _)| l.is_view() && (!weak || first.is_some() || follow(l)))
                .map(|(l, ended)| Target {
                    place: l.place.join(first.as_slice()).join(&rest),
                    weak,
                    ended: ended.clone(),
                })
                .collect::<Vec<_>>()
        };
        let own = || {
            let place = Place { root, steps: Vec::new() }.join(steps);
            vec![Target { place, weak: false, ended: None }]
        };
        if let Some(at) = steps.iter().rposition(|s| *s == Step::Deref) {
            let mut out = match self.alias.get(&root) {
                Some(Alias::Exact(to)) => through(to, None, steps, false),
                _ => own(),
            };
            out.extend(through(&self.loans_of(root), None, &steps[at + 1..], true));
            return out;
        }
        match self.alias.get(&root) {
            Some(Alias::Held) => through(&self.loans_of(root), None, steps, true),
            Some(Alias::Exact(to)) => through(to, None, steps, false),
            Some(Alias::Element(to)) => through(to, Some(Step::Index(Elem::Any)), steps, true),
            Some(Alias::Contents(_)) | None => own(),
        }
    }

    fn view_of(&self, path: &Path, kind: LoanKind) -> Loans {
        let loan = |t: Target| (Loan { place: t.place, kind }, t.ended);
        self.reach(path, |_| true).into_iter().map(loan).collect()
    }

    /// The name `*path` of what the views stored in `path` point at.
    fn behind(&self, path: &Path) -> Vec<Place> {
        let mut path = path.clone();
        path.steps.push(Step::Deref);
        let own = self.reach(&path, |_| false);
        own.into_iter().filter(|t| !t.weak).map(|t| t.place).collect()
    }

    /// The value in `root` at `steps` is replaced or dies, so `*v` names nothing any more. Views
    /// made from it keep the loans they took over from it.
    fn forget_behind(&mut self, root: Root, steps: &[Step]) {
        for loans in self.st.held.values_mut() {
            loans.retain(|l, ended| {
                let at = &l.place.steps;
                let behind = l.place.root == root
                    && at.len() >= steps.len()
                    && at.iter().zip(steps).all(|(a, b)| a.may_equal(*b))
                    && at[steps.len()..].contains(&Step::Deref);
                !behind || ended.is_some()
            });
        }
    }

    /// Makes `val` the only usable copy of the exclusive view in `path`.
    fn lend(&mut self, path: &Path, val: Val) {
        let places = self.behind(path);
        self.log(&places, true, self.at);
        for place in &places {
            self.end(&Target { place: place.clone(), weak: false, ended: None }, How::Used);
        }
        let mut loans = self.val(val);
        for place in places {
            loans.remove(&Loan { place: place.clone(), kind: LoanKind::Shared });
            loans.insert(Loan { place, kind: LoanKind::Exclusive }, None);
        }
        self.set_val(val, loans);
    }

    /// Fails if `path` reaches the container of an in-place access that is still running.
    fn check_scopes(&self, path: &Path, modifies: bool, span: Span) -> Result<(), SemaError> {
        let (root, _) = self.root(path);
        // The parameter of an access is the legitimate way to its container.
        let from = self.scopes.iter().rposition(|s| s.param == root).map_or(0, |i| i + 1);
        let scopes = &self.scopes[from..];
        if scopes.is_empty() {
            return Ok(());
        }
        let targets = self.targets(path);
        let held = scopes.iter().filter(|s| modifies || s.mutable).flat_map(|s| &s.places);
        let hit = held.into_iter().find(|p| {
            let loan = Loan { place: (*p).clone(), kind: LoanKind::Shared };
            targets.iter().any(|t| !t.weak && t.conflicts(&loan))
        });
        let Some(place) = hit else {
            return Ok(());
        };
        let source = self.source_name(place.root);
        Err(Self::error(
            "E0040",
            format!("exclusivity violation: {source} is used inside a closure that is accessing it in place"),
            "use the closure parameter instead, or move this use before or after the access",
            span,
        ))
    }

    /// Notes a use of captured values by the body of a `par for`.
    fn log<'p>(&mut self, places: impl IntoIterator<Item = &'p Place>, write: bool, span: Span) {
        let Some(log) = &mut self.log else {
            return;
        };
        for place in places {
            if let Root::Var(CaptureRoot::Local { body: PAR_KERNEL_BODY, id: local }) = place.root {
                let access = ParAccess { local, steps: place.steps.clone(), write, span };
                if !log.contains(&access) {
                    log.push(access);
                }
            }
        }
    }

    fn log_path(&mut self, path: &Path, write: bool, span: Span) {
        self.at = span;
        if self.log.is_some() {
            let targets = self.targets(path);
            self.log(targets.iter().map(|t| &t.place), write, span);
        }
    }

    /// The closure whose body runs, and those that it is written in.
    fn closures_around(&self) -> Vec<usize> {
        let mut around = Vec::new();
        let mut body = self.body();
        while body != self.ck.body_id {
            around.push(body - 1);
            let Some(outer) = self.made_in.get(&(body - 1)) else { break };
            body = *outer;
        }
        around
    }

    /// Fails if `target` changes while a closure runs that captured it by reference, unless that
    /// closure makes the change.
    fn check_running(&self, target: &Target, span: Span) -> Result<(), SemaError> {
        let around = self.closures_around();
        let captured = |id: usize| {
            let place = Place { root: target.place.root, steps: Vec::new() };
            let loan = Loan { place, kind: LoanKind::Capture { mutable: false, by: id, of: Captured::Reference } };
            let is_own = matches!(target.place.root, Root::Var(CaptureRoot::EnvField { body, .. }) if body == id + 1);
            let roots = &self.ck.mono.closure_captures[id];
            let has_copy = || self.copied.get(&id).is_some_and(|c| c.contains(&target.place.root));
            !is_own && (roots.iter().any(|(_, r)| Root::Var(*r) == target.place.root) || has_copy()) && target.conflicts(&loan)
        };
        let mut running = self.frames.iter().filter(|f| f.body != self.ck.body_id).map(|f| f.body - 1);
        if !running.any(|id| !around.contains(&id) && captured(id)) {
            return Ok(());
        }
        let source = self.source_name(target.place.root);
        Err(Self::error(
            "E0040",
            format!("exclusivity violation: a closure changes {source} while another closure that captured {source} is running"),
            "let only one closure capture the value, and pass it to the other one as a parameter",
            span,
        ))
    }

    /// `path` changes.
    fn change(&mut self, path: &Path, span: Span) -> Result<(), SemaError> {
        for t in self.targets(path) {
            self.check_running(&t, span)?;
            self.end(&t, How::Changed);
        }
        Ok(())
    }

    /// Ends every loan that `target` conflicts with.
    fn end(&mut self, target: &Target, how: How) {
        let source = self.source_name(target.place.root);
        let around = self.closures_around();
        for loans in self.st.held.values_mut() {
            for (loan, ended) in loans.iter_mut() {
                let how = match loan.kind {
                    LoanKind::Capture { by, of, .. } if how == How::Changed => {
                        if around.contains(&by) {
                            continue;
                        }
                        if of == Captured::Reference { How::ChangedOutside } else { How::ChangedCopy }
                    }
                    LoanKind::Capture { of, .. } if how == How::Used || of == Captured::Copied => continue,
                    _ => how,
                };
                if ended.is_none() && target.conflicts(loan) {
                    *ended = Some(Ended { source: source.clone(), how, span: self.at });
                }
            }
        }
    }

    /// `path` is read, which ends the exclusive loans on it.
    fn end_exclusive(&mut self, path: &Path) {
        for t in self.targets(path).iter().filter(|t| !t.weak) {
            let source = self.source_name(t.place.root);
            for (loan, ended) in self.st.held.values_mut().flatten() {
                if ended.is_none() && loan.kind == LoanKind::Exclusive && t.conflicts(loan) {
                    *ended = Some(Ended { source: source.clone(), how: How::Used, span: self.at });
                }
            }
        }
    }

    /// The value of type `ty` in `root` dies or moves away, along with closures it owns.
    fn end_value(&mut self, root: Root, ty: &Ty, how: How) {
        self.end(&Target { place: Place { root, steps: Vec::new() }, weak: false, ended: None }, how);
        self.forget_behind(root, &[]);
        let mut owned = Vec::new();
        self.closures_in(ty, &mut HashSet::new(), &mut owned);
        for id in owned {
            for field in 0..self.ck.mono.closure_captures[id].len() {
                let root = Root::Var(CaptureRoot::EnvField { body: id + 1, field });
                self.end(&Target { place: Place { root, steps: Vec::new() }, weak: false, ended: None }, how);
                self.forget_behind(root, &[]);
            }
        }
    }

    /// Adds `loans` to every value that `path` may store into.
    fn store_into(&mut self, path: &Path, loans: &Loans) {
        if loans.is_empty() {
            return;
        }
        let mut roots = vec![self.root(path).0];
        let reached = self.reach(path, |l| l.kind == LoanKind::Shared);
        roots.extend(reached.iter().map(|t| t.place.root));
        for root in roots {
            if let Root::Var(v) = root {
                join_loans(self.st.held.entry(Holder::Var(v)).or_default(), loans);
            }
        }
    }

    /// `stored` was written through the exclusive views in `views`, so what they borrow from
    /// holds it from now on.
    fn store_behind(&mut self, views: &Loans, stored: &Loans) {
        let stored = with_kind(stored.clone(), LoanKind::Exclusive, LoanKind::Shared);
        for loan in views.keys().filter(|l| l.kind == LoanKind::Exclusive) {
            let mut stored = stored.clone();
            // Copies of what the container already holds.
            stored.retain(|l, _| l.place.root != loan.place.root);
            if let Root::Var(v) = loan.place.root
                && !stored.is_empty()
            {
                join_loans(self.st.held.entry(Holder::Var(v)).or_default(), &stored);
            }
        }
    }

    // ---- running access lists ----

    fn run_body(&mut self, body: usize, params: &[HirParam]) -> Result<Loans, SemaError> {
        let ops = self.bodies[&body].ops.clone();
        let inout_params = params
            .iter()
            .filter(|p| {
                body == self.ck.body_id
                    && (p.conv == ParamConv::Inout || self.stores_views(&p.ty))
            })
            .map(|p| p.local_id)
            .collect();
        let task_params =
            params.iter().filter(|p| self.runs_tasks(&p.ty)).map(|p| p.local_id).collect();
        let (exits, ret) = (State::default(), Loans::new());
        self.frames.push(Frame { body, inout_params, task_params, exits, ret });
        let result = self.run(&ops);
        let frame = self.frames.pop().unwrap();
        result?;
        self.st = frame.exits;
        if self.alone == Some(body) {
            self.find_kept_param(body);
        }
        // Nothing outside can name the values of this body.
        for loans in self.st.held.values_mut() {
            loans.retain(|l, ended| ended.is_some() || !l.place.root.is_in(body));
        }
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
                match kind {
                    AccessKind::Consume if !self.ck.mono.ty_is_copy(ty) => self.move_out(path, *span),
                    AccessKind::Modify => self.put_back(path),
                    _ => {}
                }
            }
            AccessOp::Borrow { path, exclusive, out } => {
                self.check_deferred_use(path, false)?;
                let kind = if *exclusive { LoanKind::Exclusive } else { LoanKind::Shared };
                let loans = self.view_of(path, kind);
                self.set_val(*out, loans);
            }
            AccessOp::Lend { path, val } => self.lend(path, *val),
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
                self.st.moved.retain(|(v, _), _| *v != var);
            }
            AccessOp::Store { path, val, .. } => {
                for t in self.targets(path).into_iter().filter(|t| !t.weak) {
                    self.forget_behind(t.place.root, &t.place.steps);
                }
                let loans = self.val(*val);
                let (root, steps) = self.root(path);
                if steps.contains(&Step::Deref) || matches!(self.alias.get(&root), Some(Alias::Held)) {
                    self.store_behind(&self.loans_of(root), &loans);
                }
                match root {
                    Root::Var(v) if steps.is_empty() && !self.alias.contains_key(&root) => {
                        self.set(Holder::Var(v), loans);
                    }
                    _ => self.store_into(path, &loans),
                }
            }
            AccessOp::Escape { id, val, thread, span } => self.escape_closure(*id, *val, *thread, *span)?,
            AccessOp::Closure { id, captures, out, span } => {
                self.closure(*id, captures, *out, *span)?;
            }
            AccessOp::Call { callee, args, ret, out, span } => {
                let loans = self.call(*callee, args, ret, *span)?;
                self.set_val(*out, loans);
                let body = self.body();
                for a in args.iter().filter(|a| a.conv == ParamConv::Sink) {
                    self.lock_temps.remove(&(body, a.val));
                }
                if let Some(lock) = self.owned_lock(ret) {
                    self.lock_temps.insert((body, *out), lock);
                }
            }
            AccessOp::Held { val, span } => {
                if let Some(ended) = self.val(*val).values().flatten().next() {
                    return Err(self.changed_in_loop(ended, *span));
                }
            }
            AccessOp::Drop { val, ty, span } => {
                if self.drop_uses_view(ty, &mut HashSet::new()) {
                    self.check_live(None, &self.val(*val), *span)?;
                }
            }
            AccessOp::Spawn { scope, task } => {
                let loans = seen_by_tasks(self.val(*task));
                self.store_into(scope, &loans);
            }
            AccessOp::ParFor { captures, span } => {
                for a in captures {
                    self.check_live(None, &self.val(a.val), *span)?;
                }
                self.par_call = true;
                let result = self.call(None, captures, &Ty::Unit, *span);
                self.par_call = false;
                result?;
            }
            AccessOp::InPlace { container, base, base_ty, closure, closure_id, out, span, .. } => {
                let held = self.val(*base);
                self.check_live(None, &held, *span)?;
                self.check_live(None, &self.val(*closure), *span)?;
                let param = &self.closure_fn(*closure_id).params[1];
                let mutable = param.conv == ParamConv::Inout;
                let param = Root::Var(CaptureRoot::Local { body: closure_id + 1, id: param.local_id });
                self.check_scopes(container, mutable, *span)?;
                self.log_path(container, mutable, *span);

                let mut storage = container.clone();
                let exclusive = self.ck.is_exclusive(base_ty);
                storage.steps.push(if exclusive { Step::Deref } else { Step::Index(Elem::Any) });
                let targets = self.targets(&storage);
                if mutable {
                    self.change(&storage, *span)?;
                }
                let contents = self.view_of(&storage, LoanKind::Shared);
                let places = targets.into_iter().chain(self.targets(container));
                let places = places.filter(|t| !t.weak).map(|t| t.place).collect();
                self.check_passed(*closure_id, *span)?;
                self.scopes.push(Scope { places, mutable, param, held: held.clone() });
                let given = ParamLoans { alias: Some(Alias::Contents(contents)), held };
                let mut loans = Loans::new();
                let result = self.run_maybe(*closure_id, vec![given], &mut loans);
                self.scopes.pop();
                result?;
                self.set_val(*out, loans);
            }
            AccessOp::Deferred { ops, on_err } => {
                let outer = self.deferred.replace(*on_err);
                let result = self.run(ops);
                self.deferred = outer;
                result?;
            }
            AccessOp::Succeeds => self.st.moved.values_mut().for_each(|m| m.1 = false),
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
            AccessOp::End { local, span, .. } => {
                self.at = *span;
                let var = CaptureRoot::Local { body: self.body(), id: *local };
                let local = &self.bodies[&self.body()].locals[*local];
                if local.needs_drop && self.drop_uses_view(&local.ty, &mut HashSet::new()) {
                    self.check_dropped(Root::Var(var), *span)?;
                }
                self.end_value(Root::Var(var), &local.ty, How::Dropped);
                self.st.held.remove(&Holder::Var(var));
                self.st.moved.retain(|(v, _), _| *v != var);
            }
            AccessOp::EndTemps { from, keep } => {
                let body = self.body();
                let dies = |v: Val| v >= *from;
                self.lock_temps.retain(|(b, v), _| *b != body || !dies(*v));
                let source: Rc<str> = "a temporary value".into();
                self.st.held.retain(|h, _| match h {
                    Holder::Val(b, v) => *b != body || !dies(*v) || Some(*v) == *keep,
                    Holder::Var(_) => true,
                });
                for loans in self.st.held.values_mut() {
                    loans.retain(|loan, ended| {
                        let dead = matches!(loan.place.root, Root::Temp(b, v) if b == body && dies(v));
                        if !dead || ended.is_some() {
                            return true;
                        }
                        *ended = Some(Ended { source: source.clone(), how: How::Dropped, span: self.at });
                        !loan.place.steps.contains(&Step::Deref)
                    });
                }
            }
            AccessOp::Exit { val, ty, span } => self.exit(*val, ty, *span)?,
        }
        Ok(())
    }

    fn move_out(&mut self, path: &Path, span: Span) {
        if let (Root::Var(v), steps) = self.root(path)
            && !steps.iter().any(|s| matches!(s, Step::Deref | Step::Index(_)))
        {
            self.st.moved.insert((v, steps.to_vec()), (span, true));
        }
    }

    fn put_back(&mut self, path: &Path) {
        if let (Root::Var(v), steps) = self.root(path) {
            self.st.moved.retain(|(m, part), _| *m != v || !part.starts_with(steps));
        }
    }

    /// The order of the source says nothing about what a `defer` uses: it runs later. All other
    /// uses of moved values are found before this. A variable that `is_replaced` may have moved, but
    /// not a part of it: its old value is dropped as a whole or not at all.
    fn check_deferred_use(&self, path: &Path, is_replaced: bool) -> Result<(), SemaError> {
        let (Some(on_err), (Root::Var(v), steps)) = (self.deferred, self.root(path)) else {
            return Ok(());
        };
        for ((m, part), &(span, may_fail)) in &self.st.moved {
            if *m == v && (may_fail || !on_err) && !(is_replaced && part.is_empty()) && (part.starts_with(steps) || steps.starts_with(part)) {
                let name = self.source_name(Root::Var(v));
                let what = if on_err { "an `errdefer`" } else { "a `defer`" };
                return Err(Self::error(
                    "E0011",
                    format!("{name} is moved here, but {what} above uses it when its block ends"),
                    "move a `.clone()` of it, or do what the `defer` does where it is needed",
                    span,
                ));
            }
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
        self.check_deferred_use(path, kind == AccessKind::Modify && path.steps.is_empty())?;
        let (root, steps) = self.root(path);
        let whole = steps.is_empty();
        let indirect = path.through_view()
            || matches!(self.alias.get(&root), Some(Alias::Held | Alias::Contents(_)));
        self.check_scopes(path, kind != AccessKind::Read, span)?;
        self.log_path(path, kind != AccessKind::Read, span);
        let reads_view = kind != AccessKind::Modify && self.tracks(ty);
        let mut out = Loans::new();
        if indirect || reads_view {
            let loans = self.loans_of(root);
            let user = match root {
                Root::Var(v) => Some(v),
                Root::Temp(..) | Root::Caller | Root::Behind(_) => None,
            };
            if self.runs_tasks(ty) {
                self.check_tasks(&loans, span)?;
            }
            self.check_live(user, &loans, span)?;
            if reads_view {
                out = loans;
                if kind == AccessKind::Read && self.ck.is_exclusive(ty) {
                    for place in self.behind(path) {
                        out.insert(Loan { place, kind: LoanKind::Shared }, None);
                    }
                }
            }
        }
        match kind {
            AccessKind::Read => self.end_exclusive(path),
            AccessKind::Modify => {
                // Replacing a value drops the old one.
                if self.drop_uses_view(ty, &mut HashSet::new()) {
                    self.check_dropped(root, span)?;
                }
                self.change(path, span)?;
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
                        if !t.weak {
                            self.forget_behind(t.place.root, &t.place.steps);
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// A thread scope or a task group.
    fn runs_tasks(&self, ty: &Ty) -> bool {
        matches!(self.std_item(ty), Some(LangItem::ThreadScope | LangItem::TaskGroup))
    }

    /// Nothing that the running tasks can see, `loans`, may have changed since they started.
    fn check_tasks(&self, loans: &Loans, span: Span) -> Result<(), SemaError> {
        let Some(Ended { source, how, span: at }) = loans.values().flatten().next() else {
            return Ok(());
        };
        let what = how.text();
        let span = if at.end > 0 { *at } else { span };
        Err(err(
            format!("data-race error: {source} {what} while a task started earlier may still be using it"),
            span,
        ))
    }

    /// The kind of lock that a value of type `ty` holds, because it is a guard or has one as a part.
    /// An enum such as the result of `try_lock` may hold none, so only what its patterns bind counts.
    fn owned_lock(&self, ty: &Ty) -> Option<&'static str> {
        match ty {
            Ty::Struct(id) => match self.std_item(ty) {
                Some(LangItem::MutexGuard) => Some("Mutex"),
                Some(LangItem::RwLockReadGuard | LangItem::RwLockWriteGuard) => Some("RwLock"),
                _ if self.is_user_struct(*id) => {
                    self.ck.mono.structs[*id].fields.iter().find_map(|(_, t)| self.owned_lock(t))
                }
                _ => None,
            },
            Ty::Closure(id) => self.owned_lock(&Ty::Struct(self.ck.mono.closures[*id].env_struct_id)),
            Ty::Tuple(ts) => ts.iter().find_map(|t| self.owned_lock(t)),
            _ => None,
        }
    }

    fn is_user_struct(&self, id: usize) -> bool {
        self.ck.mono.struct_origin[id].0 != PRELUDE_MOD
    }

    /// Fails if the call gets an `Io` while a `Mutex` or `RwLock` is locked: it may wait, and everyone who
    /// wants the lock would wait with it.
    fn check_no_lock(&self, callee: Option<usize>, args: &[AccessArg], span: Span) -> Result<(), SemaError> {
        let runs = |body: usize| self.frames[self.lock_frame..].iter().any(|f| f.body == body);
        let lock_of = |holder: &Holder| match holder {
            Holder::Val(body, val) if runs(*body) => self.lock_temps.get(&(*body, *val)).copied(),
            Holder::Var(CaptureRoot::Local { body, id }) if runs(*body) => {
                self.owned_lock(&self.bodies[body].locals[*id].ty)
            }
            Holder::Var(CaptureRoot::EnvField { body, field }) if runs(*body) => {
                let env = self.ck.mono.closures[body - 1].env_struct_id;
                self.owned_lock(&self.ck.mono.structs[env].fields[*field].1)
            }
            _ => None,
        };
        // Std containers only store what they get.
        let in_std = callee.is_some_and(|f| self.ck.mono.fn_in_prelude(f));
        // `Condvar.wait_on` unlocks the one it gets.
        let unlocked = args.iter().filter(|a| in_std && self.std_item(&a.ty) == Some(LangItem::MutexGuard)).find_map(|a| {
            match self.root(a.place.as_ref()?) {
                (Root::Var(v), []) => Some(v),
                _ => None,
            }
        });
        let is_unlocked = |h: &Holder| matches!(h, Holder::Var(v) if Some(*v) == unlocked);
        let locked = self.st.held.keys().filter(|h| !is_unlocked(h)).find_map(|h| Some((h, lock_of(h)?)));
        if locked.is_none() && !self.ck.in_drop {
            return Ok(());
        }
        let io = (PRELUDE_MOD, "Io".to_string());
        let gets_io = |a: &AccessArg| {
            if in_std {
                self.ck.mono.implements_trait(&io, &a.ty)
            } else {
                self.ck.mono.uses_io(&a.ty, false, &mut HashSet::new())
            }
        };
        if !args.iter().any(gets_io) {
            return Ok(());
        }
        if self.ck.in_drop {
            return Err(Self::error(
                "E0044",
                "`drop` calls a function that gets an `Io`, which may wait".into(),
                super::traits::DROP_IO_HINT,
                span,
            ));
        }
        let Some((holder, lock)) = locked else {
            return Ok(());
        };
        let guard = match holder {
            Holder::Var(v) => self.var_name(*v).filter(|n| !n.starts_with("__")),
            Holder::Val(..) => None,
        };
        let by = guard.map_or(String::new(), |n| format!(" by `{n}`"));
        Err(Self::error(
            "E0043",
            format!("{} `{lock}` is still locked{by} during a call that gets an `Io`, which may wait", if lock == "Mutex" { "a" } else { "an" }),
            "copy or move what the call needs out of the lock first, and end the lock before the call: put it in a block of its own",
            span,
        ))
    }

    /// The value in `root` is dropped, and its `drop` looks through the views it holds.
    fn check_dropped(&self, root: Root, span: Span) -> Result<(), SemaError> {
        let loans = self.loans_of(root);
        if let Root::Var(CaptureRoot::Local { body, id }) = root
            && self.runs_tasks(&self.bodies[&body].locals[id].ty)
        {
            return self.check_tasks(&loans, span);
        }
        let Some(ended) = loans.values().flatten().next() else {
            return Ok(());
        };
        let name = self.source_name(root);
        let source = &ended.source;
        let what = ended.how.text();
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
        for id in self.frames.last().unwrap().task_params.clone() {
            self.check_tasks(&self.loans_of(Root::Var(CaptureRoot::Local { body, id })), span)?;
        }
        for id in self.frames.last().unwrap().inout_params.clone() {
            let var = CaptureRoot::Local { body, id };
            self.check_returned(Some(var), &self.loans_of(Root::Var(var)), span)?;
        }
        self.leave_contents(&mut returned);
        let st = std::mem::take(&mut self.st);
        let frame = self.frames.last_mut().unwrap();
        frame.exits.join(&st);
        returned.retain(|l, _| !l.place.root.is_in(body));
        join_loans(&mut frame.ret, &returned);
        Ok(())
    }

    /// Turns loans on in-place parameters of the closure that returns into loans on the contents
    /// of their containers.
    fn leave_contents(&mut self, returned: &mut Loans) {
        let body = self.body();
        // Views stored through the parameter are now held by the container.
        if let Some(scope) = self.scopes.last()
            && scope.mutable
            && scope.param.is_in(body)
            && let Some(Alias::Contents(to)) = self.alias.get(&scope.param)
        {
            let mut stored = self.loans_of(scope.param);
            stored.retain(|l, _| l.place.root != scope.param && !scope.held.contains_key(l));
            for loan in to.keys() {
                if let Root::Var(v) = loan.place.root
                    && !stored.is_empty()
                {
                    join_loans(self.st.held.entry(Holder::Var(v)).or_default(), &stored);
                }
            }
        }
        for (root, alias) in &self.alias {
            let Alias::Contents(to) = alias else {
                continue;
            };
            if !root.is_in(body) {
                continue;
            }
            for loans in self.st.held.values_mut().chain([&mut *returned]) {
                let mut moved = Loans::new();
                for (l, ended) in loans.iter().filter(|(l, _)| l.place.root == *root) {
                    for t in to.keys() {
                        let place = t.place.join(&l.place.steps);
                        moved.insert(Loan { place, kind: l.kind }, ended.clone());
                    }
                }
                loans.retain(|l, _| l.place.root != *root);
                join_loans(loans, &moved);
            }
        }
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
        self.made_in.insert(id, self.body());
        if !self.bodies.contains_key(&body) {
            let f = self.closure_fn(id);
            let ops = Rc::new(self.ck.accesses(&f.locals, &f.params, &f.body, f.span));
            self.bodies.insert(body, Body { locals: &f.locals, ops });
        }
        let mut loans = Loans::new();
        for (field, c) in captures.iter().enumerate() {
            match c {
                CaptureSource::Ref { path, mutable } => {
                    let (root, _) = self.root(path);
                    if let Root::Var(v) = root {
                        self.check_live(Some(v), &self.loans_of(root), span)?;
                    }
                    let field = &self.ck.mono.structs[self.ck.mono.closures[id].env_struct_id].fields[field].1;
                    let is_copy = matches!(field, Ty::CapturePtr { ty, mutable: false } if self.ck.mono.ty_is_copy(ty));
                    let of = if is_copy { Captured::ToCopy } else { Captured::Reference };
                    let kind = LoanKind::Capture { mutable: *mutable, by: id, of };
                    loans.insert(Loan { place: Place { root, steps: Vec::new() }, kind }, None);
                }
                CaptureSource::Value { val: v, path } => {
                    if let Some(path) = path
                        && self.writes_capture(id, field)
                    {
                        self.lend(path, *v);
                    }
                    let held = self.val(*v);
                    join_loans(&mut loans, &held);
                    self.set(Holder::Var(CaptureRoot::EnvField { body, field }), held);
                }
            }
        }
        let mut copied = Vec::new();
        for local in &self.ck.mono.closures[id].copied {
            let (root, _) = self.root(&Path::local(*local));
            let kind = LoanKind::Capture { mutable: false, by: id, of: Captured::Copied };
            loans.insert(Loan { place: Place { root, steps: Vec::new() }, kind }, None);
            copied.push(root);
        }
        self.copied.insert(id, copied);
        self.set_val(out, loans);
        let f = self.closure_fn(id);
        if self.closures.insert(self.ck.mono.closures[id].call_fn_id, id).is_some() {
            return Ok(());
        }
        // Check the body once on its own, so a closure that never runs is checked too.
        let saved = self.st.clone();
        self.mark_params(body, &f.params[1..], Root::Behind);
        let lock_frame = std::mem::replace(&mut self.lock_frame, self.frames.len());
        let alone = self.alone.replace(body);
        let ret = self.run_body(body, &f.params);
        self.alone = alone;
        self.lock_frame = lock_frame;
        let ret = ret?;
        let own = |l: &Loan| matches!(l.place.root, Root::Var(CaptureRoot::EnvField { body: b, .. }) if b == body);
        if ret.keys().any(|l| own(l) && !l.place.steps.contains(&Step::Deref)) {
            self.lends_captures.insert(id);
        }
        if self.ck.mono.closures[id].holds_str {
            let field = |h: &Holder| matches!(h, Holder::Var(CaptureRoot::EnvField { body: b, .. }) if *b == body);
            if self.st.held.iter().any(|(h, loans)| field(h) && !loans.is_empty()) {
                self.keeps_views.insert(id);
            }
        }
        self.st = saved;
        Ok(())
    }

    /// Gives the views in `params` a loan, so that a view with none is known to be of static data.
    fn mark_params(&mut self, body: usize, params: &[HirParam], root: impl Fn(CaptureRoot) -> Root) {
        for p in params {
            if !self.holds_view(&p.ty) {
                continue;
            }
            let var = CaptureRoot::Local { body, id: p.local_id };
            let place = Place { root: root(var), steps: Vec::new() };
            let loans = Loans::from([(Loan { place, kind: LoanKind::Shared }, None)]);
            self.set(Holder::Var(var), loans);
        }
    }

    /// The parameter of closure body `body` that a view in `loan` comes from.
    fn param_of(&self, loan: &Loan, body: usize) -> Option<usize> {
        let (Root::Var(CaptureRoot::Local { body: b, id }) | Root::Behind(CaptureRoot::Local { body: b, id })) =
            loan.place.root
        else {
            return None;
        };
        let params = &self.closure_fn(body - 1).params[1..];
        (b == body && params.iter().any(|p| p.local_id == id)).then_some(id)
    }

    /// Notes a view of a parameter that is held outside of `body` when the body ends.
    fn find_kept_param(&mut self, body: usize) {
        let mut outside = self.st.held.iter().filter_map(|(h, loans)| match h {
            Holder::Var(CaptureRoot::Local { body: b, .. }) if *b == body => None,
            Holder::Var(v) => Some((*v, loans)),
            Holder::Val(..) => None,
        });
        let kept = outside.find_map(|(into, loans)| {
            let id = loans.keys().find_map(|l| self.param_of(l, body))?;
            let param = self.source_name(Root::Var(CaptureRoot::Local { body, id }));
            Some((into, KeptParam { param, into: self.source_name(Root::Var(into)) }))
        });
        if let Some((into, kept)) = kept {
            if matches!(into, CaptureRoot::EnvField { .. }) {
                self.keeps_views.insert(body - 1);
            }
            self.keeps_params.insert(body - 1, kept);
        }
    }

    /// Fails if closure `id`, which is passed to another function, keeps a view of a parameter.
    fn check_passed(&self, id: usize, span: Span) -> Result<(), SemaError> {
        let Some(KeptParam { param, into }) = self.keeps_params.get(&id) else {
            return Ok(());
        };
        Err(Self::error(
            "E0026",
            format!("a closure passed to another function cannot store a view of its parameter {param} in {into}: {param} may be dropped or changed right after the call"),
            "use a `for` loop, or store a copy such as `s.to_string()`",
            span,
        ))
    }

    /// Neither the type of a boxed closure nor a thread shows the `Str`s in it, so they must be
    /// literals.
    fn escape_closure(&self, id: usize, val: Val, thread: bool, span: Span) -> Result<(), SemaError> {
        if self.lends_captures.contains(&id) {
            if thread {
                return Err(Self::error(
                    "E0033",
                    "data-race error: `thread_spawn` closure cannot return a view of a value it captured with `move`: the value dies with the thread".into(),
                    "return an owned value (`.clone()`)",
                    span,
                ));
            }
            // Nothing in the type of the box says that the result dies with it.
            return Err(Self::error(
                "E0026",
                "escaping `Box[fn(..)]` closure cannot return a view of a value it captured with `move`".into(),
                "return an owned value (`.clone()`), or call the closure without boxing it",
                span,
            ));
        }
        if !self.ck.mono.closures[id].holds_str {
            return Ok(());
        }
        let loans = self.val(val);
        self.check_live(None, &loans, span)?;
        let source = match loans.keys().next() {
            Some(loan) => self.source_name(loan.place.root),
            None if self.keeps_views.contains(&id) => "a view that its body stores in a captured value".into(),
            // The values a kernel captures come without their loans.
            None if self.ck.body_id == PAR_KERNEL_BODY => "a captured value of the `par for`".into(),
            None => return Ok(()),
        };
        if thread {
            return Err(Self::error(
                "E0033",
                format!("data-race error: `thread_spawn` closure cannot borrow outer variables: it captured a `Str` that borrows from {source}"),
                "capture owned values with `move`, such as `s.to_string()`, or a string literal, or use `thread_scope`",
                span,
            ));
        }
        Err(Self::error(
            "E0026",
            format!("escaping `Box[fn(..)]` closure cannot borrow outer variables: it captured a `Str` that borrows from {source}"),
            "capture owned values with `move`, such as `s.to_string()`, or a string literal",
            span,
        ))
    }

    /// True if closure `id` may write through the view it holds in environment field `field`.
    fn writes_capture(&self, id: usize, field: usize) -> bool {
        let f = self.closure_fn(id);
        self.writes_field(&self.ck.accesses(&f.locals, &f.params, &f.body, f.span), field)
    }

    fn writes_field(&self, ops: &[AccessOp], field: usize) -> bool {
        let is_field = |p: &Path| {
            p.base == Base::Local(0) && p.steps.first() == Some(&Step::Field(field))
        };
        ops.iter().any(|op| match op {
            AccessOp::Access { kind, path, .. } => *kind != AccessKind::Read && is_field(path),
            AccessOp::Lend { path, .. } => is_field(path),
            AccessOp::Call { args, .. } => {
                args.iter().any(|a| a.lend.iter().chain(&a.place).any(is_field))
            }
            AccessOp::InPlace { container, closure_id, .. } => {
                is_field(container) && self.closure_fn(*closure_id).params[1].conv == ParamConv::Inout
            }
            AccessOp::Closure { id, captures, .. } => {
                captures.iter().enumerate().any(|(i, c)| match c {
                    CaptureSource::Ref { path, mutable } => *mutable && is_field(path),
                    CaptureSource::Value { path, .. } => {
                        path.as_ref().is_some_and(is_field) && self.writes_capture(*id, i)
                    }
                })
            }
            AccessOp::Branch(arms) => arms.iter().any(|a| self.writes_field(a, field)),
            AccessOp::Loop(body) | AccessOp::Deferred { ops: body, .. } => self.writes_field(body, field),
            _ => false,
        })
    }

    fn run_closure(&mut self, id: usize, params: &[ParamLoans]) -> Result<Loans, SemaError> {
        let body = id + 1;
        let f = self.closure_fn(id);
        if self.frames.iter().any(|fr| fr.body == body) {
            return Ok(Loans::new());
        }
        for (p, given) in f.params[1..].iter().zip(params) {
            let var = CaptureRoot::Local { body, id: p.local_id };
            let in_place = matches!(given.alias, Some(Alias::Contents(_)));
            // An exclusive view passed by value is a new view, lent for the call.
            let by_pointer = p.conv == ParamConv::Inout
                || p.ty.is_aggregate() && !self.ck.is_exclusive(&p.ty);
            match &given.alias {
                Some(a) if in_place || by_pointer => {
                    self.alias.insert(Root::Var(var), a.clone());
                }
                _ => {
                    self.alias.remove(&Root::Var(var));
                }
            }
            // An `inout` parameter is the argument itself, so it holds what that holds.
            let is_arg = p.conv == ParamConv::Inout && matches!(given.alias, Some(Alias::Exact(_)));
            let held = if !is_arg && (in_place || self.holds_view(&p.ty)) {
                given.held.clone()
            } else {
                Loans::new()
            };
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
        self.check_exclusive_args(args)?;
        self.check_no_lock(callee, args, span)?;
        // The environment of a closure called directly is not changed as a whole: its body runs
        // below.
        let passed = if direct.is_some() { &args[1..] } else { args };

        for a in passed {
            if let Some(place) = &a.place {
                self.check_scopes(place, true, a.span)?;
                self.log_path(place, true, a.span);
                self.change(place, a.span)?;
            }
            if let Some(path) = &a.lend {
                self.at = a.span;
                self.lend(path, a.val);
            }
        }
        if let Some(f) = callee
            && self.ck.mono.std_clear_fns.contains(&f)
            && let Some(place) = &args[0].place
        {
            if self.drop_uses_view(&args[0].ty, &mut HashSet::new()) {
                self.check_dropped(self.root(place).0, span)?;
            }
            self.clear(place);
            return Ok(Loans::new());
        }

        if let Some(id) = direct {
            let params: Vec<ParamLoans> = passed
                .iter()
                .map(|a| {
                    let mut own = a.ptr.map(|p| self.val(p));
                    if let Some(place) = &a.place {
                        if self.is_inout_place(self.root(place).0) {
                            // Not what its container borrows from: see `targets`.
                            let targets = self.targets(place);
                            own.iter_mut().for_each(|l| {
                                l.retain(|loan, _| targets.iter().any(|t| t.place == loan.place));
                            });
                        }
                        // Remade: the call's own `inout` access has just ended it.
                        own.iter_mut().flat_map(|l| l.values_mut()).for_each(|ended| *ended = None);
                    }
                    ParamLoans { alias: own.map(Alias::Exact), held: self.val(a.val) }
                })
                .collect();
            return self.run_closure(id, &params);
        }

        let mut returned = Loans::new();
        let mut ran = Vec::new();
        for a in args {
            let known = ran.len();
            self.closures_in(&a.ty, &mut HashSet::new(), &mut ran);
            for id in &ran[known..] {
                self.check_passed(*id, a.span)?;
            }
        }
        for id in ran {
            self.run_repeatedly(id, args, &mut returned)?;
        }

        for (i, a) in args.iter().enumerate() {
            if self.runs_tasks(&a.ty) {
                // The callee may start tasks that use its other arguments.
                let others = args.iter().enumerate().filter(|(j, _)| *j != i);
                let lent = seen_by_tasks(self.lent_by(others, &self.kinds(&a.ty), false));
                let scopes = a.ptr.map_or(Loans::new(), |p| self.val(p));
                for loan in scopes.into_keys() {
                    if let Root::Var(v) = loan.place.root {
                        join_loans(self.st.held.entry(Holder::Var(v)).or_default(), &lent);
                    }
                }
                continue;
            }
            if let Some(place) = &a.place
                && self.holds_view(&a.ty)
                // Its body ran above, or `check_passed` saw it where it was passed to this function.
                && !matches!(a.ty, Ty::Closure(_) | Ty::FnSig { .. })
                // Views allocated in a region are only reachable through the box or id returned.
                && self.std_item(&a.ty) != Some(LangItem::Region)
            {
                let kinds = self.kinds(&a.ty);
                let others = args.iter().enumerate().filter(|(j, _)| *j != i);
                let mut stored = self.lent_by(others, &kinds, self.ck.is_exclusive(&a.ty));
                stored.retain(|l, _| kinds.any || l.is_view());
                self.store_into(place, &stored);
            }
        }
        for (i, a) in args.iter().enumerate() {
            if !self.stores_views(&a.ty) {
                continue;
            }
            let kinds = self.behind_kinds(&a.ty);
            let others = args.iter().enumerate().filter(|(j, _)| *j != i);
            let mut stored = self.lent_by(others, &kinds, false);
            stored.retain(|l, _| kinds.any || l.is_view());
            let mut views = self.val(a.val);
            if let Some(place) = &a.place {
                join_loans(&mut views, &self.loans_of(self.root(place).0));
            }
            // A captured view may point at something that has no name here.
            if let Some(body) = self.alone
                && let Some(path) = a.lend.as_ref().or(a.place.as_ref())
            {
                let mut kept = stored.clone();
                kept.retain(|l, _| self.param_of(l, body).is_some());
                self.store_into(path, &kept);
            }
            self.store_behind(&views, &stored);
        }
        if !self.holds_view(ret) {
            return Ok(Loans::new());
        }
        let kinds = self.kinds(ret);
        let exclusive = self.ck.is_exclusive(ret);
        // A place that can be changed never lies in an argument that is read-only.
        // The std lends elements of the receiver only, never of a key or an index.
        let from_receiver = self.ck.mono.holds_lent(ret) && callee.is_some_and(|f| self.ck.mono.fn_in_prelude(f));
        let lends = |i: usize, a: &AccessArg| {
            (!(kinds.place && exclusive) || a.place.is_some() || self.ck.is_exclusive(&a.ty))
                && (!from_receiver || i == 0 || self.ck.mono.holds_lent(&a.ty))
        };
        let lenders = args.iter().enumerate().filter(|(i, a)| lends(*i, a));
        let mut out = self.lent_by(lenders, &kinds, exclusive);
        join_loans(&mut out, &returned);
        // A closure that the callee takes and does not give back is dropped, with what it captured.
        let (mut taken, mut kept) = (Vec::new(), Vec::new());
        for a in args.iter().filter(|a| a.conv == ParamConv::Sink) {
            self.closures_in(&a.ty, &mut HashSet::new(), &mut taken);
        }
        self.closures_in(ret, &mut HashSet::new(), &mut kept);
        taken.retain(|id| !kept.contains(id));
        for (loan, ended) in out.iter_mut().filter(|(_, ended)| ended.is_none()) {
            if let Root::Var(CaptureRoot::EnvField { body, .. }) = loan.place.root
                && taken.iter().any(|id| id + 1 == body)
                && !loan.place.steps.contains(&Step::Deref)
            {
                let source = self.source_name(loan.place.root).into();
                *ended = Some(Ended { source, how: How::Dropped, span });
            }
        }
        self.check_live(None, &out, span)?;
        Ok(out)
    }

    /// What `args` can lend to a value that holds views of `kinds`. `exclusive`: whether that value
    /// can write through them.
    fn lent_by<'x>(
        &self,
        args: impl Iterator<Item = (usize, &'x AccessArg)>,
        kinds: &Kinds,
        exclusive: bool,
    ) -> Loans {
        let mut out = Loans::new();
        for (_, a) in args {
            if self.flows(&a.ty, kinds) {
                let mut held = match &a.place {
                    // Views may have been stored in it during the call.
                    Some(p) => self.loans_of(self.root(p).0),
                    None => self.val(a.val),
                };
                if let Some(p) = &a.place
                    && self.ck.is_exclusive(&a.ty)
                {
                    for place in self.behind(p) {
                        held.insert(Loan { place, kind: LoanKind::Exclusive }, None);
                    }
                }
                // A shared view made from an exclusive one no longer writes.
                if !exclusive {
                    held = with_kind(held, LoanKind::Exclusive, LoanKind::Shared);
                }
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
                if exclusive {
                    view = with_kind(view, LoanKind::Shared, LoanKind::Exclusive);
                }
                join_loans(&mut out, &view);
            }
        }
        out
    }

    /// The loans of `val`, and those of the values its closures captured by reference.
    fn reachable(&self, val: Val) -> Loans {
        let mut out = self.val(val);
        let captured = |l: &Loan| (!l.is_view()).then_some(l.place.root);
        let mut todo: Vec<Root> = out.keys().filter_map(captured).collect();
        let mut seen = HashSet::new();
        while let Some(root) = todo.pop() {
            if seen.insert(root) {
                let mut more = self.loans_of(root);
                more.retain(|_, ended| ended.is_none());
                todo.extend(more.keys().filter_map(captured));
                join_loans(&mut out, &more);
            }
        }
        out
    }

    /// No argument may reach what an `inout` argument, an exclusive view or a `&` capture can
    /// change.
    fn check_exclusive_args(&self, args: &[AccessArg]) -> Result<(), SemaError> {
        let strong = |place| Target { place, weak: false, ended: None };
        for (i, a) in args.iter().enumerate() {
            let mut targets = a.place.as_ref().map(|p| self.targets(p)).unwrap_or_default();
            targets.extend(a.lend.iter().flat_map(|p| self.behind(p)).map(strong));
            let mut captured = Vec::new();
            let mut changed = Vec::new();
            let mut exclusive = Vec::new();
            for loan in self.reachable(a.val).into_keys() {
                match loan.kind {
                    LoanKind::Capture { mutable: true, by, .. } => {
                        changed.push((strong(loan.place.clone()), by));
                        captured.push(strong(loan.place));
                    }
                    LoanKind::Exclusive => exclusive.push(strong(loan.place)),
                    _ => {}
                }
            }
            // `&g.value_mut()`: the callee changes what the hidden local points at. Making that
            // place ended the views of `g`, but a closure that captured `g` still reaches it.
            if let Some(root) = a.place.as_ref().map(|p| self.root(p).0)
                && self.is_inout_place(root)
            {
                let places = self.loans_of(root).into_keys();
                exclusive.extend(
                    places.filter(|l| l.kind == LoanKind::Exclusive).map(|l| strong(l.place)),
                );
            }
            for (j, b) in args.iter().enumerate() {
                let held = self.reachable(b.val);
                let own = if i == j { Loans::new() } else { b.ptr.map_or(Loans::new(), |p| self.val(p)) };
                if i != j
                    && let Some(t) = targets.iter().find(|t| {
                        held.keys().chain(own.keys()).any(|l| t.conflicts(l))
                    })
                {
                    let by_closure = held.keys().any(|l| !l.is_view() && t.conflicts(l));
                    return Err(self.exclusivity_error(t.place.root, by_closure, a.span.merge(b.span)));
                }
                // The callee can run both closures, in any order.
                let other = held.keys().find(|l| {
                    matches!(l.kind, LoanKind::Capture { by, .. } if changed.iter().any(|(t, id)| *id != by && t.conflicts(l)))
                });
                if let Some(l) = other {
                    return Err(Self::error(
                        "E0040",
                        format!(
                            "exclusivity violation: this call can run two closures that captured {}, and one of them can change it",
                            self.source_name(l.place.root)
                        ),
                        "let only one closure capture the value, and pass it to the other one as a parameter",
                        a.span.merge(b.span),
                    ));
                }
                let mut views = held.keys().filter(|l| l.is_view()).chain(own.keys());
                let hit = views.find(|l| captured.iter().any(|t| t.conflicts(l))).or_else(|| {
                    // What a closure has a copy of is not in reach of a write: a copied view counts with what it borrows.
                    held.keys().find(|l| {
                        matches!(l.kind, LoanKind::Capture { of, .. } if of != Captured::Copied) && exclusive.iter().any(|t| t.conflicts(l))
                    })
                });
                if let Some(l) = hit {
                    return Err(self.exclusivity_error(l.place.root, true, a.span.merge(b.span)));
                }
            }
        }
        Ok(())
    }

    /// The container in `path` was emptied, so it holds no views any more.
    fn clear(&mut self, path: &Path) {
        let (mut root, mut whole) = (self.root(path).0, self.root(path).1.is_empty());
        if let Some(Alias::Exact(to)) = self.alias.get(&root) {
            let mut places = to.keys().map(|l| &l.place);
            let (Some(place), None) = (places.next(), places.next()) else {
                return;
            };
            whole &= place.steps.is_empty();
            root = place.root;
        }
        if let Root::Var(v) = root
            && whole
        {
            self.st.held.remove(&Holder::Var(v));
        }
    }

    fn exclusivity_error(&self, root: Root, by_closure: bool, span: Span) -> SemaError {
        let source = self.source_name(root);
        if self.par_call {
            return err(
                format!("par for error: the loop body writes {source}, and also uses a view of it that other iterations may be writing to"),
                span,
            );
        }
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
            format!("exclusivity violation: {source} can be changed through one argument of this call and is used or viewed by another"),
            "make two separate calls, or copy the viewed data out first",
            span,
        )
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
                && !matches!(a.ty, Ty::Closure(_))
            {
                join_loans(&mut reachable, &self.val(ptr));
            }
        }
        reachable.retain(|l, _| l.is_view());
        let params: Vec<ParamLoans> = self.closure_fn(id).params[1..]
            .iter()
            .map(|p| ParamLoans {
                alias: (!reachable.is_empty()).then(|| Alias::Element(reachable.clone())),
                held: if self.runs_tasks(&p.ty) {
                    // Only what tasks capture is held, not what the closure itself does.
                    Loans::new()
                } else {
                    self.lent_by(
                        args.iter().enumerate(),
                        &self.kinds(&p.ty),
                        self.ck.is_exclusive(&p.ty),
                    )
                },
            })
            .collect();
        // The state in front of each run is the one behind the call too: the callee may not run it, or not again. That also holds for
        // a closure that never returns.
        loop {
            let mut head = self.st.clone();
            join_loans(ret, &self.run_closure(id, &params)?);
            let grew = head.join(&self.st);
            self.st = head;
            if !grew {
                return Ok(());
            }
        }
    }
}
