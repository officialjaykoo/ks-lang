//! The access list of a function body: every use of a place, in evaluation order.
//!
//! This is the one place that knows how HIR evaluates (argument order, temporaries, scope ends,
//! `defer`, in-place bindings). Checks that reason about memory read this list instead of
//! walking HIR themselves, so they cannot disagree about what a program touches.
//!
//! A place is a [`Path`]. Values that may hold views are numbered ([`Val`]) so a reader can
//! follow a view from where it is made to where it is used.

use std::collections::HashSet;

use ks_syntax::{AssignOp, BinOp, ParamConv, Span};

use crate::hir::*;
use crate::iter_index::IterIndex;

/// Name of the hidden locals that hold a new value while a method changes it, as in
/// `m.lock().value_mut()`. The value dies when the statement ends.
pub(crate) const RECEIVER_LOCAL: &str = "__temp:self";

/// The result of one expression.
pub type Val = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Elem {
    /// Some element.
    Any,
    /// An element that only this iteration of the enclosing `par for` selects, if every access
    /// uses the same stride. The number names the stride.
    Own(usize),
    /// The current element of the `iter_mut()` loop over an `@soa` list that starts at this source
    /// position.
    Current(usize),
    /// Every element of that list but the current one.
    NotCurrent(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    Field(usize),
    Tuple(usize),
    Index(Elem),
    /// The length of a container, which no write to an element changes.
    Len,
    /// Through the view stored at the path so far, into the storage it points at.
    Deref,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    Local(usize),
    /// A temporary holding this value. It dies at the end of its statement.
    Temp(Val),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    pub base: Base,
    pub steps: Vec<Step>,
}

impl Step {
    /// False if the two steps lead to different storage. Elements are not told apart: whether two
    /// iterations of a `par for` pick different ones is decided by the race check.
    pub fn may_equal(self, other: Step) -> bool {
        match (self, other) {
            (Step::Index(Elem::Current(a)), Step::Index(Elem::NotCurrent(b)))
            | (Step::Index(Elem::NotCurrent(a)), Step::Index(Elem::Current(b))) => a != b,
            (Step::Index(_), Step::Index(_)) => true,
            _ => self == other,
        }
    }
}

impl Path {
    pub fn local(id: usize) -> Self {
        Path { base: Base::Local(id), steps: Vec::new() }
    }

    pub fn through_view(&self) -> bool {
        self.steps.contains(&Step::Deref)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessKind {
    Read,
    Modify,
    Consume,
}

#[derive(Debug, Clone)]
pub struct AccessArg {
    pub conv: ParamConv,
    pub ty: Ty,
    /// The argument place, for `inout`.
    pub place: Option<Path>,
    /// The place of an exclusive view the callee may write through.
    pub lend: Option<Path>,
    /// The argument's value: carries the views it holds.
    pub val: Val,
    /// A view of the argument itself, if the callee receives a pointer to it.
    pub ptr: Option<Val>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum CaptureSource {
    /// Captured by reference.
    Ref { path: Path, mutable: bool },
    /// Copied or moved into the closure. `path`: copied from an exclusive view stored there.
    Value { val: Val, path: Option<Path> },
}

#[derive(Debug, Clone)]
pub enum AccessOp {
    /// An instant access. `out` receives the value read or moved out.
    Access { kind: AccessKind, path: Path, ty: Ty, out: Option<Val>, span: Span },
    /// `out` is a view of `path`.
    Borrow { path: Path, exclusive: bool, out: Val },
    /// `val`, a copy of the exclusive view in `path`, may be written through: until `val` is last
    /// used, nothing else may use that view.
    Lend { path: Path, val: Val },
    /// `out` is built from `from`. With `ty`, it keeps their views only if `ty` can hold one.
    Derive { out: Val, from: Vec<Val>, ty: Option<Ty> },
    /// Initializes a local. `by_ref`: the local is a pointer to what `val` views.
    Bind { local: usize, val: Val, by_ref: bool },
    /// Writes `val` into `path`, whose `Modify` access precedes this. `drop_old` is what happens to the old value.
    Store { path: Path, val: Val, drop_old: AssignDrop },
    /// `Box[fn(..)]`, or a new thread if `thread`, takes closure `id`, held by `val`, out of reach
    /// of its loans.
    Escape { id: usize, val: Val, thread: bool, span: Span },
    Closure { id: usize, captures: Vec<CaptureSource>, out: Val, span: Span },
    /// `callee` is `None` for builtins, C functions, boxed closures and task spawns.
    Call { callee: Option<usize>, args: Vec<AccessArg>, ret: Ty, out: Val, span: Span },
    /// `pool.with_mut(h, f)`, `rc.with_ref(f)`, ...: runs `closure` on the contents of `container`.
    InPlace {
        container: Path,
        base: Val,
        base_ty: Ty,
        closure: Val,
        closure_id: usize,
        ret: Ty,
        out: Val,
        span: Span,
    },
    /// `val`, a view that a loop goes over, must still be good.
    Held { val: Val, span: Span },
    /// Runs the `drop` of `val`, a temporary of type `ty`.
    Drop { val: Val, ty: Ty, span: Span },
    /// The closure in `task` runs from now until the thread scope or task group in `scope` ends.
    Spawn { scope: Path, task: Val },
    /// Runs a `par for` kernel on the values it captures, all iterations at the same time.
    ParFor { captures: Vec<AccessArg>, span: Span },
    /// The block of a `defer`, or of an `errdefer` if `on_err`, where it runs.
    Deferred { ops: Vec<AccessOp>, on_err: bool },
    /// The function returns an `Ok` from here: no `errdefer` runs.
    Succeeds,
    /// Runs exactly one of the lists.
    Branch(Vec<Vec<AccessOp>>),
    /// Repeats until a `Break`.
    Loop(Vec<AccessOp>),
    Break,
    Continue,
    /// The scope of a local ends: its value is dropped and its storage dies.
    /// `keep` is the value that leaves the scope.
    End { local: usize, keep: Option<Val>, gone: Vec<Vec<usize>>, span: Span },
    /// Temporaries numbered `from` and up die. `keep` is the value that leaves the scope.
    EndTemps { from: Val, keep: Option<Val> },
    /// The function returns.
    Exit { val: Option<Val>, ty: Ty, span: Span },
}

/// What the builder must know beyond the body itself.
pub struct AccessCx<'a> {
    pub enums: &'a [HirEnum],
    pub is_copy: &'a dyn Fn(&Ty) -> bool,
    /// Convention of parameter `.1` of function `.0`.
    pub param_conv: &'a dyn Fn(usize, usize) -> ParamConv,
    /// True if a value of this type holds a view that can be written through.
    pub is_exclusive: &'a dyn Fn(&Ty) -> bool,
    /// True for exclusive views that write to what they point at, rather than iterate over it.
    pub is_direct: &'a dyn Fn(&Ty) -> bool,
    /// True for functions of the standard library.
    pub is_std: &'a dyn Fn(usize) -> bool,
    /// True for `clear` methods, which forget the views their receiver holds.
    pub clears: &'a dyn Fn(usize) -> bool,
    /// True for std methods that read the length of their receiver and nothing else.
    pub reads_len: &'a dyn Fn(usize) -> bool,
}

/// Lists the accesses of `body`. Every path through the list ends in [`AccessOp::Exit`].
pub fn access_list(
    cx: &AccessCx<'_>,
    locals: &[HirLocal],
    params: &[HirParam],
    body: &HirBlock,
    span: Span,
) -> Vec<AccessOp> {
    build(cx, locals, params, body, span, None).0
}

/// The accesses of a `par for` kernel, whose iterations are counted by the local `iter`, and the
/// strides that its [`Elem::Own`] steps refer to. `outer`: the locals that hold captured values.
pub fn par_access_list(
    cx: &AccessCx<'_>,
    locals: &[HirLocal],
    params: &[HirParam],
    body: &HirBlock,
    span: Span,
    iter: usize,
    outer: HashSet<usize>,
) -> (Vec<AccessOp>, Vec<HirExpr>) {
    build(cx, locals, params, body, span, Some(IterIndex::new(iter, outer)))
}

/// The accesses of one block of a function, without what runs when the function returns.
pub fn block_access_list(cx: &AccessCx<'_>, locals: &[HirLocal], block: &HirBlock) -> Vec<AccessOp> {
    let mut b = Builder::new(cx, locals, None);
    b.block(block);
    b.ops
}

/// The accesses of one expression of a function.
pub fn expr_access_list(cx: &AccessCx<'_>, locals: &[HirLocal], expr: &HirExpr) -> Vec<AccessOp> {
    let mut b = Builder::new(cx, locals, None);
    b.expr(expr);
    b.ops
}

fn build<'h>(
    cx: &AccessCx<'_>,
    locals: &[HirLocal],
    params: &[HirParam],
    body: &'h HirBlock,
    span: Span,
    par: Option<IterIndex<'h>>,
) -> (Vec<AccessOp>, Vec<HirExpr>) {
    let mut b = Builder::new(cx, locals, par);
    let owned = params.iter().filter(|p| p.conv == ParamConv::Sink);
    b.cleanups.extend(owned.map(|p| Cleanup::Local(p.local_id, NOWHERE)));
    b.note_successes(body.tail.as_deref());
    let val = b.block_until(body, ErrDefers::Maybe);
    b.cleanup(0, Some(val), ErrDefers::Maybe, &body.partial_drops, span);
    let span = body.tail.as_ref().map_or(span, |t| t.span);
    b.ops.push(AccessOp::Exit { val: Some(val), ty: body.ty.clone(), span });
    (b.ops, b.par.map(IterIndex::into_strides).unwrap_or_default())
}

pub fn is_fat_view(ty: &Ty) -> bool {
    matches!(ty, Ty::Slice(_) | Ty::SliceMut(_) | Ty::Str)
}

const NOWHERE: Span = Span { start: 0, end: 0 };

#[derive(Clone, Copy)]
enum Cleanup<'h> {
    /// With the place of its value, for a block without a result.
    Local(usize, Span),
    Temps(Val),
    /// A view that must still be good when its scope ends.
    Held(Val, Span),
    /// An operand that no call or literal owns yet.
    Pending(Val, &'h Ty, Span),
    Defer(&'h HirBlock),
    ErrDefer(&'h HirBlock),
}

/// Whether an exit runs the `errdefer` blocks it leaves.
#[derive(Clone, Copy, PartialEq)]
enum ErrDefers {
    Never,
    Maybe,
    Always,
}

struct Builder<'c, 'h> {
    cx: &'c AccessCx<'c>,
    locals: &'c [HirLocal],
    /// Set while listing a `par for` kernel.
    par: Option<IterIndex<'h>>,
    ops: Vec<AccessOp>,
    next_val: Val,
    cleanups: Vec<Cleanup<'h>>,
    /// Cleanup depth outside each enclosing loop body.
    loops: Vec<usize>,
    /// Hidden locals that hold the receiver of a method until the statement ends.
    receivers: Vec<(usize, Val, &'h Ty, Span)>,
    /// Index local and source position of each `iter_mut()` loop over an `@soa` list so far.
    soa_loops: Vec<(usize, usize)>,
    /// The `Ok(..)` expressions that are the result of the function.
    successes: HashSet<*const HirExpr>,
}

impl<'c, 'h> Builder<'c, 'h> {
    fn new(cx: &'c AccessCx<'c>, locals: &'c [HirLocal], par: Option<IterIndex<'h>>) -> Self {
        Builder {
            cx,
            locals,
            par,
            ops: Vec::new(),
            next_val: 0,
            cleanups: Vec::new(),
            loops: Vec::new(),
            receivers: Vec::new(),
            soa_loops: Vec::new(),
            successes: HashSet::new(),
        }
    }

    fn new_val(&mut self) -> Val {
        self.next_val += 1;
        self.next_val - 1
    }

    fn derive(&mut self, from: Vec<Val>, ty: &Ty) -> Val {
        let out = self.new_val();
        self.ops.push(AccessOp::Derive { out, from, ty: Some(ty.clone()) });
        out
    }

    fn borrow(&mut self, path: Path) -> Val {
        let out = self.new_val();
        self.ops.push(AccessOp::Borrow { path, exclusive: false, out });
        out
    }

    /// Evaluates an operand that is only read, so an exclusive view in a place is not lent.
    fn operand(&mut self, e: &'h HirExpr) -> Val {
        let HirExprKind::Place(p) = &e.kind else {
            return self.expr(e);
        };
        self.indices(p);
        let mut path = self.path(p);
        let val = self.access(AccessKind::Read, path.clone(), &e.ty, e.span);
        if (self.cx.is_exclusive)(&e.ty) {
            path.steps.push(Step::Deref);
            let (kind, ty) = (AccessKind::Read, Ty::Unit);
            self.ops.push(AccessOp::Access { kind, path, ty, out: None, span: e.span });
        }
        val
    }

    /// The place `e` copies an exclusive view from.
    fn exclusive_place(&self, e: &HirExpr) -> Option<Path> {
        match &e.kind {
            HirExprKind::Place(p) if (self.cx.is_exclusive)(&e.ty) => Some(self.path(p)),
            _ => None,
        }
    }

    fn access(&mut self, kind: AccessKind, path: Path, ty: &Ty, span: Span) -> Val {
        let out = self.new_val();
        self.ops.push(AccessOp::Access { kind, path, ty: ty.clone(), out: Some(out), span });
        out
    }

    fn modify(&mut self, path: Path, ty: &Ty, span: Span) {
        let kind = AccessKind::Modify;
        self.ops.push(AccessOp::Access { kind, path, ty: ty.clone(), out: None, span });
    }

    /// Collects the operations `f` emits instead of appending them.
    fn list(&mut self, f: impl FnOnce(&mut Self)) -> Vec<AccessOp> {
        let outer = std::mem::take(&mut self.ops);
        f(self);
        std::mem::replace(&mut self.ops, outer)
    }

    fn path(&self, place: &HirPlace) -> Path {
        let (base, step) = match &place.kind {
            HirPlaceKind::Local(id) => return Path::local(*id),
            HirPlaceKind::Field { base, field_idx } => (base, Some(Step::Field(*field_idx))),
            HirPlaceKind::TupleIndex { base, index } => (base, Some(Step::Tuple(*index))),
            HirPlaceKind::Index { base, index } => {
                let elem = match self.soa_loop(index) {
                    Some(at) => Elem::Current(at),
                    None => self.par.as_ref().map_or(Elem::Any, |p| p.classify(index)),
                };
                (base, Some(Step::Index(elem)))
            }
            HirPlaceKind::Call { local, .. } => return Path::local(*local),
            // A place that a call returned: what the hidden local holding the pointer views.
            HirPlaceKind::DerefCapture(base)
                if matches!(base.kind, HirPlaceKind::Call { .. } | HirPlaceKind::Local(_)) =>
            {
                (base, Some(Step::Deref))
            }
            HirPlaceKind::DerefCapture(base) => (base, None),
        };
        let mut path = self.contents(base);
        path.steps.extend(step);
        path
    }

    fn soa_loop(&self, index: &HirExpr) -> Option<usize> {
        let HirExprKind::Place(HirPlace { kind: HirPlaceKind::Local(id), .. }) = &index.kind else {
            return None;
        };
        self.soa_loops.iter().find(|(local, _)| local == id).map(|(_, at)| *at)
    }

    /// The storage `place` gives access to: what it points at if it is a view, else itself.
    fn contents(&self, place: &HirPlace) -> Path {
        let mut path = self.path(place);
        if is_fat_view(&place.ty) {
            path.steps.push(Step::Deref);
        }
        path
    }

    /// Evaluates the index expressions and the call inside `place`.
    fn indices(&mut self, place: &'h HirPlace) {
        match &place.kind {
            HirPlaceKind::Call { local, call } => {
                let val = self.expr(call);
                self.ops.push(AccessOp::End { local: *local, keep: None, gone: Vec::new(), span: call.span });
                self.bind(*local, val, false);
                if self.locals[*local].name == RECEIVER_LOCAL {
                    self.receivers.push((*local, val, &call.ty, call.span));
                }
            }
            HirPlaceKind::Local(_) => {}
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::DerefCapture(base) => self.indices(base),
            HirPlaceKind::Index { base, index } => {
                self.indices(base);
                self.expr(index);
            }
        }
    }

    /// Emits everything that runs when control leaves the scopes above `depth`.
    /// `moved` are the parts of locals that have moved there.
    fn cleanup(&mut self, depth: usize, keep: Option<Val>, err: ErrDefers, moved: &PartialDrops, span: Span) {
        let leaving = self.cleanups.split_off(depth);
        for (i, c) in leaving.iter().enumerate().rev() {
            match *c {
                Cleanup::Local(local, from) => {
                    let span = if span == NOWHERE { from } else { span };
                    let gone = moved.iter().find(|(id, _)| *id == local).map_or_else(Vec::new, |(_, parts)| parts.clone());
                    self.ops.push(AccessOp::End { local, keep, gone, span });
                }
                Cleanup::Temps(from) => self.end_temps(from, keep),
                Cleanup::Pending(val, ty, span) => self.ops.push(AccessOp::Drop { val, ty: ty.clone(), span }),
                Cleanup::Held(val, span) => self.ops.push(AccessOp::Held { val, span }),
                Cleanup::Defer(b) => {
                    let ops = self.list(|s| s.deferred(b, &leaving[..i]));
                    self.ops.push(AccessOp::Deferred { ops, on_err: false });
                }
                Cleanup::ErrDefer(b) => {
                    let ops = self.list(|s| s.deferred(b, &leaving[..i]));
                    let run = AccessOp::Deferred { ops, on_err: true };
                    match err {
                        ErrDefers::Never => {}
                        ErrDefers::Always => self.ops.push(run),
                        ErrDefers::Maybe => self.ops.push(AccessOp::Branch(vec![vec![run], Vec::new()])),
                    }
                }
            }
        }
        self.cleanups.extend(leaving);
    }

    fn deferred(&mut self, b: &'h HirBlock, outer: &[Cleanup<'h>]) {
        let depth = self.cleanups.len();
        self.cleanups.extend(outer);
        self.block(b);
        self.cleanups.truncate(depth);
    }

    /// Runs `f`, then ends the temporaries it made.
    fn statement<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let from = self.next_val;
        self.cleanups.push(Cleanup::Temps(from));
        let out = f(self);
        self.cleanups.pop();
        self.end_temps(from, None);
        self.receivers.retain(|r| r.1 < from);
        out
    }

    /// The temporaries made since `from` die, all but `keep`.
    fn end_temps(&mut self, from: Val, keep: Option<Val>) {
        for &(local, val, ty, span) in self.receivers.iter().rev().filter(|r| r.1 >= from) {
            self.ops.push(AccessOp::Drop { val, ty: ty.clone(), span });
            self.ops.push(AccessOp::End { local, keep: None, gone: Vec::new(), span });
        }
        self.ops.push(AccessOp::EndTemps { from, keep });
    }

    /// Notes where `result`, a result of the function, is an `Ok(..)`.
    fn note_successes(&mut self, result: Option<&HirExpr>) {
        let Some(e) = result else {
            return;
        };
        match &e.kind {
            HirExprKind::EnumLit { enum_id, variant_idx: 0, .. }
                if self.cx.enums[*enum_id].lang == Some(LangItem::Result) =>
            {
                self.successes.insert(e);
            }
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => self.note_successes(b.tail.as_deref()),
            HirExprKind::If { then_block, else_branch, .. } => {
                self.note_successes(then_block.tail.as_deref());
                self.note_successes(else_branch.as_deref());
            }
            HirExprKind::Match { arms, .. } => arms.iter().for_each(|a| self.note_successes(Some(&a.body))),
            _ => {}
        }
    }

    fn block(&mut self, b: &'h HirBlock) -> Val {
        self.block_until(b, ErrDefers::Never)
    }

    fn block_until(&mut self, b: &'h HirBlock, err: ErrDefers) -> Val {
        let depth = self.cleanups.len();
        for s in &b.stmts {
            self.stmt(s);
        }
        let from = self.next_val;
        self.cleanups.push(Cleanup::Temps(from));
        let (val, span) = match &b.tail {
            Some(t) => (self.expr(t), t.span),
            None => (self.new_val(), NOWHERE),
        };
        self.cleanup(depth, Some(val), err, &b.partial_drops, span);
        self.cleanups.truncate(depth);
        self.receivers.retain(|r| r.1 < from);
        val
    }

    fn stmt(&mut self, s: &'h HirStmt) {
        match s {
            HirStmt::Let { local_id, value } => {
                let local = &self.locals[*local_id];
                if let Some(par) = &mut self.par
                    && !local.mutable
                {
                    par.record_let(*local_id, value);
                }
                let by_ref = local.is_param_ptr
                    && matches!(value.ty, Ty::Ptr(_))
                    && !matches!(local.ty, Ty::Ptr(_));
                self.statement(|s| {
                    let val = s.expr(value);
                    s.bind(*local_id, val, by_ref);
                });
                self.cleanups.push(Cleanup::Local(*local_id, value.span));
            }
            HirStmt::BindBorrow { local_id, place } => {
                self.statement(|s| {
                    s.indices(place);
                    let val = s.reference(place, place.span);
                    s.bind(*local_id, val, true);
                });
                self.cleanups.push(Cleanup::Local(*local_id, place.span));
            }
            HirStmt::Hold { place, part: HoldPart::Changes } => {
                let mut path = self.contents(place);
                path.steps.push(Step::Index(Elem::Any));
                self.modify(path, &place.ty, place.span);
            }
            HirStmt::Hold { place, part } => {
                let mut path = self.contents(place);
                path.steps.push(match part {
                    HoldPart::Len => Step::Len,
                    HoldPart::Elements => Step::Index(Elem::Any),
                    HoldPart::OtherElements(index) => {
                        self.soa_loops.push((*index, place.span.start));
                        Step::Index(Elem::NotCurrent(place.span.start))
                    }
                    HoldPart::Changes => unreachable!("holds nothing"),
                });
                let held = self.borrow(path);
                self.cleanups.push(Cleanup::Held(held, place.span));
            }
            HirStmt::Assign { target, op, value, drop_old } => self.statement(|s| {
                let depth = s.cleanups.len();
                let val = s.expr(value);
                s.pend(val, value);
                s.indices(target);
                s.cleanups.truncate(depth);
                let path = s.path(target);
                if *op != AssignOp::Assign {
                    s.access(AccessKind::Read, path.clone(), &target.ty, target.span);
                }
                s.modify(path.clone(), &target.ty, target.span);
                if *op == AssignOp::Assign {
                    s.ops.push(AccessOp::Store { path, val, drop_old: drop_old.clone() });
                }
            }),
            HirStmt::For { var_local, start, end, body } => {
                self.range_loop(*var_local, start, end, body);
            }
            HirStmt::While { cond, body } => {
                let ops = self.list(|s| {
                    s.statement(|s| s.expr(cond));
                    s.ops.push(AccessOp::Branch(vec![vec![AccessOp::Break], Vec::new()]));
                    s.loop_body(body);
                });
                self.ops.push(AccessOp::Loop(ops));
            }
            HirStmt::Loop { body, .. } => {
                let ops = self.list(|s| s.loop_body(body));
                self.ops.push(AccessOp::Loop(ops));
            }
            HirStmt::Defer(b, _) => self.cleanups.push(Cleanup::Defer(b)),
            HirStmt::ErrDefer(b, _) => self.cleanups.push(Cleanup::ErrDefer(b)),
            HirStmt::Expr(e) => {
                self.statement(|s| s.expr(e));
            }
        }
    }

    fn bind(&mut self, local: usize, val: Val, by_ref: bool) {
        self.ops.push(AccessOp::Bind { local, val, by_ref });
    }

    /// A pointer to `place`, which also reaches the views stored there.
    fn reference(&mut self, place: &HirPlace, span: Span) -> Val {
        let path = self.path(place);
        let held = self.access(AccessKind::Read, path.clone(), &place.ty, span);
        let ptr = self.borrow(path);
        let out = self.new_val();
        self.ops.push(AccessOp::Derive { out, from: vec![held, ptr], ty: None });
        out
    }

    fn loop_body(&mut self, body: &'h HirBlock) {
        self.loops.push(self.cleanups.len());
        self.block(body);
        self.loops.pop();
    }

    fn range_loop(
        &mut self,
        var: usize,
        start: &'h HirExpr,
        end: &'h HirExpr,
        body: &'h HirBlock,
    ) {
        if let Some(par) = &mut self.par
            && !self.locals[var].mutable
        {
            par.record_range(var, start, end);
        }
        self.statement(|s| {
            s.expr(start);
            s.expr(end);
        });
        let ops = self.list(|s| {
            s.ops.push(AccessOp::Branch(vec![vec![AccessOp::Break], Vec::new()]));
            let val = s.new_val();
            s.bind(var, val, false);
            s.loop_body(body);
        });
        self.ops.push(AccessOp::Loop(ops));
    }

    /// One arm of a branch whose result is `out`.
    fn arm(&mut self, out: Val, f: impl FnOnce(&mut Self) -> Val) -> Vec<AccessOp> {
        self.list(|s| {
            let val = f(s);
            s.ops.push(AccessOp::Derive { out, from: vec![val], ty: None });
        })
    }

    fn bind_pattern(
        &mut self,
        pat: &HirPattern,
        value: Val,
        pointer: Option<Val>,
        exclusive: Option<&Path>,
    ) {
        let mut ids: Vec<usize> = Vec::new();
        collect_bindings(pat, &mut ids);
        for id in ids {
            let ty = &self.locals[id].ty;
            // A place is matched in place: non-`Copy` payloads are bound as pointers into it.
            match pointer {
                Some(ptr) if !(self.cx.is_copy)(ty) => self.bind(id, ptr, true),
                _ => {
                    let val = self.derive(vec![value], ty);
                    if let Some(path) = exclusive
                        && (self.cx.is_exclusive)(ty)
                    {
                        self.ops.push(AccessOp::Lend { path: path.clone(), val });
                    }
                    self.bind(id, val, false);
                }
            }
            self.cleanups.push(Cleanup::Local(id, NOWHERE));
        }
    }

    fn value_arg(&mut self, e: &'h HirExpr, conv: ParamConv, only_reads: bool) -> AccessArg {
        let val = self.operand(e);
        let lend = if only_reads { None } else { self.exclusive_place(e) };
        let by_pointer = conv == ParamConv::Let && e.ty.is_aggregate();
        let ptr = by_pointer.then(|| {
            let path = match &e.kind {
                HirExprKind::Place(p) => self.path(p),
                _ => Path { base: Base::Temp(val), steps: Vec::new() },
            };
            self.borrow(path)
        });
        AccessArg { conv, ty: e.ty.clone(), place: None, lend, val, ptr, span: e.span }
    }

    /// `xs.len()` while listing a `par for` kernel, where other iterations may be writing the
    /// elements of `xs`.
    fn len_call(&mut self, args: &'h [HirArg], ret: &Ty, span: Span) -> Option<Val> {
        self.par.as_ref()?;
        let [HirArg::Value(HirExpr { kind: HirExprKind::Place(p), .. })] = args else {
            return None;
        };
        self.indices(p);
        let mut path = self.path(p);
        path.steps.push(Step::Len);
        Some(self.access(AccessKind::Read, path, ret, span))
    }

    fn call(&mut self, callee: Option<usize>, args: &'h [HirArg], ret: &Ty, span: Span) -> Val {
        if callee.is_some_and(|f| (self.cx.reads_len)(f))
            && let Some(val) = self.len_call(args, ret, span)
        {
            return val;
        }
        let mut list: Vec<AccessArg> = Vec::with_capacity(args.len());
        let is_std = callee.is_none_or(|f| (self.cx.is_std)(f));
        // Std functions that take an exclusive view by value and return data only read it.
        let only_reads = is_std && *ret != Ty::Unit && !(self.cx.is_exclusive)(ret);
        let clears = callee.is_some_and(|f| (self.cx.clears)(f));
        let depth = self.cleanups.len();
        for (i, a) in args.iter().enumerate() {
            let arg = match a {
                HirArg::Value(e) => {
                    let conv = callee.map_or(ParamConv::Let, |f| (self.cx.param_conv)(f, i));
                    let arg = self.value_arg(e, conv, only_reads);
                    if conv == ParamConv::Sink {
                        self.pend(arg.val, e);
                    }
                    arg
                }
                HirArg::Inout(p) => {
                    self.indices(p);
                    let path = self.path(p);
                    // The address of an element is taken here, before the later arguments run.
                    let ptr = path.steps.iter().any(|s| matches!(s, Step::Index(_))).then(|| self.borrow(path.clone()));
                    // Std iterators hand out each element once, so `next` leaves earlier ones alone.
                    let advances = is_std && !(self.cx.is_direct)(&p.ty);
                    let lend = (!advances && (self.cx.is_exclusive)(&p.ty)).then(|| path.clone());
                    AccessArg {
                        conv: ParamConv::Inout,
                        ty: p.ty.clone(),
                        place: Some(path),
                        lend,
                        val: 0,
                        ptr,
                        span: p.span,
                    }
                }
            };
            list.push(arg);
        }
        self.cleanups.truncate(depth);
        for arg in &mut list {
            if let Some(path) = &arg.place {
                arg.val = if clears {
                    self.new_val()
                } else {
                    self.access(AccessKind::Read, path.clone(), &arg.ty, arg.span)
                };
                if arg.ptr.is_none() {
                    arg.ptr = Some(self.borrow(path.clone()));
                }
            }
        }
        self.finish_call(callee, list, ret, span)
    }

    fn finish_call(
        &mut self,
        callee: Option<usize>,
        args: Vec<AccessArg>,
        ret: &Ty,
        span: Span,
    ) -> Val {
        let out = self.new_val();
        self.ops.push(AccessOp::Call { callee, args, ret: ret.clone(), out, span });
        out
    }

    fn in_place(
        &mut self,
        base: &'h HirExpr,
        closure_id: usize,
        closure: &'h HirExpr,
        e: &HirExpr,
    ) -> Val {
        let container = container_place(base);
        let base_val = match container {
            // The address in a `RegionBox` carries no loans, so the box is read instead.
            Some(p) if matches!(base.kind, HirExprKind::Place(_)) && p.ty != base.ty => {
                self.access(AccessKind::Read, self.path(p), &p.ty, base.span)
            }
            _ => self.operand(base),
        };
        let closure_val = self.expr(closure);
        let out = self.new_val();
        self.ops.push(AccessOp::InPlace {
            container: container.map_or(
                Path { base: Base::Temp(base_val), steps: Vec::new() },
                |p| self.path(p),
            ),
            base: base_val,
            base_ty: container.map_or(&base.ty, |p| &p.ty).clone(),
            closure: closure_val,
            closure_id,
            ret: e.ty.clone(),
            out,
            span: e.span,
        });
        out
    }

    fn all(&mut self, es: &'h [HirExpr], ty: &Ty) -> Val {
        self.owned(in_order(es, &[]), ty)
    }

    /// Builds a value of type `ty` that takes ownership of `es`. If a later one leaves the
    /// expression, the earlier ones are dropped on the way out.
    fn owned(&mut self, es: Vec<(usize, &'h HirExpr)>, ty: &Ty) -> Val {
        let depth = self.cleanups.len();
        let mut vals = Vec::with_capacity(es.len());
        for (_, e) in es {
            let val = self.expr(e);
            self.pend(val, e);
            vals.push(val);
        }
        self.cleanups.truncate(depth);
        self.derive(vals, ty)
    }

    /// `val`, the result of `e`, waits for the operands after it.
    fn pend(&mut self, val: Val, e: &'h HirExpr) {
        if !(self.cx.is_copy)(&e.ty) {
            self.cleanups.push(Cleanup::Pending(val, &e.ty, e.span));
        }
    }

    fn expr(&mut self, e: &'h HirExpr) -> Val {
        match &e.kind {
            HirExprKind::IntLit(_)
            | HirExprKind::U8Lit(_)
            | HirExprKind::UsizeLit(_)
            | HirExprKind::IntVal(_)
            | HirExprKind::FloatLit(_)
            | HirExprKind::BoolLit(_)
            | HirExprKind::CharLit(_)
            | HirExprKind::StrLit(_)
            | HirExprKind::UnitLit
            | HirExprKind::FnItemLit(_)
            | HirExprKind::CFnPtr(_) => self.new_val(),
            HirExprKind::Place(p) => {
                self.indices(p);
                let path = self.path(p);
                let val = self.access(AccessKind::Read, path.clone(), &e.ty, e.span);
                if (self.cx.is_exclusive)(&e.ty) {
                    self.ops.push(AccessOp::Lend { path, val });
                }
                val
            }
            HirExprKind::MoveLocal(id) => {
                self.access(AccessKind::Consume, Path::local(*id), &e.ty, e.span)
            }
            HirExprKind::MoveField(p) => {
                self.indices(p);
                self.access(AccessKind::Consume, self.path(p), &e.ty, e.span)
            }
            HirExprKind::AddrOfLocal(id) => self.borrow(Path::local(*id)),
            HirExprKind::AddrOf(p) => {
                self.indices(p);
                let val = self.reference(p, e.span);
                if !matches!(e.ty, Ty::CapturePtr { mutable: true, .. }) {
                    return val;
                }
                let path = self.path(p);
                self.modify(path.clone(), &Ty::Unit, e.span);
                let out = self.new_val();
                self.ops.push(AccessOp::Borrow { path, exclusive: true, out });
                out
            }
            HirExprKind::ClosureLit { closure_id, fields } => {
                let captures = fields.iter().map(|f| self.capture(f)).collect();
                let out = self.new_val();
                let id = *closure_id;
                self.ops.push(AccessOp::Closure { id, captures, out, span: e.span });
                out
            }
            HirExprKind::ArrayLit(fields)
            | HirExprKind::TupleLit(fields)
            | HirExprKind::SimdOp { args: fields, .. } => self.all(fields, &e.ty),
            HirExprKind::StructLit { fields, order, .. } | HirExprKind::EnumLit { fields, order, .. } => {
                let val = self.owned(in_order(fields, order), &e.ty);
                if self.successes.contains(&std::ptr::from_ref(e)) {
                    self.ops.push(AccessOp::Succeeds);
                }
                val
            }
            HirExprKind::BoxClosure { closure_id, closure_expr: x } => {
                let val = self.expr(x);
                self.ops.push(AccessOp::Escape { id: *closure_id, val, thread: false, span: x.span });
                self.derive(vec![val], &e.ty)
            }
            HirExprKind::ThreadSpawn { closure_id, closure_expr: x, .. } => {
                let val = self.expr(x);
                self.ops.push(AccessOp::Escape { id: *closure_id, val, thread: true, span: x.span });
                self.derive(vec![val], &e.ty)
            }
            HirExprKind::TupleIndex { base: x, .. }
            | HirExprKind::ArrayFilled { value: x, .. }
            | HirExprKind::Cast { expr: x, .. }
            | HirExprKind::TryCast { expr: x, .. }
            | HirExprKind::Unary { expr: x, .. } => {
                let val = self.expr(x);
                self.derive(vec![val], &e.ty)
            }
            HirExprKind::CallBoxedFn { callee, args } => {
                let mut list = vec![self.value_arg(callee, ParamConv::Let, false)];
                list.extend(args.iter().map(|a| self.value_arg(a, ParamConv::Let, false)));
                self.finish_call(None, list, &e.ty, e.span)
            }
            HirExprKind::ScopeSpawn { scope_expr: x, closure_expr, .. }
            | HirExprKind::TaskGroupSpawn { group_expr: x, closure_expr, .. } => {
                self.expr(x);
                let closure = self.value_arg(closure_expr, ParamConv::Sink, false);
                let task = closure.val;
                let out = self.finish_call(None, vec![closure], &e.ty, e.span);
                if let HirExprKind::Place(p) = &x.kind {
                    self.ops.push(AccessOp::Spawn { scope: self.path(p), task });
                }
                out
            }
            HirExprKind::MutElemAccess { elem_expr: x, closure_id, closure_expr }
            | HirExprKind::RcAccess { rc_expr: x, closure_id, closure_expr, .. }
            | HirExprKind::AddrAccess { addr_expr: x, closure_id, closure_expr, .. } => {
                self.in_place(x, *closure_id, closure_expr, e)
            }
            HirExprKind::ParFor { start, end, grain, env_fields, env_written, reduce_init, .. } => {
                self.expr(start);
                self.expr(end);
                for x in [grain, reduce_init].into_iter().flatten() {
                    self.expr(x);
                }
                let mut captures = Vec::with_capacity(env_fields.len());
                for (f, written) in env_fields.iter().zip(env_written) {
                    captures.push(self.par_capture(f, *written, e.span));
                }
                self.ops.push(AccessOp::ParFor { captures, span: e.span });
                self.new_val()
            }
            HirExprKind::VectorFor { var_local, start, end, body, .. } => {
                self.range_loop(*var_local, start, end, body);
                self.new_val()
            }
            HirExprKind::Slice { base, start, end } => {
                let held = self.operand(base);
                let exclusive = matches!(e.ty, Ty::SliceMut(_));
                let lent = if exclusive { self.exclusive_place(base) } else { None };
                let storage = match &base.kind {
                    _ if lent.is_some() => None,
                    HirExprKind::Place(p) => Some(self.contents(p)),
                    _ if is_fat_view(&base.ty) => None,
                    _ => Some(Path { base: Base::Temp(held), steps: Vec::new() }),
                };
                let mut from = vec![held];
                from.extend(storage.clone().map(|p| self.borrow(p)));
                for bound in [start, end].into_iter().flatten() {
                    self.expr(bound);
                }
                // The bounds may still read the source, so exclusivity starts here.
                if let Some(path) = lent {
                    self.ops.push(AccessOp::Lend { path, val: held });
                } else if let Some(path) = storage.filter(|_| exclusive) {
                    let val = self.new_val();
                    // The view can write the elements, but not replace or resize the source.
                    let mut elems = path.clone();
                    elems.steps.push(Step::Index(Elem::Any));
                    self.modify(elems, &Ty::Unit, e.span);
                    self.ops.push(AccessOp::Borrow { path, exclusive, out: val });
                    from = vec![val];
                }
                self.derive(from, &e.ty)
            }
            HirExprKind::Try { expr, err_variant, is_result, partial_drops, .. } => {
                let val = self.expr(expr);
                let on_err = self.list(|s| {
                    let err_ty = match &expr.ty {
                        Ty::Enum(id) if *is_result => {
                            s.cx.enums[*id].variants[*err_variant].fields[0].1.clone()
                        }
                        _ => Ty::Unit,
                    };
                    let err = s.derive(vec![val], &err_ty);
                    s.cleanup(0, Some(err), ErrDefers::Always, partial_drops, e.span);
                    s.ops.push(AccessOp::Exit { val: Some(err), ty: err_ty, span: e.span });
                });
                self.ops.push(AccessOp::Branch(vec![on_err, Vec::new()]));
                self.derive(vec![val], &e.ty)
            }
            HirExprKind::Call { callee, args } => match callee {
                HirCallee::Fn(id) => self.call(Some(*id), args, &e.ty, e.span),
                // Element pointers of `for x in slice`: they view what the slice views.
                HirCallee::Builtin(
                    Builtin::SliceRawPtr(_)
                    | Builtin::SliceMutRawPtr(_)
                    | Builtin::PtrOffsetUsize(_)
                    | Builtin::PtrReadAt(_),
                ) if let [HirArg::Value(ptr), rest @ ..] = args.as_slice() => {
                    let val = self.operand(ptr);
                    for a in rest {
                        if let HirArg::Value(x) = a {
                            self.expr(x);
                        }
                    }
                    self.derive(vec![val], &e.ty)
                }
                HirCallee::Builtin(Builtin::SliceLen(_) | Builtin::SliceMutLen(_)) => self
                    .len_call(args, &e.ty, e.span)
                    .unwrap_or_else(|| self.call(None, args, &e.ty, e.span)),
                _ => self.call(None, args, &e.ty, e.span),
            },
            HirExprKind::Binary { op, lhs, rhs } => {
                let l = self.expr(lhs);
                let r = if matches!(op, BinOp::And | BinOp::Or) {
                    let out = self.new_val();
                    let ops = self.arm(out, |s| s.expr(rhs));
                    self.ops.push(AccessOp::Branch(vec![ops, Vec::new()]));
                    out
                } else {
                    self.expr(rhs)
                };
                self.derive(vec![l, r], &e.ty)
            }
            HirExprKind::If { cond, then_block, else_branch } => {
                self.expr(cond);
                let out = self.new_val();
                let then_ops = self.arm(out, |s| s.block(then_block));
                let else_ops = match else_branch {
                    Some(eb) => self.arm(out, |s| s.expr(eb)),
                    None => Vec::new(),
                };
                self.ops.push(AccessOp::Branch(vec![then_ops, else_ops]));
                out
            }
            HirExprKind::Match { scrutinee, arms } => {
                let value = self.operand(scrutinee);
                let exclusive = self.exclusive_place(scrutinee);
                let pointer = match &scrutinee.kind {
                    HirExprKind::Place(p) => Some(self.reference(p, scrutinee.span)),
                    _ => None,
                };
                let out = self.new_val();
                let mut lists = Vec::with_capacity(arms.len());
                for a in arms {
                    lists.push(self.arm(out, |s| {
                        let depth = s.cleanups.len();
                        s.bind_pattern(&a.pattern, value, pointer, exclusive.as_ref());
                        let val = s.expr(&a.body);
                        s.cleanup(depth, Some(val), ErrDefers::Never, &a.partial_drops, a.body.span);
                        s.cleanups.truncate(depth);
                        val
                    }));
                }
                self.ops.push(AccessOp::Branch(lists));
                out
            }
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => self.block(b),
            HirExprKind::Return { value, partial_drops } => {
                self.note_successes(value.as_deref());
                let (val, ty) = match value {
                    Some(v) => (self.expr(v), v.ty.clone()),
                    None => (self.new_val(), Ty::Unit),
                };
                self.cleanup(0, Some(val), ErrDefers::Maybe, partial_drops, e.span);
                self.ops.push(AccessOp::Exit { val: Some(val), ty, span: e.span });
                self.new_val()
            }
            HirExprKind::Break { partial_drops } | HirExprKind::Continue { partial_drops } => {
                if let Some(&depth) = self.loops.last() {
                    self.cleanup(depth, None, ErrDefers::Never, partial_drops, e.span);
                    self.ops.push(match e.kind {
                        HirExprKind::Break { .. } => AccessOp::Break,
                        _ => AccessOp::Continue,
                    });
                }
                self.new_val()
            }
            HirExprKind::SimdLoad { src, idx, .. } => {
                self.operand(src);
                self.expr(idx);
                self.new_val()
            }
            HirExprKind::SimdStore { vec, dst_place, idx, elem, .. } => {
                self.expr(vec);
                self.indices(dst_place);
                self.expr(idx);
                let mut path = self.contents(dst_place);
                path.steps.push(Step::Index(Elem::Any));
                self.modify(path, elem, e.span);
                self.new_val()
            }
        }
    }

    /// A value captured by a `par for` body, passed like an argument: `inout` if the body writes
    /// its elements.
    fn par_capture(&mut self, f: &'h HirExpr, written: bool, span: Span) -> AccessArg {
        let HirExprKind::AddrOfLocal(id) = &f.kind else {
            return self.value_arg(f, ParamConv::Let, !written);
        };
        let ty = self.locals[*id].ty.clone();
        let path = Path::local(*id);
        let val = self.access(AccessKind::Read, path.clone(), &ty, span);
        let exclusive = (self.cx.is_exclusive)(&ty);
        if exclusive && !written {
            let mut path = path.clone();
            path.steps.push(Step::Deref);
            self.access(AccessKind::Read, path, &Ty::Unit, span);
        }
        AccessArg {
            conv: if written { ParamConv::Inout } else { ParamConv::Let },
            ty,
            place: written.then(|| path.clone()),
            lend: (written && exclusive).then(|| path.clone()),
            val,
            ptr: Some(self.borrow(path)),
            span,
        }
    }

    fn capture(&mut self, f: &'h HirExpr) -> CaptureSource {
        let Ty::CapturePtr { mutable, .. } = f.ty else {
            let path = self.exclusive_place(f);
            return CaptureSource::Value { val: self.operand(f), path };
        };
        let path = match &f.kind {
            HirExprKind::AddrOfLocal(id) => Path::local(*id),
            // Passes on a pointer the enclosing closure captured.
            HirExprKind::Place(p) => self.path(p),
            _ => return CaptureSource::Value { val: self.expr(f), path: None },
        };
        CaptureSource::Ref { path, mutable }
    }
}

fn collect_bindings(pat: &HirPattern, out: &mut Vec<usize>) {
    match pat {
        HirPattern::Bind(id) => out.push(*id),
        HirPattern::Variant { fields: pats, .. } | HirPattern::Tuple(pats) | HirPattern::Struct(pats) => pats.iter().for_each(|p| collect_bindings(p, out)),
        HirPattern::Wildcard
        | HirPattern::IntLit(_)
        | HirPattern::BoolLit(_)
        | HirPattern::CharLit(_) => {}
    }
}

/// The container an in-place access reads its address from: the place itself, the pool passed to
/// `__slot_addr`, or the `RegionBox` whose pointer field is read.
pub fn container_place(base: &HirExpr) -> Option<&HirPlace> {
    match &base.kind {
        // The address stored in a `RegionBox`.
        HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Field { base, field_idx: 0 },
            ty: Ty::Ptr(_),
            ..
        }) => Some(base),
        HirExprKind::Place(p) => Some(p),
        // The address of a slot in a `Pool`.
        HirExprKind::Call { args, .. } if matches!(base.ty, Ty::Ptr(_)) => match args.first()? {
            HirArg::Value(HirExpr { kind: HirExprKind::Place(p), .. }) => Some(p),
            _ => None,
        },
        _ => None,
    }
}
