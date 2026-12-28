use ks_syntax::{CallArg, Expr, ExprKind, Span, TypeArg};

use crate::hir::*;

use crate::check::modules::{TargetKey, PRELUDE_MOD};
use crate::check::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    /// The methods of std that run a closure on what a value holds, where it is: `with_ref(fn(x) -> R)`
    /// and `with_mut(fn(inout x) -> R)` of `MutElem`, `RegionBox` and, behind a handle and as an
    /// `Option[R]`, of `Pool`; `with_ref`, `get_mut` (an `Option[R]`) and `make_mut` of `Rc` and `Arc`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::check) fn check_inside(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        sid: usize,
        method: &str,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let changes = method != "with_ref";
        let lang = self.mono.structs[sid].lang;
        let is_pool = lang == Some(LangItem::Pool);
        let of = match lang {
            Some(LangItem::Rc) => "Rc",
            Some(LangItem::Arc) => "Arc",
            Some(LangItem::MutElem) => "MutElem",
            Some(LangItem::RegionBox) => "RegionBox",
            _ => "Pool",
        };
        let wanted = 1 + usize::from(is_pool);
        if args.len() != wanted {
            let takes = if is_pool { "a handle and a closure" } else { "a closure" };
            return Err(err(format!("`{of}.{method}` takes {takes}, got {} argument(s)", args.len()), span));
        }
        let arg = &args[wanted - 1];
        let ExprKind::Closure { captures, params, ret_ty, body } = &arg.expr.kind else {
            return Err(Self::wrong_inside(of, method, arg.span));
        };
        if params.len() != 1 || params[0].is_inout != changes {
            return Err(Self::wrong_inside(of, method, arg.span));
        }

        let place = |place: HirPlace| HirExpr { ty: place.ty.clone(), kind: HirExprKind::Place(place), span: base.span };
        let on = if changes && lang == Some(LangItem::MutElem) {
            // It is a view, which writes through any variable that holds it.
            let on = self.check_expr(base, None)?;
            if let HirExprKind::Place(p) = &on.kind {
                self.check_place_writable(p, base, base.span)?;
            }
            on
        } else if changes {
            place(self.mutable_receiver(base, method)?)
        } else if lang == Some(LangItem::RegionBox) {
            place(self.check_place(base)?)
        } else {
            self.check_expr(base, None)?
        };
        let inner_ty = self.mono.struct_origin[sid].2[0].clone();
        let handle = if is_pool {
            let handle_ty = Ty::Struct(self.mono.lang_struct(LangItem::Handle, vec![inner_ty.clone()], args[0].span)?);
            let handle = self.check_expr(&args[0].expr, Some(&handle_ty))?;
            if handle.ty != handle_ty {
                return Err(self.mismatch("argument type mismatch", &handle_ty, &handle.ty, &args[0].expr, args[0].span));
            }
            Some(handle)
        } else {
            None
        };
        // What it returns is inside of an `Option`.
        let expected = if is_pool || method == "get_mut" { None } else { expected };
        let closure = self.check_closure_with_param_hints(
            captures,
            params,
            ret_ty.as_ref(),
            body,
            std::slice::from_ref(&inner_ty),
            expected,
            arg.span,
        )?;
        let Ty::Closure(closure_id) = closure.ty else { unreachable!() };
        let ret = self.mono.closures[closure_id].ret_ty.clone();
        if !changes && !is_pool && lang != Some(LangItem::MutElem) {
            // Others may have a pointer to it too: no `noalias` and `readonly`.
            let call_fn = self.mono.closures[closure_id].call_fn_id;
            if let Some(f) = &mut self.mono.functions[call_fn] {
                f.has_shared_ref_param = true;
            }
        }
        let closure_expr = Box::new(closure);
        let (kind, ty) = match (lang, method) {
            (Some(LangItem::MutElem), _) => (HirExprKind::MutElemAccess { elem_expr: Box::new(on), closure_id, closure_expr }, ret),
            (Some(LangItem::RegionBox), _) => {
                let HirExprKind::Place(on) = on.kind else { unreachable!() };
                let ty = Ty::Ptr(Box::new(inner_ty.clone()));
                let kind = HirPlaceKind::Field { base: Box::new(on), field_idx: 0 };
                let addr = HirPlace { kind, ty: ty.clone(), span: base.span };
                let addr_expr = Box::new(HirExpr { kind: HirExprKind::Place(addr), ty, span: base.span });
                (HirExprKind::AddrAccess { addr_expr, closure_id, closure_expr, inner_ty, option_enum_id: None }, ret)
            }
            (Some(LangItem::Pool), _) => {
                let slot = self.method_inside(recv_ty, &inner_ty, "__slot_addr", span)?;
                let args = [on].into_iter().chain(handle).map(HirArg::Value).collect();
                let kind = HirExprKind::Call { callee: HirCallee::Fn(slot), args };
                let addr_expr = Box::new(HirExpr { kind, ty: Ty::Ptr(Box::new(inner_ty.clone())), span });
                let option = self.mono.lang_enum(LangItem::Option, vec![ret], span)?;
                (HirExprKind::AddrAccess { addr_expr, closure_id, closure_expr, inner_ty, option_enum_id: Some(option) }, Ty::Enum(option))
            }
            _ => {
                let (kind, ty) = match method {
                    "with_ref" => (RcAccessKind::WithRef, ret),
                    "get_mut" => {
                        let is_unique_fn = self.method_inside(recv_ty, &inner_ty, "__is_unique", span)?;
                        let option_enum_id = self.mono.lang_enum(LangItem::Option, vec![ret], span)?;
                        (RcAccessKind::GetMut { is_unique_fn, option_enum_id }, Ty::Enum(option_enum_id))
                    }
                    _ => {
                        let copyable = self.mono.lang_key(LangItem::Copyable);
                        if !self.mono.implements_trait(&copyable, &inner_ty) {
                            let inner = self.show(&inner_ty);
                            return Err(err(format!("type `{inner}` does not implement trait `Copyable` (required by `{of}.make_mut`)"), span));
                        }
                        (RcAccessKind::MakeMut { make_unique_fn: self.method_inside(recv_ty, &inner_ty, "__make_unique", span)? }, ret)
                    }
                };
                (HirExprKind::RcAccess { rc_expr: Box::new(on), kind, closure_id, closure_expr, inner_ty }, ty)
            }
        };
        Ok(HirExpr { kind, ty, span })
    }

    /// The argument of `of.method` is no closure that it can run.
    fn wrong_inside(of: &str, method: &str, span: Span) -> SemaError {
        let form = if method == "with_ref" { "fn(x) { ... }" } else { "fn(inout x) { ... }" };
        let mut e = err(format!("`{of}.{method}` expects a closure with one parameter, as in `{form}`"), span);
        e.hint = Some(match (of, method) {
            (_, "with_ref") if matches!(of, "Rc" | "Arc") => "`with_ref` only reads: to change the value, use `get_mut` or `make_mut`".into(),
            (_, "with_ref") => "`with_ref` only reads: to change the value, use `with_mut`".into(),
            _ => format!("write the closure in the call; `{method}` changes the value through its `inout` parameter"),
        });
        e
    }

    /// A method that only the compiler calls.
    fn method_inside(&mut self, on: &Ty, inner: &Ty, name: &str, span: Span) -> Result<usize, SemaError> {
        let tk = TargetKey::from_ty(on, self.mono).expect("a type of std");
        let found = self.mono.instantiate_inherent_method(PRELUDE_MOD, &tk, on, vec![inner.clone()], name, Vec::new(), span)?;
        found.map(|(fid, _)| fid).ok_or_else(|| err(format!("missing `{name}`"), span))
    }

    /// `Region.alloc[T](val)`, `Region.alloc_id[T](val)`, and `Region.alloc_slice[T](count, fill)`:
    /// infer `T` from argument (or explicit type_args) and reject types with non-trivial `Drop` (E0035).
    pub(in crate::check) fn check_region_alloc_method(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        method: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let expected_arity = if method == "alloc_slice" { 2 } else { 1 };
        if args.len() != expected_arity {
            return Err(err(
                format!(
                    "`Region.{method}` expects {expected_arity} argument(s), got {}",
                    args.len()
                ),
                span,
            ));
        }
        let val_arg_idx = if method == "alloc_slice" { 1 } else { 0 };
        let elem_ty = if !type_args.is_empty() {
            self.mono.read_type_args(type_args);
            if type_args.len() != 1 {
                return Err(err(
                    format!(
                        "`Region.{method}` expects 1 type argument, got {}",
                        type_args.len()
                    ),
                    span,
                ));
            }
            match &type_args[0] {
                ks_syntax::TypeArg::Type(te) => {
                    self.mono.resolve_type(self.mod_id, te, self.subst)?
                }
                _ => {
                    return Err(err(
                        format!("`Region.{method}` expects a type argument, not a comptime expression"),
                        span,
                    ));
                }
            }
        } else {
            let probed = self.check_expr(&args[val_arg_idx].expr, None)?;
            probed.ty
        };
        if self.mono.ty_needs_drop(&elem_ty) {
            return Err(err(
                format!(
                    "cannot allocate type with `Drop` in a region (`{}`); regions bulk-free memory without running per-object destructors (use `Pool[T]` for types with `Drop`)",
                    elem_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                args[val_arg_idx].span,
            ));
        }
        let tk = self.mono.lang_target(LangItem::Region);
        let (fid, _) = self
            .mono
            .instantiate_inherent_method(
                PRELUDE_MOD,
                &tk,
                recv_ty,
                Vec::new(),
                method,
                vec![elem_ty],
                span,
            )?
            .ok_or_else(|| err(format!("missing `Region.{method}`"), span))?;
        self.check_instance_method(base, recv_ty, method, fid, args, span)
    }

    /// `Region.get[T](id: RegionId[T])` and `Region.set[T](id: RegionId[T], val: T)`:
    /// infer `T` from the `RegionId[T]` first argument.
    pub(in crate::check) fn check_region_get_set_method(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        method: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let expected_arity = if method == "get" { 1 } else { 2 };
        if args.len() != expected_arity {
            return Err(err(
                format!(
                    "`Region.{method}` expects {expected_arity} argument(s), got {}",
                    args.len()
                ),
                span,
            ));
        }
        let elem_ty = if !type_args.is_empty() {
            self.mono.read_type_args(type_args);
            if type_args.len() != 1 {
                return Err(err(
                    format!(
                        "`Region.{method}` expects 1 type argument, got {}",
                        type_args.len()
                    ),
                    span,
                ));
            }
            match &type_args[0] {
                ks_syntax::TypeArg::Type(te) => {
                    self.mono.resolve_type(self.mod_id, te, self.subst)?
                }
                _ => {
                    return Err(err(
                        format!("`Region.{method}` expects a type argument, not a comptime expression"),
                        span,
                    ));
                }
            }
        } else {
            let id_probed = self.check_expr(&args[0].expr, None)?;
            match id_probed.ty {
                Ty::Struct(id_sid)
                    if self.mono.structs[id_sid].lang == Some(LangItem::RegionId)
                        && self.mono.struct_origin[id_sid].2.len() == 1 =>
                {
                    self.mono.struct_origin[id_sid].2[0].clone()
                }
                _ => {
                    return Err(err(
                        format!("`Region.{method}` expects a `RegionId[T]` as its first argument"),
                        args[0].span,
                    ));
                }
            }
        };
        let tk = self.mono.lang_target(LangItem::Region);
        let (fid, _) = self
            .mono
            .instantiate_inherent_method(
                PRELUDE_MOD,
                &tk,
                recv_ty,
                Vec::new(),
                method,
                vec![elem_ty],
                span,
            )?
            .ok_or_else(|| err(format!("missing `Region.{method}`"), span))?;
        self.check_instance_method(base, recv_ty, method, fid, args, span)
    }
}
