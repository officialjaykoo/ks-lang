use std::collections::HashMap;

use ks_syntax::{ArgMark, CallArg, Expr, ExprKind, FieldInit, ParamConv, Span, TypeArg};

use crate::hir::*;

use super::intrinsics::is_prelude_intrinsic;
use super::modules::{ResolvedTypeTarget, TargetKey, PRELUDE_MOD};
use super::moves::{place_root_local, try_expr_root_local};
use super::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_call(
        &mut self,
        qualifier: Option<&str>,
        callee: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let (hir_callee, param_sigs, ret_ty): (HirCallee, Vec<(ParamConv, Ty)>, Ty) =
            if qualifier.is_none() {
                match callee {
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
                    "__io_println" => (
                        HirCallee::Builtin(Builtin::IoPrintln),
                        vec![(ParamConv::Let, Ty::Str)],
                        Ty::Unit,
                    ),
                    "__io_write_file" => (
                        HirCallee::Builtin(Builtin::IoWriteFile),
                        vec![(ParamConv::Let, Ty::Str), (ParamConv::Let, Ty::Str)],
                        Ty::Bool,
                    ),
                    "__io_read_file" => {
                        let io_err = self.mono.instantiate_enum(PRELUDE_MOD, "IoError", Vec::new(), span)?;
                        let res_ty = self.mono.instantiate_enum(
                            PRELUDE_MOD,
                            "Result",
                            vec![Ty::Str, Ty::Enum(io_err)],
                            span,
                        )?;
                        (
                            HirCallee::Builtin(Builtin::IoReadFile),
                            vec![(ParamConv::Let, Ty::Str)],
                            Ty::Enum(res_ty),
                        )
                    }
                    "__io_read_line" => {
                        let io_err = self.mono.instantiate_enum(PRELUDE_MOD, "IoError", Vec::new(), span)?;
                        let res_ty = self.mono.instantiate_enum(
                            PRELUDE_MOD,
                            "Result",
                            vec![Ty::Str, Ty::Enum(io_err)],
                            span,
                        )?;
                        (
                            HirCallee::Builtin(Builtin::IoReadLine),
                            vec![],
                            Ty::Enum(res_ty),
                        )
                    }
                    callee if is_prelude_intrinsic(callee) => {
                        self.resolve_prelude_intrinsic(callee, type_args, span)?
                    }
                    _ => self.resolve_user_fn_call(None, callee, type_args, args, expected, span)?,
                }
            } else {
                self.resolve_user_fn_call(qualifier, callee, type_args, args, expected, span)?
            };

        self.check_call_with_sig(callee, hir_callee, &param_sigs, ret_ty, args, span)
    }

    fn resolve_user_fn_call(
        &mut self,
        qualifier: Option<&str>,
        callee: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<(HirCallee, Vec<(ParamConv, Ty)>, Ty), SemaError> {
        let (fn_mod, fn_name) = self
            .mono
            .resolve_fn_target(self.mod_id, qualifier, callee, span)?
            .ok_or_else(|| err(format!("undefined function `{callee}`"), span))?;
        let (_, _, def) = self.mono.fn_defs[&(fn_mod, fn_name.clone())];
        let concrete_args = if !type_args.is_empty() {
            self.mono
                .resolve_type_args(self.mod_id, type_args, self.subst)?
        } else if def.generics.is_empty() {
            Vec::new()
        } else {
            self.infer_fn_type_args(fn_mod, &fn_name, def, args, expected, span)?
        };
        let fid = self
            .mono
            .instantiate_fn(fn_mod, &fn_name, concrete_args, span)?;
        let sig = &self.mono.fn_sigs[fid];
        Ok((HirCallee::Fn(fid), sig.params.clone(), sig.ret_ty.clone()))
    }

    fn infer_fn_type_args(
        &mut self,
        fn_mod: usize,
        name: &str,
        def: &ks_syntax::FnDef,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Vec<Ty>, SemaError> {
        let gnames: Vec<String> = def.generics.iter().map(|g| g.name.clone()).collect();
        let mut inferred = HashMap::new();
        if let (Some(exp), Some(ret_pat)) = (expected, &def.ret_ty) {
            self.mono
                .unify_type_expr(ret_pat, exp, &gnames, &mut inferred);
        }
        for (arg, param) in args.iter().zip(def.params.iter()) {
            let hint = self.mono.resolve_type(fn_mod, &param.ty, &inferred).ok();
            let aty = self.peek_expr_type_with_hint(&arg.expr, hint.as_ref())?;
            self.mono
                .unify_type_expr(&param.ty, &aty, &gnames, &mut inferred);
        }
        let mut out = Vec::with_capacity(gnames.len());
        for gp in &gnames {
            let ty = inferred.remove(gp).ok_or_else(|| {
                err(
                    format!(
                        "cannot infer type parameter `{gp}` for `{name}`; specify it explicitly (e.g. `{name}[T](...)`)"
                    ),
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
                    let is_prim_copy =
                        pty.is_numeric() || matches!(pty, Ty::Bool | Ty::Char | Ty::Unit);
                    if is_place.is_some() && !is_prim_copy && mark != ArgMark::Move {
                        return Err(err(
                            "parameter is `sink`; call site must mark moved variable with `move`",
                            arg.span,
                        ));
                    }
                    let mut val = self.check_expr(&arg.expr, Some(pty))?;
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
                        if !is_prim_copy || mark == ArgMark::Move {
                            to_move.push(root);
                            if let HirExprKind::Place(HirPlace {
                                kind: HirPlaceKind::Local(id),
                                ..
                            }) = &val.kind
                            {
                                val = HirExpr {
                                    kind: HirExprKind::MoveLocal(*id),
                                    ty: val.ty,
                                    span: val.span,
                                };
                            }
                        }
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

        // 2. Module-qualified function call or struct literal: `math.add(1, 2)` or `math.Point(x: 1, y: 2)`
        if let ExprKind::Ident(mname) = &base.kind
            && self.mono.lookup_imported_mod(self.mod_id, mname).is_some()
        {
            let all_named = !args.is_empty() && args.iter().all(|a| a.name.is_some());
            if all_named {
                let fields: Vec<FieldInit> = args
                    .iter()
                    .map(|a| FieldInit {
                        name: a.name.clone().unwrap(),
                        value: a.expr.clone(),
                        span: a.span,
                    })
                    .collect();
                return self.check_struct_lit(Some(mname), method, &[], &fields, expected, span);
            }
            return self.check_call(Some(mname), method, &[], args, expected, span);
        }

        // 3. Qualified enum variant constructor: `Shape.Circle(...)`, `Option[i64].Some(5)`, `math.Shape.Circle(...)`
        let static_target: Option<(Option<&str>, &str, &[TypeArg])> = match &base.kind {
            ExprKind::Ident(name) => Some((None, name.as_str(), &[])),
            ExprKind::TypeApp { name, type_args } => {
                Some((None, name.as_str(), type_args.as_slice()))
            }
            ExprKind::Field {
                base: mod_base,
                field: tname,
            } => {
                if let ExprKind::Ident(mname) = &mod_base.kind
                    && self.mono.lookup_imported_mod(self.mod_id, mname).is_some()
                {
                    Some((Some(mname.as_str()), tname.as_str(), &[]))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some((qmod, tname, type_args)) = static_target
            && let Some(resolved) = self
                .mono
                .resolve_type_target(self.mod_id, qmod, tname, base.span)?
        {
            if let ResolvedTypeTarget::Enum(em, ref en) = resolved {
                let (_, edef) = self.mono.enum_defs[&(em, en.clone())];
                if let Some(vidx) = edef.variants.iter().position(|v| v.name == method) {
                    return self.check_enum_variant_ctor(
                        em, en, type_args, vidx, args, expected, span,
                    );
                }
            }
            let (tmod, tname_owned) = match resolved {
                ResolvedTypeTarget::Struct(m, n) | ResolvedTypeTarget::Enum(m, n) => (m, n),
            };
            if let Some(res) =
                self.try_check_assoc_fn(tmod, &tname_owned, type_args, method, args, expected, span)?
            {
                return Ok(res);
            }
        }

        // 4. Forbid direct `.drop()` calls (SPEC §6.6)
        if method == "drop" {
            return Err(err(
                "`Drop.drop` is called automatically at scope exit and cannot be called directly",
                span,
            ));
        }

        // 5. Explicit `.copy()` via `Copyable` trait or bit-copy for `Copy` types (SPEC §6 item 2)
        if method == "copy" {
            if !args.is_empty() {
                return Err(err("`.copy()` takes no arguments", span));
            }
            let recv_ty = self.peek_expr_type(base)?;
            let copyable_key = (PRELUDE_MOD, "Copyable".to_string());
            if let Some((fid, true)) = self.mono.instantiate_trait_method(
                &copyable_key,
                &recv_ty,
                "copy",
                Vec::new(),
                span,
            )? {
                return self.check_instance_method(base, &recv_ty, "copy", fid, args, span);
            }
            if self.mono.ty_is_copy(&recv_ty) {
                return self.check_expr(base, expected);
            }
            return Err(err(
                format!(
                    "type `{}` does not implement trait `Copyable` (required by `.copy()`)",
                    recv_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        }

        // 5. Numeric conversion methods (SPEC §3: to_T, try_to_T, wrapping_to_T, truncated_to_T)
        if let Some((mode, to)) = parse_numeric_cast(method) {
            return self.check_numeric_cast(base, method, mode, to, args, span);
        }

        // 6. Instance method: inherent impl first, then trait impl (including default methods).
        let recv_ty = self.peek_expr_type(base)?;
        if let Some(tk) = TargetKey::from_ty(&recv_ty, self.mono) {
            let target_args = self.mono.target_type_args(&recv_ty);
            if let Some((fid, true)) = self.mono.instantiate_inherent_method(
                self.mod_id,
                &tk,
                &recv_ty,
                target_args,
                method,
                Vec::new(),
                span,
            )? {
                return self.check_instance_method(base, &recv_ty, method, fid, args, span);
            }
            if let Some((fid, true)) = self
                .mono
                .find_trait_method_for_ty(&recv_ty, method, span)?
            {
                return self.check_instance_method(base, &recv_ty, method, fid, args, span);
            }
        }

        Err(err(format!("unknown method `.{method}()`"), span))
    }

    #[allow(clippy::too_many_arguments)]
    fn try_check_assoc_fn(
        &mut self,
        tmod: usize,
        tname: &str,
        type_args: &[TypeArg],
        method: &str,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Option<HirExpr>, SemaError> {
        let tk = TargetKey::Named(tmod, tname.to_string());
        let Some(impls) = self.mono.impl_defs.get(&tk).cloned() else {
            return Ok(None);
        };
        let mut found = None;
        for (impl_mod, imp) in impls {
            if let Some(m) = imp.methods.iter().find(|m| m.def.name == method) {
                found = Some((impl_mod, imp, m));
                break;
            }
        }
        let Some((impl_mod, imp, m)) = found else {
            return Ok(None);
        };
        if m.def.params.first().is_some_and(|p| p.is_self) {
            return Ok(None);
        }
        let target_args = if !type_args.is_empty() {
            self.mono
                .resolve_type_args(self.mod_id, type_args, self.subst)?
        } else if imp.generics.is_empty() {
            Vec::new()
        } else {
            let gnames: Vec<String> = imp.generics.iter().map(|g| g.name.clone()).collect();
            let mut inferred = HashMap::new();
            if let (Some(exp), Some(ret_pat)) = (expected, &m.def.ret_ty) {
                self.mono
                    .unify_type_expr(ret_pat, exp, &gnames, &mut inferred);
            }
            for (arg, param) in args.iter().zip(m.def.params.iter()) {
                let hint = self.mono.resolve_type(impl_mod, &param.ty, &inferred).ok();
                let aty = self.peek_expr_type_with_hint(&arg.expr, hint.as_ref())?;
                self.mono
                    .unify_type_expr(&param.ty, &aty, &gnames, &mut inferred);
            }
            let mut out = Vec::with_capacity(gnames.len());
            for gp in &gnames {
                let ty = inferred.remove(gp).ok_or_else(|| {
                    err(
                        format!(
                            "cannot infer type parameter `{gp}` for `{tname}.{method}`; specify `{tname}[T].{method}(...)`"
                        ),
                        span,
                    )
                })?;
                out.push(ty);
            }
            out
        };
        let target_ty = if self.mono.type_defs.contains_key(&(tmod, tname.to_string())) {
            Ty::Struct(
                self.mono
                    .instantiate_struct(tmod, tname, target_args.clone(), span)?,
            )
        } else {
            Ty::Enum(
                self.mono
                    .instantiate_enum(tmod, tname, target_args.clone(), span)?,
            )
        };
        let Some((fid, false)) = self.mono.instantiate_inherent_method(
            self.mod_id,
            &tk,
            &target_ty,
            target_args,
            method,
            Vec::new(),
            span,
        )?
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
        mode: CastMode,
        to: Ty,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if !args.is_empty() {
            return Err(err(format!("`.{method}()` takes no arguments"), span));
        }
        let recv = self.check_expr(base, None)?;
        if !(recv.ty.is_numeric() || recv.ty == Ty::Char) {
            return Err(err(
                format!(
                    "cannot call `.{method}()` on `{}`",
                    recv.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        }
        match mode {
            CastMode::Try => {
                let opt_id =
                    self.mono
                        .instantiate_enum(PRELUDE_MOD, "Option", vec![to.clone()], span)?;
                Ok(HirExpr {
                    kind: HirExprKind::TryCast {
                        expr: Box::new(recv),
                        to,
                        option_enum_id: opt_id,
                    },
                    ty: Ty::Enum(opt_id),
                    span,
                })
            }
            CastMode::Direct(kind) => Ok(HirExpr {
                kind: HirExprKind::Cast {
                    expr: Box::new(recv),
                    to: to.clone(),
                    kind,
                },
                ty: to,
                span,
            }),
        }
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
                let is_prelude_copy_enum = matches!(recv_ty, Ty::Enum(eid) if self.mono.enum_origin[*eid].0 == PRELUDE_MOD)
                    && self.mono.ty_is_copy(recv_ty);
                let mut val = self.check_expr(base, Some(recv_ty))?;
                if !is_prelude_copy_enum {
                    if let HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::Local(id),
                        ..
                    }) = &val.kind
                    {
                        val = HirExpr {
                            kind: HirExprKind::MoveLocal(*id),
                            ty: val.ty,
                            span: val.span,
                        };
                    }
                    move_recv = root;
                }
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

enum CastMode {
    Direct(CastKind),
    Try,
}

fn parse_numeric_cast(method: &str) -> Option<(CastMode, Ty)> {
    let (mode, suf) = if let Some(s) = method.strip_prefix("try_to_") {
        (CastMode::Try, s)
    } else if let Some(s) = method.strip_prefix("wrapping_to_") {
        (CastMode::Direct(CastKind::Wrapping), s)
    } else if let Some(s) = method.strip_prefix("truncated_to_") {
        (CastMode::Direct(CastKind::Truncated), s)
    } else if let Some(s) = method.strip_prefix("to_") {
        (CastMode::Direct(CastKind::Normal), s)
    } else {
        return None;
    };
    let ty = Ty::from_primitive_name(suf)?;
    if ty.is_numeric() || ty == Ty::Char {
        Some((mode, ty))
    } else {
        None
    }
}
