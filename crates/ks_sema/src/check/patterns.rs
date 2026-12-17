use std::collections::HashMap;

use ks_syntax::{Expr, MatchArm, Pattern, PatternKind, Span};

use crate::hir::*;

use super::prelude::prelude_variant;
use super::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_match(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchArm],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if arms.is_empty() {
            return Err(err("`match` must have at least one arm", span));
        }
        let scr = self.check_expr(scrutinee, None)?;
        let scr_ty = scr.ty.clone();
        let saved_moved = self.moved.clone();
        let mut merged_moved = saved_moved.clone();

        let mut hir_arms = Vec::with_capacity(arms.len());
        let mut result_ty: Option<Ty> = expected.cloned();

        for arm in arms {
            self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
            self.scopes.push(HashMap::new());
            let hir_pat = self.check_pattern(&arm.pattern, &scr_ty)?;
            let body = self.check_expr(&arm.body, result_ty.as_ref())?;
            self.scopes.pop();

            if let Some(ref rt) = result_ty {
                if &body.ty != rt {
                    return Err(err(
                        format!(
                            "`match` arm type mismatch: expected `{}`, found `{}`",
                            rt.display(&self.mono.structs, &self.mono.enums),
                            body.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        arm.body.span,
                    ));
                }
            } else {
                result_ty = Some(body.ty.clone());
            }

            for i in 0..saved_moved.len() {
                merged_moved[i] |= self.moved[i];
            }
            hir_arms.push(HirMatchArm {
                pattern: hir_pat,
                body,
            });
        }

        self.moved[..saved_moved.len()].copy_from_slice(&merged_moved);
        check_exhaustiveness(&scr_ty, &hir_arms, &self.mono.enums, span)?;

        Ok(HirExpr {
            kind: HirExprKind::Match {
                scrutinee: Box::new(scr),
                arms: hir_arms,
            },
            ty: result_ty.unwrap_or(Ty::Unit),
            span,
        })
    }

    fn check_pattern(&mut self, pat: &Pattern, scr_ty: &Ty) -> Result<HirPattern, SemaError> {
        match &pat.kind {
            PatternKind::Wildcard => Ok(HirPattern::Wildcard),
            PatternKind::Ident(name) => {
                let id = self.add_local(name.clone(), scr_ty.clone(), false, false);
                Ok(HirPattern::Bind(id))
            }
            PatternKind::BoolLit(b) => {
                if *scr_ty != Ty::Bool {
                    return Err(err("bool pattern on non-`bool` scrutinee", pat.span));
                }
                Ok(HirPattern::BoolLit(*b))
            }
            PatternKind::IntLit(n) => {
                if !scr_ty.is_int() {
                    return Err(err("integer pattern on non-integer scrutinee", pat.span));
                }
                Ok(HirPattern::IntLit(*n))
            }
            PatternKind::CharLit(c) => {
                if *scr_ty != Ty::Char {
                    return Err(err("char pattern on non-`char` scrutinee", pat.span));
                }
                Ok(HirPattern::CharLit(*c as u32))
            }
            PatternKind::Tuple(pats) => {
                let Ty::Tuple(elem_tys) = scr_ty else {
                    return Err(err(
                        format!(
                            "tuple pattern on non-tuple type `{}`",
                            scr_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        pat.span,
                    ));
                };
                if pats.len() != elem_tys.len() {
                    return Err(err(
                        format!(
                            "tuple pattern has {} elements, expected {}",
                            pats.len(),
                            elem_tys.len()
                        ),
                        pat.span,
                    ));
                }
                let mut hir_pats = Vec::with_capacity(pats.len());
                for (p, ety) in pats.iter().zip(elem_tys.iter()) {
                    hir_pats.push(self.check_pattern(p, ety)?);
                }
                Ok(HirPattern::Tuple(hir_pats))
            }
            PatternKind::Variant {
                mod_name,
                enum_name,
                variant,
                bindings,
            } => {
                let Ty::Enum(eid) = *scr_ty else {
                    return Err(err(
                        format!(
                            "variant pattern `{variant}` on non-enum type `{}`",
                            scr_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        pat.span,
                    ));
                };
                let (orig_mod, orig_enum_name) = (
                    self.mono.enum_origin[eid].0,
                    self.mono.enum_origin[eid].1.clone(),
                );
                if let Some(mn) = mod_name {
                    let target_mod = self
                        .mono
                        .lookup_imported_mod(self.mod_id, mn)
                        .ok_or_else(|| err(format!("unknown module `{mn}`"), pat.span))?;
                    if target_mod != orig_mod {
                        return Err(err(
                            format!("pattern module `{mn}` does not match scrutinee enum `{orig_enum_name}`"),
                            pat.span,
                        ));
                    }
                }
                match enum_name {
                    Some(en) if en != &orig_enum_name => {
                        return Err(err(
                            format!(
                                "pattern enum `{en}` does not match scrutinee `{orig_enum_name}`"
                            ),
                            pat.span,
                        ));
                    }
                    None => {
                        let is_allowed_prelude = prelude_variant(variant)
                            .is_some_and(|(pe, _)| pe == orig_enum_name);
                        if !is_allowed_prelude {
                            return Err(err(
                                format!(
                                    "enum variant `{variant}` must be qualified as `{orig_enum_name}.{variant}`"
                                ),
                                pat.span,
                            ));
                        }
                    }
                    Some(_) => {}
                }
                let (vidx, fields) = {
                    let edef = &self.mono.enums[eid];
                    let (vi, vdef) = edef
                        .variants
                        .iter()
                        .enumerate()
                        .find(|(_, v)| v.name == *variant)
                        .ok_or_else(|| {
                            err(
                                format!("no variant `{variant}` on enum `{orig_enum_name}`"),
                                pat.span,
                            )
                        })?;
                    (vi, vdef.fields.clone())
                };
                if bindings.len() != fields.len() {
                    return Err(err(
                        format!(
                            "variant `{variant}` has {} fields, pattern has {}",
                            fields.len(),
                            bindings.len()
                        ),
                        pat.span,
                    ));
                }
                let mut hir_bindings = Vec::with_capacity(bindings.len());
                for (bname, (_, fty)) in bindings.iter().zip(fields.iter()) {
                    if bname == "_" {
                        hir_bindings.push(None);
                    } else {
                        let id = self.add_local(bname.clone(), fty.clone(), false, false);
                        hir_bindings.push(Some(id));
                    }
                }
                Ok(HirPattern::Variant {
                    enum_id: eid,
                    variant_idx: vidx,
                    bindings: hir_bindings,
                })
            }
        }
    }
}

fn is_irrefutable(pat: &HirPattern) -> bool {
    match pat {
        HirPattern::Wildcard | HirPattern::Bind(_) => true,
        HirPattern::Tuple(sub) => sub.iter().all(is_irrefutable),
        _ => false,
    }
}

/// Maranget-style pattern exhaustiveness check (SPEC §3: non-exhaustive match is a compile error).
fn check_exhaustiveness(
    scr_ty: &Ty,
    arms: &[HirMatchArm],
    enums: &[HirEnum],
    span: Span,
) -> Result<(), SemaError> {
    if arms.iter().any(|a| is_irrefutable(&a.pattern)) {
        return Ok(());
    }

    match scr_ty {
        Ty::Bool => {
            let has_true = arms
                .iter()
                .any(|a| matches!(a.pattern, HirPattern::BoolLit(true)));
            let has_false = arms
                .iter()
                .any(|a| matches!(a.pattern, HirPattern::BoolLit(false)));
            if !has_true || !has_false {
                return Err(err("non-exhaustive `match` on `bool`", span));
            }
            Ok(())
        }
        Ty::Enum(eid) => {
            let edef = &enums[*eid];
            let mut covered = vec![false; edef.variants.len()];
            for arm in arms {
                if let HirPattern::Variant { variant_idx, .. } = arm.pattern {
                    covered[variant_idx] = true;
                }
            }
            let missing: Vec<&str> = edef
                .variants
                .iter()
                .enumerate()
                .filter(|(i, _)| !covered[*i])
                .map(|(_, v)| v.name.as_str())
                .collect();
            if !missing.is_empty() {
                return Err(err(
                    format!(
                        "non-exhaustive `match` on `{}`: missing {}",
                        edef.name,
                        missing.join(", ")
                    ),
                    span,
                ));
            }
            Ok(())
        }
        _ => Err(err(
            "non-exhaustive `match`: add a wildcard `_ => ...` arm",
            span,
        )),
    }
}
