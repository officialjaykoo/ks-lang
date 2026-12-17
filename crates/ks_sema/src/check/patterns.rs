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
        let raw_scr = self.check_expr(scrutinee, None)?;
        let scr_ty = raw_scr.ty.clone();
        let is_borrowed_param = matches!(
            &raw_scr.kind,
            HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(id),
                ..
            }) if self.locals[*id].is_param_ptr && !self.locals[*id].needs_drop
        );
        let any_arm_binds = arms.iter().any(|a| pattern_has_bindings(&a.pattern));
        let (scr, pattern_owns) = if !is_borrowed_param && any_arm_binds && !self.mono.ty_is_copy(&scr_ty) {
            (self.consume_if_non_copy(raw_scr), true)
        } else {
            (raw_scr, false)
        };
        let saved_moved = self.moved.clone();
        let mut merged_moved = saved_moved.clone();

        let mut hir_arms = Vec::with_capacity(arms.len());
        let mut result_ty: Option<Ty> = expected.cloned();

        for arm in arms {
            self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
            self.scopes.push(HashMap::new());
            let hir_pat = self.check_pattern(&arm.pattern, &scr_ty, pattern_owns)?;
            let body = self.check_expr(&arm.body, result_ty.as_ref())?;
            let body = self.consume_if_non_copy(body);
            self.scopes.pop();

            let arm_div = super::stmts::hir_expr_diverges(&body);
            if !arm_div {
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

    fn check_pattern(
        &mut self,
        pat: &Pattern,
        scr_ty: &Ty,
        pattern_owns: bool,
    ) -> Result<HirPattern, SemaError> {
        match &pat.kind {
            PatternKind::Wildcard => Ok(HirPattern::Wildcard),
            PatternKind::Ident(name) => {
                if !pattern_owns && !self.mono.ty_is_copy(scr_ty) {
                    return Err(err(
                        format!(
                            "cannot move non-Copy value `{name}` out of borrowed `match` scrutinee; declare parameter as `sink`"
                        ),
                        pat.span,
                    ));
                }
                let needs_drop = pattern_owns && self.mono.ty_needs_drop(scr_ty);
                let id = self.add_local_with_drop(name.clone(), scr_ty.clone(), false, false, needs_drop);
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
                    hir_pats.push(self.check_pattern(p, ety, pattern_owns)?);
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
                        if !pattern_owns && !self.mono.ty_is_copy(fty) {
                            return Err(err(
                                format!(
                                    "cannot move non-Copy field `{bname}` out of borrowed `match` scrutinee; declare parameter as `sink`"
                                ),
                                pat.span,
                            ));
                        }
                        let needs_drop = pattern_owns && self.mono.ty_needs_drop(fty);
                        let id = self.add_local_with_drop(bname.clone(), fty.clone(), false, false, needs_drop);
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

fn pattern_has_bindings(pat: &Pattern) -> bool {
    match &pat.kind {
        PatternKind::Ident(_) => true,
        PatternKind::Variant { bindings, .. } => bindings.iter().any(|b| b != "_"),
        PatternKind::Tuple(sub) => sub.iter().any(pattern_has_bindings),
        _ => false,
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
    let pats: Vec<&HirPattern> = arms.iter().map(|a| &a.pattern).collect();
    if is_exhaustive_ty(scr_ty, &pats, enums) {
        return Ok(());
    }

    match scr_ty {
        Ty::Bool => Err(err("non-exhaustive `match` on `bool`", span)),
        Ty::Enum(eid) => {
            let edef = &enums[*eid];
            let mut covered = vec![false; edef.variants.len()];
            for p in &pats {
                if let HirPattern::Variant { variant_idx, .. } = p {
                    covered[*variant_idx] = true;
                }
            }
            let missing: Vec<&str> = edef
                .variants
                .iter()
                .enumerate()
                .filter(|(i, _)| !covered[*i])
                .map(|(_, v)| v.name.as_str())
                .collect();
            Err(err(
                format!(
                    "non-exhaustive `match` on `{}`: missing {}",
                    edef.name,
                    missing.join(", ")
                ),
                span,
            ))
        }
        _ => Err(err(
            "non-exhaustive `match`: add a wildcard `_ => ...` arm",
            span,
        )),
    }
}

fn is_exhaustive_ty(ty: &Ty, pats: &[&HirPattern], enums: &[HirEnum]) -> bool {
    if pats.iter().any(|p| is_irrefutable(p)) {
        return true;
    }
    match ty {
        Ty::Bool => {
            let has_true = pats.iter().any(|p| matches!(p, HirPattern::BoolLit(true)));
            let has_false = pats.iter().any(|p| matches!(p, HirPattern::BoolLit(false)));
            has_true && has_false
        }
        Ty::Enum(eid) => {
            let edef = &enums[*eid];
            let mut covered = vec![false; edef.variants.len()];
            for p in pats {
                if let HirPattern::Variant { variant_idx, .. } = p {
                    covered[*variant_idx] = true;
                }
            }
            covered.into_iter().all(|c| c)
        }
        Ty::Tuple(elem_tys) => {
            let rows: Vec<Vec<&HirPattern>> = pats
                .iter()
                .filter_map(|p| match p {
                    HirPattern::Tuple(sub) if sub.len() == elem_tys.len() => {
                        Some(sub.iter().collect())
                    }
                    _ => None,
                })
                .collect();
            is_exhaustive_matrix(elem_tys, &rows, enums)
        }
        _ => false,
    }
}

fn is_exhaustive_matrix(tys: &[Ty], rows: &[Vec<&HirPattern>], enums: &[HirEnum]) -> bool {
    if rows.is_empty() {
        return false;
    }
    if tys.is_empty() {
        return true;
    }
    let first_ty = &tys[0];
    let rest_tys = &tys[1..];

    // If all rows have an irrefutable first column, check the remaining columns directly.
    if rows.iter().all(|r| is_irrefutable(r[0])) {
        let rest_rows: Vec<Vec<&HirPattern>> = rows.iter().map(|r| r[1..].to_vec()).collect();
        return is_exhaustive_matrix(rest_tys, &rest_rows, enums);
    }

    match first_ty {
        Ty::Bool => [true, false].iter().all(|&b| {
            let specialized: Vec<Vec<&HirPattern>> = rows
                .iter()
                .filter(|r| matches!(r[0], HirPattern::BoolLit(v) if *v == b) || is_irrefutable(r[0]))
                .map(|r| r[1..].to_vec())
                .collect();
            is_exhaustive_matrix(rest_tys, &specialized, enums)
        }),
        Ty::Enum(eid) => (0..enums[*eid].variants.len()).all(|vidx| {
            let specialized: Vec<Vec<&HirPattern>> = rows
                .iter()
                .filter(|r| {
                    matches!(r[0], HirPattern::Variant { variant_idx, .. } if *variant_idx == vidx)
                        || is_irrefutable(r[0])
                })
                .map(|r| r[1..].to_vec())
                .collect();
            is_exhaustive_matrix(rest_tys, &specialized, enums)
        }),
        _ => {
            let default_rows: Vec<Vec<&HirPattern>> = rows
                .iter()
                .filter(|r| is_irrefutable(r[0]))
                .map(|r| r[1..].to_vec())
                .collect();
            is_exhaustive_matrix(rest_tys, &default_rows, enums)
        }
    }
}
