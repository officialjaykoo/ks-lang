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
        let any_arm_binds = arms.iter().any(|a| pattern_has_bindings(&a.pattern));
        let is_non_copy = !self.mono.ty_is_copy(&scr_ty);
        let is_projected_or_borrowed_place = match &raw_scr.kind {
            HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(id),
                ..
            }) => !self.is_owned_local(*id),
            HirExprKind::Place(_) => true,
            _ => false,
        };
        let is_owned_local_place = matches!(
            &raw_scr.kind,
            HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(_),
                ..
            })
        ) && !is_projected_or_borrowed_place;

        let scr_views = self.expr_view_roots(&raw_scr);
        let scr_root = match &raw_scr.kind {
            HirExprKind::Place(p) => Some(super::moves::place_root_local(p)),
            _ => None,
        };
        let is_temp_drop_scr = !matches!(raw_scr.kind, HirExprKind::Place(_))
            && self.mono.ty_needs_drop(&scr_ty);
        let (scr, hir_arms, result_ty) = if (!any_arm_binds && !is_temp_drop_scr)
            || !is_non_copy
            || is_projected_or_borrowed_place
        {
            let (hir_arms, result_ty) =
                self.check_match_arms(arms, &scr_ty, expected, false, scr_root, &scr_views)?;
            (raw_scr, hir_arms, result_ty)
        } else if is_owned_local_place {
            // Try borrowing the local scrutinee in place first (Hylo projection semantics):
            // if all arms only read the bound payload, no move/copy/drop occurs and the
            // local stays live (including across loop iterations). If any arm moves a
            // pattern binding, roll back and consume the local instead.
            let saved_locals_len = self.locals.len();
            let saved_moved = self.moved.clone();
            let saved_partial = self.partial_moved.clone();
            let saved_borrowed = self.borrowed.clone();
            let saved_borrow_locked = self.borrow_locked.clone();
            let saved_decl_reg = self.local_decl_region.clone();
            let saved_decl_scope = self.local_decl_scope.clone();
            let saved_taint = self.local_region_taint.clone();
            let saved_scopes_len = self.scopes.len();
            match self.check_match_arms(arms, &scr_ty, expected, false, scr_root, &scr_views) {
                Ok((hir_arms, result_ty)) => (raw_scr, hir_arms, result_ty),
                Err(e) if e.message.contains("cannot move out of borrowed value") => {
                    self.locals.truncate(saved_locals_len);
                    self.moved = saved_moved;
                    self.partial_moved = saved_partial;
                    self.borrowed = saved_borrowed;
                    self.borrow_locked = saved_borrow_locked;
                    self.local_decl_region = saved_decl_reg;
                    self.local_decl_scope = saved_decl_scope;
                    self.local_region_taint = saved_taint;
                    self.scopes.truncate(saved_scopes_len);
                    let scr = self.consume_if_non_copy(raw_scr)?;
                    let (hir_arms, result_ty) =
                        self.check_match_arms(arms, &scr_ty, expected, true, None, &scr_views)?;
                    (scr, hir_arms, result_ty)
                }
                Err(e) => return Err(e),
            }
        } else {
            let scr = self.consume_if_non_copy(raw_scr)?;
            let (hir_arms, result_ty) =
                self.check_match_arms(arms, &scr_ty, expected, true, None, &scr_views)?;
            (scr, hir_arms, result_ty)
        };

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

    fn check_match_arms(
        &mut self,
        arms: &[MatchArm],
        scr_ty: &Ty,
        expected: Option<&Ty>,
        pattern_owns: bool,
        borrow_lock_root: Option<usize>,
        scr_views: &[super::moves::CaptureRoot],
    ) -> Result<(Vec<HirMatchArm>, Option<Ty>), SemaError> {
        let saved_moved = self.moved.clone();
        let saved_partial = self.partial_moved.clone();
        let mut merged_moved = saved_moved.clone();
        let mut merged_partial: Option<Vec<std::collections::HashSet<Vec<usize>>>> = None;
        let lock_if_binds = !pattern_owns && !self.mono.ty_is_copy(scr_ty);

        let mut hir_arms = Vec::with_capacity(arms.len());
        let mut result_ty: Option<Ty> = expected.cloned();

        for arm in arms {
            self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
            for i in 0..saved_partial.len() {
                self.partial_moved[i] = saved_partial[i].clone();
            }
            self.scopes.push(HashMap::new());
            let first_binding = self.locals.len();
            let hir_pat = self.check_pattern(&arm.pattern, scr_ty, pattern_owns)?;
            if !scr_views.is_empty() {
                for id in first_binding..self.locals.len() {
                    if self.mono.ty_holds_view(&self.locals[id].ty) {
                        self.add_view_roots(id, scr_views.to_vec());
                    }
                }
            }
            let arm_lock = if lock_if_binds && pattern_has_bindings(&arm.pattern) {
                borrow_lock_root
            } else {
                None
            };
            if let Some(lr) = arm_lock {
                self.borrow_locked[lr] += 1;
            }
            let body_res = self
                .check_expr(&arm.body, result_ty.as_ref())
                .and_then(|b| self.consume_if_non_copy(b));
            if let Some(lr) = arm_lock {
                self.borrow_locked[lr] -= 1;
            }
            let body = body_res?;
            self.scopes.pop();
            let arm_partial_drops = self.snapshot_partial_drops();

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
                if let Some(ref expected_partial) = merged_partial {
                    for (i, exp_set) in expected_partial.iter().enumerate() {
                        if self.partial_moved[i] != *exp_set {
                            return Err(err(
                                format!(
                                    "cannot partially move field of `{}` on only some `match` arms",
                                    self.locals[i].name
                                ),
                                arm.body.span,
                            ));
                        }
                    }
                } else {
                    merged_partial = Some(self.partial_moved[..saved_partial.len()].to_vec());
                }
            }

            for i in 0..saved_moved.len() {
                merged_moved[i] |= self.moved[i];
            }
            hir_arms.push(HirMatchArm {
                pattern: hir_pat,
                body,
                partial_drops: arm_partial_drops,
            });
        }

        self.moved[..saved_moved.len()].copy_from_slice(&merged_moved);
        if let Some(mp) = merged_partial {
            for (i, set) in mp.into_iter().enumerate() {
                self.partial_moved[i] = set;
            }
        } else {
            for (i, set) in saved_partial.into_iter().enumerate() {
                self.partial_moved[i] = set;
            }
        }
        Ok((hir_arms, result_ty))
    }

    fn check_pattern(
        &mut self,
        pat: &Pattern,
        scr_ty: &Ty,
        pattern_owns: bool,
    ) -> Result<HirPattern, SemaError> {
        match &pat.kind {
            PatternKind::Wildcard => {
                if pattern_owns && self.mono.ty_needs_drop(scr_ty) {
                    let id = self.add_local_with_drop("_" .into(), scr_ty.clone(), false, false, true);
                    Ok(HirPattern::Bind(id))
                } else {
                    Ok(HirPattern::Wildcard)
                }
            }
            PatternKind::Ident(name) => {
                let id = if !pattern_owns && !self.mono.ty_is_copy(scr_ty) {
                    self.add_borrowed_local(name.clone(), scr_ty.clone())
                } else {
                    let needs_drop = pattern_owns && self.mono.ty_needs_drop(scr_ty);
                    self.add_local_with_drop(name.clone(), scr_ty.clone(), false, false, needs_drop)
                };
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
                let in_range = match scr_ty {
                    Ty::I8 => *n >= i8::MIN as i64 && *n <= i8::MAX as i64,
                    Ty::I16 => *n >= i16::MIN as i64 && *n <= i16::MAX as i64,
                    Ty::I32 => *n >= i32::MIN as i64 && *n <= i32::MAX as i64,
                    Ty::I64 | Ty::Isize | Ty::I128 => true,
                    Ty::U8 => *n >= 0 && *n <= u8::MAX as i64,
                    Ty::U16 => *n >= 0 && *n <= u16::MAX as i64,
                    Ty::U32 => *n >= 0 && *n <= u32::MAX as i64,
                    Ty::U64 | Ty::Usize | Ty::U128 => *n >= 0,
                    _ => false,
                };
                if !in_range {
                    return Err(err(
                        format!(
                            "integer pattern `{n}` is out of range for type `{}`",
                            scr_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        pat.span,
                    ));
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
                            let insert_span = Span {
                                start: pat.span.start,
                                end: pat.span.start,
                            };
                            return Err(super::err_with_fix(
                                format!(
                                    "enum variant `{variant}` must be qualified as `{orig_enum_name}.{variant}`"
                                ),
                                pat.span,
                                ks_syntax::Fix::single(
                                    format!("qualify variant as `{orig_enum_name}.{variant}`"),
                                    ks_syntax::Applicability::MachineApplicable,
                                    insert_span,
                                    format!("{orig_enum_name}."),
                                ),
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
                        if pattern_owns && self.mono.ty_needs_drop(fty) {
                            let id = self.add_local_with_drop("_" .into(), fty.clone(), false, false, true);
                            hir_bindings.push(Some(id));
                        } else {
                            hir_bindings.push(None);
                        }
                    } else {
                        let id = if !pattern_owns && !self.mono.ty_is_copy(fty) {
                            self.add_borrowed_local(bname.clone(), fty.clone())
                        } else {
                            let needs_drop = pattern_owns && self.mono.ty_needs_drop(fty);
                            self.add_local_with_drop(bname.clone(), fty.clone(), false, false, needs_drop)
                        };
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
        Ty::Tuple(sub_tys) => {
            let mut flat_tys = Vec::with_capacity(sub_tys.len() + rest_tys.len());
            flat_tys.extend_from_slice(sub_tys);
            flat_tys.extend_from_slice(rest_tys);
            let wild = HirPattern::Wildcard;
            let flat_rows: Vec<Vec<&HirPattern>> = rows
                .iter()
                .filter_map(|r| {
                    let mut row = Vec::with_capacity(sub_tys.len() + rest_tys.len());
                    match r[0] {
                        HirPattern::Tuple(sub) if sub.len() == sub_tys.len() => {
                            row.extend(sub.iter());
                        }
                        p if is_irrefutable(p) => {
                            for _ in 0..sub_tys.len() {
                                row.push(&wild);
                            }
                        }
                        _ => return None,
                    }
                    row.extend_from_slice(&r[1..]);
                    Some(row)
                })
                .collect();
            is_exhaustive_matrix(&flat_tys, &flat_rows, enums)
        }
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
