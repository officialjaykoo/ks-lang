use std::collections::HashMap;

use ks_syntax::{CallArg, Expr, FieldInit, Span, TypeArg};

use crate::hir::*;

use super::arg_names::names_of_args;
use super::modules::{ResolvedTypeTarget, TargetKey, PRELUDE_MOD};
use super::methods::{check_no_inout, type_args_in_order};
use super::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_unit_enum_variant(
        &mut self,
        enum_mod: usize,
        ename: &str,
        type_args: &[TypeArg],
        vidx: usize,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let (_, edef) = self.mono.enum_defs[&(enum_mod, ename.to_string())];
        let vname = edef.variants[vidx].name.clone();
        if !edef.variants[vidx].fields.is_empty() {
            return Err(err(
                format!("enum variant `{ename}.{vname}` requires field arguments"),
                span,
            ));
        }
        let resolved_args = if !type_args.is_empty() {
            self.mono.resolve_type_args(self.mod_id, type_args, self.subst)?
        } else if edef.generics.is_empty() {
            Vec::new()
        } else if let Some(Ty::Enum(exp_eid)) = expected
            && self.mono.enum_origin[*exp_eid].0 == enum_mod
            && self.mono.enum_origin[*exp_eid].1 == ename
        {
            self.mono.enum_origin[*exp_eid].2.clone()
        } else {
            return Err(err(
                format!(
                    "cannot infer type arguments for `{ename}.{vname}`; specify them explicitly (e.g. `{ename}[T].{vname}`)"
                ),
                span,
            ));
        };
        let eid = self
            .mono
            .instantiate_enum(enum_mod, ename, resolved_args, span)?;
        Ok(HirExpr {
            kind: HirExprKind::EnumLit {
                enum_id: eid,
                variant_idx: vidx,
                fields: Vec::new(),
                order: Vec::new(),
            },
            ty: Ty::Enum(eid),
            span,
        })
    }

    pub(super) fn check_struct_lit(
        &mut self,
        qualifier: Option<&str>,
        name: &str,
        type_args: &[TypeArg],
        fields: &[FieldInit],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if let Some(ResolvedTypeTarget::Struct(smod, sname)) =
            self.type_in_expr(qualifier, name, span)?
        {
            let (_, tdef) = self.mono.type_defs[&(smod, sname.clone())];
            let resolved_args = if !type_args.is_empty() {
                self.mono.resolve_type_args(self.mod_id, type_args, self.subst)?
            } else if tdef.generics.is_empty() {
                Vec::new()
            } else {
                let gnames: Vec<String> = tdef.generics.iter().map(|g| g.name.clone()).collect();
                let mut inferred = HashMap::new();
                if let Some(Ty::Struct(exp_sid)) = expected
                    && self.mono.struct_origin[*exp_sid].0 == smod
                    && self.mono.struct_origin[*exp_sid].1 == sname
                {
                    for (gp, ty) in gnames.iter().zip(self.mono.struct_origin[*exp_sid].2.iter()) {
                        inferred.insert(gp.clone(), ty.clone());
                    }
                }
                for f in fields {
                    if let Some(fdef) = tdef.fields.iter().find(|fd| fd.name == f.name) {
                        let fty = self.peek_expr_type(&f.value)?;
                        self.mono
                            .unify_type_expr(&fdef.ty, &fty, &gnames, &mut inferred);
                    }
                }
                let mut out = Vec::with_capacity(gnames.len());
                for gp in &gnames {
                    let ty = inferred.remove(gp).ok_or_else(|| {
                        err(
                            format!(
                                "cannot infer type parameter `{gp}` for `{sname}`; specify it explicitly"
                            ),
                            span,
                        )
                    })?;
                    out.push(ty);
                }
                out
            };
            let sid = self
                .mono
                .instantiate_struct(smod, &sname, resolved_args, span)?;
            for f in fields {
                self.check_field_visible(sid, &f.name, f.span)?;
            }
            self.check_can_create(sid, span)?;
            let expected_fields = self.mono.structs[sid].fields.clone();
            let (ordered, order) = self.check_named_fields(&sname, &expected_fields, fields, span)?;
            return Ok(HirExpr {
                kind: HirExprKind::StructLit {
                    struct_id: sid,
                    fields: ordered,
                    order,
                },
                ty: Ty::Struct(sid),
                span,
            });
        }
        if qualifier.is_none()
            && let Some(ename) = self
                .mono
                .user_variant_owner
                .get(&(self.mod_id, name.to_string()))
        {
            let insert_span = Span {
                start: span.start,
                end: span.start,
            };
            return Err(super::err_with_fix(
                format!("enum variant `{name}` must be qualified as `{ename}.{name}`"),
                span,
                ks_syntax::Fix::single(
                    format!("qualify variant as `{ename}.{name}`"),
                    ks_syntax::Applicability::MachineApplicable,
                    insert_span,
                    format!("{ename}."),
                ),
            ));
        }
        if qualifier.is_none() && self.names_function(name) {
            let given = fields.iter().map(|f| (f.name.as_str(), f.span.start, f.value_at)).collect::<Vec<_>>();
            let params = self.params_of_fn(None, name, span);
            return Err(names_of_args(name, &given, fields.len(), params.as_deref(), fields[0].span));
        }
        Err(err(format!("unknown struct `{name}`"), span))
    }

    pub(super) fn check_enum_variant_ctor(
        &mut self,
        enum_mod: usize,
        ename: &str,
        type_args: &[TypeArg],
        vidx: usize,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        check_no_inout(args)?;
        let (_, edef) = self.mono.enum_defs[&(enum_mod, ename.to_string())];
        let vdef = &edef.variants[vidx];
        let resolved_args = if !type_args.is_empty() {
            self.mono.resolve_type_args(self.mod_id, type_args, self.subst)?
        } else if edef.generics.is_empty() {
            Vec::new()
        } else {
            let gnames: Vec<String> = edef.generics.iter().map(|g| g.name.clone()).collect();
            let mut inferred = HashMap::new();
            if let Some(Ty::Enum(exp_eid)) = expected
                && self.mono.enum_origin[*exp_eid].0 == enum_mod
                && self.mono.enum_origin[*exp_eid].1 == ename
            {
                for (gp, ty) in gnames.iter().zip(self.mono.enum_origin[*exp_eid].2.iter()) {
                    inferred.insert(gp.clone(), ty.clone());
                }
            }
            for (pos, arg) in args.iter().enumerate() {
                let fdef = if let Some(fname) = &arg.name {
                    vdef.fields.iter().find(|f| &f.name == fname)
                } else {
                    vdef.fields.get(pos)
                };
                if let Some(fdef) = fdef {
                    let hint = self.mono.resolve_type(enum_mod, &fdef.ty, &inferred).ok();
                    let aty = self.peek_expr_type_with_hint(&arg.expr, hint.as_ref())?;
                    self.mono
                        .unify_type_expr(&fdef.ty, &aty, &gnames, &mut inferred);
                }
            }
            let mut out = Vec::with_capacity(gnames.len());
            for gp in &gnames {
                let ty = inferred.remove(gp).ok_or_else(|| {
                    err(
                        format!(
                            "cannot infer type parameter `{gp}` for `{ename}.{}`; specify it explicitly",
                            vdef.name
                        ),
                        span,
                    )
                })?;
                out.push(ty);
            }
            out
        };
        let eid = self
            .mono
            .instantiate_enum(enum_mod, ename, resolved_args, span)?;
        self.check_variant_call(eid, vidx, args, span)
    }

    /// The first of the fields in `names` that this module cannot use: one without `pub` of a type of
    /// another module. All those of std are private: they hold addresses and lengths that its `unsafe`
    /// code trusts.
    fn hidden_field(&self, sid: usize, mut has_name: impl FnMut(&str) -> bool) -> Option<&'a ks_syntax::FieldDef> {
        let (owner, name, _) = &self.mono.struct_origin[sid];
        if matches!(self.mod_id, PRELUDE_MOD) || self.mod_id == *owner {
            return None;
        }
        let (_, def) = self.mono.type_defs.get(&(*owner, name.clone()))?;
        def.fields.iter().find(|f| !f.is_pub && has_name(&f.name))
    }

    /// `x.field`, and `field` in a literal or a pattern, need a field that this module can use.
    pub(super) fn check_field_visible(&self, sid: usize, field: &str, span: Span) -> Result<(), SemaError> {
        if self.hidden_field(sid, |name| name == field).is_none() {
            return Ok(());
        }
        let (owner, name, _) = &self.mono.struct_origin[sid];
        if *owner == PRELUDE_MOD {
            let mut e = err(format!("field `{field}` of the std type `{name}` is private"), span);
            e.hint = Some(format!("create and use `{name}` only through its functions and methods"));
            return Err(e);
        }
        let module = &self.mono.mod_scopes[*owner].name;
        let mut e = err(format!("field `{field}` of `{name}` in module `{module}` is private"), span);
        e.hint = Some(format!("write `pub {field}: ...` in the declaration of `{name}`, or use a method of `{name}`"));
        Err(e)
    }

    /// `P(x: 1)` gives every field a value, so all of them must be ones that this module can use.
    fn check_can_create(&self, sid: usize, span: Span) -> Result<(), SemaError> {
        let Some(hidden) = self.hidden_field(sid, |_| true) else {
            return Ok(());
        };
        let (owner, name, _) = &self.mono.struct_origin[sid];
        if *owner == PRELUDE_MOD {
            let mut e = err(format!("field `{}` of the std type `{name}` is private", hidden.name), span);
            e.hint = Some(format!("create and use `{name}` only through its functions and methods"));
            return Err(e);
        }
        let module = &self.mono.mod_scopes[*owner].name;
        let mut e = err(format!("`{name}` in module `{module}` cannot be created here: its field `{}` is private", hidden.name), span);
        e.hint = Some(format!("call a function of `{module}` that returns a `{name}`, or write `pub` in front of the fields of `{name}`"));
        Err(e)
    }

    pub(super) fn check_named_fields(
        &mut self,
        owner: &str,
        expected_fields: &[(String, Ty)],
        inits: &[FieldInit],
        span: Span,
    ) -> Result<(Vec<HirExpr>, FieldOrder), SemaError> {
        if inits.len() != expected_fields.len() {
            return Err(err(
                format!(
                    "`{owner}` expects {} fields, got {}",
                    expected_fields.len(),
                    inits.len()
                ),
                span,
            ));
        }
        let mut ordered: Vec<Option<HirExpr>> = vec![None; expected_fields.len()];
        let mut order = Vec::with_capacity(inits.len());
        for f in inits {
            let (idx, (_, fty)) = expected_fields
                .iter()
                .enumerate()
                .find(|(_, (n, _))| n == &f.name)
                .ok_or_else(|| err(format!("no field `{}` on `{owner}`", f.name), f.span))?;
            if ordered[idx].is_some() {
                return Err(err(format!("duplicate field `{}`", f.name), f.span));
            }
            let val = self.check_expr(&f.value, Some(fty))?;
            let val = self.consume_if_non_copy(val)?;
            if &val.ty != fty {
                return Err(err(
                    format!(
                        "field `{}` expects `{}`, found `{}`",
                        f.name,
                        fty.display(&self.mono.structs, &self.mono.enums),
                        val.ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    f.value.span,
                ));
            }
            ordered[idx] = Some(val);
            order.push(idx);
        }
        Ok((ordered.into_iter().map(Option::unwrap).collect(), order))
    }

    pub(super) fn check_variant_call(
        &mut self,
        eid: usize,
        vidx: usize,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let (vname, vfields) = {
            let vdef = &self.mono.enums[eid].variants[vidx];
            (vdef.name.clone(), vdef.fields.clone())
        };
        if args.len() != vfields.len() {
            return Err(err(
                format!(
                    "variant `{vname}` expects {} arguments, got {}",
                    vfields.len(),
                    args.len()
                ),
                span,
            ));
        }
        if let Some(bare) = args.iter().find(|a| a.name.is_none()).filter(|_| args.iter().any(|a| a.name.is_some())) {
            let mut e = err(format!("some values of variant `{vname}` have a name and some have none"), bare.span);
            e.code = "E0009";
            let names: Vec<_> = vfields.iter().map(|(n, _)| format!("{n}: ..")).collect();
            e.hint = Some(format!("name all of them, `{vname}({})`, or none", names.join(", ")));
            return Err(e);
        }
        let mut ordered: Vec<Option<HirExpr>> = vec![None; vfields.len()];
        let mut order = Vec::with_capacity(args.len());
        for (pos, arg) in args.iter().enumerate() {
            let (idx, fty) = if let Some(name) = &arg.name {
                let (i, (_, t)) = vfields
                    .iter()
                    .enumerate()
                    .find(|(_, (n, _))| n == name)
                    .ok_or_else(|| {
                        err(format!("no field `{name}` on variant `{vname}`"), arg.span)
                    })?;
                (i, t.clone())
            } else {
                (pos, vfields[pos].1.clone())
            };
            if ordered[idx].is_some() {
                return Err(err(format!("duplicate field `{}`", vfields[idx].0), arg.span));
            }
            let val = self.check_expr(&arg.expr, Some(&fty))?;
            let val = self.consume_if_non_copy(val)?;
            if val.ty != fty {
                return Err(err(
                    format!(
                        "variant field type mismatch: expected `{}`, found `{}`",
                        fty.display(&self.mono.structs, &self.mono.enums),
                        val.ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    arg.span,
                ));
            }
            ordered[idx] = Some(val);
            order.push(idx);
        }
        Ok(HirExpr {
            kind: HirExprKind::EnumLit {
                enum_id: eid,
                variant_idx: vidx,
                fields: ordered.into_iter().map(Option::unwrap).collect(),
                order,
            },
            ty: Ty::Enum(eid),
            span,
        })
    }

    pub(super) fn check_tuple_lit(
        &mut self,
        elems: &[Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let exp_elems = match expected {
            Some(Ty::Tuple(es)) if es.len() == elems.len() => Some(es.as_slice()),
            _ => None,
        };
        let mut hir_elems = Vec::with_capacity(elems.len());
        let mut tys = Vec::with_capacity(elems.len());
        for (i, e) in elems.iter().enumerate() {
            let he = self.check_expr(e, exp_elems.map(|es| &es[i]))?;
            let he = self.consume_if_non_copy(he)?;
            tys.push(he.ty.clone());
            hir_elems.push(he);
        }
        Ok(HirExpr {
            kind: HirExprKind::TupleLit(hir_elems),
            ty: Ty::Tuple(tys),
            span,
        })
    }

    pub(super) fn check_array_lit(
        &mut self,
        elems: &[Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if elems.is_empty() {
            return Err(err("empty array literals are not supported", span));
        }
        let exp_elem = match expected {
            Some(Ty::Array { elem, .. }) => Some(elem.as_ref()),
            _ => None,
        };
        let mut hir_elems = Vec::with_capacity(elems.len());
        let first = self.check_expr(&elems[0], exp_elem)?;
        let first = self.consume_if_non_copy(first)?;
        let elem_ty = first.ty.clone();
        hir_elems.push(first);
        for e in &elems[1..] {
            let he = self.check_expr(e, Some(&elem_ty))?;
            let he = self.consume_if_non_copy(he)?;
            if he.ty != elem_ty {
                return Err(err(
                    format!(
                        "array element mismatch: expected `{}`, found `{}`",
                        elem_ty.display(&self.mono.structs, &self.mono.enums),
                        he.ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    e.span,
                ));
            }
            hir_elems.push(he);
        }
        let len = hir_elems.len();
        Ok(HirExpr {
            kind: HirExprKind::ArrayLit(hir_elems),
            ty: Ty::Array {
                elem: Box::new(elem_ty),
                len,
            },
            span,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_check_assoc_fn(
        &mut self,
        tmod: usize,
        tname: &str,
        type_args: &[TypeArg],
        method: &str,
        given_args: &[TypeArg],
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Option<HirExpr>, SemaError> {
        let tk = TargetKey::Named(tmod, tname.to_string());
        let Some((impl_mod, imp, m)) = self.mono.inherent_method(self.mod_id, &tk, method) else {
            return Ok(None);
        };
        if m.def.params.first().is_some_and(|p| p.is_self) {
            return Ok(None);
        }
        self.check_makes_io(tmod, tname, method, span)?;
        if super::items::takes_fn_without_self(&m.def) {
            // Its declaration has an error.
            return Err(super::recover::reported());
        }
        let target_args = if !type_args.is_empty() {
            self.mono
                .resolve_type_args(self.mod_id, type_args, self.subst)?
        } else if imp.generics.is_empty() {
            Vec::new()
        } else {
            let inferred =
                self.infer_type_args(impl_mod, &imp.generics, HashMap::new(), &m.def.params, &m.def.ret_ty, args, expected)?;
            let find = |g: &ks_syntax::GenericParam| {
                inferred.get(&g.name).cloned().ok_or_else(|| {
                    let g = &g.name;
                    err(
                        format!("cannot infer type parameter `{g}` for `{tname}.{method}`; specify `{tname}[T].{method}(...)`"),
                        span,
                    )
                })
            };
            imp.generics.iter().map(find).collect::<Result<Vec<_>, _>>()?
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
        let method_args = if m.def.generics.is_empty() {
            Vec::new()
        } else {
            let mut known = HashMap::from([("Self".to_string(), target_ty.clone())]);
            known.extend(imp.generics.iter().map(|g| g.name.clone()).zip(target_args.iter().cloned()));
            let inferred = if given_args.is_empty() {
                self.infer_type_args(impl_mod, &m.def.generics, known, &m.def.params, &m.def.ret_ty, args, expected)?
            } else {
                let given = self.mono.resolve_type_args(self.mod_id, given_args, self.subst)?;
                let given = self.add_io_type_args(impl_mod, &m.def.generics, known, &m.def.params, args, given)?;
                if given.len() != m.def.generics.len() {
                    let (want, got) = (m.def.generics.len(), given.len());
                    return Err(err(format!("method `{method}` expects {want} type argument(s), got {got}"), span));
                }
                m.def.generics.iter().map(|g| g.name.clone()).zip(given).collect()
            };
            type_args_in_order(&m.def.generics, &inferred, method, &format!("{tname}.{method}"), span)?
        };
        let mut runtime_args = args.to_vec();
        let inst = if super::items::fn_has_comptime_param(&m.def) {
            let mut subst = HashMap::from([("Self".to_string(), target_ty.clone())]);
            subst.extend(imp.generics.iter().map(|g| g.name.clone()).zip(target_args.iter().cloned()));
            subst.extend(m.def.generics.iter().map(|g| g.name.clone()).zip(method_args.iter().cloned()));
            let (vals, rest) = self.method_comptime_args(impl_mod, &m.def, 0, args, &mut subst, span)?;
            runtime_args = rest;
            self.mono.instantiate_inherent_method_with_overrides(
                self.mod_id, &tk, &target_ty, target_args, method, method_args, vals, span,
            )?
        } else {
            self.mono.instantiate_inherent_method(
                self.mod_id, &tk, &target_ty, target_args, method, method_args, span,
            )?
        };
        let Some((fid, false)) = inst else {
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
            &runtime_args,
            span,
        )?))
    }
}
