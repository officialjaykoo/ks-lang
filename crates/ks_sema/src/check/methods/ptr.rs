use ks_syntax::{CallArg, Expr, ParamConv, Span, TypeArg};

use crate::hir::*;

use crate::check::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    /// `Ptr[T].null()` and `Ptr[T].from_addr(addr)`
    pub(in crate::check) fn check_ptr_assoc_method(
        &mut self,
        ptr_targs: &[TypeArg],
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let inner_ty = self
            .mono
            .resolve_type_args(self.mod_id, ptr_targs, self.subst)?
            .into_iter()
            .next()
            .unwrap();
        let ptr_ty = Ty::Ptr(Box::new(inner_ty.clone()));
        match method {
            "null" => {
                if !args.is_empty() {
                    return Err(err("`Ptr[T].null()` takes no arguments", span));
                }
                Ok(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::PtrNull(inner_ty)),
                        args: Vec::new(),
                    },
                    ty: ptr_ty,
                    span,
                })
            }
            "from_addr" => self.check_call_with_sig(
                "from_addr",
                HirCallee::Builtin(Builtin::PtrFromAddr(inner_ty)),
                &[(ParamConv::Let, Ty::Usize)],
                ptr_ty,
                args,
                span,
            ),
            _ => Err(err(
                format!("unknown method `{method}` on `Ptr` (expected `null` or `from_addr`)"),
                span,
            )),
        }
    }

    /// Raw pointer `*T` instance methods: `is_null`, `addr`, `cast`, `read`, `write`, `offset`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::check) fn check_ptr_instance_method(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        inner: Ty,
        method: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let base_expr = self.check_expr(base, None)?;
        match method {
            "is_null" => {
                if !args.is_empty() {
                    return Err(err("`is_null()` takes no arguments", span));
                }
                Ok(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::PtrIsNull(inner)),
                        args: vec![HirArg::Value(base_expr)],
                    },
                    ty: Ty::Bool,
                    span,
                })
            }
            "addr" => {
                if !args.is_empty() {
                    return Err(err("`addr()` takes no arguments", span));
                }
                Ok(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::PtrAddr(inner)),
                        args: vec![HirArg::Value(base_expr)],
                    },
                    ty: Ty::Usize,
                    span,
                })
            }
            "cast" => {
                if !args.is_empty() {
                    return Err(err("`cast[U]()` takes no value arguments", span));
                }
                if type_args.len() != 1 {
                    return Err(err("`cast[U]()` expects 1 type argument", span));
                }
                let target = self
                    .mono
                    .resolve_type_args(self.mod_id, type_args, self.subst)?
                    .into_iter()
                    .next()
                    .unwrap();
                let out_ty = Ty::Ptr(Box::new(target.clone()));
                Ok(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::PtrCast(inner, target)),
                        args: vec![HirArg::Value(base_expr)],
                    },
                    ty: out_ty,
                    span,
                })
            }
            "read" => {
                if !self.in_unsafe {
                    return Err(err(
                        "unsafe operation: raw pointer `.read()` requires an `unsafe` block or `unsafe fn`",
                        span,
                    ));
                }
                if !args.is_empty() {
                    return Err(err("`read()` takes no arguments", span));
                }
                Ok(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::PtrRead(inner.clone())),
                        args: vec![HirArg::Value(base_expr)],
                    },
                    ty: inner,
                    span,
                })
            }
            "write" => {
                if !self.in_unsafe {
                    return Err(err(
                        "unsafe operation: raw pointer `.write()` requires an `unsafe` block or `unsafe fn`",
                        span,
                    ));
                }
                if args.len() != 1 {
                    return Err(err(
                        format!("`write` expects 1 argument, got {}", args.len()),
                        span,
                    ));
                }
                let val = self.check_expr(&args[0].expr, Some(&inner))?;
                if val.ty != inner {
                    return Err(err(
                        format!(
                            "argument type mismatch: expected `{}`, found `{}`",
                            inner.display(&self.mono.structs, &self.mono.enums),
                            val.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
                if !self.mono.ty_is_copy(&inner)
                    && matches!(val.kind, HirExprKind::Place(_))
                    && args[0].mark != ks_syntax::ArgMark::Move
                {
                    return Err(err(
                        "parameter is `move`; call site must mark moved variable with `move`",
                        args[0].span,
                    ));
                }
                let val = self.consume_if_non_copy(val)?;
                Ok(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::PtrWrite(inner)),
                        args: vec![HirArg::Value(base_expr), HirArg::Value(val)],
                    },
                    ty: Ty::Unit,
                    span,
                })
            }
            "offset" => {
                if !self.in_unsafe {
                    return Err(err(
                        "unsafe operation: raw pointer `.offset()` requires an `unsafe` block or `unsafe fn`",
                        span,
                    ));
                }
                if args.len() != 1 {
                    return Err(err(
                        format!("`offset` expects 1 `isize` argument, got {}", args.len()),
                        span,
                    ));
                }
                let count = self.check_expr(&args[0].expr, Some(&Ty::Isize))?;
                if count.ty != Ty::Isize {
                    return Err(err(
                        format!(
                            "argument type mismatch: expected `isize`, found `{}`",
                            count.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
                Ok(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::PtrOffset(inner.clone())),
                        args: vec![HirArg::Value(base_expr), HirArg::Value(count)],
                    },
                    ty: Ty::Ptr(Box::new(inner)),
                    span,
                })
            }
            _ => Err(err(
                format!(
                    "unknown method `{method}` on `{}`",
                    recv_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            )),
        }
    }
}
