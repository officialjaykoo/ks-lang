use std::collections::HashMap;

use ks_syntax::{AssignOp, BinOp, Block, Expr, ExprKind, Span, Stmt, StmtKind, UnaryOp};

use crate::hir::*;

use super::items::resolve_type;
use super::moves::{place_root_local, try_expr_root_local};
use super::{err, FnChecker, SemaError};

impl<'a> FnChecker<'a> {
    pub(super) fn check_block(
        &mut self,
        block: &Block,
        expected: Option<&Ty>,
    ) -> Result<HirBlock, SemaError> {
        self.scopes.push(HashMap::new());
        let mut stmts = Vec::with_capacity(block.stmts.len());
        for s in &block.stmts {
            stmts.push(self.check_stmt(s)?);
        }
        let (tail, ty) = if let Some(t) = &block.tail {
            let e = self.check_expr(t, expected)?;
            let ty = e.ty.clone();
            (Some(Box::new(e)), ty)
        } else {
            (None, Ty::Unit)
        };
        self.scopes.pop();
        Ok(HirBlock { stmts, tail, ty })
    }

    pub(super) fn check_stmt(&mut self, stmt: &Stmt) -> Result<HirStmt, SemaError> {
        match &stmt.kind {
            StmtKind::Binding {
                mutable,
                name,
                ty,
                value,
            } => {
                let expected = match ty {
                    Some(t) => Some(resolve_type(t, self.struct_map, self.enum_map)?),
                    None => None,
                };
                let val = self.check_expr(value, expected.as_ref())?;
                if let Some(exp) = &expected
                    && &val.ty != exp
                {
                    return Err(err(
                        format!(
                            "type mismatch: expected `{}`, found `{}`",
                            exp.display(self.structs, self.enums),
                            val.ty.display(self.structs, self.enums)
                        ),
                        value.span,
                    ));
                }
                let local_id = self.add_local(name.clone(), val.ty.clone(), *mutable, false);
                Ok(HirStmt::Let {
                    local_id,
                    value: val,
                })
            }
            StmtKind::Assign { target, op, value } => {
                let is_direct_reinit =
                    *op == AssignOp::Assign && matches!(target.kind, ExprKind::Ident(_));
                let place = self.check_place_inner(target, !is_direct_reinit)?;
                let root = place_root_local(&place);
                if !self.locals[root].mutable {
                    return Err(err(
                        format!(
                            "cannot mutate immutable binding `{}` (declare it with `var`)",
                            self.locals[root].name
                        ),
                        target.span,
                    ));
                }
                let val = self.check_expr(value, Some(&place.ty))?;
                if val.ty != place.ty {
                    return Err(err(
                        format!(
                            "assignment type mismatch: expected `{}`, found `{}`",
                            place.ty.display(self.structs, self.enums),
                            val.ty.display(self.structs, self.enums)
                        ),
                        value.span,
                    ));
                }
                if *op != AssignOp::Assign
                    && !matches!(place.ty, Ty::F64 | Ty::I64 | Ty::Usize | Ty::U8)
                {
                    return Err(err(
                        "compound assignment requires a numeric type",
                        stmt.span,
                    ));
                }
                if is_direct_reinit {
                    self.moved[root] = false;
                }
                Ok(HirStmt::Assign {
                    target: place,
                    op: *op,
                    value: val,
                })
            }
            StmtKind::For {
                var,
                start,
                end,
                body,
            } => {
                let end_hint = self
                    .infer_int_hint(end)
                    .or_else(|| self.infer_int_hint(start))
                    .or_else(|| {
                        if block_uses_var_as_index(body, var) {
                            Some(Ty::Usize)
                        } else {
                            None
                        }
                    });
                let loop_ty = end_hint.unwrap_or(Ty::I64);
                let s = self.check_expr(start, Some(&loop_ty))?;
                let e = self.check_expr(end, Some(&loop_ty))?;
                if s.ty != loop_ty || e.ty != loop_ty {
                    return Err(err(
                        format!(
                            "`for` range bounds must both have type `{}`",
                            loop_ty.display(self.structs, self.enums)
                        ),
                        stmt.span,
                    ));
                }
                self.scopes.push(HashMap::new());
                let var_local = self.add_local(var.clone(), loop_ty, false, false);
                let hir_body = self.check_block(body, Some(&Ty::Unit))?;
                self.scopes.pop();
                Ok(HirStmt::For {
                    var_local,
                    start: s,
                    end: e,
                    body: hir_body,
                })
            }
            StmtKind::While { cond, body } => {
                let c = self.check_expr(cond, Some(&Ty::Bool))?;
                if c.ty != Ty::Bool {
                    return Err(err("`while` condition must be `bool`", cond.span));
                }
                let b = self.check_block(body, Some(&Ty::Unit))?;
                Ok(HirStmt::While { cond: c, body: b })
            }
            StmtKind::Loop { body } => {
                let b = self.check_block(body, Some(&Ty::Unit))?;
                Ok(HirStmt::Loop { body: b })
            }
            StmtKind::Expr(e) => Ok(HirStmt::Expr(self.check_expr(e, None)?)),
        }
    }

    pub(super) fn infer_int_hint(&self, expr: &Expr) -> Option<Ty> {
        match &expr.kind {
            ExprKind::IntLit(_, Some(suf)) => match suf.as_str() {
                "usize" => Some(Ty::Usize),
                "i64" => Some(Ty::I64),
                "u8" => Some(Ty::U8),
                _ => None,
            },
            ExprKind::Ident(name) => self
                .lookup_local(name)
                .map(|id| self.locals[id].ty.clone())
                .filter(|t| matches!(t, Ty::Usize | Ty::I64 | Ty::U8)),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.infer_int_hint(lhs).or_else(|| self.infer_int_hint(rhs))
            }
            _ => None,
        }
    }

    pub(super) fn check_place(&mut self, expr: &Expr) -> Result<HirPlace, SemaError> {
        self.check_place_inner(expr, true)
    }

    pub(super) fn check_place_inner(
        &mut self,
        expr: &Expr,
        require_live: bool,
    ) -> Result<HirPlace, SemaError> {
        match &expr.kind {
            ExprKind::Ident(name) => {
                let id = self
                    .lookup_local(name)
                    .ok_or_else(|| err(format!("undefined variable `{name}`"), expr.span))?;
                if require_live {
                    self.check_not_moved(id, expr.span)?;
                }
                Ok(HirPlace {
                    kind: HirPlaceKind::Local(id),
                    ty: self.locals[id].ty.clone(),
                    span: expr.span,
                })
            }
            ExprKind::Field { base, field } => {
                let b = self.check_place_inner(base, require_live)?;
                let Ty::Struct(sid) = b.ty else {
                    return Err(err(
                        format!(
                            "field access `.{field}` on non-struct type `{}`",
                            b.ty.display(self.structs, self.enums)
                        ),
                        expr.span,
                    ));
                };
                let (idx, (_, fty)) = self.structs[sid]
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (n, _))| n == field)
                    .ok_or_else(|| {
                        err(
                            format!("no field `{field}` on type `{}`", self.structs[sid].name),
                            expr.span,
                        )
                    })?;
                Ok(HirPlace {
                    kind: HirPlaceKind::Field {
                        base: Box::new(b),
                        field_idx: idx,
                    },
                    ty: fty.clone(),
                    span: expr.span,
                })
            }
            ExprKind::Index { base, index } => {
                let b = self.check_place_inner(base, require_live)?;
                let Ty::Array { elem, .. } = &b.ty else {
                    return Err(err(
                        format!(
                            "cannot index type `{}`",
                            b.ty.display(self.structs, self.enums)
                        ),
                        expr.span,
                    ));
                };
                let elem_ty = (**elem).clone();
                let idx = self.check_expr(index, Some(&Ty::Usize))?;
                if idx.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "array index must be `usize`, found `{}`",
                            idx.ty.display(self.structs, self.enums)
                        ),
                        index.span,
                    ));
                }
                Ok(HirPlace {
                    kind: HirPlaceKind::Index {
                        base: Box::new(b),
                        index: Box::new(idx),
                    },
                    ty: elem_ty,
                    span: expr.span,
                })
            }
            _ => Err(err("expression is not a mutable place", expr.span)),
        }
    }

    pub(super) fn check_expr(
        &mut self,
        expr: &Expr,
        expected: Option<&Ty>,
    ) -> Result<HirExpr, SemaError> {
        let span = expr.span;
        match &expr.kind {
            ExprKind::IntLit(v, suffix) => self.check_int_lit(*v, suffix.as_deref(), expected, span),
            ExprKind::FloatLit(v) => Ok(HirExpr {
                kind: HirExprKind::FloatLit(*v),
                ty: Ty::F64,
                span,
            }),
            ExprKind::BoolLit(v) => Ok(HirExpr {
                kind: HirExprKind::BoolLit(*v),
                ty: Ty::Bool,
                span,
            }),
            ExprKind::StrLit(s) => Ok(HirExpr {
                kind: HirExprKind::StrLit(s.clone()),
                ty: Ty::Str,
                span,
            }),
            ExprKind::UnitLit => Ok(HirExpr {
                kind: HirExprKind::UnitLit,
                ty: Ty::Unit,
                span,
            }),
            ExprKind::Move(inner) => {
                let val = self.check_expr(inner, expected)?;
                if let Some(root) = try_expr_root_local(inner, self) {
                    self.mark_moved(root);
                }
                Ok(val)
            }
            ExprKind::Ident(name) => self.check_ident_expr(expr, name, span),
            ExprKind::Field { base, field } => self.check_field_expr(expr, base, field, span),
            ExprKind::Index { .. } => {
                let place = self.check_place(expr)?;
                let ty = place.ty.clone();
                Ok(HirExpr {
                    kind: HirExprKind::Place(place),
                    ty,
                    span,
                })
            }
            ExprKind::ArrayLit(elems) => self.check_array_lit(elems, expected, span),
            ExprKind::StructLit { name, fields } => self.check_struct_lit(name, fields, span),
            ExprKind::Call { callee, args } => {
                if !self.fn_map.contains_key(callee)
                    && let Some(&(eid, vidx)) = self.variant_map.get(callee)
                {
                    return self.check_variant_call(eid, vidx, args, span);
                }
                self.check_call(callee, args, span)
            }
            ExprKind::MethodCall { base, method, args } => {
                self.check_method_call(base, method, args, expected, span)
            }
            ExprKind::Unary { op, expr: inner } => {
                let he = self.check_expr(inner, expected)?;
                match op {
                    UnaryOp::Neg => {
                        if !matches!(he.ty, Ty::F64 | Ty::I64) {
                            return Err(err("unary `-` requires `f64` or `i64`", span));
                        }
                    }
                    UnaryOp::Not => {
                        if he.ty != Ty::Bool {
                            return Err(err("unary `!` requires `bool`", span));
                        }
                    }
                }
                let ty = he.ty.clone();
                Ok(HirExpr {
                    kind: HirExprKind::Unary {
                        op: *op,
                        expr: Box::new(he),
                    },
                    ty,
                    span,
                })
            }
            ExprKind::Binary { op, lhs, rhs } => self.check_binary(*op, lhs, rhs, expected, span),
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self.check_if(cond, then_block, else_branch.as_deref(), expected, span),
            ExprKind::Match { scrutinee, arms } => {
                self.check_match(scrutinee, arms, expected, span)
            }
            ExprKind::Block(b) => {
                let hb = self.check_block(b, expected)?;
                let ty = hb.ty.clone();
                Ok(HirExpr {
                    kind: HirExprKind::Block(hb),
                    ty,
                    span,
                })
            }
            ExprKind::Return(val) => self.check_return(val.as_deref(), span),
            ExprKind::Break => Ok(HirExpr {
                kind: HirExprKind::Break,
                ty: Ty::Unit,
                span,
            }),
            ExprKind::Continue => Ok(HirExpr {
                kind: HirExprKind::Continue,
                ty: Ty::Unit,
                span,
            }),
        }
    }

    fn check_int_lit(
        &self,
        v: u128,
        suffix: Option<&str>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let ty = match suffix {
            Some("u8") => Ty::U8,
            Some("usize") => Ty::Usize,
            Some("i64") => Ty::I64,
            Some(other) => {
                return Err(err(format!("unsupported integer suffix `{other}`"), span));
            }
            None => match expected {
                Some(Ty::U8) => Ty::U8,
                Some(Ty::Usize) => Ty::Usize,
                _ => Ty::I64,
            },
        };
        let kind = match ty {
            Ty::U8 => HirExprKind::U8Lit(v as u8),
            Ty::Usize => HirExprKind::UsizeLit(v as u64),
            _ => HirExprKind::IntLit(v as i64),
        };
        Ok(HirExpr { kind, ty, span })
    }

    fn check_ident_expr(
        &mut self,
        expr: &Expr,
        name: &str,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if self.lookup_local(name).is_some() {
            let place = self.check_place(expr)?;
            let ty = place.ty.clone();
            return Ok(HirExpr {
                kind: HirExprKind::Place(place),
                ty,
                span,
            });
        }
        if let Some(&(eid, vidx)) = self.variant_map.get(name) {
            if !self.enums[eid].variants[vidx].fields.is_empty() {
                return Err(err(
                    format!("enum variant `{name}` requires field arguments"),
                    span,
                ));
            }
            return Ok(HirExpr {
                kind: HirExprKind::EnumLit {
                    enum_id: eid,
                    variant_idx: vidx,
                    fields: Vec::new(),
                },
                ty: Ty::Enum(eid),
                span,
            });
        }
        Err(err(format!("undefined variable `{name}`"), span))
    }

    fn check_field_expr(
        &mut self,
        expr: &Expr,
        base: &Expr,
        field: &str,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if let ExprKind::Ident(ename) = &base.kind
            && let Some(&eid) = self.enum_map.get(ename)
        {
            let (vidx, vdef) = self.enums[eid]
                .variants
                .iter()
                .enumerate()
                .find(|(_, v)| v.name == field)
                .ok_or_else(|| err(format!("no variant `{field}` on enum `{ename}`"), span))?;
            if !vdef.fields.is_empty() {
                return Err(err(
                    format!("enum variant `{ename}.{field}` requires field arguments"),
                    span,
                ));
            }
            return Ok(HirExpr {
                kind: HirExprKind::EnumLit {
                    enum_id: eid,
                    variant_idx: vidx,
                    fields: Vec::new(),
                },
                ty: Ty::Enum(eid),
                span,
            });
        }
        let place = self.check_place(expr)?;
        let ty = place.ty.clone();
        Ok(HirExpr {
            kind: HirExprKind::Place(place),
            ty,
            span,
        })
    }

    fn check_array_lit(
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
        let elem_ty = first.ty.clone();
        hir_elems.push(first);
        for e in &elems[1..] {
            let he = self.check_expr(e, Some(&elem_ty))?;
            if he.ty != elem_ty {
                return Err(err(
                    format!(
                        "array element mismatch: expected `{}`, found `{}`",
                        elem_ty.display(self.structs, self.enums),
                        he.ty.display(self.structs, self.enums)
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

    fn check_struct_lit(
        &mut self,
        name: &str,
        fields: &[ks_syntax::FieldInit],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if let Some(&sid) = self.struct_map.get(name) {
            let sdef = &self.structs[sid];
            let ordered = self.check_named_fields(name, &sdef.fields, fields, span)?;
            return Ok(HirExpr {
                kind: HirExprKind::StructLit {
                    struct_id: sid,
                    fields: ordered,
                },
                ty: Ty::Struct(sid),
                span,
            });
        }
        if let Some(&(eid, vidx)) = self.variant_map.get(name) {
            let vdef = &self.enums[eid].variants[vidx];
            let ordered = self.check_named_fields(name, &vdef.fields, fields, span)?;
            return Ok(HirExpr {
                kind: HirExprKind::EnumLit {
                    enum_id: eid,
                    variant_idx: vidx,
                    fields: ordered,
                },
                ty: Ty::Enum(eid),
                span,
            });
        }
        Err(err(format!("unknown struct or variant `{name}`"), span))
    }

    fn check_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let hint = expected
            .filter(|t| matches!(t, Ty::U8 | Ty::Usize | Ty::I64 | Ty::F64))
            .cloned()
            .or_else(|| self.infer_int_hint(lhs))
            .or_else(|| self.infer_int_hint(rhs));
        let l = self.check_expr(lhs, hint.as_ref())?;
        let r = self.check_expr(rhs, Some(&l.ty))?;
        if l.ty != r.ty {
            return Err(err(
                format!(
                    "binary operator `{op:?}` type mismatch: `{}` vs `{}`",
                    l.ty.display(self.structs, self.enums),
                    r.ty.display(self.structs, self.enums)
                ),
                span,
            ));
        }
        let ty = match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                if !matches!(l.ty, Ty::F64 | Ty::I64 | Ty::Usize | Ty::U8) {
                    return Err(err("arithmetic operator requires numeric operands", span));
                }
                l.ty.clone()
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => Ty::Bool,
            BinOp::And | BinOp::Or => {
                if l.ty != Ty::Bool {
                    return Err(err("logical operator requires `bool` operands", span));
                }
                Ty::Bool
            }
        };
        Ok(HirExpr {
            kind: HirExprKind::Binary {
                op,
                lhs: Box::new(l),
                rhs: Box::new(r),
            },
            ty,
            span,
        })
    }

    fn check_if(
        &mut self,
        cond: &Expr,
        then_block: &Block,
        else_branch: Option<&Expr>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let c = self.check_expr(cond, Some(&Ty::Bool))?;
        if c.ty != Ty::Bool {
            return Err(err("`if` condition must be `bool`", cond.span));
        }
        let saved_moved = self.moved.clone();
        let tb = self.check_block(then_block, expected)?;
        let then_moved = self.moved.clone();

        self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
        let eb = match else_branch {
            Some(e) => {
                let he = self.check_expr(e, Some(&tb.ty))?;
                if he.ty != tb.ty {
                    return Err(err(
                        format!(
                            "`if`/`else` branch mismatch: `{}` vs `{}`",
                            tb.ty.display(self.structs, self.enums),
                            he.ty.display(self.structs, self.enums)
                        ),
                        e.span,
                    ));
                }
                Some(Box::new(he))
            }
            None => None,
        };
        for i in 0..saved_moved.len() {
            self.moved[i] = then_moved[i] || self.moved[i];
        }
        let ty = if eb.is_some() { tb.ty.clone() } else { Ty::Unit };
        Ok(HirExpr {
            kind: HirExprKind::If {
                cond: Box::new(c),
                then_block: tb,
                else_branch: eb,
            },
            ty,
            span,
        })
    }

    fn check_return(&mut self, val: Option<&Expr>, span: Span) -> Result<HirExpr, SemaError> {
        let expected_ret = self.ret_ty.clone();
        let hv = match val {
            Some(e) => {
                let he = self.check_expr(e, Some(&expected_ret))?;
                if he.ty != expected_ret {
                    return Err(err(
                        format!(
                            "return type mismatch: expected `{}`, found `{}`",
                            expected_ret.display(self.structs, self.enums),
                            he.ty.display(self.structs, self.enums)
                        ),
                        e.span,
                    ));
                }
                Some(Box::new(he))
            }
            None => {
                if expected_ret != Ty::Unit {
                    return Err(err("missing return value", span));
                }
                None
            }
        };
        Ok(HirExpr {
            kind: HirExprKind::Return(hv),
            ty: expected_ret,
            span,
        })
    }

    pub(super) fn check_named_fields(
        &mut self,
        owner: &str,
        expected_fields: &[(String, Ty)],
        inits: &[ks_syntax::FieldInit],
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
                        fty.display(self.structs, self.enums),
                        val.ty.display(self.structs, self.enums)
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
        args: &[ks_syntax::CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let vdef = &self.enums[eid].variants[vidx];
        if args.len() != vdef.fields.len() {
            return Err(err(
                format!(
                    "variant `{}` expects {} arguments, got {}",
                    vdef.name,
                    vdef.fields.len(),
                    args.len()
                ),
                span,
            ));
        }
        let mut ordered: Vec<Option<HirExpr>> = vec![None; vdef.fields.len()];
        for (pos, arg) in args.iter().enumerate() {
            let (idx, fty) = if let Some(name) = &arg.name {
                let (i, (_, t)) = vdef
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (n, _))| n == name)
                    .ok_or_else(|| {
                        err(
                            format!("no field `{name}` on variant `{}`", vdef.name),
                            arg.span,
                        )
                    })?;
                (i, t.clone())
            } else {
                (pos, vdef.fields[pos].1.clone())
            };
            let val = self.check_expr(&arg.expr, Some(&fty))?;
            if val.ty != fty {
                return Err(err(
                    format!(
                        "variant field type mismatch: expected `{}`, found `{}`",
                        fty.display(self.structs, self.enums),
                        val.ty.display(self.structs, self.enums)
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

fn block_uses_var_as_index(block: &Block, var: &str) -> bool {
    block.stmts.iter().any(|s| stmt_uses_var_as_index(s, var))
        || block
            .tail
            .as_ref()
            .is_some_and(|e| expr_uses_var_as_index(e, var))
}

fn stmt_uses_var_as_index(stmt: &Stmt, var: &str) -> bool {
    match &stmt.kind {
        StmtKind::Binding { value, .. } => expr_uses_var_as_index(value, var),
        StmtKind::Assign { target, value, .. } => {
            expr_uses_var_as_index(target, var) || expr_uses_var_as_index(value, var)
        }
        StmtKind::For {
            start, end, body, ..
        } => {
            expr_uses_var_as_index(start, var)
                || expr_uses_var_as_index(end, var)
                || block_uses_var_as_index(body, var)
        }
        StmtKind::While { cond, body } => {
            expr_uses_var_as_index(cond, var) || block_uses_var_as_index(body, var)
        }
        StmtKind::Loop { body } => block_uses_var_as_index(body, var),
        StmtKind::Expr(e) => expr_uses_var_as_index(e, var),
    }
}

fn expr_contains_ident(expr: &Expr, var: &str) -> bool {
    match &expr.kind {
        ExprKind::Ident(n) => n == var,
        ExprKind::Binary { lhs, rhs, .. } => {
            expr_contains_ident(lhs, var) || expr_contains_ident(rhs, var)
        }
        ExprKind::Unary { expr, .. } => expr_contains_ident(expr, var),
        _ => false,
    }
}

fn expr_uses_var_as_index(expr: &Expr, var: &str) -> bool {
    match &expr.kind {
        ExprKind::Index { base, index } => {
            expr_contains_ident(index, var)
                || expr_uses_var_as_index(base, var)
                || expr_uses_var_as_index(index, var)
        }
        ExprKind::Field { base, .. } => expr_uses_var_as_index(base, var),
        ExprKind::MethodCall { base, args, .. } => {
            expr_uses_var_as_index(base, var)
                || args.iter().any(|a| expr_uses_var_as_index(&a.expr, var))
        }
        ExprKind::Call { args, .. } => args.iter().any(|a| expr_uses_var_as_index(&a.expr, var)),
        ExprKind::ArrayLit(elems) => elems.iter().any(|e| expr_uses_var_as_index(e, var)),
        ExprKind::StructLit { fields, .. } => {
            fields.iter().any(|f| expr_uses_var_as_index(&f.value, var))
        }
        ExprKind::Unary { expr, .. } => expr_uses_var_as_index(expr, var),
        ExprKind::Binary { lhs, rhs, .. } => {
            expr_uses_var_as_index(lhs, var) || expr_uses_var_as_index(rhs, var)
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            expr_uses_var_as_index(cond, var)
                || block_uses_var_as_index(then_block, var)
                || else_branch
                    .as_ref()
                    .is_some_and(|e| expr_uses_var_as_index(e, var))
        }
        ExprKind::Match { scrutinee, arms } => {
            expr_uses_var_as_index(scrutinee, var)
                || arms.iter().any(|a| expr_uses_var_as_index(&a.body, var))
        }
        ExprKind::Block(b) => block_uses_var_as_index(b, var),
        ExprKind::Return(Some(e)) => expr_uses_var_as_index(e, var),
        ExprKind::Move(e) => expr_uses_var_as_index(e, var),
        _ => false,
    }
}
