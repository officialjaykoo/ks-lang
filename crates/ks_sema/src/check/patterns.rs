use std::collections::{HashMap, HashSet};

use ks_syntax::{Expr, FieldPattern, MatchArm, Pattern, PatternKind, Span};

use crate::hir::*;

use super::closures::collect_pattern_names;
use super::recover::reported;
use super::moves::join_moved;
use super::prelude::prelude_variant;
use super::{err, FnChecker, SemaError, PRELUDE_MOD};

/// A variant that a later std may add, in what `FnChecker::uncovered` finds.
const NOT_YET: &str = "_ of std ";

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

        let is_temp_drop_scr = !matches!(raw_scr.kind, HirExprKind::Place(_))
            && self.mono.ty_needs_drop(&scr_ty);
        let (scr, hir_arms, result_ty) = if (!any_arm_binds && !is_temp_drop_scr)
            || !is_non_copy
            || is_projected_or_borrowed_place
        {
            let (hir_arms, result_ty) =
                self.check_match_arms(arms, &scr_ty, expected, false)?;
            (raw_scr, hir_arms, result_ty)
        } else if is_owned_local_place {
            // Try borrowing the local scrutinee in place first (Hylo projection semantics):
            // if all arms only read the bound payload, no move/copy/drop occurs and the
            // local stays live (including across loop iterations). If any arm moves a
            // pattern binding, roll back and consume the local instead.
            let before = self.locals_state();
            let skips_branch = self.skips_branch;
            let first_error_only = std::mem::replace(&mut self.mono.first_error_only, true);
            // A move in here says nothing about a `match` around that is checked once more.
            let hides = std::mem::take(&mut self.mono.hide_borrowed_moves);
            let mut names = HashSet::new();
            arms.iter().for_each(|a| collect_pattern_names(&a.pattern, &mut names));
            let mut around: HashSet<String> = self.scopes.iter().flat_map(HashMap::keys).chain(self.capture_map.keys()).cloned().collect();
            around.retain(|name| !names.contains(name));
            let lent = self.check_match_arms(arms, &scr_ty, expected, false);
            self.mono.hide_borrowed_moves = hides;
            self.mono.first_error_only = first_error_only;
            match lent {
                Ok((hir_arms, result_ty)) => (raw_scr, hir_arms, result_ty),
                Err(e) => {
                    let moves = super::recover::borrowed_move(&e).is_some_and(|name| !around.contains(name));
                    if !moves && !self.recovers() {
                        return Err(e);
                    }
                    self.go_back(before);
                    self.skips_branch = skips_branch;
                    if !moves {
                        // Once more, for the errors in all arms.
                        let before = self.locals_state();
                        let (errors, hidden) = (self.mono.errors.len(), self.mono.hidden.clone());
                        if let Some(outer) = &self.mono.hide_borrowed_moves {
                            around.retain(|name| outer.contains(name));
                        }
                        let hides = self.mono.hide_borrowed_moves.replace(around);
                        let hid = std::mem::replace(&mut self.mono.hid_borrowed_move, false);
                        let again = self.check_match_arms(arms, &scr_ty, expected, false);
                        self.mono.hide_borrowed_moves = hides;
                        if !std::mem::replace(&mut self.mono.hid_borrowed_move, hid) {
                            return Err(again.err().unwrap_or(e));
                        }
                        // An arm behind the one with the error moves a part: the `match` takes the value.
                        self.go_back(before);
                        self.skips_branch = skips_branch;
                        self.mono.errors.truncate(errors);
                        self.mono.hidden = hidden;
                    }
                    let scr = self.consume_if_non_copy(raw_scr)?;
                    let (hir_arms, result_ty) =
                        self.check_match_arms(arms, &scr_ty, expected, true)?;
                    (scr, hir_arms, result_ty)
                }
            }
        } else {
            let scr = self.consume_if_non_copy(raw_scr)?;
            let (hir_arms, result_ty) =
                self.check_match_arms(arms, &scr_ty, expected, true)?;
            (scr, hir_arms, result_ty)
        };

        self.check_exhaustiveness(&scr_ty, &hir_arms, span)?;
        self.check_arms_reached(&hir_arms, arms)?;

        Ok(HirExpr {
            kind: HirExprKind::Match {
                scrutinee: Box::new(scr),
                arms: hir_arms,
            },
            ty: result_ty.unwrap_or(Ty::Unit),
            span,
        })
    }

    fn check_arm(
        &mut self,
        arm: &MatchArm,
        scr_ty: &Ty,
        pattern_owns: bool,
        expected: Option<&Ty>,
    ) -> Result<(HirPattern, HirExpr), SemaError> {
        let pattern = self.check_pattern(&arm.pattern, scr_ty, pattern_owns)?;
        let body = self.check_expr(&arm.body, expected)?;
        Ok((pattern, self.consume_if_non_copy(body)?))
    }

    fn check_match_arms(
        &mut self,
        arms: &[MatchArm],
        scr_ty: &Ty,
        expected: Option<&Ty>,
        pattern_owns: bool,
    ) -> Result<(Vec<HirMatchArm>, Option<Ty>), SemaError> {
        let saved_moved = self.moved.clone();
        let saved_partial = self.partial_moved.clone();
        // What any of the arms that go on moved, or left moved.
        let mut merged_moved: Option<Vec<bool>> = None;
        let mut merged_partial: Option<Vec<HashSet<Vec<usize>>>> = None;

        let mut hir_arms = Vec::with_capacity(arms.len());
        let mut result_ty: Option<Ty> = expected.cloned();
        let recovers = self.recovers();
        let mut failed = false;

        for arm in arms {
            if let Some((name, span)) = repeated_name(&arm.pattern, &mut HashSet::new()) {
                return Err(err(format!("duplicate name `{name}` in pattern"), span));
            }
            self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
            for i in 0..saved_partial.len() {
                self.partial_moved[i] = saved_partial[i].clone();
            }
            self.scopes.push(HashMap::new());
            let checked = if recovers {
                let point = self.point();
                let knows_type = !failed || expected.is_some();
                let checked = self.check_arm(arm, scr_ty, pattern_owns, result_ty.as_ref()).map_err(|e| {
                    let may_follow = !knows_type && matches!(e.code, "E0014" | "E0039" | "E0006" | "E0013");
                    if may_follow { reported() } else { e }
                });
                self.settle(point, checked, || format!("{arm:?}")).map_err(|()| reported())
            } else {
                self.check_arm(arm, scr_ty, pattern_owns, result_ty.as_ref())
            };
            let (hir_pat, body) = match checked {
                Ok(arm) => arm,
                Err(e) if !recovers => return Err(e),
                Err(_) => {
                    failed = true;
                    self.scopes.pop();
                    continue;
                }
            };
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
                        if !self.gone && self.partial_moved[i] != *exp_set {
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

            // An arm that leaves says nothing about what comes after the `match`.
            if !arm_div {
                let after = &self.moved[..saved_moved.len()];
                match &mut merged_moved {
                    Some(merged) => join_moved(merged, after),
                    None => merged_moved = Some(after.to_vec()),
                }
            }
            hir_arms.push(HirMatchArm {
                pattern: hir_pat,
                body,
                partial_drops: arm_partial_drops,
            });
        }

        if failed {
            return Err(reported());
        }
        self.moved[..saved_moved.len()].copy_from_slice(&merged_moved.unwrap_or(saved_moved));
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
            PatternKind::IntLit(n, suffix) => {
                if !scr_ty.is_int() {
                    return Err(err("integer pattern on non-integer scrutinee", pat.span));
                }
                let shown = scr_ty.display(&self.mono.structs, &self.mono.enums);
                if let Some(suffix) = suffix.as_ref().filter(|s| **s != shown) {
                    return Err(err(format!("integer pattern `{n}{suffix}` on a value of type `{shown}`"), pat.span));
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
                            "integer pattern `{n}` is out of range for type `{shown}`"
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
                fields: pats,
                rest,
            } => {
                if let Ty::Struct(sid) = *scr_ty {
                    let module = match mod_name {
                        None => enum_name.as_deref(),
                        // `a.b.P`: no type is in a type.
                        Some(_) => {
                            let name = &self.mono.struct_origin[sid].1;
                            return Err(err(format!("pattern `{variant}` does not match scrutinee `{name}`"), pat.span));
                        }
                    };
                    return self.check_struct_pattern(sid, module, variant, pats, *rest, pattern_owns, pat);
                }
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
                        .lookup_imported_mod(self.mod_id, mn, &orig_enum_name, pat.span)?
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
                            .is_some_and(|(item, _)| self.mono.enums[eid].lang == Some(item));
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
                if let Some(rest) = rest {
                    let mut e = err(format!("`..` in a pattern for variant `{variant}`"), *rest);
                    e.hint = Some("give every field of the variant a pattern; `_` ignores one".into());
                    return Err(e);
                }
                if let Some(f) = pats.iter().find(|f| f.field.is_some()) {
                    let mut e = err(format!("field name in a pattern for variant `{variant}`"), f.pattern.span);
                    e.hint = Some("the fields of a variant are matched by position: write only the pattern".into());
                    return Err(e);
                }
                if pats.len() != fields.len() {
                    return Err(err(
                        format!(
                            "variant `{variant}` has {} fields, pattern has {}",
                            fields.len(),
                            pats.len()
                        ),
                        pat.span,
                    ));
                }
                let fields_owned = self.pattern_splits(pat, scr_ty, pattern_owns)?;
                let mut hir_fields = Vec::with_capacity(pats.len());
                for (f, (_, fty)) in pats.iter().zip(fields.iter()) {
                    hir_fields.push(self.check_pattern(&f.pattern, fty, fields_owned)?);
                }
                Ok(HirPattern::Variant {
                    enum_id: eid,
                    variant_idx: vidx,
                    fields: hir_fields,
                })
            }
        }
    }

    /// Whether the parts of a value matched by `pat` belong to the pattern. A type that implements
    /// `Drop` stays whole, so nothing in it can be bound if the pattern owns the value.
    fn pattern_splits(&self, pat: &Pattern, ty: &Ty, pattern_owns: bool) -> Result<bool, SemaError> {
        if !pattern_owns || !self.mono.ty_has_own_drop(ty) {
            return Ok(pattern_owns);
        }
        if pattern_has_bindings(pat) {
            let mut e = err(
                format!(
                    "cannot move out of field of type `{}` because it implements `Drop`",
                    ty.display(&self.mono.structs, &self.mono.enums)
                ),
                pat.span,
            );
            e.hint = Some("put the matched value in a local and only read the parts in the arms".into());
            return Err(e);
        }
        Ok(false)
    }

    #[allow(clippy::too_many_arguments)]
    fn check_struct_pattern(
        &mut self,
        sid: usize,
        module: Option<&str>,
        name: &str,
        pats: &[FieldPattern],
        rest: Option<Span>,
        pattern_owns: bool,
        pat: &Pattern,
    ) -> Result<HirPattern, SemaError> {
        let (orig_mod, orig_name) = (self.mono.struct_origin[sid].0, self.mono.struct_origin[sid].1.clone());
        let same_module = match module {
            Some(m) => {
                let found = self.mono.lookup_imported_mod(self.mod_id, m, name, pat.span)?;
                found.ok_or_else(|| err(format!("unknown module `{m}`"), pat.span))? == orig_mod
            }
            None => true,
        };
        if name != orig_name || !same_module {
            return Err(err(format!("pattern `{name}` does not match scrutinee `{orig_name}`"), pat.span));
        }
        let fields = self.mono.structs[sid].fields.clone();
        let mut given: Vec<Option<&Pattern>> = vec![None; fields.len()];
        for f in pats {
            let field = match (&f.field, &f.pattern.kind) {
                (Some(field), _) | (None, PatternKind::Ident(field)) => field,
                _ => {
                    let mut e = err(format!("pattern for `{orig_name}` without a field name"), f.pattern.span);
                    e.hint = Some("write `field: pattern`, or just `field` to bind the field to its own name".into());
                    return Err(e);
                }
            };
            self.check_field_visible(sid, field, f.pattern.span)?;
            let Some(i) = fields.iter().position(|(n, _)| n == field) else {
                return Err(err(format!("no field `{field}` on `{orig_name}`"), f.pattern.span));
            };
            if given[i].replace(&f.pattern).is_some() {
                return Err(err(format!("duplicate field `{field}` in pattern"), f.pattern.span));
            }
        }
        let left_out: Vec<String> = (fields.iter().zip(&given))
            .filter(|(_, g)| g.is_none())
            .map(|((n, _), _)| format!("`{n}`"))
            .collect();
        if rest.is_none() && !left_out.is_empty() {
            let mut e = err(format!("pattern for `{orig_name}` leaves out {}", left_out.join(", ")), pat.span);
            e.hint = Some("give every field a pattern, or end the pattern with `..`".into());
            return Err(e);
        }
        let fields_owned = self.pattern_splits(pat, &Ty::Struct(sid), pattern_owns)?;
        let ignored = Pattern { kind: PatternKind::Wildcard, span: pat.span };
        let mut out = Vec::with_capacity(fields.len());
        for (g, (_, fty)) in given.iter().zip(&fields) {
            out.push(self.check_pattern(g.unwrap_or(&ignored), fty, fields_owned)?);
        }
        Ok(HirPattern::Struct(out))
    }

    /// SPEC §3: a non-exhaustive match is a compile error.
    fn check_exhaustiveness(&self, scr_ty: &Ty, arms: &[HirMatchArm], span: Span) -> Result<(), SemaError> {
        let rows: Vec<Vec<&HirPattern>> = arms.iter().map(|a| vec![&a.pattern]).collect();
        let Some(mut missing) = self.uncovered(std::slice::from_ref(scr_ty), &rows) else {
            return Ok(());
        };
        let mut grows = match scr_ty {
            Ty::Enum(id) if self.can_grow(*id) => Some(self.mono.enums[*id].name.clone()),
            _ => None,
        };
        while let Some((before, after)) = missing[0].split_once(NOT_YET) {
            let (name, rest) = after.split_once(';').expect("the name of the enum");
            grows.get_or_insert(name.to_string());
            missing[0] = format!("{before}_{rest}");
        }
        let message = match scr_ty {
            Ty::Bool => "non-exhaustive `match` on `bool`".to_string(),
            Ty::Enum(eid) => {
                let edef = &self.mono.enums[*eid];
                let seen = |vi: usize| {
                    arms.iter()
                        .any(|a| matches!(a.pattern, HirPattern::Variant { variant_idx, .. } if variant_idx == vi))
                };
                let unseen: Vec<&str> = (edef.variants.iter().enumerate())
                    .filter(|(i, _)| !seen(*i))
                    .map(|(_, v)| v.name.as_str())
                    .collect();
                let what = if unseen.is_empty() { format!("`{}`", missing[0]) } else { unseen.join(", ") };
                format!("non-exhaustive `match` on `{}`: missing {what}", scr_ty.display(&self.mono.structs, &self.mono.enums))
            }
            _ if missing[0] != "_" => format!("non-exhaustive `match`: missing `{}`", missing[0]),
            _ => "non-exhaustive `match`: add a wildcard `_ => ...` arm".to_string(),
        };
        let mut e = err(message, span);
        if let Some(name) = grows {
            e.hint = Some(format!("a later std can have more kinds of `{name}`: write an arm for all others, as in `_ => ...`"));
        }
        Err(e)
    }

    /// Std can add variants to this enum, so a `match` of a program on it needs a `_` arm: that is so
    /// for every error of std.
    pub(super) fn can_grow(&self, enum_id: usize) -> bool {
        let (owner, name, _) = &self.mono.enum_origin[enum_id];
        self.mod_id != PRELUDE_MOD && *owner == PRELUDE_MOD && name.ends_with("Error")
    }

    /// Values of the types `tys` that no row matches, written as one pattern for each column
    /// (Maranget's matrix algorithm).
    fn uncovered(&self, tys: &[Ty], rows: &[Vec<&HirPattern>]) -> Option<Vec<String>> {
        let Some((first, rest)) = tys.split_first() else {
            return rows.is_empty().then(Vec::new);
        };
        let is_wild = |p: &HirPattern| matches!(p, HirPattern::Wildcard | HirPattern::Bind(_));
        // The rows that go on when the first column has the constructor whose fields `open` finds.
        let wild = HirPattern::Wildcard;
        let specialized = |subs: &[Ty], open: &dyn Fn(&HirPattern) -> bool| {
            let mut next_tys = subs.to_vec();
            next_tys.extend_from_slice(rest);
            let mut next_rows = Vec::new();
            for r in rows {
                let mut row: Vec<&HirPattern> = match r[0] {
                    p if is_wild(p) => vec![&wild; subs.len()],
                    p if !open(p) => continue,
                    HirPattern::Variant { fields, .. } | HirPattern::Tuple(fields) | HirPattern::Struct(fields) => {
                        fields.iter().collect()
                    }
                    _ => Vec::new(),
                };
                row.extend_from_slice(&r[1..]);
                next_rows.push(row);
            }
            let mut found = self.uncovered(&next_tys, &next_rows)?;
            let tail = found.split_off(subs.len());
            Some((found, tail))
        };
        let join = |head: String, tail: Vec<String>| {
            let mut all = vec![head];
            all.extend(tail);
            all
        };
        if rows.iter().all(|r| is_wild(r[0])) {
            return specialized(&[], &|_| true).map(|(_, tail)| join("_".into(), tail));
        }
        match first {
            Ty::Bool => [true, false].into_iter().find_map(|b| {
                specialized(&[], &|p| matches!(p, HirPattern::BoolLit(v) if *v == b))
                    .map(|(_, tail)| join(b.to_string(), tail))
            }),
            Ty::Enum(eid) => {
                let edef = &self.mono.enums[*eid];
                edef.variants.iter().enumerate().find_map(|(vi, v)| {
                    let subs: Vec<Ty> = v.fields.iter().map(|(_, t)| t.clone()).collect();
                    let is_it = |p: &HirPattern| matches!(p, HirPattern::Variant { variant_idx, .. } if *variant_idx == vi);
                    specialized(&subs, &is_it).map(|(subs, tail)| {
                        let mut head = v.name.clone();
                        if prelude_variant(&v.name).is_none_or(|(item, _)| edef.lang != Some(item)) {
                            head = format!("{}.{head}", self.mono.enum_origin[*eid].1);
                        }
                        if !subs.is_empty() {
                            head = format!("{head}({})", subs.join(", "));
                        }
                        join(head, tail)
                    })
                })
                .or_else(|| {
                    let unknown = self.can_grow(*eid).then(|| specialized(&[], &|_| false))??;
                    Some(join(format!("{NOT_YET}{};", edef.name), unknown.1))
                })
            }
            Ty::Tuple(subs) => {
                specialized(subs, &|_| true).map(|(subs, tail)| join(format!("({})", subs.join(", ")), tail))
            }
            Ty::Struct(sid) => {
                let fields = &self.mono.structs[*sid].fields;
                let subs: Vec<Ty> = fields.iter().map(|(_, t)| t.clone()).collect();
                specialized(&subs, &|_| true).map(|(subs, tail)| {
                    let named: Vec<String> = (fields.iter().zip(subs)).map(|((n, _), s)| format!("{n}: {s}")).collect();
                    join(format!("{}({})", self.mono.struct_origin[*sid].1, named.join(", ")), tail)
                })
            }
            // No list of literals covers the other types.
            _ => specialized(&[], &|_| false).map(|(_, tail)| join("_".into(), tail)),
        }
    }
}

fn pattern_has_bindings(pat: &Pattern) -> bool {
    match &pat.kind {
        PatternKind::Ident(_) => true,
        PatternKind::Variant { fields, .. } => fields.iter().any(|f| pattern_has_bindings(&f.pattern)),
        PatternKind::Tuple(sub) => sub.iter().any(pattern_has_bindings),
        _ => false,
    }
}

/// A name bound twice in one pattern.
fn repeated_name<'p>(pat: &'p Pattern, seen: &mut HashSet<&'p str>) -> Option<(&'p str, Span)> {
    match &pat.kind {
        PatternKind::Ident(n) => (!seen.insert(n)).then_some((n, pat.span)),
        PatternKind::Variant { fields, .. } => fields.iter().find_map(|f| repeated_name(&f.pattern, seen)),
        PatternKind::Tuple(sub) => sub.iter().find_map(|p| repeated_name(p, seen)),
        _ => None,
    }
}
