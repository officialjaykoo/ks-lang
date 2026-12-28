use std::collections::{HashMap, HashSet};

use ks_syntax::{AssignOp, Block, Expr, Span};

use crate::hir::*;

use super::moves::place_root_local;
use super::places::PLACE_LOCAL;
use super::{FnChecker, SemaError};

fn vec_err(msg: impl Into<String>, span: Span) -> SemaError {
    SemaError {
        code: "E0036",
        message: msg.into(),
        hint: Some(
            "`vector for` requires primitive lanes, unit-stride memory accesses, and no loop-carried dependencies or calls"
                .into(),
        ),
        span,
        fixes: Vec::new(),
    }
}

fn is_vec_primitive(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::F64
            | Ty::F32
            | Ty::I64
            | Ty::I32
            | Ty::U64
            | Ty::U32
            | Ty::U8
            | Ty::Usize
            | Ty::Isize
            | Ty::Bool
    )
}

fn is_indexable_container(ty: &Ty, structs: &[HirStruct]) -> Option<Ty> {
    match ty {
        Ty::Array { elem, .. } | Ty::Slice(elem) | Ty::SliceMut(elem) => Some((**elem).clone()),
        Ty::Struct(sid) if structs[*sid].lang == Some(LangItem::List) => {
            // Field 0 is `ptr: *T`
            if let Some((_, Ty::Ptr(elem))) = structs[*sid].fields.first() {
                Some((**elem).clone())
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Canonical representation of a uniform offset `off` in a unit-stride index `off + iv` / `iv + off`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum OffsetKey {
    Zero,
    Const(u64),
    Local(usize),
    Unary(ks_syntax::UnaryOp, Box<OffsetKey>),
    Binary(ks_syntax::BinOp, Box<OffsetKey>, Box<OffsetKey>),
    Cast(Box<OffsetKey>, Ty),
    /// `iv - off`, which only reads may use.
    Minus(Box<OffsetKey>),
    Opaque,
}

/// `inner` are the variables of the `for` loops in the body. All lanes have the same value in them, but not for the whole loop, so
/// nothing can be said about two places with one in their index.
fn extract_offset_key(expr: &HirExpr, inner: &HashSet<usize>) -> OffsetKey {
    if expr_uses_any_local(expr, inner) {
        return OffsetKey::Opaque;
    }
    let of = |parts: &[&OffsetKey], key: OffsetKey| {
        if parts.contains(&&OffsetKey::Opaque) { OffsetKey::Opaque } else { key }
    };
    match &expr.kind {
        HirExprKind::UsizeLit(0) | HirExprKind::IntLit(0) => OffsetKey::Zero,
        HirExprKind::UsizeLit(k) => OffsetKey::Const(*k),
        HirExprKind::IntLit(k) if *k >= 0 => OffsetKey::Const(*k as u64),
        HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(id),
            ..
        }) => OffsetKey::Local(*id),
        HirExprKind::Unary { op, expr: e } => {
            let e = extract_offset_key(e, inner);
            of(&[&e], OffsetKey::Unary(*op, Box::new(e.clone())))
        }
        HirExprKind::Binary { op, lhs, rhs } => {
            let (l, r) = (extract_offset_key(lhs, inner), extract_offset_key(rhs, inner));
            of(&[&l, &r], OffsetKey::Binary(*op, Box::new(l.clone()), Box::new(r.clone())))
        }
        HirExprKind::Cast { expr: e, to, .. } => {
            let e = extract_offset_key(e, inner);
            of(&[&e], OffsetKey::Cast(Box::new(e.clone()), to.clone()))
        }
        _ => OffsetKey::Opaque,
    }
}

/// Classifies an index expression relative to the `vector for` induction variable `iv`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum IndexPattern {
    /// Does not depend on `iv` or any varying local (uniform across all lanes).
    Uniform,
    /// Unit stride in `iv`: `iv`, `base + iv`, `iv + base` or `iv - base` where `base` is uniform.
    UnitStride(OffsetKey),
    /// Anything else (non-unit stride, indirect/gather, reversed, etc.).
    Unsupported,
}

fn expr_uses_any_local(expr: &HirExpr, set: &HashSet<usize>) -> bool {
    match &expr.kind {
        HirExprKind::IntLit(_)
        | HirExprKind::U8Lit(_)
        | HirExprKind::UsizeLit(_)
        | HirExprKind::IntVal(_)
        | HirExprKind::FloatLit(_)
        | HirExprKind::BoolLit(_)
        | HirExprKind::CharLit(_)
        | HirExprKind::StrLit(_)
        | HirExprKind::UnitLit
        | HirExprKind::FnItemLit(_) => false,
        HirExprKind::Place(p) | HirExprKind::MoveField(p) => place_uses_any_local(p, set),
        HirExprKind::TupleIndex { base, .. } => expr_uses_any_local(base, set),
        HirExprKind::TupleLit(parts) | HirExprKind::ArrayLit(parts) => parts.iter().any(|e| expr_uses_any_local(e, set)),
        HirExprKind::StructLit { fields, .. } | HirExprKind::EnumLit { fields, .. } => {
            fields.iter().any(|e| expr_uses_any_local(e, set))
        }
        HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => set.contains(id),
        HirExprKind::Unary { expr: e, .. }
        | HirExprKind::Cast { expr: e, .. }
        | HirExprKind::Return { value: Some(e), .. } => expr_uses_any_local(e, set),
        HirExprKind::Binary { lhs, rhs, .. } => {
            expr_uses_any_local(lhs, set) || expr_uses_any_local(rhs, set)
        }
        HirExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            expr_uses_any_local(cond, set)
                || block_uses_any_local(then_block, set)
                || else_branch
                    .as_ref()
                    .is_some_and(|e| expr_uses_any_local(e, set))
        }
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_uses_any_local(b, set),
        HirExprKind::Call { args, .. } => args.iter().any(|a| match a {
            HirArg::Value(e) => expr_uses_any_local(e, set),
            HirArg::Inout(p) => place_uses_any_local(p, set),
        }),
        _ => true,
    }
}

fn place_uses_any_local(place: &HirPlace, set: &HashSet<usize>) -> bool {
    match &place.kind {
        HirPlaceKind::Local(id) => set.contains(id),
        HirPlaceKind::Call { call, .. } => expr_uses_any_local(call, set),
        HirPlaceKind::Field { base, .. }
        | HirPlaceKind::TupleIndex { base, .. }
        | HirPlaceKind::DerefCapture(base) => place_uses_any_local(base, set),
        HirPlaceKind::Index { base, index } => {
            place_uses_any_local(base, set) || expr_uses_any_local(index, set)
        }
    }
}

fn block_uses_any_local(block: &HirBlock, set: &HashSet<usize>) -> bool {
    block.stmts.iter().any(|s| match s {
        HirStmt::Let { value, .. } | HirStmt::Expr(value) => expr_uses_any_local(value, set),
        HirStmt::Assign { target, value, .. } => {
            place_uses_any_local(target, set) || expr_uses_any_local(value, set)
        }
        HirStmt::For {
            start, end, body, ..
        } => {
            expr_uses_any_local(start, set)
                || expr_uses_any_local(end, set)
                || block_uses_any_local(body, set)
        }
        HirStmt::While { cond, body } => {
            expr_uses_any_local(cond, set) || block_uses_any_local(body, set)
        }
        HirStmt::Loop { body, .. } | HirStmt::Defer(body, _) | HirStmt::ErrDefer(body, _) => {
            block_uses_any_local(body, set)
        }
        HirStmt::BindBorrow { place, .. } => place_uses_any_local(place, set),
        HirStmt::Hold { .. } => false,
    }) || block
        .tail
        .as_ref()
        .is_some_and(|t| expr_uses_any_local(t, set))
}

fn classify_index(expr: &HirExpr, iv: usize, inner: &HashSet<usize>, varying: &HashSet<usize>) -> IndexPattern {
    if !expr_uses_any_local(expr, varying) {
        return IndexPattern::Uniform;
    }
    match &expr.kind {
        HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(id),
            ..
        }) if *id == iv => IndexPattern::UnitStride(OffsetKey::Zero),
        HirExprKind::Binary {
            op: ks_syntax::BinOp::Add,
            lhs,
            rhs,
        } => {
            let l_is_iv = matches!(
                &lhs.kind,
                HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(id),
                    ..
                }) if *id == iv
            );
            let r_is_iv = matches!(
                &rhs.kind,
                HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(id),
                    ..
                }) if *id == iv
            );
            if l_is_iv && !expr_uses_any_local(rhs, varying) {
                IndexPattern::UnitStride(extract_offset_key(rhs, inner))
            } else if r_is_iv && !expr_uses_any_local(lhs, varying) {
                IndexPattern::UnitStride(extract_offset_key(lhs, inner))
            } else {
                IndexPattern::Unsupported
            }
        }
        HirExprKind::Binary { op: ks_syntax::BinOp::Sub, lhs, rhs }
            if matches!(&lhs.kind, HirExprKind::Place(HirPlace { kind: HirPlaceKind::Local(id), .. }) if *id == iv)
                && !expr_uses_any_local(rhs, varying) =>
        {
            IndexPattern::UnitStride(match extract_offset_key(rhs, inner) {
                key @ (OffsetKey::Zero | OffsetKey::Opaque) => key,
                key => OffsetKey::Minus(Box::new(key)),
            })
        }
        _ => IndexPattern::Unsupported,
    }
}

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_vector_for(
        &mut self,
        var: &str,
        start: &Expr,
        end: &Expr,
        width_opt: Option<usize>,
        body: &Block,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let width = width_opt.unwrap_or(4);
        if !matches!(width, 2 | 4 | 8 | 16) {
            return Err(vec_err(
                format!("`vector for` width must be 2, 4, 8, or 16, found `{width}`"),
                span,
            ));
        }

        let end_hint = self
            .infer_int_hint(end)
            .or_else(|| self.infer_int_hint(start))
            .or_else(|| {
                if super::stmts::block_uses_var_as_index(body, var) {
                    Some(Ty::Usize)
                } else {
                    None
                }
            });
        let (s, e) = self.check_range_bounds(start, end, end_hint)?;
        let loop_ty = s.ty.clone();
        if !matches!(loop_ty, Ty::Usize | Ty::I64) {
            return Err(vec_err(
                format!(
                    "`vector for` range bounds must be `usize` or `i64`, found `{}`",
                    loop_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        }
        if e.ty != loop_ty {
            return Err(vec_err(
                format!(
                    "`vector for` range bounds must both have type `{}`",
                    loop_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        }

        let locals_before = self.locals.len();
        self.scopes.push(HashMap::new());
        let var_local = self.add_local(var.to_string(), loop_ty, false, false);
        let hir_body = self.check_for_body(body, var_local)?;
        self.scopes.pop();

        let is_place = |l: &&HirLocal| l.name.starts_with(PLACE_LOCAL);
        if let Some(l) = self.locals[locals_before..].iter().find(is_place) {
            return Err(vec_err(
                format!(
                    "`vector for` does not support place results (`{}` returns `{}`); read the value before the loop",
                    l.name.trim_start_matches(PLACE_LOCAL),
                    l.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                body.span,
            ));
        }

        // Collect all locals declared inside the `vector for` body.
        let mut inner_locals: HashSet<usize> = HashSet::new();
        for lid in locals_before..self.locals.len() {
            inner_locals.insert(lid);
        }
        let mut varying: HashSet<usize> = inner_locals.clone();
        varying.insert(var_local);

        // Pass 1: collect all outer containers and their written unit-stride offsets so we can
        // detect loop-carried array dependencies (e.g. `a[i + 1] = a[i] + 1.0`, `a[i] = a[i - 1] + 1.0`).
        let mut written_containers: HashMap<usize, Vec<OffsetKey>> = HashMap::new();
        self.verify_vec_block(
            &hir_body,
            var_local,
            &inner_locals,
            &varying,
            false,
            &mut written_containers,
            true,
        )?;
        // Pass 2: verify reads against `written_containers` as well.
        self.verify_vec_block(
            &hir_body,
            var_local,
            &inner_locals,
            &varying,
            false,
            &mut written_containers,
            false,
        )?;

        Ok(HirExpr {
            kind: HirExprKind::VectorFor {
                var_local,
                start: Box::new(s),
                end: Box::new(e),
                width,
                body: hir_body,
            },
            ty: Ty::Unit,
            span,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_vec_block(
        &self,
        block: &HirBlock,
        iv: usize,
        inner_locals: &HashSet<usize>,
        varying: &HashSet<usize>,
        in_divergent: bool,
        written_containers: &mut HashMap<usize, Vec<OffsetKey>>,
        collect_writes_only: bool,
    ) -> Result<(), SemaError> {
        for stmt in &block.stmts {
            self.verify_vec_stmt(
                stmt,
                iv,
                inner_locals,
                varying,
                in_divergent,
                written_containers,
                collect_writes_only,
            )?;
        }
        if let Some(tail) = &block.tail {
            self.verify_vec_expr(
                tail,
                iv,
                inner_locals,
                varying,
                in_divergent,
                written_containers,
                collect_writes_only,
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_vec_stmt(
        &self,
        stmt: &HirStmt,
        iv: usize,
        inner_locals: &HashSet<usize>,
        varying: &HashSet<usize>,
        in_divergent: bool,
        written_containers: &mut HashMap<usize, Vec<OffsetKey>>,
        collect_writes_only: bool,
    ) -> Result<(), SemaError> {
        match stmt {
            HirStmt::Let { local_id, value } => {
                let HirLocal { name, ty, .. } = &self.locals[*local_id];
                // A table that is known before the program runs.
                if name == "__table" {
                    return Err(vec_err("`vector for` contains an expression that cannot be vectorized", value.span));
                }
                if !is_vec_primitive(ty) {
                    return Err(vec_err(
                        format!(
                            "`vector for` cannot vectorize local `{}` of non-primitive type `{}`",
                            self.locals[*local_id].name,
                            ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        value.span,
                    ));
                }
                self.verify_vec_expr(
                    value,
                    iv,
                    inner_locals,
                    varying,
                    in_divergent,
                    written_containers,
                    collect_writes_only,
                )
            }
            HirStmt::Assign { target, op, value, .. } => {
                self.verify_vec_expr(
                    value,
                    iv,
                    inner_locals,
                    varying,
                    in_divergent,
                    written_containers,
                    collect_writes_only,
                )?;
                match &target.kind {
                    HirPlaceKind::Local(id) => {
                        if !inner_locals.contains(id) {
                            return Err(vec_err(
                                format!(
                                    "`vector for` cannot write to outer variable `{}` (loop-carried dependency)",
                                    self.locals[*id].name
                                ),
                                target.span,
                            ));
                        }
                        if !is_vec_primitive(&target.ty) {
                            return Err(vec_err(
                                format!(
                                    "`vector for` cannot assign non-primitive type `{}`",
                                    target.ty.display(&self.mono.structs, &self.mono.enums)
                                ),
                                target.span,
                            ));
                        }
                        if *op != AssignOp::Assign && !target.ty.is_numeric() {
                            return Err(vec_err(
                                "`vector for` compound assignment requires numeric type",
                                target.span,
                            ));
                        }
                        Ok(())
                    }
                    HirPlaceKind::Index { base, index } => {
                        if in_divergent {
                            return Err(vec_err(
                                "`vector for` cannot store to memory inside divergent `if`/`while` (assign to a local and store after)",
                                target.span,
                            ));
                        }
                        let root = place_root_local(base);
                        let elem_ty = is_indexable_container(&base.ty, &self.mono.structs)
                            .ok_or_else(|| {
                                vec_err(
                                    format!(
                                        "`vector for` cannot store into unsupported container `{}`",
                                        self.locals[root].name
                                    ),
                                    target.span,
                                )
                            })?;
                        if !is_vec_primitive(&elem_ty) {
                            return Err(vec_err(
                                format!(
                                    "`vector for` cannot vectorize stores of non-primitive element type `{}`",
                                    elem_ty.display(&self.mono.structs, &self.mono.enums)
                                ),
                                target.span,
                            ));
                        }
                        self.check_vec_base(base, index, varying)?;
                        let pat = classify_index(index, iv, inner_locals, varying);
                        let is_minus = matches!(index.kind, HirExprKind::Binary { op: ks_syntax::BinOp::Sub, .. });
                        let (IndexPattern::UnitStride(write_off), false) = (pat, is_minus) else {
                            return Err(vec_err(
                                format!(
                                    "`vector for` requires unit-stride index (`{}` or `base + {}`) on store to `{}`",
                                    self.locals[iv].name,
                                    self.locals[iv].name,
                                    self.locals[root].name
                                ),
                                index.span,
                            ));
                        };
                        // Lane by lane, the last write to an element is the one of the last lane, and not of the last round of the inner loop.
                        if let Some(id) = inner_locals.iter().filter(|id| !varying.contains(id) && expr_uses_any_local(index, &HashSet::from([**id]))).min() {
                            return Err(vec_err(
                                format!(
                                    "`vector for` cannot store to `{}` at an index with the inner loop variable `{}`: lanes would write the same element in another order",
                                    self.locals[root].name, self.locals[*id].name
                                ),
                                index.span,
                            ));
                        }
                        if collect_writes_only {
                            let offs = written_containers.entry(root).or_default();
                            if write_off == OffsetKey::Opaque || !offs.contains(&write_off) {
                                offs.push(write_off);
                            }
                        } else if let Some(offs) = written_containers.get(&root)
                            && offs.iter().any(|o| *o != write_off || (*o == OffsetKey::Opaque && offs.len() > 1))
                        {
                            return Err(vec_err(
                                format!(
                                    "`vector for` has loop-carried dependency on `{}` (writes at different unit-stride offsets)",
                                    self.locals[root].name
                                ),
                                target.span,
                            ));
                        }
                        Ok(())
                    }
                    _ => Err(vec_err(
                        "`vector for` only supports assignments to inner locals or unit-stride array/slice/list elements",
                        target.span,
                    )),
                }
            }
            HirStmt::For {
                var_local,
                start,
                end,
                body,
            } => {
                if expr_uses_any_local(start, varying) || expr_uses_any_local(end, varying) {
                    return Err(vec_err(
                        "`vector for` inner `for` loop bounds must be uniform (use `while` for lane-divergent loops)",
                        start.span,
                    ));
                }
                self.verify_vec_expr(
                    start,
                    iv,
                    inner_locals,
                    varying,
                    in_divergent,
                    written_containers,
                    collect_writes_only,
                )?;
                self.verify_vec_expr(
                    end,
                    iv,
                    inner_locals,
                    varying,
                    in_divergent,
                    written_containers,
                    collect_writes_only,
                )?;
                // Inner uniform `for` var is uniform across lanes
                let mut inner_varying = varying.clone();
                inner_varying.remove(var_local);
                self.verify_vec_block(
                    body,
                    iv,
                    inner_locals,
                    &inner_varying,
                    in_divergent,
                    written_containers,
                    collect_writes_only,
                )
            }
            HirStmt::While { cond, body } => {
                self.verify_vec_expr(
                    cond,
                    iv,
                    inner_locals,
                    varying,
                    true,
                    written_containers,
                    collect_writes_only,
                )?;
                self.verify_vec_block(
                    body,
                    iv,
                    inner_locals,
                    varying,
                    true,
                    written_containers,
                    collect_writes_only,
                )
            }
            HirStmt::Expr(e) => self.verify_vec_expr(
                e,
                iv,
                inner_locals,
                varying,
                in_divergent,
                written_containers,
                collect_writes_only,
            ),
            HirStmt::Loop { span, .. } => Err(vec_err(
                "`vector for` does not support unbounded `loop` (use `while` with a lane condition)",
                *span,
            )),
            HirStmt::Defer(_, span) | HirStmt::ErrDefer(_, span) => Err(vec_err(
                "`vector for` does not support `defer`/`errdefer`",
                *span,
            )),
            HirStmt::Hold { .. } => Ok(()),
            HirStmt::BindBorrow { place, .. } => Err(vec_err(
                "`vector for` does not support iterator loops inside vector body",
                place.span,
            )),
        }
    }

    /// The container in front of an index has to be the same one for all lanes, and what is computed for it and for the index runs once
    /// for all of them.
    fn check_vec_base(&self, base: &HirPlace, index: &HirExpr, varying: &HashSet<usize>) -> Result<(), SemaError> {
        if place_uses_any_local(base, varying) {
            return Err(vec_err(
                format!(
                    "`vector for` needs the same container in all lanes: the place in front of the last index on `{}` is another one in each",
                    self.locals[place_root_local(base)].name
                ),
                base.span,
            ));
        }
        let mut place = base;
        let mut index = Some(index);
        loop {
            if let Some(index) = index.filter(|i| crate::effects::may_write(i)) {
                return Err(vec_err("`vector for` cannot call non-vectorizable functions (only `sqrt` and primitive casts are allowed)", index.span));
            }
            (place, index) = match &place.kind {
                HirPlaceKind::Index { base, index } => (base, Some(&**index)),
                HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } | HirPlaceKind::DerefCapture(base) => (base, None),
                HirPlaceKind::Local(_) => return Ok(()),
                // It would run once for all lanes.
                HirPlaceKind::Call { .. } => {
                    return Err(vec_err("`vector for` cannot call non-vectorizable functions (only `sqrt` and primitive casts are allowed)", place.span));
                }
            };
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_vec_expr(
        &self,
        expr: &HirExpr,
        iv: usize,
        inner_locals: &HashSet<usize>,
        varying: &HashSet<usize>,
        in_divergent: bool,
        written_containers: &mut HashMap<usize, Vec<OffsetKey>>,
        collect_writes_only: bool,
    ) -> Result<(), SemaError> {
        match &expr.kind {
            HirExprKind::IntLit(_)
            | HirExprKind::U8Lit(_)
            | HirExprKind::UsizeLit(_)
            | HirExprKind::IntVal(_)
            | HirExprKind::FloatLit(_)
            | HirExprKind::BoolLit(_)
            | HirExprKind::UnitLit => Ok(()),
            HirExprKind::Place(place) => match &place.kind {
                HirPlaceKind::Local(id) => {
                    if !is_vec_primitive(&place.ty) {
                        return Err(vec_err(
                            format!(
                                "`vector for` cannot use non-primitive variable `{}` of type `{}`",
                                self.locals[*id].name,
                                place.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            place.span,
                        ));
                    }
                    Ok(())
                }
                HirPlaceKind::Index { base, index } => {
                    let root = place_root_local(base);
                    let elem_ty =
                        is_indexable_container(&base.ty, &self.mono.structs).ok_or_else(|| {
                            vec_err(
                                format!(
                                    "`vector for` cannot index unsupported container `{}`",
                                    self.locals[root].name
                                ),
                                place.span,
                            )
                        })?;
                    if !is_vec_primitive(&elem_ty) {
                        return Err(vec_err(
                            format!(
                                "`vector for` cannot load non-primitive element type `{}`",
                                elem_ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            place.span,
                        ));
                    }
                    self.check_vec_base(base, index, varying)?;
                    let pat = classify_index(index, iv, inner_locals, varying);
                    match pat {
                        IndexPattern::UnitStride(read_off) => {
                            if !collect_writes_only
                                && let Some(write_offs) = written_containers.get(&root)
                                && write_offs.iter().any(|w_off| {
                                    *w_off == OffsetKey::Opaque
                                        || read_off == OffsetKey::Opaque
                                        || *w_off != read_off
                                })
                            {
                                return Err(vec_err(
                                    format!(
                                        "`vector for` has loop-carried dependency on `{}` (read and write at different unit-stride offsets)",
                                        self.locals[root].name
                                    ),
                                    place.span,
                                ));
                            }
                            Ok(())
                        }
                        IndexPattern::Uniform => {
                            if !collect_writes_only && written_containers.contains_key(&root) {
                                return Err(vec_err(
                                    format!(
                                        "`vector for` has loop-carried dependency on `{}` (read at uniform index while written)",
                                        self.locals[root].name
                                    ),
                                    place.span,
                                ));
                            }
                            Ok(())
                        }
                        IndexPattern::Unsupported => {
                            if !collect_writes_only && written_containers.contains_key(&root) {
                                return Err(vec_err(
                                    format!(
                                        "`vector for` has loop-carried dependency on `{}` (read at non-matching index)",
                                        self.locals[root].name
                                    ),
                                    place.span,
                                ));
                            }
                            Err(vec_err(
                                format!(
                                    "`vector for` requires unit-stride or uniform index on `{}` (gather/indirect indexing is not supported)",
                                    self.locals[root].name
                                ),
                                index.span,
                            ))
                        }
                    }
                }
                _ => Err(vec_err(
                    "`vector for` does not support struct/tuple field projections inside vector body",
                    place.span,
                )),
            },
            HirExprKind::Unary { expr: e, .. } => self.verify_vec_expr(
                e,
                iv,
                inner_locals,
                varying,
                in_divergent,
                written_containers,
                collect_writes_only,
            ),
            HirExprKind::Binary { lhs, rhs, .. } => {
                self.verify_vec_expr(
                    lhs,
                    iv,
                    inner_locals,
                    varying,
                    in_divergent,
                    written_containers,
                    collect_writes_only,
                )?;
                self.verify_vec_expr(
                    rhs,
                    iv,
                    inner_locals,
                    varying,
                    in_divergent,
                    written_containers,
                    collect_writes_only,
                )
            }
            HirExprKind::Cast { expr: e, to, .. } => {
                if !is_vec_primitive(to) || !is_vec_primitive(&e.ty) {
                    return Err(vec_err(
                        "`vector for` only supports primitive numeric/bool casts",
                        expr.span,
                    ));
                }
                self.verify_vec_expr(
                    e,
                    iv,
                    inner_locals,
                    varying,
                    in_divergent,
                    written_containers,
                    collect_writes_only,
                )
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                if expr.ty != Ty::Unit && !is_vec_primitive(&expr.ty) {
                    return Err(vec_err(
                        "`vector for` `if` expression must return unit or a primitive type",
                        expr.span,
                    ));
                }
                self.verify_vec_expr(
                    cond,
                    iv,
                    inner_locals,
                    varying,
                    true,
                    written_containers,
                    collect_writes_only,
                )?;
                self.verify_vec_block(
                    then_block,
                    iv,
                    inner_locals,
                    varying,
                    true,
                    written_containers,
                    collect_writes_only,
                )?;
                if let Some(eb) = else_branch {
                    self.verify_vec_expr(
                        eb,
                        iv,
                        inner_locals,
                        varying,
                        true,
                        written_containers,
                        collect_writes_only,
                    )?;
                }
                Ok(())
            }
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => self.verify_vec_block(
                b,
                iv,
                inner_locals,
                varying,
                in_divergent,
                written_containers,
                collect_writes_only,
            ),
            HirExprKind::Call {
                callee: HirCallee::Builtin(Builtin::Sqrt),
                args,
            } => {
                if let Some(HirArg::Value(e)) = args.first() {
                    self.verify_vec_expr(
                        e,
                        iv,
                        inner_locals,
                        varying,
                        in_divergent,
                        written_containers,
                        collect_writes_only,
                    )
                } else {
                    Ok(())
                }
            }
            HirExprKind::Call { .. } | HirExprKind::CallBoxedFn { .. } => Err(vec_err(
                "`vector for` cannot call non-vectorizable functions (only `sqrt` and primitive casts are allowed)",
                expr.span,
            )),
            HirExprKind::Return { .. } => Err(vec_err(
                "`vector for` does not support `return` inside vector loop",
                expr.span,
            )),
            HirExprKind::Break { .. } | HirExprKind::Continue { .. } => Err(vec_err(
                "`vector for` does not support `break`/`continue` (use `while` condition for lane exit)",
                expr.span,
            )),
            HirExprKind::ParFor { .. } | HirExprKind::VectorFor { .. } => Err(vec_err(
                "`vector for` cannot contain nested `par for` or `vector for`",
                expr.span,
            )),
            _ => Err(vec_err(
                "`vector for` contains an expression that cannot be vectorized",
                expr.span,
            )),
        }
    }
}
