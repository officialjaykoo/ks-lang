use std::collections::HashMap;

use ks_syntax::{CallArg, FieldInit, Span, TypeArg};

use crate::hir::*;

use super::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_unit_enum_variant(
        &mut self,
        ename: &str,
        type_args: &[TypeArg],
        vidx: usize,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let edef = self.mono.enum_defs[ename];
        let vname = edef.variants[vidx].name.clone();
        if !edef.variants[vidx].fields.is_empty() {
            return Err(err(
                format!("enum variant `{ename}.{vname}` requires field arguments"),
                span,
            ));
        }
        let resolved_args = if !type_args.is_empty() {
            self.mono.resolve_type_args(type_args, self.subst)?
        } else if edef.generics.is_empty() {
            Vec::new()
        } else if let Some(Ty::Enum(exp_eid)) = expected
            && self.mono.enum_origin[*exp_eid].0 == ename
        {
            self.mono.enum_origin[*exp_eid].1.clone()
        } else {
            return Err(err(
                format!(
                    "cannot infer type arguments for `{ename}.{vname}`; specify them explicitly (e.g. `{ename}[T].{vname}`)"
                ),
                span,
            ));
        };
        let eid = self.mono.instantiate_enum(ename, resolved_args, span)?;
        Ok(HirExpr {
            kind: HirExprKind::EnumLit {
                enum_id: eid,
                variant_idx: vidx,
                fields: Vec::new(),
            },
            ty: Ty::Enum(eid),
            span,
        })
    }

    pub(super) fn check_struct_lit(
        &mut self,
        name: &str,
        type_args: &[TypeArg],
        fields: &[FieldInit],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if let Some(&tdef) = self.mono.type_defs.get(name) {
            let resolved_args = if !type_args.is_empty() {
                self.mono.resolve_type_args(type_args, self.subst)?
            } else if tdef.generics.is_empty() {
                Vec::new()
            } else {
                let gnames: Vec<String> = tdef.generics.iter().map(|g| g.name.clone()).collect();
                let mut inferred = HashMap::new();
                if let Some(Ty::Struct(exp_sid)) = expected
                    && self.mono.struct_origin[*exp_sid].0 == name
                {
                    for (gp, ty) in gnames.iter().zip(self.mono.struct_origin[*exp_sid].1.iter()) {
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
                                "cannot infer type parameter `{gp}` for `{name}`; specify it explicitly"
                            ),
                            span,
                        )
                    })?;
                    out.push(ty);
                }
                out
            };
            let sid = self.mono.instantiate_struct(name, resolved_args, span)?;
            let expected_fields = self.mono.structs[sid].fields.clone();
            let ordered = self.check_named_fields(name, &expected_fields, fields, span)?;
            return Ok(HirExpr {
                kind: HirExprKind::StructLit {
                    struct_id: sid,
                    fields: ordered,
                },
                ty: Ty::Struct(sid),
                span,
            });
        }
        if let Some(ename) = self.mono.user_variant_owner.get(name) {
            return Err(err(
                format!("enum variant `{name}` must be qualified as `{ename}.{name}`"),
                span,
            ));
        }
        Err(err(format!("unknown struct `{name}`"), span))
    }

    pub(super) fn check_enum_variant_ctor(
        &mut self,
        ename: &str,
        type_args: &[TypeArg],
        vidx: usize,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let edef = self.mono.enum_defs[ename];
        let vdef = &edef.variants[vidx];
        let resolved_args = if !type_args.is_empty() {
            self.mono.resolve_type_args(type_args, self.subst)?
        } else if edef.generics.is_empty() {
            Vec::new()
        } else {
            let gnames: Vec<String> = edef.generics.iter().map(|g| g.name.clone()).collect();
            let mut inferred = HashMap::new();
            if let Some(Ty::Enum(exp_eid)) = expected
                && self.mono.enum_origin[*exp_eid].0 == ename
            {
                for (gp, ty) in gnames.iter().zip(self.mono.enum_origin[*exp_eid].1.iter()) {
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
                    let hint = self.mono.resolve_type(&fdef.ty, &inferred).ok();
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
        let eid = self.mono.instantiate_enum(ename, resolved_args, span)?;
        self.check_variant_call(eid, vidx, args, span)
    }

    pub(super) fn check_named_fields(
        &mut self,
        owner: &str,
        expected_fields: &[(String, Ty)],
        inits: &[FieldInit],
        span: Span,
    ) -> Result<Vec<HirExpr>, SemaError> {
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
        }
        Ok(ordered.into_iter().map(Option::unwrap).collect())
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
        let mut ordered: Vec<Option<HirExpr>> = vec![None; vfields.len()];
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
            let val = self.check_expr(&arg.expr, Some(&fty))?;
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
        }
        Ok(HirExpr {
            kind: HirExprKind::EnumLit {
                enum_id: eid,
                variant_idx: vidx,
                fields: ordered.into_iter().map(Option::unwrap).collect(),
            },
            ty: Ty::Enum(eid),
            span,
        })
    }
}
