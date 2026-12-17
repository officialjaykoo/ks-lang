use ks_syntax::{ArgMark, CallArg, Expr, ExprKind, ParamConv, Span};

use crate::hir::*;

use super::moves::{place_root_local, try_expr_root_local};
use super::{err, FnChecker, SemaError};

impl<'a> FnChecker<'a> {
    pub(super) fn check_call(
        &mut self,
        callee: &str,
        args: &[CallArg],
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
                let &fid = self
                    .fn_map
                    .get(callee)
                    .ok_or_else(|| err(format!("undefined function `{callee}`"), span))?;
                let sig = &self.fn_sigs[fid];
                (HirCallee::Fn(fid), sig.params.clone(), sig.ret_ty.clone())
            }
        };

        self.check_call_with_sig(callee, hir_callee, &param_sigs, ret_ty, args, span)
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
                                pty.display(self.structs, self.enums),
                                place.ty.display(self.structs, self.enums)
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
                                pty.display(self.structs, self.enums),
                                val.ty.display(self.structs, self.enums)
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
                                pty.display(self.structs, self.enums),
                                val.ty.display(self.structs, self.enums)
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

        // 2. Qualified enum variant constructor: `Shape.Circle(r: 2.0)` or `Shape.Circle(2.0)`
        if let ExprKind::Ident(ename) = &base.kind
            && let Some(&eid) = self.enum_map.get(ename)
            && let Some(vidx) = self.enums[eid]
                .variants
                .iter()
                .position(|v| v.name == method)
        {
            return self.check_variant_call(eid, vidx, args, span);
        }

        // 3. Associated function on a type: `Point.new(...)`
        if let ExprKind::Ident(tname) = &base.kind {
            let assoc_ty = self
                .struct_map
                .get(tname)
                .map(|&id| Ty::Struct(id))
                .or_else(|| self.enum_map.get(tname).map(|&id| Ty::Enum(id)));
            if let Some(tty) = assoc_ty
                && let Some(entry) = self.method_map.get(&(tty, method.to_string()))
                && !entry.has_self
            {
                let fid = entry.fn_id;
                let sig = &self.fn_sigs[fid];
                let params = sig.params.clone();
                let ret = sig.ret_ty.clone();
                return self.check_call_with_sig(
                    method,
                    HirCallee::Fn(fid),
                    &params,
                    ret,
                    args,
                    span,
                );
            }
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

        // 6. Instance method on struct/enum
        let recv_ty = self.peek_expr_type(base)?;
        if let Some(entry) = self.method_map.get(&(recv_ty.clone(), method.to_string()))
            && entry.has_self
        {
            return self.check_instance_method(base, &recv_ty, method, entry.fn_id, args, span);
        }

        Err(err(format!("unknown method `.{method}()`"), span))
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
                    elem.display(self.structs, self.enums),
                    val.ty.display(self.structs, self.enums)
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
                    recv.ty.display(self.structs, self.enums)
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
        let sig = &self.fn_sigs[fid];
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

    fn peek_expr_type(&mut self, expr: &Expr) -> Result<Ty, SemaError> {
        let saved_moved = self.moved.clone();
        let res = self.check_expr(expr, None).map(|e| e.ty);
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
