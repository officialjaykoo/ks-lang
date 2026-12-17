use std::collections::HashMap;

use ks_syntax::{ArgMark, CallArg, Expr, ExprKind, ParamConv, Span, TypeArg};

use crate::hir::*;

use super::moves::{place_root_local, try_expr_root_local};
use super::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_call(
        &mut self,
        callee: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let (hir_callee, param_sigs, ret_ty): (HirCallee, Vec<(ParamConv, Ty)>, Ty) = match callee {
            "sqrt" => (
                HirCallee::Builtin(Builtin::Sqrt),
                vec![(ParamConv::Let, Ty::F64)],
                Ty::F64,
            ),
            "arg_i64" => (
                HirCallee::Builtin(Builtin::ArgI64),
                vec![(ParamConv::Let, Ty::I64), (ParamConv::Let, Ty::I64)],
                Ty::I64,
            ),
            "print_f64" => (
                HirCallee::Builtin(Builtin::PrintF64),
                vec![(ParamConv::Let, Ty::F64), (ParamConv::Let, Ty::I64)],
                Ty::Unit,
            ),
            "print_i64" => (
                HirCallee::Builtin(Builtin::PrintI64),
                vec![(ParamConv::Let, Ty::I64)],
                Ty::Unit,
            ),
            "print_i64_inline" => (
                HirCallee::Builtin(Builtin::PrintI64Inline),
                vec![(ParamConv::Let, Ty::I64)],
                Ty::Unit,
            ),
            "print_str" => (
                HirCallee::Builtin(Builtin::PrintStr),
                vec![(ParamConv::Let, Ty::Str)],
                Ty::Unit,
            ),
            "assert" => (
                HirCallee::Builtin(Builtin::Assert),
                vec![(ParamConv::Let, Ty::Bool)],
                Ty::Unit,
            ),
            _ => {
                let (_, def) = *self
                    .mono
                    .fn_defs
                    .get(callee)
                    .ok_or_else(|| err(format!("undefined function `{callee}`"), span))?;
                let concrete_args = if !type_args.is_empty() {
                    self.mono.resolve_type_args(type_args, self.subst)?
                } else if def.generics.is_empty() {
                    Vec::new()
                } else {
                    self.infer_fn_type_args(callee, def, args, expected, span)?
                };
                let fid = self.mono.instantiate_fn(callee, concrete_args, span)?;
                let sig = &self.mono.fn_sigs[fid];
                (HirCallee::Fn(fid), sig.params.clone(), sig.ret_ty.clone())
            }
        };

        self.check_call_with_sig(callee, hir_callee, &param_sigs, ret_ty, args, span)
    }

    fn infer_fn_type_args(
        &mut self,
        name: &str,
        def: &ks_syntax::FnDef,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Vec<Ty>, SemaError> {
        let gnames: Vec<String> = def.generics.iter().map(|g| g.name.clone()).collect();
        let mut inferred = HashMap::new();
        if let (Some(exp), Some(ret_pat)) = (expected, &def.ret_ty) {
            self.mono.unify_type_expr(ret_pat, exp, &gnames, &mut inferred);
        }
        for (arg, param) in args.iter().zip(def.params.iter()) {
            let hint = self.mono.resolve_type(&param.ty, &inferred).ok();
            let aty = self.peek_expr_type_with_hint(&arg.expr, hint.as_ref())?;
            self.mono
                .unify_type_expr(&param.ty, &aty, &gnames, &mut inferred);
        }
        let mut out = Vec::with_capacity(gnames.len());
        for gp in &gnames {
            let ty = inferred.remove(gp).ok_or_else(|| {
                err(
                    format!("cannot infer type parameter `{gp}` for `{name}`; specify it explicitly (e.g. `{name}[T](...)`)"),
                    span,
                )
            })?;
            out.push(ty);
        }
        Ok(out)
    }

    pub(super) fn check_call_with_sig(
        &mut self,
        callee_name: &str,
        hir_callee: HirCallee,
        param_sigs: &[(ParamConv, Ty)],
        ret_ty: Ty,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if args.len() != param_sigs.len() {
            return Err(err(
                format!(
                    "`{callee_name}` expects {} arguments, got {}",
                    param_sigs.len(),
                    args.len()
                ),
                span,
            ));
        }

        let mut inout_roots: Vec<(usize, Span)> = Vec::new();
        let mut read_roots: Vec<(usize, Span)> = Vec::new();
        let mut to_move: Vec<usize> = Vec::new();
        let mut hir_args = Vec::with_capacity(args.len());

        for (arg, (conv, pty)) in args.iter().zip(param_sigs.iter()) {
            match (conv, arg.mark) {
                (ParamConv::Inout, ArgMark::Inout) => {
                    let place = self.check_place(&arg.expr)?;
                    let root = place_root_local(&place);
                    if !self.locals[root].mutable {
                        return Err(err(
                            format!(
                                "cannot pass immutable `{}` as `inout` (`&`)",
                                self.locals[root].name
                            ),
                            arg.span,
                        ));
                    }
                    if &place.ty != pty {
                        return Err(err(
                            format!(
                                "argument type mismatch: expected `{}`, found `{}`",
                                pty.display(&self.mono.structs, &self.mono.enums),
                                place.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            arg.span,
                        ));
                    }
                    inout_roots.push((root, arg.span));
                    hir_args.push(HirArg::Inout(place));
                }
                (ParamConv::Inout, _) => {
                    return Err(err(
                        "parameter is `inout`; call site must mark the argument with `&`",
                        arg.span,
                    ));
                }
                (_, ArgMark::Inout) => {
                    return Err(err(
                        "unexpected `&` on argument for non-`inout` parameter",
                        arg.span,
                    ));
                }
                (ParamConv::Sink, mark) => {
                    let is_place = try_expr_root_local(&arg.expr, self);
                    if is_place.is_some() && mark != ArgMark::Move {
                        return Err(err(
                            "parameter is `sink`; call site must mark moved variable with `move`",
                            arg.span,
                        ));
                    }
                    let val = self.check_expr(&arg.expr, Some(pty))?;
                    if &val.ty != pty {
                        return Err(err(
                            format!(
                                "argument type mismatch: expected `{}`, found `{}`",
                                pty.display(&self.mono.structs, &self.mono.enums),
                                val.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            arg.span,
                        ));
                    }
                    if let Some(root) = is_place {
                        read_roots.push((root, arg.span));
                        to_move.push(root);
                    }
                    hir_args.push(HirArg::Value(val));
                }
                (ParamConv::Let, _) => {
                    if let Some(root) = try_expr_root_local(&arg.expr, self) {
                        read_roots.push((root, arg.span));
                    }
                    let val = self.check_expr(&arg.expr, Some(pty))?;
                    if &val.ty != pty {
                        return Err(err(
                            format!(
                                "argument type mismatch: expected `{}`, found `{}`",
                                pty.display(&self.mono.structs, &self.mono.enums),
                                val.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            arg.span,
                        ));
                    }
                    hir_args.push(HirArg::Value(val));
                }
            }
        }

        self.check_exclusivity(&inout_roots, &read_roots)?;
        for root in to_move {
            self.mark_moved(root);
        }

        Ok(HirExpr {
            kind: HirExprKind::Call {
                callee: hir_callee,
                args: hir_args,
            },
            ty: ret_ty,
            span,
        })
    }

    pub(super) fn check_method_call(
        &mut self,
        base: &Expr,
        method: &str,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        // 1. `Array.filled(x)`
        if let ExprKind::Ident(name) = &base.kind
            && name == "Array"
            && method == "filled"
        {
            return self.check_array_filled(args, expected, span);
        }

        // 2. Qualified enum variant constructor: `Shape.Circle(r: 2.0)` or `Option[i64].Some(5)`
        let static_target: Option<(&str, &[TypeArg])> = match &base.kind {
            ExprKind::Ident(name) => Some((name.as_str(), &[])),
            ExprKind::TypeApp { name, type_args } => Some((name.as_str(), type_args.as_slice())),
            _ => None,
        };
        if let Some((ename, type_args)) = static_target
            && let Some(&edef) = self.mono.enum_defs.get(ename)
            && let Some(vidx) = edef.variants.iter().position(|v| v.name == method)
        {
            return self.check_enum_variant_ctor(ename, type_args, vidx, args, expected, span);
        }

        // 3. Associated function on a type: `Point.new(...)` or `Box[i64].new(42)`
        if let Some((tname, type_args)) = static_target
            && (self.mono.type_defs.contains_key(tname) || self.mono.enum_defs.contains_key(tname))
            && let Some(res) = self.try_check_assoc_fn(tname, type_args, method, args, expected, span)?
        {
            return Ok(res);
        }

        // 4. Explicit `.copy()` (SPEC §6 item 2)
        if method == "copy" {
            if !args.is_empty() {
                return Err(err("`.copy()` takes no arguments", span));
            }
            return self.check_expr(base, expected);
        }

        // 5. Numeric conversion methods (SPEC §3)
        if let Some(to) = numeric_cast_target(method) {
            return self.check_numeric_cast(base, method, to, args, span);
        }

        // 6. Instance method on struct/enum (including monomorphized generic types!)
        let recv_ty = self.peek_expr_type(base)?;
        let origin = match &recv_ty {
            Ty::Struct(sid) => Some(self.mono.struct_origin[*sid].clone()),
            Ty::Enum(eid) => Some(self.mono.enum_origin[*eid].clone()),
            _ => None,
        };
        if let Some((target_name, target_args)) = origin
            && let Some((fid, true)) = self
                .mono
                .instantiate_method(&target_name, target_args, method, Vec::new(), span)?
        {
            return self.check_instance_method(base, &recv_ty, method, fid, args, span);
        }

        Err(err(format!("unknown method `.{method}()`"), span))
    }

    fn try_check_assoc_fn(
        &mut self,
        tname: &str,
        type_args: &[TypeArg],
        method: &str,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Option<HirExpr>, SemaError> {
        let Some(impls) = self.mono.impl_defs.get(tname).cloned() else {
            return Ok(None);
        };
        let mut found = None;
        for imp in impls {
            if let Some(m) = imp.methods.iter().find(|m| m.name == method) {
                found = Some((imp, m));
                break;
            }
        }
        let Some((imp, m)) = found else {
            return Ok(None);
        };
        if m.params.first().is_some_and(|p| p.is_self) {
            return Ok(None);
        }
        let target_args = if !type_args.is_empty() {
            self.mono.resolve_type_args(type_args, self.subst)?
        } else if imp.generics.is_empty() {
            Vec::new()
        } else {
            let gnames: Vec<String> = imp.generics.iter().map(|g| g.name.clone()).collect();
            let mut inferred = HashMap::new();
            if let (Some(exp), Some(ret_pat)) = (expected, &m.ret_ty) {
                self.mono.unify_type_expr(ret_pat, exp, &gnames, &mut inferred);
            }
            for (arg, param) in args.iter().zip(m.params.iter()) {
                let hint = self.mono.resolve_type(&param.ty, &inferred).ok();
                let aty = self.peek_expr_type_with_hint(&arg.expr, hint.as_ref())?;
                self.mono
                    .unify_type_expr(&param.ty, &aty, &gnames, &mut inferred);
            }
            let mut out = Vec::with_capacity(gnames.len());
            for gp in &gnames {
                let ty = inferred.remove(gp).ok_or_else(|| {
                    err(
                        format!("cannot infer type parameter `{gp}` for `{tname}.{method}`; specify `{tname}[T].{method}(...)`"),
                        span,
                    )
                })?;
                out.push(ty);
            }
            out
        };
        let Some((fid, false)) = self
            .mono
            .instantiate_method(tname, target_args, method, Vec::new(), span)?
        else {
            return Ok(None);
        };
        let sig = &self.mono.fn_sigs[fid];
        let params = sig.params.clone();
        let ret = sig.ret_ty.clone();
        Ok(Some(self.check_call_with_sig(
            method,
            HirCallee::Fn(fid),
            &params,
            ret,
            args,
            span,
        )?))
    }

    fn check_array_filled(
        &mut self,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if args.len() != 1 {
            return Err(err("`Array.filled` expects 1 argument", span));
        }
        let Some(Ty::Array { elem, len }) = expected else {
            return Err(err(
                "`Array.filled` requires a known `Array[T, N]` type from context",
                span,
            ));
        };
        let val = self.check_expr(&args[0].expr, Some(elem))?;
        if &val.ty != elem.as_ref() {
            return Err(err(
                format!(
                    "`Array.filled` element mismatch: expected `{}`, found `{}`",
                    elem.display(&self.mono.structs, &self.mono.enums),
                    val.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                args[0].span,
            ));
        }
        Ok(HirExpr {
            kind: HirExprKind::ArrayFilled {
                value: Box::new(val),
                len: *len,
            },
            ty: Ty::Array {
                elem: elem.clone(),
                len: *len,
            },
            span,
        })
    }

    fn check_numeric_cast(
        &mut self,
        base: &Expr,
        method: &str,
        to: Ty,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if !args.is_empty() {
            return Err(err(format!("`.{method}()` takes no arguments"), span));
        }
        let recv = self.check_expr(base, None)?;
        if !matches!(recv.ty, Ty::U8 | Ty::I64 | Ty::Usize | Ty::F64) {
            return Err(err(
                format!(
                    "cannot call `.{method}()` on `{}`",
                    recv.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        }
        Ok(HirExpr {
            kind: HirExprKind::Cast {
                expr: Box::new(recv),
                to: to.clone(),
            },
            ty: to,
            span,
        })
    }

    fn check_instance_method(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        method: &str,
        fid: usize,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let sig = &self.mono.fn_sigs[fid];
        let recv_conv = sig.params[0].0;
        let rest_params = sig.params[1..].to_vec();
        let ret_ty = sig.ret_ty.clone();

        if args.len() != rest_params.len() {
            return Err(err(
                format!(
                    "method `{method}` expects {} arguments, got {}",
                    rest_params.len(),
                    args.len()
                ),
                span,
            ));
        }

        let mut all_args = Vec::with_capacity(args.len() + 1);
        let mut move_recv: Option<usize> = None;
        let mut recv_inout_root: Option<usize> = None;

        match recv_conv {
            ParamConv::Inout => {
                let place = self.check_place(base)?;
                let root = place_root_local(&place);
                if !self.locals[root].mutable {
                    return Err(err(
                        format!(
                            "cannot call mutating method `{method}` on immutable `{}` (declare with `var`)",
                            self.locals[root].name
                        ),
                        base.span,
                    ));
                }
                recv_inout_root = Some(root);
                all_args.push(HirArg::Inout(place));
            }
            ParamConv::Sink => {
                let root = try_expr_root_local(base, self);
                let val = self.check_expr(base, Some(recv_ty))?;
                move_recv = root;
                all_args.push(HirArg::Value(val));
            }
            ParamConv::Let => {
                let val = self.check_expr(base, Some(recv_ty))?;
                all_args.push(HirArg::Value(val));
            }
        }

        let dummy = self.check_call_with_sig(
            method,
            HirCallee::Fn(fid),
            &rest_params,
            ret_ty.clone(),
            args,
            span,
        )?;
        if let HirExprKind::Call {
            args: mut rest_hir, ..
        } = dummy.kind
        {
            if let Some(r_self) = recv_inout_root {
                for a in args {
                    if try_expr_root_local(&a.expr, self) == Some(r_self) {
                        return Err(err(
                            format!(
                                "exclusivity violation: `{}` is mutated as `inout self` and also passed as an argument",
                                self.locals[r_self].name
                            ),
                            a.span,
                        ));
                    }
                }
            }
            all_args.append(&mut rest_hir);
        }

        if let Some(r) = move_recv {
            self.mark_moved(r);
        }

        Ok(HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Fn(fid),
                args: all_args,
            },
            ty: ret_ty,
            span,
        })
    }

    pub(super) fn peek_expr_type(&mut self, expr: &Expr) -> Result<Ty, SemaError> {
        self.peek_expr_type_with_hint(expr, None)
    }

    pub(super) fn peek_expr_type_with_hint(
        &mut self,
        expr: &Expr,
        hint: Option<&Ty>,
    ) -> Result<Ty, SemaError> {
        let saved_moved = self.moved.clone();
        let res = self.check_expr(expr, hint).map(|e| e.ty);
        self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
        res
    }
}

fn numeric_cast_target(method: &str) -> Option<Ty> {
    match method {
        "to_f64" => Some(Ty::F64),
        "to_usize" | "wrapping_to_usize" | "truncated_to_usize" => Some(Ty::Usize),
        "to_i64" | "wrapping_to_i64" | "truncated_to_i64" => Some(Ty::I64),
        "to_u8" | "wrapping_to_u8" | "truncated_to_u8" => Some(Ty::U8),
        _ => None,
    }
}
