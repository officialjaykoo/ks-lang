use ks_syntax::{CallArg, Expr, ExprKind, Span, TypeArg};

use crate::hir::*;

use crate::check::modules::{TargetKey, PRELUDE_MOD};
use crate::check::moves::{place_root_local, try_expr_root_local};
use crate::access::container_place;
use crate::check::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    /// `Rc[T]` and `Arc[T]` closure-based access: `with_ref(fn(x) -> R)`,
    /// `get_mut(fn(inout x) -> R) -> Option[R]`, and `make_mut(fn(inout x) -> R) -> R`.
    pub(in crate::check) fn check_rc_arc_access(
        &mut self,
        base: &Expr,
        sid: usize,
        method: &str,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if args.len() != 1 {
            return Err(err(
                format!("`{method}` expects 1 closure argument, got {}", args.len()),
                span,
            ));
        }
        let type_name = self.mono.struct_origin[sid].1.clone();
        let inner_ty = self.mono.struct_origin[sid].2[0].clone();
        let is_mut_op = matches!(method, "get_mut" | "make_mut");
        let lock_root = try_expr_root_local(base, self);
        if is_mut_op {
            if let Some(root_lid) = lock_root {
                if !self.locals[root_lid].mutable {
                    return Err(err(
                        format!(
                            "cannot call `.{method}()` on immutable `{}`; declare it with `var`",
                            self.locals[root_lid].name
                        ),
                        base.span,
                    ));
                }
                self.check_not_borrow_locked(self.local_root(root_lid), base.span)?;
            } else {
                return Err(err(
                    format!("`.{method}()` requires a mutable variable (`var` or `inout`)"),
                    base.span,
                ));
            }
        }
        let rc_expr = self.check_expr(base, None)?;
        let ExprKind::Closure {
            captures,
            params,
            ret_ty,
            body,
        } = &args[0].expr.kind
        else {
            return Err(err(
                format!(
                    "`{method}` expects a closure (`fn({}x) {{ ... }}`)",
                    if is_mut_op { "inout " } else { "" }
                ),
                args[0].span,
            ));
        };
        if params.len() != 1 {
            return Err(err(
                format!(
                    "`{method}` closure must take 1 parameter, got {}",
                    params.len()
                ),
                args[0].span,
            ));
        }
        if is_mut_op && !params[0].is_inout {
            return Err(err(
                format!(
                    "`{method}` expects an `inout` closure parameter, e.g. `fn(inout x) {{ ... }}`"
                ),
                args[0].span,
            ));
        }
        if !is_mut_op && params[0].is_inout {
            return Err(err(
                "`with_ref` provides read-only shared access; remove `inout` (use `get_mut` or `make_mut` to mutate)",
                args[0].span,
            ));
        }
        let c_expected = if method == "get_mut" { None } else { expected };
        if let Some(lr) = lock_root {
            self.lock_root(self.local_root(lr));
        }
        let c_res = self.check_closure_with_param_hints(
            captures,
            params,
            ret_ty.as_ref(),
            body,
            &[inner_ty.clone()],
            c_expected,
            args[0].span,
        );
        if let Some(lr) = lock_root {
            self.unlock_root(self.local_root(lr));
        }
        let c_expr = c_res?;
        let Ty::Closure(cid) = c_expr.ty else {
            unreachable!()
        };
        self.check_container_access(container_place(&rc_expr), &c_expr.ty, is_mut_op, span)?;
        let call_fid = self.mono.closures[cid].call_fn_id;
        let ret_t = self.mono.closures[cid].ret_ty.clone();
        let tk = TargetKey::Named(PRELUDE_MOD, type_name);

        let (kind, out_ty) = match method {
            "with_ref" => {
                // Mark closure param 1 as shared behind Rc/Arc -> suppress `noalias` and `readonly`.
                if let Some(ref mut f) = self.mono.functions[call_fid] {
                    f.has_shared_ref_param = true;
                }
                (RcAccessKind::WithRef, ret_t)
            }
            "get_mut" => {
                let (is_unique_fn, _) = self
                    .mono
                    .instantiate_inherent_method(
                        PRELUDE_MOD,
                        &tk,
                        &rc_expr.ty,
                        vec![inner_ty.clone()],
                        "__is_unique",
                        Vec::new(),
                        span,
                    )?
                    .ok_or_else(|| err("missing __is_unique on Rc/Arc", span))?;
                let opt_eid =
                    self.mono
                        .instantiate_enum(PRELUDE_MOD, "Option", vec![ret_t.clone()], span)?;
                (
                    RcAccessKind::GetMut {
                        is_unique_fn,
                        option_enum_id: opt_eid,
                    },
                    Ty::Enum(opt_eid),
                )
            }
            "make_mut" => {
                let copy_trait = (PRELUDE_MOD, "Copyable".to_string());
                if !self.mono.implements_trait(&copy_trait, &inner_ty) {
                    return Err(err(
                        format!(
                            "`make_mut` requires `{}` to implement `Copyable` for copy-on-write",
                            inner_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                let (make_unique_fn, _) = self
                    .mono
                    .instantiate_inherent_method(
                        PRELUDE_MOD,
                        &tk,
                        &rc_expr.ty,
                        vec![inner_ty.clone()],
                        "__make_unique",
                        Vec::new(),
                        span,
                    )?
                    .ok_or_else(|| err("missing __make_unique on Rc/Arc", span))?;
                (RcAccessKind::MakeMut { make_unique_fn }, ret_t)
            }
            _ => unreachable!(),
        };

        Ok(HirExpr {
            kind: HirExprKind::RcAccess {
                rc_expr: Box::new(rc_expr),
                kind,
                closure_id: cid,
                closure_expr: Box::new(c_expr),
                inner_ty,
            },
            ty: out_ty,
            span,
        })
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
        let tk = TargetKey::Named(PRELUDE_MOD, "Region".into());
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
                    if self.mono.struct_origin[id_sid].0 == PRELUDE_MOD
                        && self.mono.struct_origin[id_sid].1 == "RegionId"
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
        let tk = TargetKey::Named(PRELUDE_MOD, "Region".into());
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

    /// `Pool[T].with_ref(h, fn(x) -> R)` and `Pool[T].with_mut(h, fn(inout x) -> R)`:
    /// Returns `Option[R]` (`None` on stale/invalid handle). Exclusive `inout` keeps LLVM `noalias`.
    pub(in crate::check) fn check_pool_access(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        sid: usize,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let is_mut_op = method == "with_mut";
        if args.len() != 2 {
            return Err(err(
                format!(
                    "`Pool.{method}` expects 2 arguments (handle and closure), got {}",
                    args.len()
                ),
                span,
            ));
        }
        if is_mut_op {
            let place = self.check_place(base)?;
            if !self.place_is_mutable(&place) {
                let root = place_root_local(&place);
                return Err(err(
                    format!(
                        "cannot call mutating method `{method}` on immutable `{}` (declare with `var`)",
                        self.locals[root].name
                    ),
                    base.span,
                ));
            }
            self.check_not_borrow_locked(self.capture_root(&place), base.span)?;
        }
        let inner_ty = self.mono.struct_origin[sid].2[0].clone();
        let handle_sid = self.mono.instantiate_struct(
            PRELUDE_MOD,
            "Handle",
            vec![inner_ty.clone()],
            args[0].span,
        )?;
        let handle_ty = Ty::Struct(handle_sid);
        let h_expr = self.check_expr(&args[0].expr, Some(&handle_ty))?;
        if h_expr.ty != handle_ty {
            return Err(err(
                format!(
                    "`Pool.{method}` expects `{}`, found `{}`",
                    handle_ty.display(&self.mono.structs, &self.mono.enums),
                    h_expr.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                args[0].span,
            ));
        }
        let pool_expr = self.check_expr(base, None)?;
        let tk = TargetKey::Named(PRELUDE_MOD, "Pool".into());
        let (slot_addr_fid, _) = self
            .mono
            .instantiate_inherent_method(
                PRELUDE_MOD,
                &tk,
                recv_ty,
                vec![inner_ty.clone()],
                "__slot_addr",
                Vec::new(),
                span,
            )?
            .ok_or_else(|| err("missing `Pool.__slot_addr`", span))?;
        let addr_expr = HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Fn(slot_addr_fid),
                args: vec![HirArg::Value(pool_expr), HirArg::Value(h_expr)],
            },
            ty: Ty::Usize,
            span,
        };
        let ExprKind::Closure {
            captures,
            params,
            ret_ty,
            body,
        } = &args[1].expr.kind
        else {
            return Err(err(
                format!(
                    "`Pool.{method}` expects a closure (`fn({}x) {{ ... }}`)",
                    if is_mut_op { "inout " } else { "" }
                ),
                args[1].span,
            ));
        };
        if params.len() != 1 {
            return Err(err(
                format!(
                    "`Pool.{method}` closure must take 1 parameter, got {}",
                    params.len()
                ),
                args[1].span,
            ));
        }
        if is_mut_op && !params[0].is_inout {
            return Err(err(
                "`Pool.with_mut` expects an `inout` closure parameter, e.g. `fn(inout x) { ... }`",
                args[1].span,
            ));
        }
        if !is_mut_op && params[0].is_inout {
            return Err(err(
                "`Pool.with_ref` provides read-only access; remove `inout` or use `with_mut`",
                args[1].span,
            ));
        }
        let lock_root = try_expr_root_local(base, self);
        if let Some(lr) = lock_root {
            self.lock_root(self.local_root(lr));
        }
        let c_res = self.check_closure_with_param_hints(
            captures,
            params,
            ret_ty.as_ref(),
            body,
            &[inner_ty.clone()],
            None,
            args[1].span,
        );
        if let Some(lr) = lock_root {
            self.unlock_root(self.local_root(lr));
        }
        let c_expr = c_res?;
        let Ty::Closure(cid) = c_expr.ty else {
            unreachable!()
        };
        self.check_container_access(container_place(&addr_expr), &c_expr.ty, is_mut_op, span)?;
        let ret_t = self.mono.closures[cid].ret_ty.clone();
        let opt_eid = self
            .mono
            .instantiate_enum(PRELUDE_MOD, "Option", vec![ret_t], span)?;
        Ok(HirExpr {
            kind: HirExprKind::AddrAccess {
                addr_expr: Box::new(addr_expr),
                closure_id: cid,
                closure_expr: Box::new(c_expr),
                inner_ty,
                option_enum_id: Some(opt_eid),
            },
            ty: Ty::Enum(opt_eid),
            span,
        })
    }

    /// `RegionBox[T].with_ref(fn(x) -> R)` and `RegionBox[T].with_mut(fn(inout x) -> R)`:
    /// `with_mut` requires `var` (exclusive, keeps `noalias`); `with_ref` marks `has_shared_ref_param = true`.
    pub(in crate::check) fn check_region_box_access(
        &mut self,
        base: &Expr,
        sid: usize,
        method: &str,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let is_mut_op = method == "with_mut";
        if args.len() != 1 {
            return Err(err(
                format!(
                    "`RegionBox.{method}` expects 1 closure argument, got {}",
                    args.len()
                ),
                span,
            ));
        }
        let rb_place = self.check_place(base)?;
        let rb_root = place_root_local(&rb_place);
        let rb_lock = self.capture_root(&rb_place);
        if is_mut_op {
            if !self.place_is_mutable(&rb_place) {
                return Err(err(
                    format!(
                        "cannot call mutating method `{method}` on immutable `{}` (declare with `var`)",
                        self.locals[rb_root].name
                    ),
                    base.span,
                ));
            }
            self.check_not_borrow_locked(rb_lock, base.span)?;
        }
        let inner_ty = self.mono.struct_origin[sid].2[0].clone();
        let addr_expr = HirExpr {
            kind: HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Field {
                    base: Box::new(rb_place),
                    field_idx: 0,
                },
                ty: Ty::Usize,
                span: base.span,
            }),
            ty: Ty::Usize,
            span: base.span,
        };
        let ExprKind::Closure {
            captures,
            params,
            ret_ty,
            body,
        } = &args[0].expr.kind
        else {
            return Err(err(
                format!(
                    "`RegionBox.{method}` expects a closure (`fn({}x) {{ ... }}`)",
                    if is_mut_op { "inout " } else { "" }
                ),
                args[0].span,
            ));
        };
        if params.len() != 1 {
            return Err(err(
                format!(
                    "`RegionBox.{method}` closure must take 1 parameter, got {}",
                    params.len()
                ),
                args[0].span,
            ));
        }
        if is_mut_op && !params[0].is_inout {
            return Err(err(
                "`RegionBox.with_mut` expects an `inout` closure parameter, e.g. `fn(inout x) { ... }`",
                args[0].span,
            ));
        }
        if !is_mut_op && params[0].is_inout {
            return Err(err(
                "`RegionBox.with_ref` provides read-only access; remove `inout` or use `with_mut`",
                args[0].span,
            ));
        }
        self.lock_root(rb_lock);
        let c_res = self.check_closure_with_param_hints(
            captures,
            params,
            ret_ty.as_ref(),
            body,
            &[inner_ty.clone()],
            expected,
            args[0].span,
        );
        self.unlock_root(rb_lock);
        let c_expr = c_res?;
        let Ty::Closure(cid) = c_expr.ty else {
            unreachable!()
        };
        self.check_container_access(container_place(&addr_expr), &c_expr.ty, is_mut_op, span)?;
        let call_fid = self.mono.closures[cid].call_fn_id;
        let ret_t = self.mono.closures[cid].ret_ty.clone();
        if !is_mut_op {
            if let Some(ref mut f) = self.mono.functions[call_fid] {
                f.has_shared_ref_param = true;
            }
        }
        Ok(HirExpr {
            kind: HirExprKind::AddrAccess {
                addr_expr: Box::new(addr_expr),
                closure_id: cid,
                closure_expr: Box::new(c_expr),
                inner_ty,
                option_enum_id: None,
            },
            ty: ret_t,
            span,
        })
    }
}
