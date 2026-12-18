use std::collections::HashMap;

use ks_syntax::{ArgMark, CallArg, Expr, ExprKind, FieldInit, ParamConv, Span, TypeArg};

use crate::hir::*;

use super::intrinsics::{is_prelude_intrinsic, parse_numeric_cast};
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
        let mut prechecked: HashMap<usize, HirExpr> = HashMap::new();
        let (hir_callee, param_sigs, ret_ty): (HirCallee, Vec<(ParamConv, Ty)>, Ty) =
            if qualifier.is_none() {
                match callee {
                    "sqrt" => (
                        HirCallee::Builtin(Builtin::Sqrt),
                        vec![(ParamConv::Let, Ty::F64)],
                        Ty::F64,
                    ),
                    "par_set_threads" => {
                        self.mono.uses_par_pool = true;
                        (
                            HirCallee::Builtin(Builtin::ParSetThreads),
                            vec![(ParamConv::Let, Ty::Usize)],
                            Ty::Unit,
                        )
                    }
                    "par_num_threads" => {
                        self.mono.uses_par_pool = true;
                        (HirCallee::Builtin(Builtin::ParNumThreads), vec![], Ty::Usize)
                    }
                    "thread_spawn" => {
                        if args.len() != 1 {
                            return Err(err(
                                format!("`thread_spawn` expects 1 closure argument, got {}", args.len()),
                                span,
                            ));
                        }
                        if !matches!(args[0].expr.kind, ExprKind::Closure { .. }) {
                            return Err(err(
                                "data-race error: `thread_spawn` expects a zero-parameter closure `fn[move ...]() { ... }`",
                                args[0].span,
                            ));
                        }
                        let c_expr = self.check_expr(&args[0].expr, None)?;
                        let Ty::Closure(cid) = c_expr.ty else {
                            return Err(err(
                                "data-race error: `thread_spawn` expects a closure",
                                args[0].span,
                            ));
                        };
                        let cls = self.mono.closures[cid].clone();
                        if !cls.params.is_empty() {
                            return Err(err(
                                format!(
                                    "data-race error: `thread_spawn` closure must take 0 parameters, got {}",
                                    cls.params.len()
                                ),
                                args[0].span,
                            ));
                        }
                        if cls.is_non_escaping {
                            return Err(err(
                                "data-race error: `thread_spawn` closure cannot borrow outer variables; capture with `move` or use `thread_scope`",
                                args[0].span,
                            ));
                        }
                        let env_fields = self.mono.structs[cls.env_struct_id].fields.clone();
                        for (fname, fty) in &env_fields {
                            if !self.mono.ty_is_sendable(fty) {
                                return Err(err(
                                    format!(
                                        "data-race error: captured variable `{fname}` of type `{}` is not `Sendable` and cannot be moved to another thread",
                                        fty.display(&self.mono.structs, &self.mono.enums)
                                    ),
                                    args[0].span,
                                ));
                            }
                        }
                        if !self.mono.ty_is_sendable(&cls.ret_ty) {
                            return Err(err(
                                format!(
                                    "data-race error: `thread_spawn` return type `{}` is not `Sendable`",
                                    cls.ret_ty.display(&self.mono.structs, &self.mono.enums)
                                ),
                                args[0].span,
                            ));
                        }
                        let handle_sid = self.mono.instantiate_struct(
                            PRELUDE_MOD,
                            "JoinHandle",
                            vec![cls.ret_ty.clone()],
                            span,
                        )?;
                        return Ok(HirExpr {
                            kind: HirExprKind::ThreadSpawn {
                                closure_id: cid,
                                closure_expr: Box::new(c_expr),
                                handle_struct_id: handle_sid,
                                ret_ty: cls.ret_ty,
                            },
                            ty: Ty::Struct(handle_sid),
                            span,
                        });
                    }
                    "ptr_of" => {
                        if args.len() != 1 || args[0].mark != ArgMark::Inout {
                            return Err(err(
                                "`ptr_of` expects a single `&place` argument (e.g. `ptr_of(&x)`)",
                                span,
                            ));
                        }
                        let place = self.check_place(&args[0].expr)?;
                        let inner_ty = place.ty.clone();
                        return Ok(HirExpr {
                            kind: HirExprKind::Call {
                                callee: HirCallee::Builtin(Builtin::PtrOf(inner_ty.clone())),
                                args: vec![HirArg::Inout(place)],
                            },
                            ty: Ty::Ptr(Box::new(inner_ty)),
                            span,
                        });
                    }
                    "assert" => (
                        HirCallee::Builtin(Builtin::Assert),
                        vec![(ParamConv::Let, Ty::Bool)],
                        Ty::Unit,
                    ),
                    "compile_error" => {
                        if args.len() == 1
                            && let ExprKind::StrLit(msg) = &args[0].expr.kind
                            && !self.in_runtime_branch
                        {
                            return Err(err(format!("comptime error: {msg}"), span));
                        }
                        (
                            HirCallee::Builtin(Builtin::CompileError),
                            vec![(ParamConv::Let, Ty::Str)],
                            Ty::Unit,
                        )
                    }
                    "__io_print" => (
                        HirCallee::Builtin(Builtin::IoPrint),
                        vec![(ParamConv::Let, Ty::Str)],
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
                    _ => {
                        if type_args.is_empty()
                            && let Some(called) = self.try_check_callable_var(callee, args, span)?
                        {
                            return Ok(called);
                        }
                        let (c, ps, rt, pc, rt_args) =
                            self.resolve_user_fn_call(None, callee, type_args, args, expected, span)?;
                        prechecked = pc;
                        return self.check_call_with_sig_prechecked(
                            callee,
                            c,
                            &ps,
                            rt,
                            &rt_args,
                            prechecked,
                            span,
                        );
                    }
                }
            } else {
                let (c, ps, rt, pc, rt_args) =
                    self.resolve_user_fn_call(qualifier, callee, type_args, args, expected, span)?;
                prechecked = pc;
                return self.check_call_with_sig_prechecked(
                    callee,
                    c,
                    &ps,
                    rt,
                    &rt_args,
                    prechecked,
                    span,
                );
            };

        self.check_call_with_sig_prechecked(
            callee,
            hir_callee,
            &param_sigs,
            ret_ty,
            args,
            prechecked,
            span,
        )
    }

    fn resolve_user_fn_call(
        &mut self,
        qualifier: Option<&str>,
        callee: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<(HirCallee, Vec<(ParamConv, Ty)>, Ty, HashMap<usize, HirExpr>, Vec<CallArg>), SemaError> {
        if let Some((ef_mod, ef_name)) =
            self.mono
                .resolve_extern_fn_target(self.mod_id, qualifier, callee, span)?
        {
            if !type_args.is_empty() {
                return Err(err(
                    format!("FFI error: `extern \"C\" fn {ef_name}` does not take generic type arguments"),
                    span,
                ));
            }
            if !self.in_unsafe {
                return Err(err(
                    format!("unsafe operation: calling `extern \"C\" fn {ef_name}` requires an `unsafe` block or `unsafe fn`"),
                    span,
                ));
            }
            let ef_id = self.mono.instantiate_extern_fn(ef_mod, &ef_name, span)?;
            let ef = &self.mono.extern_fns[ef_id];
            let ps: Vec<(ParamConv, Ty)> = ef.params.iter().map(|t| (ParamConv::Let, t.clone())).collect();
            let rt = ef.ret_ty.clone();
            return Ok((
                HirCallee::ExternFn(ef_id),
                ps,
                rt,
                HashMap::new(),
                args.to_vec(),
            ));
        }
        let (fn_mod, fn_name) = self
            .mono
            .resolve_fn_target(self.mod_id, qualifier, callee, span)?
            .ok_or_else(|| err(format!("undefined function `{callee}`"), span))?;
        let (_, _, def) = self.mono.fn_defs[&(fn_mod, fn_name.clone())];
        if def.is_unsafe && !self.in_unsafe {
            return Err(err(
                format!("unsafe operation: calling `unsafe fn {fn_name}` requires an `unsafe` block or `unsafe fn`"),
                span,
            ));
        }
        let concrete_args = if !type_args.is_empty() {
            self.mono
                .resolve_type_args(self.mod_id, type_args, self.subst)?
        } else if def.generics.is_empty() {
            Vec::new()
        } else {
            self.infer_fn_type_args(fn_mod, &fn_name, def, args, expected, span)?
        };
        if super::items::fn_has_comptime_param(def) {
            if args.len() != def.params.len() {
                return Err(err(
                    format!(
                        "`{callee}` expects {} arguments, got {}",
                        def.params.len(),
                        args.len()
                    ),
                    span,
                ));
            }
            let mut def_subst = HashMap::new();
            for (gp, ty) in def.generics.iter().zip(concrete_args.iter()) {
                def_subst.insert(gp.name.clone(), ty.clone());
            }
            let mut comptime_vals = Vec::new();
            let mut runtime_args = Vec::new();
            for (p, arg) in def.params.iter().zip(args.iter()) {
                if p.conv == ParamConv::Comptime {
                    let expected_ty = self.mono.resolve_type(fn_mod, &p.ty, &def_subst)?;
                    let (val_ty, val) = super::comptime_eval::eval_comptime_expr(
                        self.mono,
                        self.mod_id,
                        self.subst,
                        &arg.expr,
                        Some(&expected_ty),
                    )
                    .map_err(|e| {
                        super::comptime_eval::refine_runtime_var_error(self, e, arg.span)
                    })?;
                    if val_ty != expected_ty {
                        return Err(err(
                            format!(
                                "comptime parameter `{}` expects `{}`, found `{}`",
                                p.name,
                                expected_ty.display(&self.mono.structs, &self.mono.enums),
                                val_ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            arg.span,
                        ));
                    }
                    def_subst.insert(
                        p.name.clone(),
                        Ty::Comptime(Box::new(val.clone())),
                    );
                    comptime_vals.push((p.name.clone(), val));
                } else {
                    runtime_args.push(arg.clone());
                }
            }
            let fid = self.mono.instantiate_fn_with_comptime(
                fn_mod,
                &fn_name,
                concrete_args,
                comptime_vals,
                span,
            )?;
            let sig = &self.mono.fn_sigs[fid];
            return Ok((
                HirCallee::Fn(fid),
                sig.params.clone(),
                sig.ret_ty.clone(),
                HashMap::new(),
                runtime_args,
            ));
        }
        let (fid, prechecked) = if super::items::fn_has_fn_param(def) {
            let mut def_subst = HashMap::new();
            for (gp, ty) in def.generics.iter().zip(concrete_args.iter()) {
                def_subst.insert(gp.name.clone(), ty.clone());
            }
            let (overrides, pc) =
                self.resolve_fn_param_overrides(fn_mod, def, &def_subst, args, 0)?;
            let fid = self.mono.instantiate_fn_with_overrides(
                fn_mod,
                &fn_name,
                concrete_args,
                overrides,
                span,
            )?;
            (fid, pc)
        } else {
            (
                self.mono
                    .instantiate_fn(fn_mod, &fn_name, concrete_args, span)?,
                HashMap::new(),
            )
        };
        let sig = &self.mono.fn_sigs[fid];
        Ok((
            HirCallee::Fn(fid),
            sig.params.clone(),
            sig.ret_ty.clone(),
            prechecked,
            args.to_vec(),
        ))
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
        self.check_call_with_sig_prechecked(
            callee_name,
            hir_callee,
            param_sigs,
            ret_ty,
            args,
            HashMap::new(),
            span,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_call_with_sig_prechecked(
        &mut self,
        callee_name: &str,
        hir_callee: HirCallee,
        param_sigs: &[(ParamConv, Ty)],
        ret_ty: Ty,
        args: &[CallArg],
        mut prechecked: HashMap<usize, HirExpr>,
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

        let mut inout_paths: Vec<(super::moves::PlacePath, Span)> = Vec::new();
        let mut read_paths: Vec<(super::moves::PlacePath, Span)> = Vec::new();
        let mut to_move: Vec<usize> = Vec::new();
        let mut hir_args = Vec::with_capacity(args.len());

        for (arg_idx, (arg, (conv, pty))) in args.iter().zip(param_sigs.iter()).enumerate() {
            if let Some(pre) = prechecked.remove(&arg_idx) {
                hir_args.push(HirArg::Value(pre));
                continue;
            }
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
                    self.check_not_borrow_locked(root, arg.span)?;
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
                    if let Some(path) = super::moves::try_expr_place_path(&arg.expr, self) {
                        inout_paths.push((path, arg.span));
                    } else {
                        inout_paths.push((
                            super::moves::PlacePath {
                                root,
                                steps: Vec::new(),
                            },
                            arg.span,
                        ));
                    }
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
                    let is_prim_copy = pty.is_numeric()
                        || matches!(pty, Ty::Bool | Ty::Char | Ty::Unit | Ty::Ptr(_) | Ty::CFn { .. });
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
                        if let Some(path) = super::moves::try_expr_place_path(&arg.expr, self) {
                            read_paths.push((path, arg.span));
                        } else {
                            read_paths.push((
                                super::moves::PlacePath {
                                    root,
                                    steps: Vec::new(),
                                },
                                arg.span,
                            ));
                        }
                        if !is_prim_copy || mark == ArgMark::Move {
                            to_move.push(root);
                            if let HirExprKind::Place(HirPlace {
                                kind: HirPlaceKind::Local(id),
                                ..
                            }) = &val.kind
                            {
                                self.check_can_move(*id, arg.span)?;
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
                (ParamConv::Comptime, _) => {
                    return Err(err(
                        "comptime error: unexpected `comptime` parameter in runtime signature",
                        arg.span,
                    ));
                }
                (ParamConv::Let, _) => {
                    if let Some(path) = super::moves::try_expr_place_path(&arg.expr, self) {
                        read_paths.push((path, arg.span));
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

        self.check_exclusivity(&inout_paths, &read_paths)?;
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
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        // 0. `f"...".to_string()` — compile-time f-string lowering into a single `String` buffer
        if let ExprKind::FStr(parts) = &base.kind {
            if method == "to_string" && args.is_empty() && type_args.is_empty() {
                return self.check_fstr_to_string(parts, span);
            }
            return Err(err(
                format!(
                    "format string only supports `.to_string()` (or pass directly to `buf.write_format(f\"...\")`), not `.{method}()`"
                ),
                span,
            ));
        }

        // 0b. `env.args()` -> `List[String]` (consistent with `io.args()` on `BlockingIo`)
        if let ExprKind::Ident(name) = &base.kind
            && name == "env"
            && method == "args"
            && self.lookup_local("env").is_none()
            && self.mono.lookup_imported_mod(self.mod_id, "env").is_none()
        {
            if !args.is_empty() {
                return Err(err("`env.args()` takes no arguments", span));
            }
            let fid = self
                .mono
                .instantiate_fn(PRELUDE_MOD, "__collect_args", Vec::new(), span)?;
            let ret_ty = self.mono.fn_sigs[fid].ret_ty.clone();
            return Ok(HirExpr {
                kind: HirExprKind::Call {
                    callee: HirCallee::Fn(fid),
                    args: Vec::new(),
                },
                ty: ret_ty,
                span,
            });
        }

        // 1. `Array.filled(x)`
        if let ExprKind::Ident(name) = &base.kind
            && name == "Array"
            && method == "filled"
        {
            return self.check_array_filled(args, expected, span);
        }

        // 1p. `Ptr[T].null()` / `Ptr[T].from_addr(addr)`
        if let ExprKind::TypeApp {
            name,
            type_args: ptr_targs,
        } = &base.kind
            && name == "Ptr"
            && ptr_targs.len() == 1
        {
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
                    return Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrNull(inner_ty)),
                            args: Vec::new(),
                        },
                        ty: ptr_ty,
                        span,
                    });
                }
                "from_addr" => {
                    return self.check_call_with_sig(
                        "from_addr",
                        HirCallee::Builtin(Builtin::PtrFromAddr(inner_ty)),
                        &[(ParamConv::Let, Ty::Usize)],
                        ptr_ty,
                        args,
                        span,
                    );
                }
                _ => {
                    return Err(err(
                        format!("unknown method `{method}` on `Ptr` (expected `null` or `from_addr`)"),
                        span,
                    ));
                }
            }
        }

        // 1a. Associated functions on primitive types (e.g. `Str.from_utf8(slice)`)
        if let ExprKind::Ident(name) = &base.kind
            && let Some(prim_ty) = Ty::from_primitive_name(name)
            && self.lookup_local(name).is_none()
        {
            let tk = TargetKey::Primitive(prim_ty.primitive_name().unwrap());
            if let Some((fid, false)) = self.mono.instantiate_inherent_method(
                self.mod_id,
                &tk,
                &prim_ty,
                Vec::new(),
                method,
                Vec::new(),
                span,
            )? {
                let sig = self.mono.fn_sigs[fid].clone();
                return self.check_call_with_sig(
                    method,
                    HirCallee::Fn(fid),
                    &sig.params,
                    sig.ret_ty,
                    args,
                    span,
                );
            }
        }

        // 1b. `Box.new(closure)` or `Box[fn(..)].new(closure)` -> `Box[fn(..)]`
        if method == "new" && args.len() == 1 {
            let is_box_fn = match &base.kind {
                ExprKind::TypeApp { name, type_args: ta } if name == "Box" && ta.len() == 1 => {
                    matches!(&ta[0], TypeArg::Type(t) if matches!(t.kind, ks_syntax::TypeExprKind::Fn { .. }))
                }
                ExprKind::Ident(name) if name == "Box" => {
                    matches!(expected, Some(Ty::BoxedFn { .. }))
                        || matches!(args[0].expr.kind, ExprKind::Closure { .. })
                }
                _ => false,
            };
            if is_box_fn {
                let fn_exp = match &base.kind {
                    ExprKind::TypeApp { type_args: ta, .. } => {
                        if let TypeArg::Type(t) = &ta[0] {
                            Some(self.mono.resolve_type(self.mod_id, t, self.subst)?)
                        } else {
                            expected.cloned()
                        }
                    }
                    _ => expected.cloned(),
                };
                return self.check_box_closure(&args[0].expr, fn_exp.as_ref(), span);
            }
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
        if let Some((mode, to)) = parse_numeric_cast(method)
            && !(method == "to_u8" && matches!(self.peek_expr_type(base), Ok(Ty::Bool)))
        {
            return self.check_numeric_cast(base, method, mode, to, args, span);
        }

        // 6. Instance method: `*T` raw pointer methods, `buf.write_format(f"...")`, tuple `.show`/`.debug`, callable struct field, inherent impl, Iter adapters/consumers, then trait impl.
        let recv_ty = self.peek_expr_type(base)?;
        if let Ty::Ptr(inner_ty) = &recv_ty {
            let inner = (**inner_ty).clone();
            let base_expr = self.check_expr(base, None)?;
            match method {
                "is_null" => {
                    if !args.is_empty() {
                        return Err(err("`is_null()` takes no arguments", span));
                    }
                    return Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrIsNull(inner)),
                            args: vec![HirArg::Value(base_expr)],
                        },
                        ty: Ty::Bool,
                        span,
                    });
                }
                "addr" => {
                    if !args.is_empty() {
                        return Err(err("`addr()` takes no arguments", span));
                    }
                    return Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrAddr(inner)),
                            args: vec![HirArg::Value(base_expr)],
                        },
                        ty: Ty::Usize,
                        span,
                    });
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
                    return Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrCast(inner, target)),
                            args: vec![HirArg::Value(base_expr)],
                        },
                        ty: out_ty,
                        span,
                    });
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
                    return Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrRead(inner.clone())),
                            args: vec![HirArg::Value(base_expr)],
                        },
                        ty: inner,
                        span,
                    });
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
                    return Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrWrite(inner)),
                            args: vec![HirArg::Value(base_expr), HirArg::Value(val)],
                        },
                        ty: Ty::Unit,
                        span,
                    });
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
                    return Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrOffset(inner.clone())),
                            args: vec![HirArg::Value(base_expr), HirArg::Value(count)],
                        },
                        ty: Ty::Ptr(Box::new(inner)),
                        span,
                    });
                }
                _ => {
                    return Err(err(
                        format!(
                            "unknown method `{method}` on `{}`",
                            recv_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
            }
        }
        if method == "start"
            && let Ty::Struct(sid) = recv_ty
            && self.mono.struct_origin[sid].0 == PRELUDE_MOD
            && self.mono.struct_origin[sid].1 == "TaskGroup"
        {
            self.mono.uses_par_pool = true;
            if args.len() != 1 {
                return Err(err(
                    format!("`TaskGroup.start` expects 1 closure argument, got {}", args.len()),
                    span,
                ));
            }
            if let ExprKind::Closure { captures, .. } = &args[0].expr.kind {
                for cap in captures {
                    if cap.mode == ks_syntax::CaptureMode::Inout {
                        return Err(err(
                            format!(
                                "data-race error: `task_group` task cannot mutably capture `&{}`; wrap shared mutable state in `Mutex[T]`, `RwLock[T]`, or an `Atomic*` type",
                                cap.name
                            ),
                            cap.span,
                        ));
                    }
                }
            } else {
                return Err(err(
                    "data-race error: `TaskGroup.start` expects a zero-parameter closure `fn() { ... }`",
                    args[0].span,
                ));
            }
            let group_expr = self.check_expr(base, None)?;
            let c_expr = self.check_expr(&args[0].expr, None)?;
            let Ty::Closure(cid) = c_expr.ty else {
                return Err(err("data-race error: `TaskGroup` expects a closure", args[0].span));
            };
            let cls = self.mono.closures[cid].clone();
            if !cls.params.is_empty() {
                return Err(err(
                    format!(
                        "data-race error: `task_group` task closure must take 0 parameters, got {}",
                        cls.params.len()
                    ),
                    args[0].span,
                ));
            }
            if cls.ret_ty != Ty::Unit {
                return Err(err(
                    format!(
                        "data-race error: `task_group` task closure must return `()`, found `{}`",
                        cls.ret_ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    args[0].span,
                ));
            }
            let group_decl_region = match &group_expr.kind {
                HirExprKind::Place(p) => self.place_decl_region(p),
                _ => self.region_depth,
            };
            let env_fields = self.mono.structs[cls.env_struct_id].fields.clone();
            let env_inits = match &c_expr.kind {
                HirExprKind::ClosureLit { fields, .. } => fields.as_slice(),
                _ => &[],
            };
            for (idx, (fname, fty)) in env_fields.iter().enumerate() {
                if let Some(init_e) = env_inits.get(idx) {
                    let cap_taint = match &init_e.kind {
                        HirExprKind::AddrOfLocal(lid) => {
                            self.local_region_taint.get(*lid).copied().unwrap_or(0)
                        }
                        _ => self.expr_region_taint(init_e),
                    };
                    if cap_taint > group_decl_region {
                        return Err(err(
                            format!(
                                "region escape: `task_group` declared outside a region cannot capture `{fname}` tied to that inner region"
                            ),
                            args[0].span,
                        ));
                    }
                }
                match fty {
                    Ty::CapturePtr { mutable: true, .. } => {
                        return Err(err(
                            format!(
                                "data-race error: `task_group` task cannot mutably capture `&{fname}`; wrap shared mutable state in `Mutex[T]`, `RwLock[T]`, or an `Atomic*` type"
                            ),
                            args[0].span,
                        ));
                    }
                    Ty::CapturePtr { mutable: false, ty } => {
                        let is_sync = match ty.as_ref() {
                            Ty::Slice(et) => self.mono.ty_is_sync(et),
                            other => self.mono.ty_is_sync(other),
                        };
                        if !is_sync {
                            return Err(err(
                                format!(
                                    "data-race error: captured variable `{fname}` of type `{}` is not `Sync` and cannot be shared across tasks",
                                    ty.display(&self.mono.structs, &self.mono.enums)
                                ),
                                args[0].span,
                            ));
                        }
                    }
                    other => {
                        let ok = match other {
                            Ty::Slice(et) => self.mono.ty_is_sync(et),
                            _ => self.mono.ty_is_sendable(other),
                        };
                        if !ok {
                            return Err(err(
                                format!(
                                    "data-race error: captured variable `{fname}` of type `{}` is not `Sendable` and cannot be moved to another task",
                                    other.display(&self.mono.structs, &self.mono.enums)
                                ),
                                args[0].span,
                            ));
                        }
                    }
                }
            }
            return Ok(HirExpr {
                kind: HirExprKind::TaskGroupSpawn {
                    group_expr: Box::new(group_expr),
                    closure_id: cid,
                    closure_expr: Box::new(c_expr),
                },
                ty: Ty::Unit,
                span,
            });
        }

        // Virtual SoA `m.with_mut(fn(inout p) { ... })` and `m.with_ref(fn(p) { ... })`
        // inside `for m in ps.iter_mut()` on an `@soa` `List[T]`: inline-check the closure
        // body with `p` bound directly to the SoA element projection `(ps, idx)` so only
        // touched field arrays are loaded/stored.
        if matches!(method, "with_mut" | "with_ref")
            && let ExprKind::Ident(mname) = &base.kind
            && let Some(mid) = self.lookup_local(mname)
            && let Some((list_place, idx_local)) = self.soa_mut_iter_bindings.get(&mid).cloned()
        {
            if args.len() != 1 {
                return Err(err(
                    format!("`{method}` expects 1 closure argument, got {}", args.len()),
                    span,
                ));
            }
            let ExprKind::Closure {
                params,
                body,
                ..
            } = &args[0].expr.kind
            else {
                return Err(err(
                    if method == "with_mut" {
                        "`with_mut` expects a closure `fn(inout x) { ... }`"
                    } else {
                        "`with_ref` expects a closure `fn(x) { ... }`"
                    },
                    args[0].span,
                ));
            };
            if method == "with_mut" && (params.len() != 1 || !params[0].is_inout) {
                return Err(err(
                    "`with_mut` expects a 1-parameter `inout` closure, e.g. `fn(inout x) { ... }`",
                    args[0].span,
                ));
            }
            if method == "with_ref" && (params.len() != 1 || params[0].is_inout) {
                return Err(err(
                    "`with_ref` expects a 1-parameter `let` closure, e.g. `fn(x) { ... }`",
                    args[0].span,
                ));
            }
            let Ty::Struct(list_sid) = list_place.ty else {
                unreachable!()
            };
            let elem_sid = self.mono.structs[list_sid].soa_elem.unwrap();
            let elem_ty = Ty::Struct(elem_sid);
            self.scopes.push(HashMap::new());
            let param_local = self.add_local_with_drop(
                params[0].name.clone(),
                elem_ty,
                method == "with_mut",
                false,
                false,
            );
            self.borrowed[param_local] = true;
            self.soa_elem_bindings.insert(
                param_local,
                (list_place, idx_local, method == "with_mut"),
            );
            let res = self.check_expr(body, expected);
            self.soa_elem_bindings.remove(&param_local);
            self.scopes.pop();
            return res;
        }

        // Direct in-place mutable access on `MutexGuard[T]` / `RwLockWriteGuard[T]`:
        // `g.with_mut(fn(inout x) { ... })` on `MutexGuard` / `RwLockWriteGuard` / `MutElem`,
        // and `m.with_ref(fn(x) { ... })` on `MutElem` — zero moves, zero copies, zero drops.
        if matches!(method, "with_mut" | "with_ref")
            && let Ty::Struct(sid) = recv_ty
            && self.mono.struct_origin[sid].0 == PRELUDE_MOD
            && ((method == "with_mut"
                && matches!(
                    self.mono.struct_origin[sid].1.as_str(),
                    "MutexGuard" | "RwLockWriteGuard" | "MutElem"
                ))
                || (method == "with_ref" && self.mono.struct_origin[sid].1 == "MutElem"))
        {
            if args.len() != 1 {
                return Err(err(
                    format!("`{method}` expects 1 closure argument, got {}", args.len()),
                    span,
                ));
            }
            if method == "with_mut" && self.mono.struct_origin[sid].1 != "MutElem" {
                if let Some(root_lid) = try_expr_root_local(base, self) {
                    if !self.locals[root_lid].mutable {
                        return Err(err(
                            format!(
                                "cannot mutate through immutable `{}`; declare the guard with `var`",
                                self.locals[root_lid].name
                            ),
                            base.span,
                        ));
                    }
                }
            }
            let guard_expr = self.check_expr(base, None)?;
            let inner_ty = self.mono.struct_origin[sid].2[0].clone();
            let ExprKind::Closure {
                captures,
                params,
                ret_ty,
                body,
            } = &args[0].expr.kind
            else {
                return Err(err(
                    if method == "with_mut" {
                        "`with_mut` expects a closure `fn(inout x) { ... }`"
                    } else {
                        "`with_ref` expects a closure `fn(x) { ... }`"
                    },
                    args[0].span,
                ));
            };
            if method == "with_mut" && (params.len() != 1 || !params[0].is_inout) {
                return Err(err(
                    "`with_mut` expects a 1-parameter `inout` closure, e.g. `fn(inout x) { ... }`",
                    args[0].span,
                ));
            }
            if method == "with_ref" && (params.len() != 1 || params[0].is_inout) {
                return Err(err(
                    "`with_ref` expects a 1-parameter `let` closure, e.g. `fn(x) { ... }`",
                    args[0].span,
                ));
            }
            let c_expr = self.check_closure_with_param_hints(
                captures,
                params,
                ret_ty.as_ref(),
                body,
                &[inner_ty],
                expected,
                args[0].span,
            )?;
            let Ty::Closure(cid) = c_expr.ty else {
                unreachable!()
            };
            let ret_t = self.mono.closures[cid].ret_ty.clone();
            return Ok(HirExpr {
                kind: HirExprKind::GuardWithMut {
                    guard_expr: Box::new(guard_expr),
                    closure_id: cid,
                    closure_expr: Box::new(c_expr),
                },
                ty: ret_t,
                span,
            });
        }

        // `Rc[T]` and `Arc[T]` closure-based access: `with_ref(fn(x) -> R)`,
        // `get_mut(fn(inout x) -> R) -> Option[R]`, and `make_mut(fn(inout x) -> R) -> R`.
        if matches!(method, "with_ref" | "get_mut" | "make_mut")
            && let Ty::Struct(sid) = recv_ty
            && self.mono.struct_origin[sid].0 == PRELUDE_MOD
            && matches!(self.mono.struct_origin[sid].1.as_str(), "Rc" | "Arc")
        {
            if args.len() != 1 {
                return Err(err(
                    format!("`{method}` expects 1 closure argument, got {}", args.len()),
                    span,
                ));
            }
            let type_name = self.mono.struct_origin[sid].1.clone();
            let inner_ty = self.mono.struct_origin[sid].2[0].clone();
            let is_mut_op = matches!(method, "get_mut" | "make_mut");
            if is_mut_op {
                if let Some(root_lid) = try_expr_root_local(base, self) {
                    if !self.locals[root_lid].mutable {
                        return Err(err(
                            format!(
                                "cannot call `.{method}()` on immutable `{}`; declare it with `var`",
                                self.locals[root_lid].name
                            ),
                            base.span,
                        ));
                    }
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
                    format!("`{method}` closure must take 1 parameter, got {}", params.len()),
                    args[0].span,
                ));
            }
            if is_mut_op && !params[0].is_inout {
                return Err(err(
                    format!("`{method}` expects an `inout` closure parameter, e.g. `fn(inout x) {{ ... }}`"),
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
            let c_expr = self.check_closure_with_param_hints(
                captures,
                params,
                ret_ty.as_ref(),
                body,
                &[inner_ty.clone()],
                c_expected,
                args[0].span,
            )?;
            let Ty::Closure(cid) = c_expr.ty else {
                unreachable!()
            };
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
                    let opt_eid = self.mono.instantiate_enum(
                        PRELUDE_MOD,
                        "Option",
                        vec![ret_t.clone()],
                        span,
                    )?;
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

            return Ok(HirExpr {
                kind: HirExprKind::RcAccess {
                    rc_expr: Box::new(rc_expr),
                    kind,
                    closure_id: cid,
                    closure_expr: Box::new(c_expr),
                    inner_ty,
                },
                ty: out_ty,
                span,
            });
        }
        // `Region.alloc[T](val)`, `Region.alloc_id[T](val)`, and `Region.alloc_slice[T](count, fill)`:
        // infer `T` from argument (or explicit type_args) and reject types with non-trivial `Drop` (E0035).
        if matches!(method, "alloc" | "alloc_id" | "alloc_slice")
            && let Ty::Struct(sid) = recv_ty
            && self.mono.struct_origin[sid].0 == PRELUDE_MOD
            && self.mono.struct_origin[sid].1 == "Region"
        {
            let expected_arity = if method == "alloc_slice" { 2 } else { 1 };
            if args.len() != expected_arity {
                return Err(err(
                    format!("`Region.{method}` expects {expected_arity} argument(s), got {}", args.len()),
                    span,
                ));
            }
            let val_arg_idx = if method == "alloc_slice" { 1 } else { 0 };
            let elem_ty = if !type_args.is_empty() {
                if type_args.len() != 1 {
                    return Err(err(
                        format!("`Region.{method}` expects 1 type argument, got {}", type_args.len()),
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
                    &recv_ty,
                    Vec::new(),
                    method,
                    vec![elem_ty],
                    span,
                )?
                .ok_or_else(|| err(format!("missing `Region.{method}`"), span))?;
            return self.check_instance_method(base, &recv_ty, method, fid, args, span);
        }
        // `Region.get[T](id: RegionId[T])` and `Region.set[T](id: RegionId[T], val: T)`:
        // infer `T` from the `RegionId[T]` first argument.
        if matches!(method, "get" | "set")
            && let Ty::Struct(sid) = recv_ty
            && self.mono.struct_origin[sid].0 == PRELUDE_MOD
            && self.mono.struct_origin[sid].1 == "Region"
        {
            let expected_arity = if method == "get" { 1 } else { 2 };
            if args.len() != expected_arity {
                return Err(err(
                    format!("`Region.{method}` expects {expected_arity} argument(s), got {}", args.len()),
                    span,
                ));
            }
            let elem_ty = if !type_args.is_empty() {
                if type_args.len() != 1 {
                    return Err(err(
                        format!("`Region.{method}` expects 1 type argument, got {}", type_args.len()),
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
                    &recv_ty,
                    Vec::new(),
                    method,
                    vec![elem_ty],
                    span,
                )?
                .ok_or_else(|| err(format!("missing `Region.{method}`"), span))?;
            return self.check_instance_method(base, &recv_ty, method, fid, args, span);
        }
        // `Pool[T].with_ref(h, fn(x) -> R)` and `Pool[T].with_mut(h, fn(inout x) -> R)`:
        // Returns `Option[R]` (`None` on stale/invalid handle). Exclusive `inout` keeps LLVM `noalias`.
        if matches!(method, "with_ref" | "with_mut")
            && let Ty::Struct(sid) = recv_ty
            && self.mono.struct_origin[sid].0 == PRELUDE_MOD
            && self.mono.struct_origin[sid].1 == "Pool"
        {
            let is_mut_op = method == "with_mut";
            if args.len() != 2 {
                return Err(err(
                    format!("`Pool.{method}` expects 2 arguments (handle and closure), got {}", args.len()),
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
                self.check_not_borrow_locked(place_root_local(&place), base.span)?;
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
                    &recv_ty,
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
                    format!("`Pool.{method}` closure must take 1 parameter, got {}", params.len()),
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
            let c_expr = self.check_closure_with_param_hints(
                captures,
                params,
                ret_ty.as_ref(),
                body,
                &[inner_ty.clone()],
                None,
                args[1].span,
            )?;
            let Ty::Closure(cid) = c_expr.ty else {
                unreachable!()
            };
            let ret_t = self.mono.closures[cid].ret_ty.clone();
            let opt_eid = self.mono.instantiate_enum(
                PRELUDE_MOD,
                "Option",
                vec![ret_t],
                span,
            )?;
            return Ok(HirExpr {
                kind: HirExprKind::AddrAccess {
                    addr_expr: Box::new(addr_expr),
                    closure_id: cid,
                    closure_expr: Box::new(c_expr),
                    inner_ty,
                    option_enum_id: Some(opt_eid),
                },
                ty: Ty::Enum(opt_eid),
                span,
            });
        }
        // `RegionBox[T].with_ref(fn(x) -> R)` and `RegionBox[T].with_mut(fn(inout x) -> R)`:
        // `with_mut` requires `var` (exclusive, keeps `noalias`); `with_ref` marks `has_shared_ref_param = true`.
        if matches!(method, "with_ref" | "with_mut")
            && let Ty::Struct(sid) = recv_ty
            && self.mono.struct_origin[sid].0 == PRELUDE_MOD
            && self.mono.struct_origin[sid].1 == "RegionBox"
        {
            let is_mut_op = method == "with_mut";
            if args.len() != 1 {
                return Err(err(
                    format!("`RegionBox.{method}` expects 1 closure argument, got {}", args.len()),
                    span,
                ));
            }
            let rb_place = self.check_place(base)?;
            if is_mut_op && !self.place_is_mutable(&rb_place) {
                let root = place_root_local(&rb_place);
                return Err(err(
                    format!(
                        "cannot call mutating method `{method}` on immutable `{}` (declare with `var`)",
                        self.locals[root].name
                    ),
                    base.span,
                ));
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
                    format!("`RegionBox.{method}` closure must take 1 parameter, got {}", params.len()),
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
            let c_expr = self.check_closure_with_param_hints(
                captures,
                params,
                ret_ty.as_ref(),
                body,
                &[inner_ty.clone()],
                expected,
                args[0].span,
            )?;
            let Ty::Closure(cid) = c_expr.ty else {
                unreachable!()
            };
            let call_fid = self.mono.closures[cid].call_fn_id;
            let ret_t = self.mono.closures[cid].ret_ty.clone();
            if !is_mut_op {
                if let Some(ref mut f) = self.mono.functions[call_fid] {
                    f.has_shared_ref_param = true;
                }
            }
            return Ok(HirExpr {
                kind: HirExprKind::AddrAccess {
                    addr_expr: Box::new(addr_expr),
                    closure_id: cid,
                    closure_expr: Box::new(c_expr),
                    inner_ty,
                    option_enum_id: None,
                },
                ty: ret_t,
                span,
            });
        }
        if method == "spawn"
            && let Ty::Struct(sid) = recv_ty
            && self.mono.struct_origin[sid].0 == PRELUDE_MOD
            && self.mono.struct_origin[sid].1 == "ThreadScope"
        {
            if args.len() != 1 {
                return Err(err(
                    format!("`ThreadScope.spawn` expects 1 closure argument, got {}", args.len()),
                    span,
                ));
            }
            if let ExprKind::Closure { captures, .. } = &args[0].expr.kind {
                for cap in captures {
                    if cap.mode == ks_syntax::CaptureMode::Inout {
                        return Err(err(
                            format!(
                                "data-race error: scoped thread cannot mutably capture `&{}`; wrap shared mutable state in `Mutex[T]`, `RwLock[T]`, or an `Atomic*` type",
                                cap.name
                            ),
                            cap.span,
                        ));
                    }
                }
            } else {
                return Err(err(
                    "data-race error: `ThreadScope.spawn` expects a zero-parameter closure `fn() { ... }`",
                    args[0].span,
                ));
            }
            let scope_expr = self.check_expr(base, None)?;
            let tk = TargetKey::Named(PRELUDE_MOD, "ThreadScope".into());
            let (push_fn_id, _) = self
                .mono
                .instantiate_inherent_method(
                    PRELUDE_MOD,
                    &tk,
                    &recv_ty,
                    Vec::new(),
                    "__push_handle",
                    Vec::new(),
                    span,
                )?
                .ok_or_else(|| err("internal error: missing ThreadScope.__push_handle", span))?;
            let c_expr = self.check_expr(&args[0].expr, None)?;
            let Ty::Closure(cid) = c_expr.ty else {
                return Err(err(
                    "data-race error: `ThreadScope.spawn` expects a closure",
                    args[0].span,
                ));
            };
            let cls = self.mono.closures[cid].clone();
            if !cls.params.is_empty() {
                return Err(err(
                    format!(
                        "data-race error: `ThreadScope.spawn` closure must take 0 parameters, got {}",
                        cls.params.len()
                    ),
                    args[0].span,
                ));
            }
            if cls.ret_ty != Ty::Unit {
                return Err(err(
                    format!(
                        "data-race error: `ThreadScope.spawn` closure must return `()`, found `{}`",
                        cls.ret_ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    args[0].span,
                ));
            }
            let scope_decl_region = match &scope_expr.kind {
                HirExprKind::Place(p) => self.place_decl_region(p),
                _ => self.region_depth,
            };
            let env_fields = self.mono.structs[cls.env_struct_id].fields.clone();
            let env_inits = match &c_expr.kind {
                HirExprKind::ClosureLit { fields, .. } => fields.as_slice(),
                _ => &[],
            };
            for (idx, (fname, fty)) in env_fields.iter().enumerate() {
                if let Some(init_e) = env_inits.get(idx) {
                    let cap_taint = match &init_e.kind {
                        HirExprKind::AddrOfLocal(lid) => {
                            self.local_region_taint.get(*lid).copied().unwrap_or(0)
                        }
                        _ => self.expr_region_taint(init_e),
                    };
                    if cap_taint > scope_decl_region {
                        return Err(err(
                            format!(
                                "region escape: `thread_scope` declared outside a region cannot capture `{fname}` tied to that inner region"
                            ),
                            args[0].span,
                        ));
                    }
                }
                match fty {
                    Ty::CapturePtr { mutable: true, .. } => {
                        return Err(err(
                            format!(
                                "data-race error: scoped thread cannot mutably capture `&{fname}`; wrap shared mutable state in `Mutex[T]`, `RwLock[T]`, or an `Atomic*` type"
                            ),
                            args[0].span,
                        ));
                    }
                    Ty::CapturePtr { mutable: false, ty } => {
                        let is_sync = match ty.as_ref() {
                            Ty::Slice(et) => self.mono.ty_is_sync(et),
                            other => self.mono.ty_is_sync(other),
                        };
                        if !is_sync {
                            return Err(err(
                                format!(
                                    "data-race error: captured variable `{fname}` of type `{}` is not `Sync` and cannot be shared across threads",
                                    ty.display(&self.mono.structs, &self.mono.enums)
                                ),
                                args[0].span,
                            ));
                        }
                    }
                    other => {
                        let ok = match other {
                            Ty::Slice(et) => self.mono.ty_is_sync(et),
                            _ => self.mono.ty_is_sendable(other),
                        };
                        if !ok {
                            return Err(err(
                                format!(
                                    "data-race error: captured variable `{fname}` of type `{}` is not `Sendable` and cannot be moved to another thread",
                                    other.display(&self.mono.structs, &self.mono.enums)
                                ),
                                args[0].span,
                            ));
                        }
                    }
                }
            }
            return Ok(HirExpr {
                kind: HirExprKind::ScopeSpawn {
                    scope_expr: Box::new(scope_expr),
                    push_fn_id,
                    closure_id: cid,
                    closure_expr: Box::new(c_expr),
                },
                ty: Ty::Unit,
                span,
            });
        }
        if method == "write_format" {
            let str_sid = self
                .mono
                .instantiate_struct(PRELUDE_MOD, "String", Vec::new(), span)?;
            if recv_ty == Ty::Struct(str_sid) {
                if args.len() != 1 {
                    return Err(err(
                        format!("`write_format` expects 1 format string argument, got {}", args.len()),
                        span,
                    ));
                }
                if let ExprKind::FStr(parts) = &args[0].expr.kind {
                    return self.check_write_format_call(base, parts, span);
                }
                return Err(err(
                    "format argument to `write_format` must be an f-string literal (`f\"...\"`)",
                    args[0].span,
                ));
            }
        }
        if matches!(recv_ty, Ty::Tuple(_)) && matches!(method, "show" | "debug") {
            return self.check_tuple_fmt_method(base, method == "debug", args, span);
        }
        if let Ty::Struct(sid) = recv_ty
            && let Some((fidx, fty)) = self.mono.structs[sid]
                .fields
                .iter()
                .enumerate()
                .find(|(_, (n, _))| n == method)
                .map(|(i, (_, t))| (i, t.clone()))
            && matches!(fty, Ty::Closure(_) | Ty::FnItem(_) | Ty::BoxedFn { .. })
        {
            let base_place = self.check_place(base)?;
            let field_place = HirPlace {
                kind: HirPlaceKind::Field {
                    base: Box::new(base_place),
                    field_idx: fidx,
                },
                ty: fty,
                span,
            };
            if let Some(called) = self.try_call_place(method, field_place, args, span)? {
                return Ok(called);
            }
        }
        if let Some(tk) = TargetKey::from_ty(&recv_ty, self.mono) {
            let target_args = self.mono.target_type_args(&recv_ty);
            // Check if inherent method has `fn(...)` parameters requiring callable monomorphization.
            if let Some(impls) = self.mono.impl_defs.get(&tk).cloned() {
                for (impl_mod, imp) in impls {
                    if let Some(m) = imp.methods.iter().find(|m| m.def.name == method)
                        && super::items::fn_has_fn_param(&m.def)
                    {
                        let mut def_subst = HashMap::new();
                        def_subst.insert("Self".into(), recv_ty.clone());
                        for (gp, ty) in imp.generics.iter().zip(target_args.iter()) {
                            def_subst.insert(gp.name.clone(), ty.clone());
                        }
                        let (overrides, pc) =
                            self.resolve_fn_param_overrides(impl_mod, &m.def, &def_subst, args, 1)?;
                        if let Some((fid, true)) = self.mono.instantiate_inherent_method_with_overrides(
                            self.mod_id,
                            &tk,
                            &recv_ty,
                            target_args.clone(),
                            method,
                            overrides,
                            span,
                        )? {
                            return self.check_instance_method_prechecked(
                                base, &recv_ty, method, fid, args, pc, span,
                            );
                        }
                        break;
                    }
                }
            }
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
            if let Some(iter_res) =
                self.try_check_iter_method(base, &recv_ty, method, type_args, args, expected, span)?
            {
                return Ok(iter_res);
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

    fn check_instance_method(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        method: &str,
        fid: usize,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        self.check_instance_method_prechecked(base, recv_ty, method, fid, args, HashMap::new(), span)
    }

    #[allow(clippy::too_many_arguments)]
    fn check_instance_method_prechecked(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        method: &str,
        fid: usize,
        args: &[CallArg],
        prechecked: HashMap<usize, HirExpr>,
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
                self.check_not_borrow_locked(root, base.span)?;
                recv_inout_root = Some(root);
                all_args.push(HirArg::Inout(place));
            }
            ParamConv::Sink => {
                let root = try_expr_root_local(base, self);
                if let Some(r) = root {
                    self.check_not_borrow_locked(r, base.span)?;
                }
                let is_prelude_copy_enum = matches!(recv_ty, Ty::Enum(eid) if self.mono.enum_origin[*eid].0 == PRELUDE_MOD)
                    && self.mono.ty_is_copy(recv_ty);
                let mut val = self.check_expr(base, Some(recv_ty))?;
                if !is_prelude_copy_enum {
                    if let HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::Local(id),
                        ..
                    }) = &val.kind
                    {
                        self.check_can_move(*id, base.span)?;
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
            ParamConv::Let | ParamConv::Comptime => {
                let val = self.check_expr(base, Some(recv_ty))?;
                all_args.push(HirArg::Value(val));
            }
        }

        let dummy = self.check_call_with_sig_prechecked(
            method,
            HirCallee::Fn(fid),
            &rest_params,
            ret_ty.clone(),
            args,
            prechecked,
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
