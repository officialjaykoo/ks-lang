use std::collections::HashMap;

use ks_syntax::{AssignOp, Block, Expr, ExprKind, Stmt, StmtKind};

use crate::hir::*;

use super::moves::place_root_local;
use super::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_block(
        &mut self,
        block: &Block,
        expected: Option<&Ty>,
    ) -> Result<HirBlock, SemaError> {
        self.scopes.push(HashMap::new());
        let mut stmts = Vec::with_capacity(block.stmts.len());
        for s in &block.stmts {
            self.check_stmt(s, &mut stmts)?;
        }
        let (tail, ty) = if let Some(t) = &block.tail {
            let e = self.check_expr(t, expected)?;
            let e = self.consume_if_non_copy(e);
            let ty = e.ty.clone();
            (Some(Box::new(e)), ty)
        } else {
            (None, Ty::Unit)
        };
        self.scopes.pop();
        Ok(HirBlock { stmts, tail, ty })
    }

    pub(super) fn check_stmt(
        &mut self,
        stmt: &Stmt,
        out: &mut Vec<HirStmt>,
    ) -> Result<(), SemaError> {
        match &stmt.kind {
            StmtKind::Binding {
                mutable,
                name,
                ty,
                value,
            } => {
                let expected = match ty {
                    Some(t) => Some(self.mono.resolve_type(self.mod_id, t, self.subst)?),
                    None => None,
                };
                let val = self.check_expr(value, expected.as_ref())?;
                let val = self.consume_if_non_copy(val);
                if let Some(exp) = &expected
                    && &val.ty != exp
                {
                    return Err(err(
                        format!(
                            "type mismatch: expected `{}`, found `{}`",
                            exp.display(&self.mono.structs, &self.mono.enums),
                            val.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        value.span,
                    ));
                }
                let local_id = self.add_local(name.clone(), val.ty.clone(), *mutable, false);
                out.push(HirStmt::Let {
                    local_id,
                    value: val,
                });
            }
            StmtKind::TupleBinding {
                mutable,
                names,
                ty,
                value,
            } => {
                let expected = match ty {
                    Some(t) => Some(self.mono.resolve_type(self.mod_id, t, self.subst)?),
                    None => None,
                };
                let val = self.check_expr(value, expected.as_ref())?;
                let val = self.consume_if_non_copy(val);
                if let Some(exp) = &expected
                    && &val.ty != exp
                {
                    return Err(err(
                        format!(
                            "type mismatch: expected `{}`, found `{}`",
                            exp.display(&self.mono.structs, &self.mono.enums),
                            val.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        value.span,
                    ));
                }
                let Ty::Tuple(elem_tys) = val.ty.clone() else {
                    return Err(err(
                        format!(
                            "cannot destructure non-tuple type `{}`",
                            val.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        value.span,
                    ));
                };
                if names.len() != elem_tys.len() {
                    return Err(err(
                        format!(
                            "tuple destructuring has {} bindings, expected {}",
                            names.len(),
                            elem_tys.len()
                        ),
                        stmt.span,
                    ));
                }
                let tmp_id = self.add_local("_".into(), val.ty.clone(), false, false);
                out.push(HirStmt::Let {
                    local_id: tmp_id,
                    value: val,
                });
                for (i, (bname, ety)) in names.iter().zip(elem_tys.into_iter()).enumerate() {
                    if bname == "_" {
                        continue;
                    }
                    let elem_local = self.add_local(bname.clone(), ety.clone(), *mutable, false);
                    let place = HirPlace {
                        kind: HirPlaceKind::TupleIndex {
                            base: Box::new(HirPlace {
                                kind: HirPlaceKind::Local(tmp_id),
                                ty: self.locals[tmp_id].ty.clone(),
                                span: stmt.span,
                            }),
                            index: i,
                        },
                        ty: ety.clone(),
                        span: stmt.span,
                    };
                    out.push(HirStmt::Let {
                        local_id: elem_local,
                        value: HirExpr {
                            kind: HirExprKind::Place(place),
                            ty: ety,
                            span: stmt.span,
                        },
                    });
                }
            }
            StmtKind::Assign { target, op, value } => {
                let is_direct_reinit =
                    *op == AssignOp::Assign && matches!(target.kind, ExprKind::Ident(_));
                let place = self.check_place_inner(target, !is_direct_reinit)?;
                let root = place_root_local(&place);
                let is_slice_mut_write = matches!(
                    &place.kind,
                    HirPlaceKind::Index { base, .. } if matches!(base.ty, Ty::SliceMut(_))
                );
                let is_slice_ro_write = matches!(
                    &place.kind,
                    HirPlaceKind::Index { base, .. } if matches!(base.ty, Ty::Slice(_))
                );
                if is_slice_ro_write {
                    return Err(err(
                        "cannot mutate through read-only `Slice[T]`; use `SliceMut[T]`",
                        target.span,
                    ));
                }
                if !is_slice_mut_write && !self.locals[root].mutable {
                    return Err(err(
                        format!(
                            "cannot mutate immutable binding `{}` (declare it with `var`)",
                            self.locals[root].name
                        ),
                        target.span,
                    ));
                }
                let val = self.check_expr(value, Some(&place.ty))?;
                let val = self.consume_if_non_copy(val);
                if val.ty != place.ty {
                    return Err(err(
                        format!(
                            "assignment type mismatch: expected `{}`, found `{}`",
                            place.ty.display(&self.mono.structs, &self.mono.enums),
                            val.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        value.span,
                    ));
                }
                if *op != AssignOp::Assign && !place.ty.is_numeric() {
                    return Err(err(
                        "compound assignment requires a numeric type",
                        stmt.span,
                    ));
                }
                if is_direct_reinit {
                    self.moved[root] = false;
                }
                out.push(HirStmt::Assign {
                    target: place,
                    op: *op,
                    value: val,
                });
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
                            loop_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        stmt.span,
                    ));
                }
                self.scopes.push(HashMap::new());
                let var_local = self.add_local(var.clone(), loop_ty, false, false);
                let hir_body = self.check_block(body, Some(&Ty::Unit))?;
                self.scopes.pop();
                out.push(HirStmt::For {
                    var_local,
                    start: s,
                    end: e,
                    body: hir_body,
                });
            }
            StmtKind::While { cond, body } => {
                let c = self.check_expr(cond, Some(&Ty::Bool))?;
                if c.ty != Ty::Bool {
                    return Err(err("`while` condition must be `bool`", cond.span));
                }
                let b = self.check_block(body, Some(&Ty::Unit))?;
                out.push(HirStmt::While { cond: c, body: b });
            }
            StmtKind::Loop { body } => {
                let b = self.check_block(body, Some(&Ty::Unit))?;
                out.push(HirStmt::Loop { body: b });
            }
            StmtKind::Defer(body) => {
                let prev = self.in_defer;
                self.in_defer = true;
                let res = self.check_block(body, Some(&Ty::Unit));
                self.in_defer = prev;
                let hb = res?;
                out.push(HirStmt::Defer(hb));
            }
            StmtKind::ErrDefer(body) => {
                let is_result_ret = matches!(
                    self.ret_ty,
                    Ty::Enum(eid)
                        if self.mono.enum_origin[eid].0 == super::modules::PRELUDE_MOD
                            && self.mono.enum_origin[eid].1 == "Result"
                );
                if !is_result_ret {
                    return Err(err(
                        "`errdefer` may only be used in a function returning `Result[T, E]`",
                        stmt.span,
                    ));
                }
                let prev = self.in_defer;
                self.in_defer = true;
                let res = self.check_block(body, Some(&Ty::Unit));
                self.in_defer = prev;
                let hb = res?;
                out.push(HirStmt::ErrDefer(hb));
            }
            StmtKind::Expr(e) => out.push(HirStmt::Expr(self.check_expr(e, None)?)),
        }
        Ok(())
    }

    pub(super) fn infer_int_hint(&self, expr: &Expr) -> Option<Ty> {
        match &expr.kind {
            ExprKind::IntLit(_, Some(suf)) => {
                Ty::from_primitive_name(suf).filter(|t| t.is_int())
            }
            ExprKind::Ident(name) => self
                .lookup_local(name)
                .map(|id| self.locals[id].ty.clone())
                .filter(|t| t.is_int()),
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
                            b.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        expr.span,
                    ));
                };
                let (idx, fty) = self.mono.structs[sid]
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, (n, _))| n == field)
                    .map(|(i, (_, t))| (i, t.clone()))
                    .ok_or_else(|| {
                        err(
                            format!(
                                "no field `{field}` on type `{}`",
                                self.mono.structs[sid].name
                            ),
                            expr.span,
                        )
                    })?;
                Ok(HirPlace {
                    kind: HirPlaceKind::Field {
                        base: Box::new(b),
                        field_idx: idx,
                    },
                    ty: fty,
                    span: expr.span,
                })
            }
            ExprKind::TupleIndex { base, index } => {
                let b = self.check_place_inner(base, require_live)?;
                let Ty::Tuple(elems) = &b.ty else {
                    return Err(err(
                        format!(
                            "tuple index `.{index}` on non-tuple type `{}`",
                            b.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        expr.span,
                    ));
                };
                let ety = elems.get(*index).cloned().ok_or_else(|| {
                    err(
                        format!(
                            "tuple index `.{index}` out of bounds for tuple of length {}",
                            elems.len()
                        ),
                        expr.span,
                    )
                })?;
                Ok(HirPlace {
                    kind: HirPlaceKind::TupleIndex {
                        base: Box::new(b),
                        index: *index,
                    },
                    ty: ety,
                    span: expr.span,
                })
            }
            ExprKind::Index { base, index } => {
                let b = self.check_place_inner(base, require_live)?;
                let elem_ty = match &b.ty {
                    Ty::Array { elem, .. } | Ty::Slice(elem) | Ty::SliceMut(elem) => {
                        (**elem).clone()
                    }
                    _ => {
                        return Err(err(
                            format!(
                                "cannot index type `{}`",
                                b.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            expr.span,
                        ));
                    }
                };
                let idx = self.check_expr(index, Some(&Ty::Usize))?;
                if idx.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "array index must be `usize`, found `{}`",
                            idx.ty.display(&self.mono.structs, &self.mono.enums)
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
        StmtKind::Binding { value, .. } | StmtKind::TupleBinding { value, .. } => {
            expr_uses_var_as_index(value, var)
        }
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
        StmtKind::Loop { body } | StmtKind::Defer(body) | StmtKind::ErrDefer(body) => {
            block_uses_var_as_index(body, var)
        }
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
        ExprKind::Slice { base, start, end } => {
            expr_uses_var_as_index(base, var)
                || start.as_ref().is_some_and(|e| expr_uses_var_as_index(e, var))
                || end.as_ref().is_some_and(|e| expr_uses_var_as_index(e, var))
        }
        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => {
            expr_uses_var_as_index(base, var)
        }
        ExprKind::MethodCall { base, args, .. } => {
            expr_uses_var_as_index(base, var)
                || args.iter().any(|a| expr_uses_var_as_index(&a.expr, var))
        }
        ExprKind::Call { args, .. } => args.iter().any(|a| expr_uses_var_as_index(&a.expr, var)),
        ExprKind::ArrayLit(elems) | ExprKind::TupleLit(elems) => {
            elems.iter().any(|e| expr_uses_var_as_index(e, var))
        }
        ExprKind::StructLit { fields, .. } => {
            fields.iter().any(|f| expr_uses_var_as_index(&f.value, var))
        }
        ExprKind::Unary { expr, .. } | ExprKind::Move(expr) | ExprKind::Try(expr) => {
            expr_uses_var_as_index(expr, var)
        }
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
        _ => false,
    }
}
