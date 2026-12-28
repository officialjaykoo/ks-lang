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
                // As for any `move` parameter, but a value that is copied needs no `move`.
                let is_copied = self.mono.ty_is_copy(&inner) && args.first().is_some_and(|a| a.mark != ks_syntax::ArgMark::Move);
                let conv = if is_copied { ParamConv::Let } else { ParamConv::Sink };
                self.check_ptr_call(base_expr, method, Builtin::PtrWrite(inner.clone()), (conv, inner), Ty::Unit, args, span)
            }
            "offset" => {
                if !self.in_unsafe {
                    return Err(err(
                        "unsafe operation: raw pointer `.offset()` requires an `unsafe` block or `unsafe fn`",
                        span,
                    ));
                }
                let ty = Ty::Ptr(Box::new(inner.clone()));
                self.check_ptr_call(base_expr, method, Builtin::PtrOffset(inner), (ParamConv::Let, Ty::Isize), ty, args, span)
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

    /// A method with one argument behind the pointer.
    #[allow(clippy::too_many_arguments)]
    fn check_ptr_call(&mut self, base: HirExpr, method: &str, of: Builtin, param: (ParamConv, Ty), ty: Ty, args: &[CallArg], span: Span) -> Result<HirExpr, SemaError> {
        let mut made = self.check_call_with_sig(method, HirCallee::Builtin(of), &[param], ty, args, span)?;
        if let HirExprKind::Call { args, .. } = &mut made.kind {
            args.insert(0, HirArg::Value(base));
        }
        Ok(made)
    }
}
