use std::collections::HashMap;

use ks_syntax::{CallArg, Expr, ExprKind, FnDef, GenericParam, Span, TypeArg, TypeExpr, TypeExprKind};

use crate::hir::*;

use super::Prechecked;
use crate::check::modules::{is_visible, TargetKey, PRELUDE_MOD};
use crate::check::mono::{MonoBody, MonoContext, MonoTask};
use crate::check::places::place_ret_ty;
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
        if type_args.len() != def.generics.len() {
            return Err(err(
                format!("function `{name}` expects {} type argument(s), got {}", def.generics.len(), type_args.len()),
                span,
            ));
        }
        self.check_trait_bounds(mod_id, &def.generics, &type_args, span)?;
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        self.check_assoc_bounds(mod_id, &def.generics, &subst, span)?;
        let mut params = Vec::with_capacity(def.params.len());
        for (i, p) in def.params.iter().enumerate() {
            let ty = if let Some((_, ov)) = param_overrides.iter().find(|(idx, _)| *idx == i) {
                ov.clone()
            } else {
                let ty = self.resolve_type(mod_id, &p.ty, &subst);
                self.at_declaration(mod_id, span, ty)?
            };
            params.push((p.conv, ty));
        }
        let ret_ty = match &def.ret_ty {
            Some(t) => {
                let ty = self.resolve_ret_type(mod_id, t, &subst);
                self.at_declaration(mod_id, span, ty)?
            }
            None => Ty::Unit,
        };
        if mod_id != PRELUDE_MOD && !self.ty_is_returnable(&ret_ty) {
            return Err(err(
                format!(
                    "`{}` is second-class and cannot be returned from function `{name}`",
                    ret_ty.display(&self.structs, &self.enums)
                ),
                def.span,
            ));
        }
        let ret_ty = place_ret_ty(ret_ty, def.ret_place);
        let base = self.mod_prefixed_name(mod_id, name);
        let mangled_name = self.mangle_name(&base, &cache_args);
        let fn_id = self.fn_sigs.len();
        self.note_noinline(mod_id, name, fn_id);
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.queue(MonoTask {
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

    /// Instantiates an inherent method with a type for each `fn(...) -> ...` parameter, or a value
    /// (`Ty::Comptime`) for each `comptime` parameter.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::check) fn instantiate_inherent_method_with_overrides(
        &mut self,
        from_mod: usize,
        target_key: &TargetKey,
        target_ty: &Ty,
        target_args: Vec<Ty>,
        method_name: &str,
        method_args: Vec<Ty>,
        param_overrides: Vec<(usize, Ty)>,
        span: Span,
    ) -> Result<Option<(usize, bool)>, SemaError> {
        let Some((impl_mod, imp, m)) = self.inherent_method(from_mod, target_key, method_name) else {
            return Ok(None);
        };
        if !is_visible(from_mod, impl_mod, m.is_pub) {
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
        all_args.extend(method_args.iter().cloned());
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
        self.check_trait_bounds(impl_mod, &m.def.generics, &method_args, span)?;
        subst.extend(m.def.generics.iter().map(|g| g.name.clone()).zip(method_args));
        self.check_assoc_bounds(impl_mod, &imp.generics, &subst, span)?;
        self.check_assoc_bounds(impl_mod, &m.def.generics, &subst, span)?;
        for (i, ty) in &param_overrides {
            if m.def.params[*i].conv == ks_syntax::ParamConv::Comptime {
                subst.insert(m.def.params[*i].name.clone(), ty.clone());
            }
        }
        let mut params = Vec::with_capacity(m.def.params.len());
        for (i, p) in m.def.params.iter().enumerate() {
            if p.conv == ks_syntax::ParamConv::Comptime {
                continue;
            }
            let ty = if let Some((_, ov)) = param_overrides.iter().find(|(idx, _)| *idx == i) {
                ov.clone()
            } else {
                let ty = self.resolve_type(impl_mod, &p.ty, &subst);
                self.at_declaration(impl_mod, span, ty)?
            };
            params.push((p.conv, ty));
        }
        let ret_ty = match &m.def.ret_ty {
            Some(t) => {
                let ty = self.resolve_ret_type(impl_mod, t, &subst);
                self.at_declaration(impl_mod, span, ty)?
            }
            None => Ty::Unit,
        };
        if impl_mod != PRELUDE_MOD && !self.ty_is_returnable(&ret_ty) {
            return Err(err(
                format!(
                    "`{}` is second-class and cannot be returned from method `{method_name}`",
                    ret_ty.display(&self.structs, &self.enums)
                ),
                m.def.span,
            ));
        }
        let ret_ty = place_ret_ty(ret_ty, m.def.ret_place);
        let mangled_name = self.mangle_name(&inst_key_name, &all_args);
        let fn_id = self.fn_sigs.len();
        if m.def.is_unsafe {
            self.unsafe_methods.insert(fn_id);
        }
        self.note_std_method(fn_id, impl_mod, target_ty, method_name);
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.queue(MonoTask {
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
        def_subst: &mut HashMap<String, Ty>,
        args: &[CallArg],
        param_offset: usize,
    ) -> Result<(Vec<(usize, Ty)>, Prechecked), SemaError> {
        let mut overrides = Vec::new();
        let mut prechecked = Prechecked::new();
        let moved = self.moved.clone();
        for (arg_i, p) in def.params[param_offset..].iter().enumerate() {
            let TypeExprKind::Fn { params, ret, .. } = &p.ty.kind else {
                continue;
            };
            let Some(arg) = args.get(arg_i) else {
                continue;
            };
            let checked = self.check_callable_arg(def_mod, params, ret, &arg.expr, def_subst)?;
            let checked = self.consume_if_non_copy(checked)?;
            self.infer_from_callable(&def.generics, params, ret, &checked.ty, def_subst);
            match self.mono.resolve_type(def_mod, &p.ty, def_subst) {
                Ok(expected) => self.verify_callable_matches(&checked.ty, &expected, arg.span)?,
                Err(e) if e.code == "E0005" && def.generics.iter().all(|g| def_subst.contains_key(&g.name)) => {
                    return self.mono.at_declaration(def_mod, arg.span, Err(e));
                }
                // A type parameter still unknown here is reported by the caller.
                Err(_) => {}
            }
            overrides.push((param_offset + arg_i, checked.ty.clone()));
            let news = (0..moved.len()).filter(|&id| self.moved[id] && !moved[id]).collect();
            prechecked.insert(arg_i, (checked, news));
        }
        // The arguments in front run before they take anything.
        self.moved[..moved.len()].copy_from_slice(&moved);
        Ok((overrides, prechecked))
    }

    /// Checks an argument for a parameter `fn(params) -> ret`. A closure takes the types it does not
    /// write from there, as far as `subst` knows them.
    pub(in crate::check) fn check_callable_arg(
        &mut self,
        def_mod: usize,
        params: &[TypeExpr],
        ret: &TypeExpr,
        arg: &Expr,
        subst: &HashMap<String, Ty>,
    ) -> Result<HirExpr, SemaError> {
        let hints: Result<Vec<Ty>, _> = params.iter().map(|p| self.mono.resolve_type(def_mod, p, subst)).collect();
        let ret = self.mono.resolve_type(def_mod, ret, subst).ok();
        match (hints, ret, &arg.kind) {
            (Ok(params), Some(ret), _) => {
                self.check_expr(arg, Some(&Ty::FnSig { params, ret: Box::new(ret) }))
            }
            (Ok(hints), None, ExprKind::Closure { captures, params, ret_ty, body }) => self
                .check_closure_with_param_hints(captures, params, ret_ty.as_ref(), body, &hints, None, arg.span),
            _ => self.check_expr(arg, None),
        }
    }

    /// Adds to `known` the type parameters that a callable of type `actual`, passed for
    /// `fn(params) -> ret`, settles.
    pub(in crate::check) fn infer_from_callable(
        &self,
        generics: &[GenericParam],
        params: &[TypeExpr],
        ret: &TypeExpr,
        actual: &Ty,
        known: &mut HashMap<String, Ty>,
    ) {
        let (act_params, act_ret) = match actual {
            Ty::Closure(id) => {
                let c = &self.mono.closures[*id];
                (c.params.clone(), c.ret_ty.clone())
            }
            Ty::FnItem(id) => {
                let sig = &self.mono.fn_sigs[*id];
                (sig.params.iter().map(|(_, ty)| ty.clone()).collect(), sig.ret_ty.clone())
            }
            Ty::BoxedFn { params, ret, .. } | Ty::FnSig { params, ret } => (params.clone(), (**ret).clone()),
            _ => return,
        };
        let names: Vec<String> = generics.iter().map(|g| g.name.clone()).collect();
        for (pat, ty) in params.iter().zip(&act_params).chain([(ret, &act_ret)]) {
            self.mono.unify_type_expr(pat, ty, &names, known);
        }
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
            Ty::BoxedFn { params, ret, .. } => (params.clone(), (**ret).clone()),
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
        let iter_trait = self.mono.lang_key(LangItem::Iter);
        if !self.mono.implements_trait(&iter_trait, recv_ty) {
            return Ok(None);
        }
        if !is_iter_method(method) {
            return Ok(None);
        }
        let item_ty = self.mono.resolve_assoc_type(PRELUDE_MOD, recv_ty, "Item", span)?;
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
                let sid = self.mono.lang_struct(
                    LangItem::MapAdapter,
                    vec![recv_ty.clone(), f_ty, out_ty],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![recv_hir, f_hir],
                        order: Vec::new(),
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
                let sid = self.mono.lang_struct(
                    LangItem::FilterAdapter,
                    vec![recv_ty.clone(), f_ty],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![recv_hir, f_hir],
                        order: Vec::new(),
                    },
                    ty: Ty::Struct(sid),
                    span,
                }))
            }
            "enumerate" => {
                expect_arity(0)?;
                let sid = self.mono.lang_struct(
                    LangItem::EnumerateAdapter,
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
                        order: Vec::new(),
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
                let sid = self.mono.lang_struct(
                    LangItem::ZipAdapter,
                    vec![recv_ty.clone(), other_ty],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![recv_hir, other],
                        order: Vec::new(),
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
                let sid = self.mono.lang_struct(
                    LangItem::TakeAdapter,
                    vec![recv_ty.clone()],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![recv_hir, n],
                        order: Vec::new(),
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
                let sid = self.mono.lang_struct(
                    LangItem::SkipAdapter,
                    vec![recv_ty.clone()],
                    span,
                )?;
                Ok(Some(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: sid,
                        fields: vec![recv_hir, n],
                        order: Vec::new(),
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
                let other_item = self.mono.resolve_assoc_type(PRELUDE_MOD, &other_ty, "Item", args[0].span)?;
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
                let sid = self.mono.lang_struct(
                    LangItem::ChainAdapter,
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
                        order: Vec::new(),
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
                if let Some(elem) = self.mono.lent_part(&item_ty) {
                    let elem = elem.display(&self.mono.structs, &self.mono.enums);
                    let mut e = err(format!("`.collect()` needs elements it can own, but this iterator only borrows each `{elem}`"), span);
                    e.code = "E0011";
                    e.hint = Some("copy them first with `.map(fn(x) => x.clone())`, or take them out of the container with `.into_iter()`".into());
                    return Err(e);
                }
                let Ty::Struct(sid) = target_ty else {
                    return Err(err("`collect` target must be `List`, `Set`, `Map`, or `String`", span));
                };
                let (_, name, targs) = self.mono.struct_origin[sid].clone();
                let fid = match self.mono.structs[sid].lang {
                    Some(LangItem::List) => self.mono.instantiate_fn(
                        PRELUDE_MOD,
                        "__iter_collect_list",
                        vec![recv_ty.clone(), targs[0].clone()],
                        span,
                    )?,
                    Some(LangItem::Set) => self.mono.instantiate_fn(
                        PRELUDE_MOD,
                        "__iter_collect_set",
                        vec![recv_ty.clone(), targs[0].clone()],
                        span,
                    )?,
                    Some(LangItem::Map) => self.mono.instantiate_fn(
                        PRELUDE_MOD,
                        "__iter_collect_map",
                        vec![recv_ty.clone(), targs[0].clone(), targs[1].clone()],
                        span,
                    )?,
                    Some(LangItem::String) => self.mono.instantiate_fn(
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

    /// The error for an `Iter` method on a type that is no iterator, but could be: it has an
    /// `.iter()`, or an `impl Iter` whose bounds do not hold.
    pub(super) fn not_an_iterator(&mut self, ty: &Ty, method: &str, span: Span) -> Option<SemaError> {
        if !is_iter_method(method) {
            return None;
        }
        let trait_key = self.mono.lang_key(LangItem::Iter);
        let name = ty.display(&self.mono.structs, &self.mono.enums);
        let unmet = self.mono.unmet_impl_bound(&trait_key, ty);
        let hint = match &unmet {
            Some((arg, bound)) => {
                let arg = arg.display(&self.mono.structs, &self.mono.enums);
                format!("its `impl Iter` needs `{arg}: {bound}`: implement `{bound}` for `{arg}`, or drop the bound")
            }
            None if self.has_iter_method(ty) => format!("call `.iter()` first: `.iter().{method}(...)`"),
            None => return None,
        };
        let mut e = err(format!("type `{name}` does not implement trait `Iter` (required by `.{method}()`)"), span);
        e.hint = Some(hint);
        Some(e)
    }

    fn has_iter_method(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Slice(_) | Ty::SliceMut(_))
            || matches!(ty, Ty::Struct(id) if self.mono.struct_origin[*id].0 == PRELUDE_MOD
                && matches!(self.mono.struct_origin[*id].1.as_str(), "List" | "Deque" | "Map" | "Set" | "Bytes" | "String"))
    }

    fn check_iter_closure(
        &mut self,
        expr: &Expr,
        param_tys: &[Ty],
        ret_ty: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        // A parameter borrows anyway, so a lent element is passed as what it is.
        let param_tys: Vec<Ty> = (param_tys.iter())
            .map(|t| match t {
                Ty::CapturePtr { ty, .. } => (**ty).clone(),
                _ => t.clone(),
            })
            .collect();
        let param_tys = param_tys.as_slice();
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
            if params.len() != param_tys.len() {
                let mut e = err(format!("callable signature mismatch: this closure has {} parameter(s), but gets {}", params.len(), param_tys.len()), span);
                e.code = "E0006";
                e.hint = None;
                return Err(e);
            }
            for (p, want) in params.iter().zip(param_tys) {
                let Some(t) = &p.ty else { continue };
                let (found, want) = (self.mono.resolve_type(self.mod_id, t, self.subst)?, self.mono.written_ty(want));
                if found != want {
                    let shown = |t: &Ty| t.display(&self.mono.structs, &self.mono.enums);
                    let (found, want) = (shown(&found), shown(&want));
                    let mut e = err(format!("type mismatch: closure parameter `{}` gets a `{want}`, not a `{found}`", p.name), p.span);
                    e.code = "E0006";
                    e.hint = Some(format!("write `{}: {want}`, or leave the type out", p.name));
                    return Err(e);
                }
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
            let e = self.check_closure(captures, params, ret_ast.as_ref(), body, Some(&exp), span)?;
            self.verify_callable_matches(&e.ty, &exp, span)?;
            return Ok(e);
        }
        let e = self.check_expr(expr, None)?;
        let e = self.consume_if_non_copy(e)?;
        let exp = Ty::FnSig {
            params: param_tys.to_vec(),
            ret: Box::new(ret_ty.cloned().unwrap_or_else(|| {
                self.callable_ret_ty(&e.ty, span).unwrap_or(Ty::Unit)
            })),
        };
        self.verify_callable_matches(&e.ty, &exp, span).map_err(|mut e| {
            if param_tys.iter().any(|t| self.mono.lent_part(t).is_some()) {
                e.hint = Some("a part of this tuple stays in its container; pass a closure that hands over the parts, as in `fn(p) => f(p.0, p.1)`".into());
            }
            e
        })?;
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

fn is_iter_method(method: &str) -> bool {
    ITER_METHODS.contains(&method)
}

/// What the compiler gives every `Iter`.
pub(in crate::check) const ITER_METHODS: &[&str] = &[
    "map", "filter", "enumerate", "zip", "take", "skip", "chain", "fold", "sum", "count", "any", "all", "find", "collect",
];
