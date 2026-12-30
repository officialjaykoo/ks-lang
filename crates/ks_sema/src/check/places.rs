//! Functions that return a place: `-> let T` and `-> inout T`.
//!
//! Such a function returns a pointer (`Ty::CapturePtr`). A call is a place: the pointer goes into
//! a hidden local, and the place is what that local points at. The loan check sees the local as
//! the holder of a view, so a result is checked like a `Slice` or a `SliceMut`. So a place does not
//! outlive the expression it appears in.
//!
//! An iterator that borrows a container of elements that are not `Copy` yields the same pointer.
//! A variable can have that type, but its name always means the element.

use ks_syntax::{ArgMark, Block, CallArg, Expr, ExprKind, RetPlace, Span, Stmt, StmtKind};

use crate::access::RECEIVER_LOCAL;
use crate::effects::may_write;
use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::moves::{place_root_local, try_expr_root_local};
use super::{err, FnChecker, SemaError};

/// Prefix of the hidden locals; the name of the called function follows.
pub(super) const PLACE_LOCAL: &str = "__place:";

/// Name of the hidden locals that hold a value while a part of it is used, as in `f(a)[0]`.
const TEMP_LOCAL: &str = "__temp";

/// Name of the hidden locals that point at an element of a `Deque`, as in `q[0]`.
const DEQUE_ELEMENT: &str = "__place:[i]";

/// Name of the hidden locals that keep an index for a second use.
const INDEX_LOCAL: &str = "__index:";

/// The type a function returns at run time.
pub(super) fn place_ret_ty(ty: Ty, place: Option<RetPlace>) -> Ty {
    match place {
        None => ty,
        Some(p) => Ty::CapturePtr { ty: Box::new(ty), mutable: p == RetPlace::Inout },
    }
}

/// True for expressions whose own result comes from inner blocks.
pub(super) fn is_control_flow(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Block(_)
            | ExprKind::Unsafe(_)
            | ExprKind::Relaxed(_)
            | ExprKind::CancelShield(_)
            | ExprKind::Return(_)
            | ExprKind::Break
            | ExprKind::Continue
    )
}

/// `a` for `a.b[i].0`.
fn root_expr(expr: &Expr) -> &Expr {
    let mut root = expr;
    while let ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } | ExprKind::Index { base, .. } =
        &root.kind
    {
        root = base;
    }
    root
}

/// True for `x.clone()`. If `x` is `Copy` it is checked as `x`, but what changes is a new value.
fn is_copy_call(expr: &Expr) -> bool {
    matches!(&expr.kind, ExprKind::MethodCall { method, args, .. } if method == "clone" && args.is_empty())
}

/// Fails if `expr`, which is to change, is `x.clone()` or a part of it.
pub(super) fn check_not_copied(expr: &Expr, span: Span) -> Result<(), SemaError> {
    if is_copy_call(expr) {
        return Err(err("expression is not a mutable place", expr.span));
    }
    if is_copy_call(root_expr(expr)) {
        return Err(err("cannot mutate a temporary value; put it in a `var` first", span));
    }
    Ok(())
}

/// True if `place` is reached through a `Slice`, which only reads.
fn read_only_view(place: &HirPlace) -> bool {
    match &place.kind {
        HirPlaceKind::Index { base, .. } => {
            matches!(base.ty, Ty::Slice(_)) || read_only_view(base)
        }
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => read_only_view(base),
        HirPlaceKind::Local(_) | HirPlaceKind::Call { .. } => false,
    }
}

/// True if `place` lies in storage that its root variable only points at.
fn behind_pointer(place: &HirPlace) -> bool {
    match &place.kind {
        HirPlaceKind::Local(_) => false,
        HirPlaceKind::DerefCapture(_) | HirPlaceKind::Call { .. } => true,
        HirPlaceKind::Index { base, .. } if matches!(base.ty, Ty::Slice(_) | Ty::SliceMut(_)) => true,
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::Index { base, .. } => behind_pointer(base),
    }
}

impl FnChecker<'_, '_> {
    /// Turns a call of a function that returns a place into that place.
    pub(super) fn call_place(&mut self, expr: &Expr, e: HirExpr) -> HirExpr {
        let Ty::CapturePtr { ty, mutable } = e.ty.clone() else {
            return e;
        };
        let name = match (&expr.kind, &e.kind) {
            (ExprKind::Call { callee: name, .. }, HirExprKind::Call { .. })
            | (ExprKind::MethodCall { method: name, .. }, HirExprKind::Call { .. }) => name.as_str(),
            (ExprKind::Index { .. }, HirExprKind::Call { .. }) => "index",
            (ExprKind::Try(_), HirExprKind::Try { .. }) => "?",
            _ => return e,
        };
        let ty = *ty;
        let ptr_ty = e.ty.clone();
        let local = self.add_hidden_place_local(name, ptr_ty.clone(), mutable);
        let span = e.span;
        let kind = HirPlaceKind::Call { local, call: Box::new(e) };
        let ptr = HirPlace { kind, ty: ptr_ty, span };
        let kind = HirPlaceKind::DerefCapture(Box::new(ptr));
        let place = HirPlace { kind, ty: ty.clone(), span };
        HirExpr { kind: HirExprKind::Place(place), ty, span }
    }

    /// The value of `expr`, which is no place, as the base of a place: `f(a)[0]`, `a[0..4][1]`, `f(a).n`.
    pub(super) fn temp_place(&mut self, expr: &Expr) -> Result<HirPlace, SemaError> {
        let e = self.check_expr(expr, None)?;
        let (ty, span) = (e.ty.clone(), e.span);
        if let HirExprKind::Place(place) = e.kind {
            return Ok(place);
        }
        if self.mono.ty_needs_drop(&ty) {
            let mut e = err(format!("cannot take a part of a temporary `{}`: it must be dropped, but no variable owns it", self.show(&ty)), span);
            e.hint = Some("put it in a variable first: `let x = ...`".into());
            return Err(e);
        }
        let mutable = matches!(ty, Ty::SliceMut(_));
        let local = self.add_local_with_drop(TEMP_LOCAL.into(), ty.clone(), mutable, false, false);
        Ok(HirPlace { kind: HirPlaceKind::Call { local, call: Box::new(e) }, ty, span })
    }

    /// The receiver of a method that takes `inout self`.
    pub(super) fn receiver_place(&mut self, base: &Expr) -> Result<HirPlace, SemaError> {
        let is_call = matches!(
            base.kind,
            ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::CallValue { .. } | ExprKind::Try(_)
        );
        if !is_call || !is_copy_call(base) && self.is_call_place(base)? {
            return self.check_place(base);
        }
        let e = self.check_expr(base, None)?;
        let (ty, span) = (e.ty.clone(), e.span);
        let local = self.add_local_with_drop(RECEIVER_LOCAL.into(), ty.clone(), true, false, false);
        Ok(HirPlace { kind: HirPlaceKind::Call { local, call: Box::new(e) }, ty, span })
    }

    /// `base[index]` for a `Deque`: the place that `base.value(index)` returns.
    pub(super) fn deque_element(&mut self, base: &Expr, index: &Expr, span: Span) -> Result<HirPlace, SemaError> {
        let arg = CallArg { name: None, value_at: index.span.start, mark: ArgMark::None, expr: index.clone(), span: index.span };
        let base = Box::new(base.clone());
        let kind = ExprKind::MethodCall { base, method: "std.value".into(), type_args: Vec::new(), args: vec![arg] };
        let HirExprKind::Place(place) = self.check_expr(&Expr { kind, span }, None)?.kind else {
            unreachable!("`Deque.value` returns a place");
        };
        self.locals[place_root_local(&place)].name = DEQUE_ELEMENT.into();
        Ok(place)
    }

    /// `{ var t = base; t.swap_remove(index) }` for `base[index]`, if `base` is a new `List` whose
    /// elements are not `Copy`: nobody else can use the list, so the element moves out of it.
    pub(super) fn take_from_temporary(
        &mut self,
        base: &Expr,
        index: &Expr,
        ty: &Ty,
        span: Span,
    ) -> Result<Option<Expr>, SemaError> {
        let Ty::Struct(sid) = ty else {
            return Ok(None);
        };
        let (owner, name, args) = &self.mono.struct_origin[*sid];
        let holds_owned = args.first().is_some_and(|t| !self.mono.ty_is_copy(t));
        if *owner != PRELUDE_MOD || !holds_owned || !matches!(name.as_str(), "List" | "Deque") {
            return Ok(None);
        }
        // An element of a temporary `Deque` is read in place, through `Index`.
        if name == "Deque" || self.is_place_expr(base)? {
            return Ok(None);
        }
        if self.mono.structs[*sid].soa_elem.is_some() {
            let mut e = err("cannot move an element out of a temporary `List` by index", span);
            e.code = "E0011";
            e.hint = Some("put it in a variable first, then take the element out with a method or copy it with `.clone()`".into());
            return Err(e);
        }
        let expr = |kind| Expr { kind, span };
        let local = "__taken_from".to_string();
        let value = base.clone();
        let list = Box::new(expr(ExprKind::Ident(local.clone())));
        let arg = CallArg { name: None, value_at: index.span.start, mark: ArgMark::None, expr: index.clone(), span: index.span };
        let take = ExprKind::MethodCall { base: list, method: "std.swap_remove".into(), type_args: Vec::new(), args: vec![arg] };
        let binding = StmtKind::Binding { mutable: true, name: local, ty: None, value };
        Ok(Some(expr(ExprKind::Block(Block {
            stmts: vec![Stmt { kind: binding, span: base.span }],
            tail: Some(Box::new(expr(take))),
            span,
        }))))
    }

    /// The place `place` names once it was evaluated. Indices that run code, or that could change
    /// before the second use (`changes`), are stored in hidden locals the first time.
    pub(super) fn evaluate_once(&mut self, place: &mut HirPlace, changes: bool) -> HirPlace {
        self.keep_indices(place, changes);
        let mut again = place.evaluated();
        let mut at = &mut again;
        loop {
            at = match &mut at.kind {
                HirPlaceKind::Local(_) | HirPlaceKind::Call { .. } => break,
                HirPlaceKind::Field { base, .. }
                | HirPlaceKind::TupleIndex { base, .. }
                | HirPlaceKind::DerefCapture(base) => base,
                HirPlaceKind::Index { base, index } => {
                    if let HirExprKind::Block(HirBlock { tail: Some(tail), stmts, .. }) = &index.kind
                        && let [HirStmt::Let { local_id, .. }] = stmts[..]
                        && self.locals[local_id].name == INDEX_LOCAL
                    {
                        *index = tail.clone();
                    }
                    base
                }
            };
        }
        again
    }

    /// `place` for any number of uses. Its calls run now, in `out`, and so does each index that runs
    /// code, or that another expression could change before the last use (`changes`).
    pub(super) fn evaluate_first(&mut self, place: &mut HirPlace, changes: bool, out: &mut Vec<HirStmt>) {
        match &mut place.kind {
            HirPlaceKind::Local(_) => {}
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::DerefCapture(base) => self.evaluate_first(base, changes, out),
            HirPlaceKind::Call { local, call } => {
                let empty = HirExpr { kind: HirExprKind::UnitLit, ty: Ty::Unit, span: call.span };
                let (local, value) = (*local, std::mem::replace(&mut **call, empty));
                out.push(HirStmt::Let { local_id: local, value });
                place.kind = HirPlaceKind::Local(local);
            }
            HirPlaceKind::Index { base, index } => {
                self.evaluate_first(base, changes || may_write(index), out);
                let is_fixed = match &index.kind {
                    HirExprKind::IntLit(_) | HirExprKind::UsizeLit(_) | HirExprKind::IntVal(_) => true,
                    HirExprKind::Place(HirPlace { kind: HirPlaceKind::Local(id), .. }) => !self.locals[*id].mutable,
                    _ => false,
                };
                if !may_write(index) && (is_fixed || !changes) {
                    return;
                }
                let (ty, span) = (index.ty.clone(), index.span);
                let local_id = self.add_local(INDEX_LOCAL.into(), ty.clone(), false, false);
                let kept = HirPlace { kind: HirPlaceKind::Local(local_id), ty: ty.clone(), span };
                let value = std::mem::replace(&mut **index, HirExpr { kind: HirExprKind::Place(kept), ty, span });
                out.push(HirStmt::Let { local_id, value });
            }
        }
    }

    fn keep_indices(&mut self, place: &mut HirPlace, changes: bool) {
        match &mut place.kind {
            HirPlaceKind::Local(_) | HirPlaceKind::Call { .. } => {}
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::DerefCapture(base) => self.keep_indices(base, changes),
            HirPlaceKind::Index { base, index } => {
                self.keep_indices(base, changes || may_write(index));
                if !changes && !may_write(index) {
                    return;
                }
                let (ty, span) = (index.ty.clone(), index.span);
                let local_id = self.add_local(INDEX_LOCAL.into(), ty.clone(), false, false);
                let kept = HirPlace { kind: HirPlaceKind::Local(local_id), ty: ty.clone(), span };
                let tail = HirExpr { kind: HirExprKind::Place(kept), ty: ty.clone(), span };
                let empty = HirExpr { kind: HirExprKind::UnitLit, ty: Ty::Unit, span };
                let value = std::mem::replace(&mut **index, empty);
                **index = HirExpr {
                    kind: HirExprKind::Block(HirBlock {
                        stmts: vec![HirStmt::Let { local_id, value }],
                        tail: Some(Box::new(tail)),
                        ty: ty.clone(),
                        partial_drops: Vec::new(),
                    }),
                    ty,
                    span,
                };
            }
        }
    }

    fn add_hidden_place_local(&mut self, name: &str, ty: Ty, mutable: bool) -> usize {
        self.add_local_with_drop(format!("{PLACE_LOCAL}{name}"), ty, mutable, false, false)
    }

    /// True if `expr` is a place that a call returned, or a part of one.
    pub(super) fn is_call_place(&mut self, expr: &Expr) -> Result<bool, SemaError> {
        let root = root_expr(expr);
        if !matches!(root.kind, ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::Try(_)) {
            return Ok(false);
        }
        let moved = self.moved.clone();
        let partial = self.partial_moved.clone();
        let e = self.check_expr(root, None);
        self.moved[..moved.len()].copy_from_slice(&moved);
        self.partial_moved[..partial.len()].clone_from_slice(&partial);
        Ok(matches!(e?.kind, HirExprKind::Place(_)))
    }

    /// True if `expr` starts at a name or at a place that a call returned, not at a new value.
    pub(super) fn is_storage(&mut self, expr: &Expr) -> Result<bool, SemaError> {
        let root = root_expr(expr);
        if let ExprKind::Ident(name) = &root.kind {
            return Ok(!self.names_constant(name, root.span)?);
        }
        self.is_call_place(expr)
    }

    /// True if `expr` names storage: a variable, a place that a call returned, or a part of one.
    pub(super) fn is_place_expr(&mut self, expr: &Expr) -> Result<bool, SemaError> {
        let captured = matches!(&root_expr(expr).kind, ExprKind::Ident(n) if self.capture_map.contains_key(n));
        Ok(captured || try_expr_root_local(expr, self).is_some() || self.is_call_place(expr)?)
    }

    /// Fails if `place` was returned as `let T` or is reached through a `Slice`: no part of it
    /// may change. It was written as `expr`.
    pub(super) fn check_place_writable(&self, place: &HirPlace, expr: &Expr, span: Span) -> Result<(), SemaError> {
        // As a receiver it is a value of its own already.
        if !matches!(place.kind, HirPlaceKind::Call { .. }) {
            check_not_copied(expr, span)?;
        }
        self.check_not_read_only_element(expr, span)?;
        if read_only_view(place) {
            return Err(err("cannot mutate through read-only `Slice[T]`; use `SliceMut[T]`", span));
        }
        if place.root_call().is_none() {
            return Ok(());
        }
        let local = &self.locals[place_root_local(place)];
        if local.mutable {
            return Ok(());
        }
        if local.name == TEMP_LOCAL {
            return Err(err("cannot mutate a temporary value; put it in a `var` first", span));
        }
        if local.name == DEQUE_ELEMENT {
            let mut e = err("cannot mutate immutable place: `q[i]` only reads an element of a `Deque`", span);
            e.hint = Some("use `q.value_mut(i)`".into());
            return Err(e);
        }
        let name = local.name.trim_start_matches(PLACE_LOCAL);
        let mut e = err(
            format!("cannot mutate immutable place: `{name}` returns `{}`", self.show(&local.ty)),
            span,
        );
        e.hint = Some("call a function that returns `inout T`, or copy the value into a `var`".into());
        Err(e)
    }

    /// Fails if `place`, which is about to be moved out of, belongs to someone else.
    pub(super) fn check_call_place_move(&self, place: &HirPlace, span: Span) -> Result<(), SemaError> {
        if place.root_call().is_none() || self.mono.ty_is_copy(&place.ty) {
            return Ok(());
        }
        let local = &self.locals[place_root_local(place)];
        // Holds no owned value, so this is an element of a view.
        if local.name == TEMP_LOCAL {
            let mut e = err(
                format!("cannot move out of borrowed place: `{}` is not `Copy`, and this view only borrows it", self.show(&place.ty)),
                span,
            );
            e.hint = Some("use the place directly, or copy it with `.clone()`".into());
            return Err(self.or_derive_copy(e, &place.ty));
        }
        if local.name == DEQUE_ELEMENT {
            let mut e = err(format!("cannot move an element out by index: `{}` is not `Copy`", self.show(&place.ty)), span);
            e.code = "E0011";
            e.hint = Some("use it in place, copy it with `.clone()`, or take it out with `.pop_front()` or `.pop_back()`".into());
            return Err(self.or_derive_copy(e, &place.ty));
        }
        let name = local.name.trim_start_matches(PLACE_LOCAL);
        let mut e = err(
            format!(
                "cannot move out of borrowed place: `{name}` returns `{}`, and `{}` is not `Copy`",
                self.show(&local.ty),
                self.show(&place.ty)
            ),
            span,
        );
        e.hint = Some("use the place directly, or copy it with `.clone()`".into());
        Err(self.or_derive_copy(e, &place.ty))
    }

    /// Checks `expr` where the pointer `want` to a lent element is needed, as in `Some(x)` for an
    /// `x` that an iterator yielded.
    pub(super) fn check_lent_element(&mut self, expr: &Expr, want: &Ty) -> Result<HirExpr, SemaError> {
        let e = self.check_expr(expr, None)?;
        match e.kind {
            HirExprKind::Place(HirPlace { kind: HirPlaceKind::DerefCapture(ptr), .. }) if ptr.ty == *want => {
                Ok(HirExpr { ty: want.clone(), span: e.span, kind: HirExprKind::Place(*ptr) })
            }
            _ => {
                let mut err = err(format!("type mismatch: expected `{}`, found `{}`", self.show(want), self.show(&e.ty)), e.span);
                err.hint = Some("this needs an element that stays in its container; to get a value of your own, use `match` and copy the element: `Some(x) => x.clone()`".into());
                Err(err)
            }
        }
    }

    /// Checks `expr` as the result of a function that returns a place, and takes its address.
    pub(super) fn check_returned_place(
        &mut self,
        expr: &Expr,
        ty: &Ty,
        mutable: bool,
    ) -> Result<HirExpr, SemaError> {
        let span = expr.span;
        let ptr_ty = Ty::CapturePtr { ty: Box::new(ty.clone()), mutable };
        let e = self.check_expr(expr, Some(ty))?;
        // There is no result, as after `abort`.
        if super::stmts::hir_expr_diverges(&e) {
            return Ok(HirExpr { ty: ptr_ty, ..e });
        }
        let place = match e.kind {
            HirExprKind::Place(p) if !is_copy_call(root_expr(expr)) => p,
            _ => {
                let mut e = err(
                    format!("this function returns a second-class place (`{}`), but this is a new value", self.show(&ptr_ty)),
                    span,
                );
                e.hint = Some("end the body in a variable, field, element or place result that belongs to a parameter, or return the type without `let` or `inout`".into());
                return Err(e);
            }
        };
        if place.ty != *ty {
            return Err(err(
                format!(
                    "return type mismatch: expected `{}`, found `{}`",
                    self.show(ty),
                    self.show(&place.ty)
                ),
                span,
            ));
        }
        if let HirPlaceKind::Index { base, .. } = &place.kind
            && let Ty::Struct(sid) = base.ty
            && self.mono.structs[sid].soa_elem.is_some()
        {
            return Err(err(
                "cannot return a whole element of `@soa` `List[T]` as a place (fields are stored in separate arrays; return a field such as `ps[i].field`)",
                span,
            ));
        }
        let root = place_root_local(&place);
        let is_param = self.local_decl_scope[root] == 1;
        if is_param && !self.locals[root].is_param_ptr && !behind_pointer(&place) {
            let mut e = err(
                format!(
                    "cannot return a second-class place inside `{}`: a parameter of type `{}` is passed by value",
                    self.locals[root].name,
                    self.show(&self.locals[root].ty)
                ),
                span,
            );
            e.hint = Some("return the value itself, or take the parameter as `inout`".into());
            return Err(e);
        }
        if mutable {
            self.check_place_writable(&place, expr, span)?;
            if !self.place_is_mutable(&place) {
                let mut e = err(
                    format!(
                        "cannot pass immutable `{}` on as an `inout` place",
                        self.locals[root].name
                    ),
                    span,
                );
                e.hint = Some("take the parameter as `inout`, or return `let T`".into());
                return Err(e);
            }
        }
        Ok(HirExpr { kind: HirExprKind::AddrOf(place), ty: ptr_ty, span })
    }

    pub(super) fn show(&self, ty: &Ty) -> String {
        ty.display(&self.mono.structs, &self.mono.enums)
    }
}
