use std::collections::HashMap;

use ks_syntax::{CallArg, Expr, FnDef, Span, TypeArg, TypeExprKind};

use crate::hir::*;

use crate::check::modules::{TargetKey, PRELUDE_MOD};
use crate::check::mono::{MonoBody, MonoContext, MonoTask};
use crate::check::{err, FnChecker, FnSig, SemaError};

impl<'a> MonoContext<'a> {
    /// Instantiates a function that has one or more `fn(...) -> ...` parameters,
    /// replacing those parameters with concrete callable types (`Closure`, `FnItem`, `BoxedFn`).
    pub(in crate::check) fn instantiate_fn_with_overrides(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        param_overrides: Vec<(usize, Ty)>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let mut cache_args = type_args.clone();
        for (_, ty) in &param_overrides {
            cache_args.push(ty.clone());
        }
        let key = (mod_id, name.to_string(), cache_args.clone());
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(id);
        }
        let (_, is_test, def) = *self
            .fn_defs
            .get(&(mod_id, name.to_string()))
            .ok_or_else(|| err(format!("undefined function `{name}`"), span))?;
        self.check_trait_bounds(mod_id, &def.generics, &type_args, span)?;
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        let mut params = Vec::with_capacity(def.params.len());
        for (i, p) in def.params.iter().enumerate() {
            let ty = if let Some((_, ov)) = param_overrides.iter().find(|(idx, _)| *idx == i) {
                ov.clone()
            } else {
                self.resolve_type(mod_id, &p.ty, &subst)?
            };
            params.push((p.conv, ty));
        }
        let ret_ty = match &def.ret_ty {
            Some(t) => self.resolve_type(mod_id, t, &subst)?,
            None => Ty::Unit,
        };
        if mod_id != PRELUDE_MOD && self.ty_is_second_class(&ret_ty) {
            return Err(err(
                format!(
                    "`{}` is second-class and cannot be returned from function `{name}`",
                    ret_ty.display(&self.structs, &self.enums)
                ),
                def.span,
            ));
        }
        let base = self.mod_prefixed_name(mod_id, name);
        let mangled_name = self.mangle_name(&base, &cache_args);
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.worklist.push_back(MonoTask {
            fn_id,
            mod_id,
            mangled_name,
            is_test: is_test && mod_id == 1,
            export_name: None,
            body: MonoBody::Fn(def),
            subst,
        });
        Ok(fn_id)
    }

    /// Instantiates an inherent method with `fn(...) -> ...` parameter overrides.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::check) fn instantiate_inherent_method_with_overrides(
        &mut self,
        from_mod: usize,
        target_key: &TargetKey,
        target_ty: &Ty,
        target_args: Vec<Ty>,
        method_name: &str,
        param_overrides: Vec<(usize, Ty)>,
        span: Span,
    ) -> Result<Option<(usize, bool)>, SemaError> {
        let Some(impls) = self.impl_defs.get(target_key).cloned() else {
            return Ok(None);
        };
        let mut found = None;
        for (impl_mod, imp) in impls {
            if let Some(m) = imp.methods.iter().find(|m| m.def.name == method_name) {
                found = Some((impl_mod, imp, m));
                break;
            }
        }
        let Some((impl_mod, imp, m)) = found else {
            return Ok(None);
        };
        if impl_mod != from_mod && impl_mod != PRELUDE_MOD && !m.is_pub {
            let mod_name = &self.mod_scopes[impl_mod].name;
            return Err(err(
                format!(
                    "method `{method_name}` on `{}` in module `{mod_name}` is private",
                    target_key.display_name()
                ),
                span,
            ));
        }
        let has_self = m.def.params.first().is_some_and(|p| p.is_self);
        let mut all_args = target_args.clone();
        for (_, ty) in &param_overrides {
            all_args.push(ty.clone());
        }
        let inst_key_name = format!(
            "{}__{}",
            self.mod_prefixed_name(impl_mod, target_key.display_name()),
            method_name
        );
        let key = (impl_mod, inst_key_name.clone(), all_args.clone());
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(Some((id, has_self)));
        }
        self.check_trait_bounds(impl_mod, &imp.generics, &target_args, span)?;
        let mut subst = HashMap::new();
        subst.insert("Self".into(), target_ty.clone());
        for (gp, ty) in imp.generics.iter().zip(target_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        // Infer method-level generic parameters (e.g. `R` in `fn read_with[R](self, f: fn(T) -> R) -> R`)
        // from concrete closure/fn-item return types in `param_overrides`.
        if !m.def.generics.is_empty() {
            for (idx, ov_ty) in &param_overrides {
                if let Some(p) = m.def.params.get(*idx)
                    && let ks_syntax::TypeExprKind::Fn { ret, .. } = &p.ty.kind
                    && let ks_syntax::TypeExprKind::Named {
                        qualifier: None,
                        name: gname,
                        args,
                    } = &ret.kind
                    && args.is_empty()
                    && m.def.generics.iter().any(|gp| gp.name == *gname)
                {
                    let concrete_ret = match ov_ty {
                        Ty::Closure(cid) => Some(self.closures[*cid].ret_ty.clone()),
                        Ty::FnItem(fid) => Some(self.fn_sigs[*fid].ret_ty.clone()),
                        Ty::BoxedFn { ret, .. } => Some((**ret).clone()),
                        _ => None,
                    };
                    if let Some(rt) = concrete_ret {
                        subst.insert(gname.clone(), rt);
                    }
                }
            }
            let mut m_args = Vec::with_capacity(m.def.generics.len());
            for gp in &m.def.generics {
                if let Some(ty) = subst.get(&gp.name) {
                    m_args.push(ty.clone());
                }
            }
            if m_args.len() == m.def.generics.len() {
                self.check_trait_bounds(impl_mod, &m.def.generics, &m_args, span)?;
            }
        }
        let mut params = Vec::with_capacity(m.def.params.len());
        for (i, p) in m.def.params.iter().enumerate() {
            let ty = if let Some((_, ov)) = param_overrides.iter().find(|(idx, _)| *idx == i) {
                ov.clone()
            } else {
                self.resolve_type(impl_mod, &p.ty, &subst)?
            };
            params.push((p.conv, ty));
        }
        let ret_ty = match &m.def.ret_ty {
            Some(t) => self.resolve_type(impl_mod, t, &subst)?,
            None => Ty::Unit,
        };
        let mangled_name = self.mangle_name(&inst_key_name, &all_args);
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.worklist.push_back(MonoTask {
            fn_id,
            mod_id: impl_mod,
            mangled_name,
            is_test: false,
            export_name: None,
            body: MonoBody::Fn(&m.def),
            subst,
        });
        Ok(Some((fn_id, has_self)))
    }
}

impl<'a, 'm> FnChecker<'a, 'm> {
    /// Checks a call to a function or method whose AST `FnDef` has `fn(...)` parameters,
    /// returning `(param_overrides, prechecked_args_by_arg_index)`.
    pub(in crate::check) fn resolve_fn_param_overrides(
        &mut self,
        def_mod: usize,
        def: &FnDef,
        def_subst: &HashMap<String, Ty>,
        args: &[CallArg],
        param_offset: usize,
    ) -> Result<(Vec<(usize, Ty)>, HashMap<usize, HirExpr>), SemaError> {
        let mut overrides = Vec::new();
        let mut prechecked = HashMap::new();
        for (arg_i, p) in def.params[param_offset..].iter().enumerate() {
            if matches!(p.ty.kind, TypeExprKind::Fn { .. }) {
                let expected_sig = if def.generics.is_empty() {
                    Some(self.mono.resolve_type(def_mod, &p.ty, def_subst)?)
                } else {
                    self.mono.resolve_type(def_mod, &p.ty, def_subst).ok()
                };
                if let Some(arg) = args.get(arg_i) {
                    let checked = self.check_expr(&arg.expr, expected_sig.as_ref())?;
                    let checked = self.consume_if_non_copy(checked)?;
                    if let Some(ref exp) = expected_sig {
                        self.verify_callable_matches(&checked.ty, exp, arg.span)?;
                    }
                    overrides.push((param_offset + arg_i, checked.ty.clone()));
                    prechecked.insert(arg_i, checked);
                }
            }
        }
        Ok((overrides, prechecked))
    }

    pub(in crate::check) fn verify_callable_matches(
        &self,
        actual: &Ty,
        expected_sig: &Ty,
        span: Span,
    ) -> Result<(), SemaError> {
        let Ty::FnSig {
            params: exp_p,
            ret: exp_r,
        } = expected_sig
        else {
            return Ok(());
        };
        let (act_p, act_r): (Vec<Ty>, Ty) = match actual {
            Ty::Closure(cid) => {
                let c = &self.mono.closures[*cid];
                if self.mono.fn_sigs[c.call_fn_id].params[1..]
                    .iter()
                    .any(|(conv, _)| *conv == ks_syntax::ParamConv::Inout)
                {
                    return Err(err(
                        "callable with `inout` parameter cannot be passed where `fn(...)` is expected",
                        span,
                    ));
                }
                (c.params.clone(), c.ret_ty.clone())
            }
            Ty::FnItem(fid) => {
                let sig = &self.mono.fn_sigs[*fid];
                if sig
                    .params
                    .iter()
                    .any(|(conv, _)| *conv == ks_syntax::ParamConv::Inout)
                {
                    return Err(err(
                        "function with `inout` parameter cannot be passed where `fn(...)` is expected",
                        span,
                    ));
                }
                (
                    sig.params.iter().map(|(_, t)| t.clone()).collect(),
                    sig.ret_ty.clone(),
                )
            }
            Ty::BoxedFn { params, ret } => (params.clone(), (**ret).clone()),
            _ => {
                return Err(err(
                    format!(
                        "expected callable `{}`, found `{}`",
                        expected_sig.display(&self.mono.structs, &self.mono.enums),
                        actual.display(&self.mono.structs, &self.mono.enums)
                    ),
                    span,
                ));
            }
        };
        if act_p != *exp_p || act_r != **exp_r {
            return Err(err(
                format!(
                    "callable signature mismatch: expected `{}`, found `fn({}) -> {}`",
                    expected_sig.display(&self.mono.structs, &self.mono.enums),
                    act_p
                        .iter()
                        .map(|t| t.display(&self.mono.structs, &self.mono.enums))
                        .collect::<Vec<_>>()
                        .join(", "),
                    act_r.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        }
        Ok(())
    }

    /// Dispatches `Iter` adapter and consumer methods (`map`, `filter`, `enumerate`, `zip`,
    /// `take`, `skip`, `chain`, `fold`, `sum`, `count`, `any`, `all`, `find`, `collect`).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::check) fn try_check_iter_method(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        method: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Option<HirExpr>, SemaError> {
        let res =
            self.check_iter_method_inner(base, recv_ty, method, type_args, args, expected, span)?;
        match res {
            Some(HirExpr {
                kind: HirExprKind::Call { ref args, .. },
                ..
            }) => {
                self.check_closure_exclusivity(args)?;
                Ok(res)
            }
            // An adapter holds the iterator and the closure in one value.
            Some(e) => {
                let arg = [HirArg::Value(e)];
                self.check_closure_exclusivity(&arg)?;
                let [HirArg::Value(e)] = arg else {
                    unreachable!()
                };
                Ok(Some(e))
            }
            None => Ok(None),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_iter_method_inner(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        method: &str,
        type_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Option<HirExpr>, SemaError> {
        let iter_trait = (PRELUDE_MOD, "Iter".to_string());
        if !self.mono.implements_trait(&iter_trait, recv_ty) {
            return Ok(None);
        }
        let is_iter_method = matches!(
            method,
            "map"
                | "filter"
                | "enumerate"
                | "zip"
                | "take"
                | "skip"
                | "chain"
                | "fold"
                | "sum"
                | "count"
                | "any"
                | "all"
                | "find"
                | "collect"
        );
        if !is_iter_method {
            return Ok(None);
        }
        let item_ty = self.mono.resolve_assoc_type(recv_ty, "Item", span)?;
        let recv_hir = self.check_expr(base, Some(recv_ty))?;
        let recv_hir = self.consume_if_non_copy(recv_hir)?;

        let expect_arity = |n: usize| -> Result<(), SemaError> {
            if args.len() != n {
                return Err(err(
                    format!("`Iter.{method}` expects {n} argument(s), got {}", args.len()),
                    span,
                ));
            }
            Ok(())
        };

        match method {
            "map" => {
                expect_arity(1)?;
                let hint = Ty::FnSig {
                    params: vec![item_ty.clone()],
                    ret: Box::new(Ty::Unit),
                };
                // Infer closure parameter type from `item_ty`; let body determine return type.
                let f_hir = self.check_iter_closure(&args[0].expr, &[item_ty], None, args[0].span)?;
                let _ = hint;
                let f_ty = f_hir.ty.clone();
                let out_ty = self.callable_ret_ty(&f_ty, args[0].span)?;
                let sid = self.mono.instantiate_struct(
                    PRELUDE_MOD,
                    "MapAdapter",
                    vec![recv_ty.clone(), f_ty, out_ty],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![recv_hir, f_hir],
                    },
                    ty: Ty::Struct(sid),
                    span,
                }))
            }
            "filter" => {
                expect_arity(1)?;
                let f_hir =
                    self.check_iter_closure(&args[0].expr, &[item_ty], Some(&Ty::Bool), args[0].span)?;
                let f_ty = f_hir.ty.clone();
                let sid = self.mono.instantiate_struct(
                    PRELUDE_MOD,
                    "FilterAdapter",
                    vec![recv_ty.clone(), f_ty],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![recv_hir, f_hir],
                    },
                    ty: Ty::Struct(sid),
                    span,
                }))
            }
            "enumerate" => {
                expect_arity(0)?;
                let sid = self.mono.instantiate_struct(
                    PRELUDE_MOD,
                    "EnumerateAdapter",
                    vec![recv_ty.clone()],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![
                            recv_hir,
                            HirExpr {
                                kind: HirExprKind::UsizeLit(0),
                                ty: Ty::Usize,
                                span,
                            },
                        ],
                    },
                    ty: Ty::Struct(sid),
                    span,
                }))
            }
            "zip" => {
                expect_arity(1)?;
                let other = self.check_expr(&args[0].expr, None)?;
                let other = self.consume_if_non_copy(other)?;
                let other_ty = other.ty.clone();
                if !self.mono.implements_trait(&iter_trait, &other_ty) {
                    return Err(err(
                        format!(
                            "type `{}` does not implement trait `Iter` (required by `Iter.zip`)",
                            other_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
                let sid = self.mono.instantiate_struct(
                    PRELUDE_MOD,
                    "ZipAdapter",
                    vec![recv_ty.clone(), other_ty],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![recv_hir, other],
                    },
                    ty: Ty::Struct(sid),
                    span,
                }))
            }
            "take" => {
                expect_arity(1)?;
                let n = self.check_expr(&args[0].expr, Some(&Ty::Usize))?;
                if n.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "`Iter.take` expects `usize`, found `{}`",
                            n.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
                let sid = self.mono.instantiate_struct(
                    PRELUDE_MOD,
                    "TakeAdapter",
                    vec![recv_ty.clone()],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![recv_hir, n],
                    },
                    ty: Ty::Struct(sid),
                    span,
                }))
            }
            "skip" => {
                expect_arity(1)?;
                let n = self.check_expr(&args[0].expr, Some(&Ty::Usize))?;
                if n.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "`Iter.skip` expects `usize`, found `{}`",
                            n.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
                let sid = self.mono.instantiate_struct(
                    PRELUDE_MOD,
                    "SkipAdapter",
                    vec![recv_ty.clone()],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![recv_hir, n],
                    },
                    ty: Ty::Struct(sid),
                    span,
                }))
            }
            "chain" => {
                expect_arity(1)?;
                let other = self.check_expr(&args[0].expr, None)?;
                let other = self.consume_if_non_copy(other)?;
                let other_ty = other.ty.clone();
                if !self.mono.implements_trait(&iter_trait, &other_ty) {
                    return Err(err(
                        format!(
                            "type `{}` does not implement trait `Iter` (required by `Iter.chain`)",
                            other_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
                let other_item = self.mono.resolve_assoc_type(&other_ty, "Item", args[0].span)?;
                if other_item != item_ty {
                    return Err(err(
                        format!(
                            "`Iter.chain` item type mismatch: expected `{}`, found `{}`",
                            item_ty.display(&self.mono.structs, &self.mono.enums),
                            other_item.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
                let sid = self.mono.instantiate_struct(
                    PRELUDE_MOD,
                    "ChainAdapter",
                    vec![recv_ty.clone(), other_ty],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![
                            recv_hir,
                            other,
                            HirExpr {
                                kind: HirExprKind::BoolLit(false),
                                ty: Ty::Bool,
                                span,
                            },
                        ],
                    },
                    ty: Ty::Struct(sid),
                    span,
                }))
            }
            "fold" => {
                expect_arity(2)?;
                let init = self.check_expr(&args[0].expr, expected)?;
                let init = self.consume_if_non_copy(init)?;
                let acc_ty = init.ty.clone();
                let f_hir = self.check_iter_closure(
                    &args[1].expr,
                    &[acc_ty.clone(), item_ty],
                    Some(&acc_ty),
                    args[1].span,
                )?;
                let f_ty = f_hir.ty.clone();
                let fid = self.mono.instantiate_fn(
                    PRELUDE_MOD,
                    "__iter_fold",
                    vec![recv_ty.clone(), acc_ty.clone(), f_ty],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(fid),
                        args: vec![
                            HirArg::Value(recv_hir),
                            HirArg::Value(init),
                            HirArg::Value(f_hir),
                        ],
                    },
                    ty: acc_ty,
                    span,
                }))
            }
            "count" => {
                expect_arity(0)?;
                let fid =
                    self.mono
                        .instantiate_fn(PRELUDE_MOD, "__iter_count", vec![recv_ty.clone()], span)?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(fid),
                        args: vec![HirArg::Value(recv_hir)],
                    },
                    ty: Ty::Usize,
                    span,
                }))
            }
            "sum" => {
                expect_arity(0)?;
                let helper = match item_ty {
                    Ty::I64 => "__iter_sum_i64",
                    Ty::I32 => "__iter_sum_i32",
                    Ty::U64 => "__iter_sum_u64",
                    Ty::Usize => "__iter_sum_usize",
                    Ty::F64 => "__iter_sum_f64",
                    Ty::F32 => "__iter_sum_f32",
                    _ => {
                        return Err(err(
                            format!(
                                "`Iter.sum` is not supported for item type `{}`",
                                item_ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            span,
                        ));
                    }
                };
                let fid =
                    self.mono
                        .instantiate_fn(PRELUDE_MOD, helper, vec![recv_ty.clone()], span)?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(fid),
                        args: vec![HirArg::Value(recv_hir)],
                    },
                    ty: item_ty,
                    span,
                }))
            }
            "any" | "all" | "find" => {
                expect_arity(1)?;
                let f_hir = self.check_iter_closure(
                    &args[0].expr,
                    &[item_ty.clone()],
                    Some(&Ty::Bool),
                    args[0].span,
                )?;
                let f_ty = f_hir.ty.clone();
                let helper = match method {
                    "any" => "__iter_any",
                    "all" => "__iter_all",
                    "find" => "__iter_find",
                    _ => unreachable!(),
                };
                let fid = self.mono.instantiate_fn(
                    PRELUDE_MOD,
                    helper,
                    vec![recv_ty.clone(), f_ty],
                    span,
                )?;
                let ret_ty = self.mono.fn_sigs[fid].ret_ty.clone();
                Ok(Some(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(fid),
                        args: vec![HirArg::Value(recv_hir), HirArg::Value(f_hir)],
                    },
                    ty: ret_ty,
                    span,
                }))
            }
            "collect" => {
                expect_arity(0)?;
                let target_ty = if !type_args.is_empty() {
                    let resolved = self.mono.resolve_type_args(self.mod_id, type_args, self.subst)?;
                    if resolved.len() != 1 {
                        return Err(err("`collect` expects 1 target collection type argument", span));
                    }
                    resolved.into_iter().next().unwrap()
                } else if let Some(exp) = expected {
                    exp.clone()
                } else {
                    return Err(err(
                        "cannot infer target collection type for `.collect()`; specify e.g. `.collect[List[i64]]()` or annotate the binding",
                        span,
                    ));
                };
                let Ty::Struct(sid) = target_ty else {
                    return Err(err("`collect` target must be `List`, `Set`, `Map`, or `String`", span));
                };
                let (m, name, targs) = self.mono.struct_origin[sid].clone();
                if m != PRELUDE_MOD {
                    return Err(err("`collect` target must be `List`, `Set`, `Map`, or `String`", span));
                }
                let fid = match name.as_str() {
                    "List" => self.mono.instantiate_fn(
                        PRELUDE_MOD,
                        "__iter_collect_list",
                        vec![recv_ty.clone(), targs[0].clone()],
                        span,
                    )?,
                    "Set" => self.mono.instantiate_fn(
                        PRELUDE_MOD,
                        "__iter_collect_set",
                        vec![recv_ty.clone(), targs[0].clone()],
                        span,
                    )?,
                    "Map" => self.mono.instantiate_fn(
                        PRELUDE_MOD,
                        "__iter_collect_map",
                        vec![recv_ty.clone(), targs[0].clone(), targs[1].clone()],
                        span,
                    )?,
                    "String" => self.mono.instantiate_fn(
                        PRELUDE_MOD,
                        "__iter_collect_string",
                        vec![recv_ty.clone()],
                        span,
                    )?,
                    _ => {
                        return Err(err(
                            format!("`collect` does not support target type `{name}`"),
                            span,
                        ));
                    }
                };
                let ret_ty = self.mono.fn_sigs[fid].ret_ty.clone();
                Ok(Some(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(fid),
                        args: vec![HirArg::Value(recv_hir)],
                    },
                    ty: ret_ty,
                    span,
                }))
            }
            _ => Ok(None),
        }
    }

    fn check_iter_closure(
        &mut self,
        expr: &Expr,
        param_tys: &[Ty],
        ret_ty: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if let ks_syntax::ExprKind::Closure {
            captures,
            params,
            ret_ty: ret_ast,
            body,
        } = &expr.kind
        {
            if params.iter().any(|p| p.is_inout) {
                return Err(err(
                    "iterator adapter closure cannot have `inout` parameters",
                    span,
                ));
            }
            let exp = Ty::FnSig {
                params: param_tys.to_vec(),
                ret: Box::new(ret_ty.cloned().unwrap_or(Ty::Unit)),
            };
            // If ret_ty is None (e.g. `map`), don't force `Unit` return type!
            if ret_ty.is_none() {
                return self.check_closure_with_param_hints(
                    captures,
                    params,
                    ret_ast.as_ref(),
                    body,
                    param_tys,
                    None,
                    span,
                );
            }
            return self.check_closure(captures, params, ret_ast.as_ref(), body, Some(&exp), span);
        }
        let e = self.check_expr(expr, None)?;
        let e = self.consume_if_non_copy(e)?;
        let exp = Ty::FnSig {
            params: param_tys.to_vec(),
            ret: Box::new(ret_ty.cloned().unwrap_or_else(|| {
                self.callable_ret_ty(&e.ty, span).unwrap_or(Ty::Unit)
            })),
        };
        self.verify_callable_matches(&e.ty, &exp, span)?;
        Ok(e)
    }

    fn callable_ret_ty(&self, ty: &Ty, span: Span) -> Result<Ty, SemaError> {
        match ty {
            Ty::Closure(cid) => Ok(self.mono.closures[*cid].ret_ty.clone()),
            Ty::FnItem(fid) => Ok(self.mono.fn_sigs[*fid].ret_ty.clone()),
            Ty::BoxedFn { ret, .. } => Ok((**ret).clone()),
            _ => Err(err(
                format!(
                    "expected callable, found `{}`",
                    ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            )),
        }
    }
}
