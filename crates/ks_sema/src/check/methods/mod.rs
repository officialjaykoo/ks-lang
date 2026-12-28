mod handles;
mod iter_dispatch;
pub(super) use iter_dispatch::ITER_METHODS;
mod ptr;
pub(super) mod simd;
pub(super) mod soa;
mod sync;
use std::collections::HashMap;

use ks_syntax::{
    ArgMark, CallArg, Expr, ExprKind, FieldInit, GenericParam, Param, ParamConv, Span, TypeArg, TypeExpr, TypeExprKind,
};

use crate::comptime::ComptimeVal;
use crate::derive::VARIANT_OF;
use crate::hir::*;

use super::intrinsics::{is_prelude_intrinsic, parse_numeric_cast};
use super::modules::{side, ResolvedTypeTarget, TargetKey, OF_STD, PRELUDE_MOD};
use super::mono::{MonoContext, ProgramMethod};
use super::moves::{is_captured_place, place_root_local, try_expr_root_local};
use super::{err, FnChecker, SemaError};

/// `&` on an argument that nobody may change.
fn unexpected_mark(arg: &CallArg) -> SemaError {
    let message = "unexpected `&` on argument for non-`inout` parameter";
    if arg.name.is_some() {
        return err(message, arg.span);
    }
    let amp = Span { start: arg.span.start, end: arg.expr.span.start };
    let fix = ks_syntax::Fix::single("remove `&` from argument", ks_syntax::Applicability::MachineApplicable, amp, "");
    super::err_with_fix(message, arg.span, fix)
}

/// The values of a literal move or are copied into it, so none of them has a `&`.
pub(super) fn check_no_inout(args: &[CallArg]) -> Result<(), SemaError> {
    args.iter().find(|a| a.mark == ArgMark::Inout).map_or(Ok(()), |a| Err(unexpected_mark(a)))
}

/// The arguments that say which instance is called, by their numbers, with the locals that each one takes.
pub(super) type Prechecked = HashMap<usize, (HirExpr, Vec<usize>)>;

impl<'a, 'm> FnChecker<'a, 'm> {
    /// The place of an argument with `&`, which the call may change.
    pub(super) fn check_inout_place(&mut self, arg: &CallArg) -> Result<HirPlace, SemaError> {
        let place = self.check_place(&arg.expr)?;
        if matches!(
            &place.kind,
            HirPlaceKind::Index { base, .. }
                if matches!(base.ty, Ty::Struct(sid) if self.mono.structs[sid].soa_elem.is_some())
        ) {
            return Err(err(
                "cannot pass whole element of `@soa` `List[T]` as `inout` (fields are stored in separate arrays; pass a field like `&ps[i].field` or copy out and assign back)",
                arg.span,
            ));
        }
        self.check_place_writable(&place, &arg.expr, arg.span)?;
        let root = place_root_local(&place);
        if !self.locals[root].mutable {
            return Err(self.immutable(
                format!("cannot pass immutable `{}` as `inout` (`&`)", self.locals[root].name),
                root,
                arg.span,
            ));
        }
        self.check_captured_mutable(&place, arg.span)?;
        Ok(place)
    }

    /// True if `name` is std's `Box` in this module.
    fn names_box(&self, name: &str, span: Span) -> Result<bool, SemaError> {
        let target = self.type_in_expr(None, name, span)?;
        Ok(matches!(
            target,
            Some(ResolvedTypeTarget::Struct(m, n)) if self.mono.lang_of(m, &n) == Some(LangItem::Box)
        ))
    }

    /// True if `name.x` is about an imported module: a local of that name comes first.
    pub(super) fn names_module(&self, name: &str) -> bool {
        self.mono.is_imported_mod(self.mod_id, name) && self.lookup_local(name).is_none() && !self.capture_map.contains_key(name)
    }

    /// The type that `name` means in `name.f(..)`, `name(x: 1)` or `name.Variant`. If a type parameter has the
    /// name, it is that one, and there is nothing to do with it yet.
    pub(super) fn type_in_expr(&self, module: Option<&str>, name: &str, span: Span) -> Result<Option<ResolvedTypeTarget>, SemaError> {
        let found = self.mono.resolve_type_target(self.mod_id, module, name, span)?;
        let Some(ResolvedTypeTarget::Struct(owner, real) | ResolvedTypeTarget::Enum(owner, real)) = &found else {
            return Ok(found);
        };
        let origin = match self.subst.get(name).filter(|_| module.is_none()) {
            None | Some(Ty::Comptime(_)) => return Ok(found),
            Some(Ty::Struct(id)) => Some(&self.mono.struct_origin[*id]),
            Some(Ty::Enum(id)) => Some(&self.mono.enum_origin[*id]),
            Some(_) => None,
        };
        if origin.is_some_and(|(o, n, _)| o == owner && n == real) {
            return Ok(found);
        }
        let mut e = err(format!("`{name}` is a type parameter here, not the type `{name}`"), span);
        e.code = "E0005";
        e.hint = Some("rename the type parameter".into());
        Err(e)
    }

    /// Module, name and type arguments, if `base` in `base.f(..)` can name a type.
    #[allow(clippy::type_complexity)]
    pub(super) fn named_type<'e>(&self, base: &'e Expr) -> Option<(Option<&'e str>, &'e str, &'e [TypeArg])> {
        match &base.kind {
            // Values come first, as in `check_ident_expr`.
            ExprKind::Ident(name) | ExprKind::TypeApp { qualifier: None, name, .. }
                if self.lookup_local(name).is_some()
                    || self.capture_map.contains_key(name)
                    || self.mono.comptime_const_vis.contains_key(&(self.mod_id, name.clone())) =>
            {
                None
            }
            ExprKind::Ident(name) => Some((None, name.as_str(), &[])),
            ExprKind::TypeApp { qualifier, name, type_args } => {
                Some((qualifier.as_deref(), name.as_str(), type_args.as_slice()))
            }
            ExprKind::Field {
                base: mod_base,
                field: tname,
            } => {
                if let ExprKind::Ident(mname) = &mod_base.kind
                    && self.names_module(mname)
                {
                    Some((Some(mname.as_str()), tname.as_str(), &[]))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Checks a call of `name`. It is an error if nothing reads its type arguments: all the functions and methods
    /// that the compiler knows itself, and that take none, end here.
    fn with_type_args(
        &mut self,
        name: &str,
        type_args: &[TypeArg],
        span: Span,
        check: impl FnOnce(&mut Self) -> Result<HirExpr, SemaError>,
    ) -> Result<HirExpr, SemaError> {
        let Some(first) = type_args.first().map(TypeArg::span) else {
            return check(self);
        };
        let outer = self.mono.unread_type_args.replace(first);
        let called = check(self);
        let is_unread = self.mono.unread_type_args.is_some();
        // `module.f[T]()` is a method call and then a call, with the same ones.
        self.mono.unread_type_args = outer.filter(|at| is_unread || *at != first);
        let called = called?;
        if is_unread {
            return Err(err(format!("`{name}` does not take type arguments"), span));
        }
        Ok(called)
    }

    pub(super) fn check_call(
        &mut self,
        qualifier: Option<&str>,
        callee: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        self.with_type_args(callee, type_args, span, |c| c.check_call_inner(qualifier, callee, type_args, args, expected, span))
    }

    fn check_call_inner(
        &mut self,
        qualifier: Option<&str>,
        callee: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let mut prechecked = Prechecked::new();
        let is_spawn = callee == "thread_spawn"
            && matches!(self.mono.resolve_fn_target(self.mod_id, qualifier, callee, span)?, Some((PRELUDE_MOD, _)));
        // What the program declares comes before the functions of std that the compiler knows.
        let is_own = self.mod_id != PRELUDE_MOD && qualifier.is_none() && self.names_function(callee);
        let (hir_callee, param_sigs, ret_ty): (HirCallee, Vec<(ParamConv, Ty)>, Ty) =
            if qualifier.is_none() || is_spawn {
                match if is_own { "" } else { callee } {
                    "sqrt" => (
                        HirCallee::Builtin(Builtin::Sqrt),
                        vec![(ParamConv::Let, Ty::F64)],
                        Ty::F64,
                    ),
                    "par_set_threads" => {
                        let set = self.mono.instantiate_fn(PRELUDE_MOD, "__pool_set_threads", Vec::new(), span)?;
                        (
                            HirCallee::Fn(set),
                            vec![(ParamConv::Let, Ty::Usize)],
                            Ty::Unit,
                        )
                    }
                    "par_num_threads" => {
                        let get = self.mono.instantiate_fn(PRELUDE_MOD, "__pool_num_threads", Vec::new(), span)?;
                        (HirCallee::Fn(get), vec![], Ty::Usize)
                    }
                    "thread_spawn" if is_spawn => {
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
                        self.starts_once = true;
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
                        if let HirExprKind::ClosureLit { fields, .. } = &c_expr.kind {
                            for ((fname, _), init) in env_fields.iter().zip(fields) {
                                self.check_no_address(fname, init, LangItem::Sendable, args[0].span)?;
                            }
                        }
                        for (fname, fty) in &env_fields {
                            // The loan check lets only literals through.
                            if *fty != Ty::Str && !self.mono.ty_is_sendable(fty) {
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
                        self.mono.need_cell_fns(span)?;
                        let handle_sid = self.mono.lang_struct(
                            LangItem::JoinHandle,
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
                        super::places::check_not_copied(&args[0].expr, args[0].span)?;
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
                    "cold_path" => (
                        HirCallee::Builtin(Builtin::ColdPath),
                        vec![],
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
                    "__io_print" if self.mod_id == PRELUDE_MOD => (
                        HirCallee::Builtin(Builtin::IoPrint),
                        vec![(ParamConv::Let, Ty::Str)],
                        Ty::Unit,
                    ),
                    "__io_println" if self.mod_id == PRELUDE_MOD => (
                        HirCallee::Builtin(Builtin::IoPrintln),
                        vec![(ParamConv::Let, Ty::Str)],
                        Ty::Unit,
                    ),
                    VARIANT_OF => {
                        let ty = self.subst["Self"].clone();
                        (HirCallee::Builtin(Builtin::VariantOf(ty.clone())), vec![(ParamConv::Let, ty)], Ty::I32)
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
                        let place = Expr { kind: ExprKind::Ident(callee.into()), span };
                        if let Some(element) = self.called_element(place, type_args)? {
                            return self.check_call_value(&element, args, span);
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

    /// True if `base.method(..)` calls a method that the program declares.
    pub(super) fn calls_own_method(&mut self, base: &Expr, method: &str) -> bool {
        self.mono.impls.program_has(method)
            && self.peek_expr_type(base).is_ok_and(|ty| self.mono.program_method(self.mod_id, &ty, method).is_some())
    }

    /// True if `name` is `i64` or the like, and no variable.
    pub(in crate::check) fn names_primitive(&self, name: &str) -> bool {
        Ty::from_primitive_name(name).is_some() && self.lookup_local(name).is_none() && !self.capture_map.contains_key(name)
    }

    /// True if `name(..)` calls a local, or a function that the program declares.
    pub(super) fn names_function(&self, name: &str) -> bool {
        let ty = match self.lookup_local(name) {
            Some(id) => Some(&self.locals[id].ty),
            None => self.capture_map.get(name).map(|c| &c.ty),
        };
        let ty = if let Some(Ty::CapturePtr { ty, .. }) = ty { Some(&**ty) } else { ty };
        matches!(ty, Some(Ty::Closure(_) | Ty::FnItem(_) | Ty::BoxedFn { .. } | Ty::CFn { .. }))
            || self.mono.declares_fn(self.mod_id, name)
    }

    fn resolve_user_fn_call(
        &mut self,
        qualifier: Option<&str>,
        callee: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<(HirCallee, Vec<(ParamConv, Ty)>, Ty, Prechecked, Vec<CallArg>), SemaError> {
        let (from, callee) = side(self.mod_id, callee);
        if let Some((ef_mod, ef_name)) =
            self.mono
                .resolve_extern_fn_target(from, qualifier, callee, span)?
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
            .resolve_fn_target(from, qualifier, callee, span)?
            .ok_or_else(|| {
                let mut e = err(format!("undefined function `{callee}`"), span);
                e.hint = self.function_hint(callee).or(e.hint);
                e
            })?;
        self.check_not_program_start(fn_mod, &fn_name, span)?;
        let (_, _, def) = self.mono.fn_defs[&(fn_mod, fn_name.clone())];
        if def.is_unsafe && !self.in_unsafe {
            return Err(err(
                format!("unsafe operation: calling `unsafe fn {fn_name}` requires an `unsafe` block or `unsafe fn`"),
                span,
            ));
        }
        if super::items::takes_fn_and_comptime(def) {
            return Err(super::recover::reported());
        }
        let concrete_args = if !type_args.is_empty() {
            let given = self.mono.resolve_type_args(self.mod_id, type_args, self.subst)?;
            self.add_io_type_args(fn_mod, &def.generics, HashMap::new(), &def.params, args, given)?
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
            let (vals, runtime_args) =
                self.eval_comptime_args(fn_mod, &def.params, args, &mut def_subst)?;
            let name_of = |(i, v): (usize, ComptimeVal)| (def.params[i].name.clone(), v);
            let comptime_vals = vals.into_iter().map(name_of).collect();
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
                self.resolve_fn_param_overrides(fn_mod, def, &mut def_subst, args, 0)?;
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

    /// Runs the arguments for the `comptime` parameters among `params`. Returns each value with the
    /// index of its parameter, and the arguments left for the call. The values join `def_subst`.
    pub(super) fn eval_comptime_args(
        &mut self,
        def_mod: usize,
        params: &[Param],
        args: &[CallArg],
        def_subst: &mut HashMap<String, Ty>,
    ) -> Result<(Vec<(usize, ComptimeVal)>, Vec<CallArg>), SemaError> {
        let mut vals = Vec::new();
        let mut runtime_args = Vec::new();
        for (i, (p, arg)) in params.iter().zip(args).enumerate() {
            if p.conv != ParamConv::Comptime {
                runtime_args.push(arg.clone());
                continue;
            }
            let expected_ty = self.mono.resolve_type(def_mod, &p.ty, def_subst);
            let expected_ty = self.mono.at_declaration(def_mod, arg.span, expected_ty)?;
            let (val_ty, val) = super::comptime_eval::eval_comptime_expr(
                self.mono,
                self.mod_id,
                self.subst,
                &arg.expr,
                Some(&expected_ty),
            )
            .map_err(|e| super::comptime_eval::refine_runtime_var_error(self, e, arg.span))?;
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
            def_subst.insert(p.name.clone(), Ty::Comptime(Box::new(val.clone())));
            vals.push((i, val));
        }
        Ok((vals, runtime_args))
    }

    /// `eval_comptime_args` for a method, whose parameters after `self` start at `first`. The values
    /// come back as overrides for `instantiate_inherent_method_with_overrides`.
    pub(super) fn method_comptime_args(
        &mut self,
        def_mod: usize,
        def: &ks_syntax::FnDef,
        first: usize,
        args: &[CallArg],
        def_subst: &mut HashMap<String, Ty>,
        span: Span,
    ) -> Result<(Vec<(usize, Ty)>, Vec<CallArg>), SemaError> {
        let params = &def.params[first..];
        if args.len() != params.len() {
            let (name, want, got) = (&def.name, params.len(), args.len());
            return Err(err(format!("`{name}` expects {want} arguments, got {got}"), span));
        }
        let (vals, runtime_args) = self.eval_comptime_args(def_mod, params, args, def_subst)?;
        let over = |(i, v)| (i + first, Ty::Comptime(Box::new(v)));
        Ok((vals.into_iter().map(over).collect(), runtime_args))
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
        if args.len() != def.params.len() {
            let (want, got) = (def.params.len(), args.len());
            return Err(err(format!("`{name}` expects {want} arguments, got {got}"), span));
        }
        let mut inferred =
            self.infer_type_args(fn_mod, &def.generics, HashMap::new(), &def.params, &def.ret_ty, args, expected)?;
        for (arg, param) in args.iter().zip(&def.params) {
            if let TypeExprKind::Fn { params, ret, .. } = &param.ty.kind
                && !def.generics.iter().all(|g| inferred.contains_key(&g.name))
            {
                let ty = self.peek_type(|c| c.check_callable_arg(fn_mod, params, ret, &arg.expr, &inferred))?;
                self.infer_from_callable(&def.generics, params, ret, &ty, &mut inferred);
            }
        }
        type_args_in_order(&def.generics, &inferred, name, name, span)
    }

    /// Finds type arguments for `generics` from the expected result and the arguments, which belong
    /// to `params`. `known` holds the types of the names around the function, such as `Self`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn infer_type_args(
        &mut self,
        def_mod: usize,
        generics: &[GenericParam],
        mut known: HashMap<String, Ty>,
        params: &[Param],
        ret: &Option<TypeExpr>,
        args: &[CallArg],
        expected: Option<&Ty>,
    ) -> Result<HashMap<String, Ty>, SemaError> {
        let gnames: Vec<String> = generics.iter().map(|g| g.name.clone()).collect();
        known.retain(|name, _| !gnames.contains(name));
        if let (Some(exp), Some(ret_pat)) = (expected, ret) {
            self.mono.unify_type_expr(ret_pat, exp, &gnames, &mut known);
        }
        for (arg, param) in args.iter().zip(params) {
            if matches!(param.ty.kind, TypeExprKind::Fn { .. }) {
                continue;
            }
            let hint = self.mono.resolve_type(def_mod, &param.ty, &known).ok();
            let aty = self.peek_expr_type_with_hint(&arg.expr, hint.as_ref())?;
            self.mono.unify_type_expr(&param.ty, &aty, &gnames, &mut known);
        }
        Ok(known)
    }

    /// The type arguments of the call `recv.method(args)` that the caller left out. `None` if the
    /// method takes none.
    fn infer_method_type_args(
        &mut self,
        from: usize,
        recv_ty: &Ty,
        method: &str,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Option<Vec<Ty>>, SemaError> {
        let Some((def_mod, generics, params, ret, known)) = self.mono.method_signature(from, recv_ty, method) else {
            return Ok(None);
        };
        if generics.is_empty() || !params.first().is_some_and(|p| p.is_self) {
            return Ok(None);
        }
        if args.len() != params.len() - 1 {
            let (want, got) = (params.len() - 1, args.len());
            return Err(err(format!("`{method}` expects {want} arguments, got {got}"), span));
        }
        let inferred = self.infer_type_args(def_mod, generics, known, &params[1..], ret, args, expected)?;
        type_args_in_order(generics, &inferred, method, &format!("x.{method}"), span).map(Some)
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
        mut prechecked: Prechecked,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if let HirCallee::Fn(fid) = hir_callee {
            self.check_unsafe_method(callee_name, fid, span)?;
        }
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

        let mut hir_args = Vec::with_capacity(args.len());

        for (arg_idx, (arg, (conv, pty))) in args.iter().zip(param_sigs.iter()).enumerate() {
            if let Some((pre, takes)) = prechecked.remove(&arg_idx) {
                takes.into_iter().for_each(|id| self.moved[id] = true);
                hir_args.push(HirArg::Value(pre));
                continue;
            }
            match (conv, arg.mark) {
                (ParamConv::Inout, ArgMark::Inout) => {
                    let place = self.check_inout_place(arg)?;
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
                    hir_args.push(HirArg::Inout(place));
                }
                (ParamConv::Inout, _) => {
                    let insert_span = Span {
                        start: arg.expr.span.start,
                        end: arg.expr.span.start,
                    };
                    return Err(super::err_with_fix(
                        "parameter is `inout`; call site must mark the argument with `&`",
                        arg.span,
                        ks_syntax::Fix::single(
                            "prefix argument with `&`",
                            ks_syntax::Applicability::MachineApplicable,
                            insert_span,
                            "&",
                        ),
                    ));
                }
                (_, ArgMark::Inout) => return Err(unexpected_mark(arg)),
                (ParamConv::Sink, mark) => {
                    let is_place = try_expr_root_local(&arg.expr, self);
                    let is_prim_copy = pty.is_numeric()
                        || matches!(
                            pty,
                            Ty::Bool
                                | Ty::Char
                                | Ty::Unit
                                | Ty::Ptr(_)
                                | Ty::CFn { .. }
                                | Ty::CapturePtr { .. }
                                | Ty::Simd { .. }
                                | Ty::Mask { .. }
                        );
                    let unmarked = || {
                        let insert_span = Span {
                            start: arg.expr.span.start,
                            end: arg.expr.span.start,
                        };
                        super::err_with_fix(
                            "parameter is `move`; call site must mark moved variable with `move`",
                            arg.span,
                            ks_syntax::Fix::single(
                                "insert `move ` before argument",
                                ks_syntax::Applicability::MachineApplicable,
                                insert_span,
                                "move ",
                            ),
                        )
                    };
                    if (is_place.is_some() || is_captured_place(&arg.expr, self)) && !is_prim_copy && mark != ArgMark::Move {
                        return Err(unmarked());
                    }
                    let mut val = self.check_expr(&arg.expr, Some(pty))?;
                    if &val.ty != pty {
                        return Err(self.mismatch("argument type mismatch", pty, &val.ty, &arg.expr, arg.span));
                    }
                    if let HirExprKind::Place(ref place) = val.kind {
                        self.check_call_place_move(place, arg.span)?;
                        // A captured value: it has no local of its own here.
                        if is_place.is_none() && !self.mono.ty_is_copy(&val.ty) {
                            if mark != ArgMark::Move {
                                return Err(unmarked());
                            }
                            val = self
                                .try_move_field_place(place, &val.ty, arg.span, true)?
                                .ok_or_else(|| {
                                    err("cannot move out of indexed or captured place; call `.copy()`", arg.span)
                                })?;
                        }
                    }
                    if is_place.is_some() && (!is_prim_copy || mark == ArgMark::Move)
                        && let HirExprKind::Place(ref place) = val.kind
                    {
                        if let HirPlaceKind::Local(id) = place.kind {
                            self.check_can_move(id, arg.span)?;
                            // Now, not after the call: later arguments may not use it.
                            self.mark_moved(id);
                            val = HirExpr {
                                kind: HirExprKind::MoveLocal(id),
                                ty: val.ty,
                                span: val.span,
                            };
                        } else if !self.mono.ty_is_copy(&val.ty) {
                            let explicit = mark == ArgMark::Move;
                            val = match self.try_move_field_place(place, &val.ty, arg.span, explicit)? {
                                Some(moved_field) => moved_field,
                                None => self.consume_if_non_copy(val)?,
                            };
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
                    let val = self.check_expr(&arg.expr, Some(pty))?;
                    if &val.ty != pty {
                        return Err(self.mismatch("argument type mismatch", pty, &val.ty, &arg.expr, arg.span));
                    }
                    hir_args.push(HirArg::Value(val));
                }
            }
        }

        self.check_inout_not_moved(&hir_args)?;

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
        self.check_names_of_args(base, method, args)?;
        let of_bound = self.call_of_bound(base, method, span);
        let outer = self.mono.bound_calls.enter(of_bound);
        let called = self.with_type_args(method, type_args, span, |c| c.check_method_call_inner(base, method, type_args, args, expected, span));
        self.mono.bound_calls.enter(outer);
        called
    }

    fn check_method_call_inner(
        &mut self,
        base: &Expr,
        method: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let (from, method) = side(self.mod_id, method);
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
            && !self.mono.is_imported_mod(self.mod_id, "env")
            && !self.mono.comptime_const_vis.contains_key(&(self.mod_id, name.clone()))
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

        // 0c. Clear error for renamed `Str.from_utf8` -> `Str.try_from_utf8`
        if let ExprKind::Ident(name) = &base.kind
            && Ty::from_primitive_name(name) == Some(Ty::Str)
            && method == "from_utf8"
            && self.lookup_local(name).is_none()
        {
            return Err(err(
                "`Str.from_utf8` was renamed to `Str.try_from_utf8` (`try_` prefix for functions that may fail)",
                span,
            ));
        }

        // 1. `Array.filled(x)`
        if let ExprKind::Ident(name) = &base.kind
            && BuiltinType::parse(name) == Some(BuiltinType::Array)
            && method == "filled"
        {
            return self.check_array_filled(args, expected, span);
        }

        // 1p. `Ptr[T].null()` / `Ptr[T].from_addr(addr)`
        if let ExprKind::TypeApp {
            qualifier: None,
            name,
            type_args: ptr_targs,
        } = &base.kind
            && BuiltinType::parse(name) == Some(BuiltinType::Ptr)
            && ptr_targs.len() == 1
        {
            return self.check_ptr_assoc_method(ptr_targs, method, args, span);
        }

        // 1s. `Simd[T, N].splat(...)`, `.from(...)`, `.load(...)`, `.load_unchecked(...)`
        if let ExprKind::TypeApp {
            qualifier: None,
            name,
            type_args: simd_targs,
        } = &base.kind
            && BuiltinType::parse(name) == Some(BuiltinType::Simd)
        {
            return self.check_simd_assoc_method(simd_targs, method, args, span);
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
            return Err(self.no_function_on(&tk, method, &[], span));
        }

        // 1b. `Box.new(closure)` or `Box[fn(..)].new(closure)` -> `Box[fn(..)]`
        if method == "new" && args.len() == 1 {
            let is_box_fn = match &base.kind {
                ExprKind::TypeApp { qualifier: None, name, type_args: ta } if self.names_box(name, base.span)? && ta.len() == 1 => {
                    matches!(&ta[0], TypeArg::Type(t) if matches!(t.kind, ks_syntax::TypeExprKind::Fn { .. }))
                }
                ExprKind::Ident(name) if self.names_box(name, base.span)? => {
                    matches!(expected, Some(Ty::BoxedFn { .. }))
                        || matches!(args[0].expr.kind, ExprKind::Closure { .. })
                }
                _ => false,
            };
            if is_box_fn {
                let fn_exp = match &base.kind {
                    ExprKind::TypeApp { type_args: ta, .. } => {
                        if let TypeArg::Type(t) = &ta[0] {
                            match self.mono.resolve_type(self.mod_id, t, self.subst)? {
                                Ty::FnSig { params, ret } => {
                                    Some(Ty::BoxedFn { params, ret, marks: super::mono::fn_marks(&ta[0]) })
                                }
                                other => Some(other),
                            }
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
            && self.names_module(mname)
        {
            let all_named = !args.is_empty() && args.iter().all(|a| a.name.is_some());
            if all_named {
                check_no_inout(args)?;
                let fields: Vec<FieldInit> = args
                    .iter()
                    .map(|a| FieldInit {
                        name: a.name.clone().unwrap(),
                        value_at: a.value_at,
                        value: a.expr.clone(),
                        span: a.span,
                    })
                    .collect();
                return self.check_struct_lit(Some(mname), method, type_args, &fields, expected, span);
            }
            return self.check_call(Some(mname), method, type_args, args, expected, span);
        }

        // 3. Qualified enum variant constructor: `Shape.Circle(...)`, `Option[i64].Some(5)`, `math.Shape.Circle(...)`
        if let Some((qmod, tname, target_args)) = self.named_type(base)
            && let Some(resolved) = self.type_in_expr(qmod, tname, base.span)?
        {
            if let ResolvedTypeTarget::Enum(em, ref en) = resolved {
                let (_, edef) = self.mono.enum_defs[&(em, en.clone())];
                if let Some(vidx) = edef.variants.iter().position(|v| v.name == method) {
                    return self.check_enum_variant_ctor(
                        em, en, target_args, vidx, args, expected, span,
                    );
                }
            }
            let (tmod, tname_owned) = match resolved {
                ResolvedTypeTarget::Struct(m, n) | ResolvedTypeTarget::Enum(m, n) => (m, n),
            };
            if let Some(res) =
                self.try_check_assoc_fn(tmod, &tname_owned, target_args, method, type_args, args, expected, span)?
            {
                return Ok(res);
            }
            if method != "drop" {
                let variants: Vec<&str> = match self.mono.enum_defs.get(&(tmod, tname_owned.clone())) {
                    Some((_, def)) => def.variants.iter().map(|v| v.name.as_str()).collect(),
                    None => Vec::new(),
                };
                return Err(self.no_function_on(&TargetKey::Named(tmod, tname_owned), method, &variants, span));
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
            let copyable_key = self.mono.lang_key(LangItem::Copyable);
            let is_plain = matches!(recv_ty, Ty::Tuple(_) | Ty::Array { .. }) || self.mono.is_of_program(&recv_ty);
            if is_plain && self.mono.ty_is_copy(&recv_ty) {
                return self.check_expr(base, expected);
            }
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
            let mut e = err(
                format!(
                    "type `{}` does not implement trait `Copyable` (required by `.copy()`)",
                    recv_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            );
            if self.mono.is_of_program(&recv_ty) {
                e.hint = Some("add `@derive(Copyable)` to the type, or write an `impl Copyable`".into());
            }
            return Err(self.or_derive_copy(e, &recv_ty));
        }

        if matches!(method, "with_mut" | "with_ref")
            && let ExprKind::Ident(mname) = &base.kind
            && let Some(mid) = self.lookup_local(mname)
            && let Some((list_place, idx_local)) = self.soa_mut_iter_bindings.get(&mid).cloned()
        {
            return self.check_soa_mut_iter_access(
                method, list_place, idx_local, args, expected, span,
            );
        }

        // 5. What the program declares comes before all of std, which can then grow.
        if from != PRELUDE_MOD && self.mono.impls.program_has(method) {
            let recv_ty = self.peek_expr_type(base)?;
            self.note_call(&recv_ty, method, span);
            if self.mono.program_method(from, &recv_ty, method).is_some()
                && !has_callable_field(self.mono, &recv_ty, method)
                && let Some(called) = self.check_declared_method(from, base, &recv_ty, method, type_args, args, expected, span)?
            {
                return Ok(called);
            }
        }

        // 5b. Numeric conversion methods (SPEC §3: to_T, try_to_T, wrapping_to_T, truncated_to_T)
        if let Some((mode, to)) = parse_numeric_cast(method)
            && !(method == "to_u8" && matches!(self.peek_expr_type(base), Ok(Ty::Bool)))
        {
            return self.check_numeric_cast(base, method, mode, to, args, span);
        }

        // 6. Instance method: `Simd`/`Mask` methods, `*T` raw pointer methods, `buf.write_format(f"...")`, tuple `.show`/`.debug`, callable struct field, inherent impl, Iter adapters/consumers, then trait impl.
        let recv_ty = self.peek_expr_type(base)?;
        if from != PRELUDE_MOD {
            self.note_call(&recv_ty, method, span);
        }
        let is_of_bound = self.mono.bound_calls.is_inside(method);
        if let Ty::Simd { elem, len } = &recv_ty {
            return self.check_simd_instance_method(base, (**elem).clone(), *len, method, args, span);
        }
        if let Ty::Mask { elem, len } = &recv_ty {
            return self.check_mask_instance_method(base, (**elem).clone(), *len, method, args, span);
        }
        if let Ty::Ptr(inner_ty) = &recv_ty {
            let inner = (**inner_ty).clone();
            return self.check_ptr_instance_method(
                base, &recv_ty, inner, method, type_args, args, span,
            );
        }
        if method == "start"
            && let Ty::Struct(sid) = recv_ty
            && self.mono.structs[sid].lang == Some(LangItem::TaskGroup)
        {
            return self.check_task_group_start(base, args, span);
        }
        if matches!(method, "alloc" | "alloc_id" | "alloc_slice")
            && let Ty::Struct(sid) = recv_ty
            && self.mono.structs[sid].lang == Some(LangItem::Region)
        {
            return self.check_region_alloc_method(base, &recv_ty, method, type_args, args, span);
        }
        if matches!(method, "get" | "set")
            && let Ty::Struct(sid) = recv_ty
            && self.mono.structs[sid].lang == Some(LangItem::Region)
        {
            return self.check_region_get_set_method(base, &recv_ty, method, type_args, args, span);
        }
        if let Ty::Struct(sid) = recv_ty
            && match self.mono.structs[sid].lang {
                Some(LangItem::MutElem | LangItem::Pool | LangItem::RegionBox) => matches!(method, "with_ref" | "with_mut"),
                Some(LangItem::Rc | LangItem::Arc) => matches!(method, "with_ref" | "get_mut" | "make_mut"),
                _ => false,
            }
        {
            return self.check_inside(base, &recv_ty, sid, method, args, expected, span);
        }
        if method == "spawn"
            && let Ty::Struct(sid) = recv_ty
            && self.mono.structs[sid].lang == Some(LangItem::ThreadScope)
        {
            return self.check_thread_scope_spawn(base, &recv_ty, args, span);
        }
        if let [CallArg { expr: Expr { kind: ExprKind::StrLit(text), span: at, .. }, .. }] = args
            && (method == "write_format" || self.is_print_call(&recv_ty, method))
        {
            self.check_no_placeholder(text, *at)?;
        }
        if method == "write_format" {
            let str_sid = self
                .mono
                .lang_struct(LangItem::String, Vec::new(), span)?;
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
        if let [CallArg { expr: Expr { kind: ExprKind::FStr(parts), .. }, .. }] = args
            && self.is_print_call(&recv_ty, method)
        {
            return self.check_print_format(base, &recv_ty, method, parts, span);
        }
        // Other tuples have an `impl`, which also takes a place that can be evaluated only once.
        if let Ty::Tuple(parts) = &recv_ty
            && matches!(method, "show" | "debug")
            && (parts.len() > crate::derive::MAX_TUPLE || self.mono.holds_lent(&recv_ty))
        {
            return self.check_tuple_fmt_method(base, method == "debug", args, span);
        }
        if !is_of_bound
            && let Ty::Struct(sid) = recv_ty
            && let Some((fidx, fty)) = self.mono.structs[sid]
                .fields
                .iter()
                .enumerate()
                .find(|(_, (n, _))| n == method)
                .map(|(i, (_, t))| (i, t.clone()))
            && matches!(fty, Ty::Closure(_) | Ty::FnItem(_) | Ty::BoxedFn { .. })
        {
            self.check_field_visible(sid, method, span)?;
            let base_place = self.check_place_inner(base, false)?;
            let field_place = HirPlace {
                kind: HirPlaceKind::Field {
                    base: Box::new(base_place),
                    field_idx: fidx,
                },
                ty: fty,
                span,
            };
            // Other fields may have moved.
            self.check_place_not_moved(&field_place, base.span)?;
            if let Some(called) = self.try_call_place(method, field_place, args, span)? {
                return Ok(called);
            }
        }
        if !is_of_bound
            && let (Ty::Struct(sid), [_]) = (&recv_ty, type_args)
            && self.mono.structs[*sid].fields.iter().any(|(n, _)| n == method)
        {
            let field = ExprKind::Field { base: Box::new(base.clone()), field: method.into() };
            if let Some(element) = self.called_element(Expr { kind: field, span }, type_args)? {
                return self.check_call_value(&element, args, span);
            }
        }
        if let Ty::Struct(list_sid) = recv_ty
            && let Some(elem_sid) = self.mono.structs[list_sid].soa_elem
        {
            if method == "sort_by_key" {
                return self.check_soa_sort_by_key(base, list_sid, elem_sid, args, span);
            }
            if matches!(
                method,
                "sort" | "sort_unstable" | "sort_by" | "sort_unstable_by"
            ) {
                let elem_name = Ty::Struct(elem_sid).display(&self.mono.structs, &self.mono.enums);
                return Err(err(
                    format!(
                        "`@soa` `List[{elem_name}]` does not support `.{method}()` directly (comparing whole structs would gather all columns on every comparison); use `.sort_by_key(fn(x) => x.field)` to sort by column key and permute each column once"
                    ),
                    span,
                ));
            }
        }
        if let Some(called) = self.check_declared_method(from, base, &recv_ty, method, type_args, args, expected, span)? {
            return Ok(called);
        }

        if let Ty::Array { len, .. } = recv_ty
            && matches!(method, "len" | "is_empty")
            && args.is_empty()
            && type_args.is_empty()
        {
            return self.array_len(base, len, method, span);
        }

        let is_string_or_str = matches!(recv_ty, Ty::Str)
            || matches!(
                recv_ty,
                Ty::Struct(sid)
                    if self.mono.structs[sid].lang == Some(LangItem::String)
            );
        if method == "len" && is_string_or_str {
            let mut e = err(format!("unknown method `.{method}()`"), span);
            e.hint = Some(
                "KS strings have no len(); byte_len() is the byte count (same as Rust's String::len), count_chars() counts characters"
                    .to_string(),
            );
            if args.is_empty() && type_args.is_empty() && base.span.end < span.end {
                e.fixes.push(ks_syntax::Fix::single(
                    "rename `.len()` to `.byte_len()`",
                    ks_syntax::Applicability::MachineApplicable,
                    Span::new(base.span.end, span.end),
                    ".byte_len()",
                ));
            }
            return Err(e);
        }

        if let Some(e) = self.not_an_iterator(&recv_ty, method, span) {
            return Err(e);
        }
        let mut e = err(format!("unknown method `.{method}()`"), span);
        e.hint = self.method_hint(&recv_ty, method).or(e.hint);
        if recv_ty == Ty::Unit && matches!(method, "wait" | "cancel" | "is_done") {
            e.hint = Some("only a task with a result has a `Task`: let the closure that `g.start` gets return a value".into());
        }
        if matches!(method, "get" | "set" | "read_with" | "with_mut")
            && let Ty::Struct(sid) = recv_ty
        {
            let of_guard = match self.mono.structs[sid].lang {
                Some(LangItem::RwLockReadGuard) => {
                    Some("a read guard's value is the place `g.value()`".to_string())
                }
                Some(LangItem::MutexGuard | LangItem::RwLockWriteGuard) => Some(
                    "a guard's value is a place: read `g.value()`, write `g.value_mut() = v`, change it in place with `g.value_mut().push(v)`"
                        .to_string(),
                ),
                _ => None,
            };
            e.hint = of_guard.or(e.hint);
        }
        Err(e)
    }

    /// `x.method()` with a method that an `impl` block or a trait declares, looked up from the module
    /// `from`. `None` if there is none. See `MonoContext::program_method` for the order.
    #[allow(clippy::too_many_arguments)]
    fn check_declared_method(
        &mut self,
        from: usize,
        base: &Expr,
        recv_ty: &Ty,
        method: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Option<HirExpr>, SemaError> {
        let Some(tk) = TargetKey::from_ty(recv_ty, self.mono) else {
            return Ok(None);
        };
        let target_args = self.mono.target_type_args(recv_ty);
        let of_program = self.mono.program_method(from, recv_ty, method);
        let is_inherent = of_program != Some(ProgramMethod::OfTrait);
        // Check if inherent method has `fn(...)` parameters requiring callable monomorphization.
        if is_inherent
            && let Some((impl_mod, imp, m)) = self.mono.inherent_method(from, &tk, method)
            && m.def.params.first().is_some_and(|p| p.is_self)
            && (super::items::fn_has_fn_param(&m.def) || super::items::fn_has_comptime_param(&m.def))
        {
            if super::items::takes_fn_and_comptime(&m.def) {
                return Err(super::recover::reported());
            }
            if impl_mod == PRELUDE_MOD
                && let Ty::Struct(sid) = recv_ty
                && let Some(elem) = self.mono.structs[*sid].soa_elem
            {
                return Err(self.mono.no_soa_method(elem, method, span));
            }
            let mut def_subst = HashMap::new();
            def_subst.insert("Self".into(), recv_ty.clone());
            for (gp, ty) in imp.generics.iter().zip(target_args.iter()) {
                def_subst.insert(gp.name.clone(), ty.clone());
            }
            let generics = &m.def.generics;
            if type_args.is_empty() {
                let (params, ret) = (&m.def.params[1..], &m.def.ret_ty);
                def_subst = self
                    .infer_type_args(impl_mod, generics, def_subst, params, ret, args, expected)?;
            } else {
                let given = self.mono.resolve_type_args(self.mod_id, type_args, self.subst)?;
                let known = def_subst.clone();
                let given = self.add_io_type_args(impl_mod, generics, known, &m.def.params[1..], args, given)?;
                if given.len() != generics.len() {
                    let (want, got) = (generics.len(), given.len());
                    let msg = format!("method `{method}` expects {want} type argument(s), got {got}");
                    return Err(err(msg, span));
                }
                def_subst.extend(generics.iter().map(|g| g.name.clone()).zip(given));
            }
            let (overrides, pc, args) = if super::items::fn_has_comptime_param(&m.def) {
                let (vals, rest) =
                    self.method_comptime_args(impl_mod, &m.def, 1, args, &mut def_subst, span)?;
                (vals, HashMap::new(), rest)
            } else {
                let (overrides, pc) =
                    self.resolve_fn_param_overrides(impl_mod, &m.def, &mut def_subst, args, 1)?;
                (overrides, pc, args.to_vec())
            };
            let method_args =
                type_args_in_order(generics, &def_subst, method, &format!("x.{method}"), span)?;
            if let Some((fid, true)) = self.mono.instantiate_inherent_method_with_overrides(
                from,
                &tk,
                recv_ty,
                target_args.clone(),
                method,
                method_args,
                overrides,
                span,
            )? {
                return self.check_instance_method_prechecked(base, recv_ty, method, fid, &args, pc, span).map(Some);
            }
        }
        if of_program.is_none()
            && let Some(by_str) = self.str_lookup(recv_ty, &target_args, method, args)
            && let Some((fid, true)) = self.mono.instantiate_inherent_method(
                PRELUDE_MOD,
                &tk,
                recv_ty,
                target_args.clone(),
                by_str,
                Vec::new(),
                span,
            )?
        {
            return self.check_instance_method(base, recv_ty, method, fid, args, span).map(Some);
        }
        let method_type_args = if type_args.is_empty() {
            self.infer_method_type_args(from, recv_ty, method, args, expected, span)?.unwrap_or_default()
        } else {
            let given = self.mono.resolve_type_args(self.mod_id, type_args, self.subst)?;
            match self.mono.method_signature(from, recv_ty, method) {
                Some((def_mod, generics, params, _, known)) if params.first().is_some_and(|p| p.is_self) => {
                    self.add_io_type_args(def_mod, generics, known, &params[1..], args, given)?
                }
                _ => given,
            }
        };
        if is_inherent
            && let Some((fid, true)) = self.mono.instantiate_inherent_method(
            from,
            &tk,
            recv_ty,
            target_args,
            method,
            method_type_args.clone(),
            span,
        )? {
            return self.check_instance_method(base, recv_ty, method, fid, args, span).map(Some);
        }
        if of_program.is_none()
            && let Some(iter_res) =
            self.try_check_iter_method(base, recv_ty, method, type_args, args, expected, span)?
        {
            return Ok(Some(iter_res));
        }
        if let Some((fid, true)) = self
            .mono
            .find_trait_method_for_ty(from, recv_ty, method, method_type_args, span)?
        {
            return self.check_instance_method(base, recv_ty, method, fid, args, span).map(Some);
        }
        Ok(None)
    }

    /// `a.len()` or `a.is_empty()` for a fixed array: a constant, unless `a` has code to run.
    fn array_len(&mut self, base: &Expr, len: usize, method: &str, span: Span) -> Result<HirExpr, SemaError> {
        let mut root = base;
        while let ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } = &root.kind {
            root = base;
        }
        if !matches!(root.kind, ExprKind::Ident(_)) {
            let kind = ExprKind::Slice { base: Box::new(base.clone()), start: None, end: None };
            let view = Expr { kind, span: base.span };
            return self.check_method_call(&view, &format!("{OF_STD}{method}"), &[], &[], None, span);
        }
        // A constant is no place.
        if self.is_place_expr(base)? {
            self.check_place(base)?;
        } else {
            self.check_expr(base, None)?;
        }
        let (kind, ty) = match method {
            "len" => (HirExprKind::UsizeLit(len as u64), Ty::Usize),
            _ => (HirExprKind::BoolLit(len == 0), Ty::Bool),
        };
        Ok(HirExpr { kind, ty, span })
    }

    pub(super) fn check_instance_method(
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

    /// The std method that looks up a `String` key by the `Str` in `args`, if this is such a call.
    /// Without it, the caller would have to allocate a `String` just to compare it.
    fn str_lookup(&mut self, recv_ty: &Ty, target_args: &[Ty], method: &str, args: &[CallArg]) -> Option<&'static str> {
        let by_str = match (self.std_item(recv_ty)?, method) {
            (LangItem::Map, "get") => "get_str",
            (LangItem::Map, "has_key") => "has_key_str",
            (LangItem::Map | LangItem::Set, "remove") => "remove_str",
            (LangItem::Set, "contains") => "contains_str",
            _ => return None,
        };
        let ([arg], Some(key)) = (args, target_args.first()) else {
            return None;
        };
        let finds = self.std_item(key) == Some(LangItem::String)
            && self.peek_expr_type(&arg.expr).is_ok_and(|t| t == Ty::Str);
        finds.then_some(by_str)
    }

    /// What stands in front of `.method(..)`, which changes it.
    pub(in crate::check) fn mutable_receiver(&mut self, base: &Expr, method: &str) -> Result<HirPlace, SemaError> {
        let place = self.receiver_place(base)?;
        if matches!(
            &place.kind,
            HirPlaceKind::Index { base: list_base, .. }
                if matches!(list_base.ty, Ty::Struct(sid) if self.mono.structs[sid].soa_elem.is_some())
        ) {
            return Err(err(
                format!(
                    "cannot call `inout` method `{method}` on whole element of `@soa` `List[T]` (fields are stored in separate arrays; mutate fields directly or copy out and assign back)"
                ),
                base.span,
            ));
        }
        self.check_place_writable(&place, base, base.span)?;
        let root = place_root_local(&place);
        if !self.locals[root].mutable {
            return Err(self.immutable(
                format!(
                    "cannot call mutating method `{method}` on immutable `{}` (declare with `var`)",
                    self.locals[root].name
                ),
                root,
                base.span,
            ));
        }
        self.check_captured_mutable(&place, base.span)?;
        Ok(place)
    }

    fn check_unsafe_method(&self, method: &str, fid: usize, span: Span) -> Result<(), SemaError> {
        if self.in_unsafe || !self.mono.unsafe_methods.contains(&fid) {
            return Ok(());
        }
        Err(err(
            format!("unsafe operation: calling the `unsafe fn` method `{method}` requires an `unsafe` block or `unsafe fn`"),
            span,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn check_instance_method_prechecked(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        method: &str,
        fid: usize,
        args: &[CallArg],
        prechecked: Prechecked,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        self.check_unsafe_method(method, fid, span)?;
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

        match recv_conv {
            ParamConv::Inout => {
                let place = self.mutable_receiver(base, method)?;
                all_args.push(HirArg::Inout(place));
            }
            ParamConv::Sink => {
                let is_prelude_copy_enum = matches!(recv_ty, Ty::Enum(eid) if self.mono.enum_origin[*eid].0 == PRELUDE_MOD)
                    && self.mono.ty_is_copy(recv_ty);
                let mut val = self.check_expr(base, Some(recv_ty))?;
                if !is_prelude_copy_enum {
                    if let HirExprKind::Place(ref place) = val.kind {
                        if let HirPlaceKind::Local(id) = place.kind {
                            self.check_can_move(id, base.span)?;
                            val = HirExpr {
                                kind: HirExprKind::MoveLocal(id),
                                ty: val.ty,
                                span: val.span,
                            };
                            self.mark_moved(id);
                        } else if !self.mono.ty_is_copy(&val.ty) {
                            if let Some(moved_field) =
                                self.try_move_field_place(place, &val.ty, base.span, true)?
                            {
                                val = moved_field;
                            } else {
                                val = self.consume_if_non_copy(val)?;
                            }
                        }
                    }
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
            all_args.append(&mut rest_hir);
        }
        self.check_inout_not_moved(&all_args[..1])?;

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
        self.peek_type(|c| c.check_expr(expr, hint))
    }

    /// The type `check` finds, without the moves it records.
    fn peek_type(
        &mut self,
        check: impl FnOnce(&mut Self) -> Result<HirExpr, SemaError>,
    ) -> Result<Ty, SemaError> {
        let saved_moved = self.moved.clone();
        let saved_partial = self.partial_moved.clone();
        // The type is known without the parts that moved, and what is done with it may not need them.
        self.partial_moved.iter_mut().for_each(|parts| parts.clear());
        let first_error_only = std::mem::replace(&mut self.mono.first_error_only, true);
        // The check that follows says what has moved, in all branches.
        let gone = std::mem::replace(&mut self.gone, true);
        let res = check(self).map(|e| e.ty);
        self.gone = gone;
        self.mono.first_error_only = first_error_only;
        self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
        for i in 0..saved_partial.len() {
            self.partial_moved[i] = saved_partial[i].clone();
        }
        res
    }
}

/// The inferred types of `generics`; `call` is how the function is called in the hint.
pub(super) fn type_args_in_order(
    generics: &[GenericParam],
    inferred: &HashMap<String, Ty>,
    name: &str,
    call: &str,
    span: Span,
) -> Result<Vec<Ty>, SemaError> {
    let find = |g: &GenericParam| {
        inferred.get(&g.name).cloned().ok_or_else(|| {
            let g = &g.name;
            err(
                format!("cannot infer type parameter `{g}` for `{name}`; specify it explicitly (e.g. `{call}[T](...)`)"),
                span,
            )
        })
    };
    generics.iter().map(find).collect()
}

/// `x.name(..)` calls the function in the field `name`, not a method.
pub(super) fn has_callable_field(mono: &MonoContext<'_>, ty: &Ty, name: &str) -> bool {
    if mono.bound_calls.is_inside(name) {
        return false;
    }
    let Ty::Struct(sid) = ty else {
        return false;
    };
    mono.structs[*sid].fields.iter().any(|(n, t)| n == name && matches!(t, Ty::Closure(_) | Ty::FnItem(_) | Ty::BoxedFn { .. }))
}
