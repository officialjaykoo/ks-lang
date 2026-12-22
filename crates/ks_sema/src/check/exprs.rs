use ks_syntax::{BinOp, Block, Expr, ExprKind, Span, TypeArg, UnaryOp};

use crate::hir::*;

use super::modules::{ResolvedTypeTarget, PRELUDE_MOD};
use super::places::is_control_flow;
use super::prelude::prelude_variant;
use super::traits::binop_operator_trait;
use super::{err, FnChecker, SemaError, PAR_KERNEL_BODY};

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_expr(
        &mut self,
        expr: &Expr,
        expected: Option<&Ty>,
    ) -> Result<HirExpr, SemaError> {
        // The result of a function that returns a place, or an element that an iterator lends out.
        if let Some(want @ Ty::CapturePtr { ty, mutable }) = expected
            && !is_control_flow(&expr.kind)
        {
            if self.ret_ty == *want {
                return self.check_returned_place(expr, ty, *mutable);
            }
            return self.check_lent_element(expr, want);
        }
        let e = self.check_expr_value(expr, expected)?;
        if ends_here(&e) {
            return Ok(never_as(e, expected.cloned().unwrap_or(Ty::Unit)));
        }
        let mut e = self.call_place(expr, e);
        if let Some(want) = expected
            && drops_marks(&e.ty, want)
        {
            // The same value; it only promises less.
            e.ty = want.clone();
        }
        Ok(e)
    }

    fn check_expr_value(
        &mut self,
        expr: &Expr,
        expected: Option<&Ty>,
    ) -> Result<HirExpr, SemaError> {
        let span = expr.span;
        if matches!(expr.kind, ExprKind::Index { .. } | ExprKind::Field { .. } | ExprKind::TupleIndex { .. })
            && let Some(block) = self.table_element(expr)?
        {
            return self.check_expr(&block, expected);
        }
        match &expr.kind {
            ExprKind::IntLit(v, suffix) => {
                self.check_int_lit(*v, suffix.as_deref(), expected, span)
            }
            ExprKind::FloatLit(v, suffix) => {
                let ty = match suffix.as_deref() {
                    Some("f32") => Ty::F32,
                    Some("f64") => Ty::F64,
                    Some(other) => {
                        return Err(err(
                            format!("unknown float literal suffix `{other}` (expected `f32` or `f64`)"),
                            span,
                        ));
                    }
                    None => {
                        if matches!(expected, Some(Ty::F32)) {
                            Ty::F32
                        } else {
                            Ty::F64
                        }
                    }
                };
                Ok(HirExpr {
                    kind: HirExprKind::FloatLit(*v),
                    ty,
                    span,
                })
            }
            ExprKind::BoolLit(v) => Ok(HirExpr {
                kind: HirExprKind::BoolLit(*v),
                ty: Ty::Bool,
                span,
            }),
            ExprKind::CharLit(c) => Ok(HirExpr {
                kind: HirExprKind::CharLit(*c as u32),
                ty: Ty::Char,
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
                if let HirExprKind::Place(ref place) = val.kind {
                    if let HirPlaceKind::Local(id) = place.kind {
                        self.check_can_move(id, span)?;
                        self.mark_moved(id);
                        return Ok(HirExpr {
                            kind: HirExprKind::MoveLocal(id),
                            ty: val.ty,
                            span,
                        });
                    }
                    self.check_call_place_move(place, span)?;
                    if !self.mono.ty_is_copy(&val.ty) {
                        if let Some(moved_field) =
                            self.try_move_field_place(place, &val.ty, span, true)?
                        {
                            return Ok(moved_field);
                        }
                        return Err(err(
                            "cannot move out of indexed or captured place; call `.copy()`",
                            span,
                        ));
                    }
                }
                Ok(val)
            }
            ExprKind::Try(inner) => self.check_try_expr(inner, span),
            ExprKind::Ident(name) => self.check_ident_expr(expr, name, expected, span),
            ExprKind::TypeApp { name, type_args } => {
                // Uppercase comptime constant array indexing (`SQUARES[5usize]`) parses as `TypeApp`.
                if type_args.len() == 1
                    && let Some((Ty::Array { elem, len }, crate::comptime::ComptimeVal::Array(elems))) =
                        self.mono
                            .lookup_comptime_const(self.mod_id, None, name, span)?
                {
                    let idx_opt = match &type_args[0] {
                        TypeArg::ConstInt(n, _) => Some(*n as usize),
                        TypeArg::ConstExpr(e) => {
                            let (_, v) = super::comptime_eval::eval_comptime_expr(
                                self.mono,
                                self.mod_id,
                                self.subst,
                                e,
                                Some(&Ty::Usize),
                            )?;
                            v.as_usize()
                        }
                        TypeArg::Type(t) => {
                            if let ks_syntax::TypeExprKind::Named {
                                qualifier: None,
                                name: idx_name,
                                args: sub_a,
                            } = &t.kind
                                && sub_a.is_empty()
                            {
                                if let Some(Ty::Comptime(v)) = self.subst.get(idx_name) {
                                    v.as_usize()
                                } else if let Some((_, v)) = self.mono.lookup_comptime_const(
                                    self.mod_id,
                                    None,
                                    idx_name,
                                    t.span,
                                )? {
                                    v.as_usize()
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        }
                    };
                    if let Some(idx) = idx_opt {
                        if idx >= len {
                            return Err(err(
                                format!(
                                    "comptime error: array index {idx} out of bounds for `{name}` (len {len})"
                                ),
                                span,
                            ));
                        }
                        return Ok(elems[idx].to_hir_expr(&elem, span));
                    }
                }
                Err(err(
                    format!("unexpected type application `{name}[...]` as value"),
                    span,
                ))
            }
            ExprKind::Field { base, field } => {
                self.check_field_expr(expr, base, field, expected, span)
            }
            ExprKind::TupleIndex { base, index } => {
                self.check_tuple_index_expr(expr, base, *index, span)
            }
            ExprKind::Index { base, index } => self.check_index_expr(expr, base, index, expected, span),
            ExprKind::Slice { base, start, end } => {
                self.check_slice_expr(base, start.as_deref(), end.as_deref(), span)
            }
            ExprKind::ArrayLit(elems) => self.check_array_lit(elems, expected, span),
            ExprKind::TupleLit(elems) => self.check_tuple_lit(elems, expected, span),
            ExprKind::StructLit {
                name,
                type_args,
                fields,
            } => self.check_struct_lit(None, name, type_args, fields, expected, span),
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => {
                if let Some((item, vidx)) = prelude_variant(callee) {
                    let (emod, ename) = self.mono.lang_key(item);
                    return self.check_enum_variant_ctor(
                        emod,
                        &ename,
                        type_args,
                        vidx,
                        args,
                        expected,
                        span,
                    );
                }
                if self
                    .mono
                    .resolve_fn_target(self.mod_id, None, callee, span)?
                    .is_none()
                    && let Some(ename) = self
                        .mono
                        .user_variant_owner
                        .get(&(self.mod_id, callee.clone()))
                {
                    let insert_span = Span {
                        start: span.start,
                        end: span.start,
                    };
                    return Err(super::err_with_fix(
                        format!("enum variant `{callee}` must be qualified as `{ename}.{callee}`"),
                        span,
                        ks_syntax::Fix::single(
                            format!("qualify variant as `{ename}.{callee}`"),
                            ks_syntax::Applicability::MachineApplicable,
                            insert_span,
                            format!("{ename}."),
                        ),
                    ));
                }
                self.check_call(None, callee, type_args, args, expected, span)
            }
            ExprKind::MethodCall {
                base,
                method,
                type_args,
                args,
            } => self.check_method_call(base, method, type_args, args, expected, span),
            ExprKind::CallValue { callee, args } => self.check_call_value(callee, args, span),
            ExprKind::Unary { op, expr: inner } => self.check_unary(*op, inner, expected, span),
            ExprKind::Binary { op, lhs, rhs } => self.check_binary(*op, lhs, rhs, expected, span),
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self.check_if(cond, then_block, else_branch.as_deref(), expected, span),
            ExprKind::Match { scrutinee, arms } => {
                self.check_match(scrutinee, arms, expected, span)
            }
            ExprKind::Closure {
                captures,
                params,
                ret_ty,
                body,
            } => {
                if matches!(expected, Some(Ty::CFn { .. })) {
                    return Err(err(
                        "FFI error: closures cannot be passed as `extern \"C\" fn` callbacks; use a top-level `fn`",
                        span,
                    ));
                }
                self.check_closure(captures, params, ret_ty.as_ref(), body, expected, span)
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
            ExprKind::Unsafe(b) => {
                let prev = self.in_unsafe;
                self.in_unsafe = true;
                let res = self.check_block(b, expected);
                self.in_unsafe = prev;
                let hb = res?;
                let ty = hb.ty.clone();
                Ok(HirExpr {
                    kind: HirExprKind::Block(hb),
                    ty,
                    span,
                })
            }
            ExprKind::Relaxed(b) => {
                let prev = self.in_relaxed;
                self.in_relaxed = true;
                let res = self.check_block(b, expected);
                self.in_relaxed = prev;
                let hb = res?;
                let ty = hb.ty.clone();
                Ok(HirExpr {
                    kind: HirExprKind::Relaxed(hb),
                    ty,
                    span,
                })
            }
            ExprKind::Comptime(b) => {
                let (ty, val) = super::comptime_eval::eval_comptime_block(
                    self.mono,
                    self.mod_id,
                    self.subst,
                    b,
                    expected,
                )
                .map_err(|e| super::comptime_eval::refine_runtime_var_error(self, e, span))?;
                Ok(val.to_hir_expr(&ty, span))
            }
            ExprKind::VectorFor {
                var,
                start,
                end,
                width,
                body,
            } => self.check_vector_for(var, start, end, *width, body, span),
            ExprKind::ParFor {
                idx_var,
                var,
                iter,
                grain,
                reduce,
                body,
            } => self.check_par_for(
                idx_var.as_deref(),
                var,
                iter,
                grain.as_deref(),
                reduce.as_ref(),
                body,
                expected,
                span,
            ),
            ExprKind::TaskGroup { name, body } => self.check_task_group(name, body, expected, span),
            ExprKind::Region { name, body } => self.check_region(name, body, expected, span),
            ExprKind::Return(val) => self.check_return(val.as_deref(), span),
            ExprKind::Break => {
                if self.body_id == PAR_KERNEL_BODY && self.loop_entry_partial.is_empty() {
                    return Err(err(
                        "par for error: `break` is not allowed to exit a `par for` loop",
                        span,
                    ));
                }
                if self.in_defer {
                    return Err(err(
                        "`break` is not allowed inside `defer` or `errdefer`",
                        span,
                    ));
                }
                if let Some(entry) = self.loop_entry_partial.last() {
                    self.check_loop_partial_moves(entry, span)?;
                }
                if let Some(breaks) = self.loop_breaks.last_mut() {
                    *breaks = true;
                }
                let partial_drops = self.snapshot_partial_drops();
                Ok(HirExpr {
                    kind: HirExprKind::Break { partial_drops },
                    ty: Ty::Unit,
                    span,
                })
            }
            ExprKind::Continue => {
                if self.in_defer {
                    return Err(err(
                        "`continue` is not allowed inside `defer` or `errdefer`",
                        span,
                    ));
                }
                if let Some(entry) = self.loop_entry_partial.last() {
                    self.check_loop_partial_moves(entry, span)?;
                }
                let partial_drops = self.snapshot_partial_drops();
                Ok(HirExpr {
                    kind: HirExprKind::Continue { partial_drops },
                    ty: Ty::Unit,
                    span,
                })
            }
            ExprKind::FStr(_) => Err(err(
                "format string cannot be used directly as a value; call `.to_string()`, print it with `io.println(f\"...\")`, or pass to `buf.write_format(f\"...\")`",
                span,
            )),
        }
    }

    fn check_unary(
        &mut self,
        op: UnaryOp,
        inner: &Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let he = self.check_expr(inner, expected)?;
        if he.ty.is_simd() || he.ty.is_mask() {
            return self.check_simd_unary(op, he, span);
        }
        match op {
            UnaryOp::Neg => {
                if he.ty.is_signed_int() || he.ty.is_float() {
                    let ty = he.ty.clone();
                    return Ok(HirExpr {
                        kind: HirExprKind::Unary {
                            op,
                            expr: Box::new(he),
                        },
                        ty,
                        span,
                    });
                }
                let trait_key = self.mono.lang_key(LangItem::Neg);
                if let Some((fid, _)) =
                    self.mono
                        .instantiate_trait_method(&trait_key, &he.ty, "neg", Vec::new(), span)?
                {
                    let ret_ty = self.mono.fn_sigs[fid].ret_ty.clone();
                    return Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Fn(fid),
                            args: vec![HirArg::Value(he)],
                        },
                        ty: ret_ty,
                        span,
                    });
                }
                Err(err(
                    format!(
                        "cannot apply unary `-` to `{}` (implement trait `Neg`)",
                        he.ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    span,
                ))
            }
            UnaryOp::Not => {
                if he.ty == Ty::Bool || he.ty.is_int() {
                    let ty = he.ty.clone();
                    return Ok(HirExpr {
                        kind: HirExprKind::Unary {
                            op,
                            expr: Box::new(he),
                        },
                        ty,
                        span,
                    });
                }
                let trait_key = self.mono.lang_key(LangItem::Not);
                if let Some((fid, _)) =
                    self.mono
                        .instantiate_trait_method(&trait_key, &he.ty, "not", Vec::new(), span)?
                {
                    let ret_ty = self.mono.fn_sigs[fid].ret_ty.clone();
                    return Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Fn(fid),
                            args: vec![HirArg::Value(he)],
                        },
                        ty: ret_ty,
                        span,
                    });
                }
                Err(err(
                    format!(
                        "cannot apply unary `!` to `{}` (implement trait `Not`)",
                        he.ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    span,
                ))
            }
        }
    }

    fn check_try_expr(&mut self, inner: &Expr, span: Span) -> Result<HirExpr, SemaError> {
        if self.body_id == PAR_KERNEL_BODY {
            return Err(err("par for error: `?` is not allowed inside `par for`", span));
        }
        if self.in_defer {
            return Err(err(
                "`?` is not allowed inside `defer` or `errdefer`",
                span,
            ));
        }
        let he = self.check_expr(inner, None)?;
        let he = self.consume_if_non_copy(he)?;
        let Ty::Enum(eid) = he.ty else {
            return Err(err(
                format!(
                    "`?` requires `Option[T]` or `Result[T, E]`, found `{}`",
                    he.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        };
        let (_, orig_name, orig_args) = self.mono.enum_origin[eid].clone();
        match self.mono.enums[eid].lang {
            Some(LangItem::Option) => {
                let Ty::Enum(ret_eid) = self.ret_ty else {
                    return Err(err(
                        "`?` on `Option` requires enclosing function to return `Option`",
                        span,
                    ));
                };
                if self.mono.enums[ret_eid].lang != Some(LangItem::Option) {
                    return Err(err(
                        "`?` on `Option` requires enclosing function to return `Option`",
                        span,
                    ));
                }
                let partial_drops = self.snapshot_partial_drops();
                Ok(HirExpr {
                    kind: HirExprKind::Try {
                        expr: Box::new(he),
                        ok_variant: 0,
                        err_variant: 1,
                        ret_enum_id: ret_eid,
                        is_result: false,
                        partial_drops,
                    },
                    ty: orig_args[0].clone(),
                    span,
                })
            }
            Some(LangItem::Result) => {
                let Ty::Enum(ret_eid) = self.ret_ty else {
                    return Err(err(
                        "`?` on `Result` requires enclosing function to return `Result`",
                        span,
                    ));
                };
                let ret_args = self.mono.enum_origin[ret_eid].2.clone();
                if self.mono.enums[ret_eid].lang != Some(LangItem::Result) {
                    return Err(err(
                        "`?` on `Result` requires enclosing function to return `Result`",
                        span,
                    ));
                }
                if orig_args[1] != ret_args[1] {
                    return Err(err(
                        format!(
                            "`?` error type mismatch: expression has `{}`, function returns `{}`",
                            orig_args[1].display(&self.mono.structs, &self.mono.enums),
                            ret_args[1].display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                let partial_drops = self.snapshot_partial_drops();
                Ok(HirExpr {
                    kind: HirExprKind::Try {
                        expr: Box::new(he),
                        ok_variant: 0,
                        err_variant: 1,
                        ret_enum_id: ret_eid,
                        is_result: true,
                        partial_drops,
                    },
                    ty: orig_args[0].clone(),
                    span,
                })
            }
            _ => Err(err(
                format!("`?` requires `Option[T]` or `Result[T, E]`, found `{orig_name}`"),
                span,
            )),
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
            Some(suf) => Ty::from_primitive_name(suf)
                .filter(|t| t.is_int())
                .ok_or_else(|| err(format!("unsupported integer suffix `{suf}`"), span))?,
            None => match expected {
                Some(t) if t.is_int() => t.clone(),
                _ => Ty::I64,
            },
        };
        let kind = match ty {
            Ty::U8 => HirExprKind::U8Lit(v as u8),
            Ty::Usize => HirExprKind::UsizeLit(v as u64),
            Ty::I64 => HirExprKind::IntLit(v as i64),
            _ => HirExprKind::IntVal(v),
        };
        Ok(HirExpr { kind, ty, span })
    }

    /// The element of the array constant `name`, if `index` is known at compile time.
    fn known_table_element(
        &mut self,
        name: &str,
        index: &Expr,
        span: Span,
    ) -> Result<Option<HirExpr>, SemaError> {
        if self.lookup_local(name).is_some() || self.capture_map.contains_key(name) {
            return Ok(None);
        }
        let Some((Ty::Array { elem, len }, crate::comptime::ComptimeVal::Array(elems))) =
            self.mono.lookup_comptime_const(self.mod_id, None, name, span)?
        else {
            return Ok(None);
        };
        let known = super::comptime_eval::eval_comptime_expr(self.mono, self.mod_id, self.subst, index, Some(&Ty::Usize));
        let Some(idx) = known.ok().and_then(|(_, v)| v.as_usize()) else {
            return Ok(None);
        };
        match elems.get(idx) {
            Some(val) => Ok(Some(val.to_hir_expr(&elem, span))),
            None => Err(err(
                format!("comptime error: array index {idx} out of bounds for `{name}` (len {len})"),
                span,
            )),
        }
    }

    /// `{ let __table = NAME; __table[i].f }` for a part of the array constant `NAME`, or the same
    /// with `NAME[3]` for `NAME`. Codegen keeps large constants in static memory.
    fn table_element(&mut self, expr: &Expr) -> Result<Option<Expr>, SemaError> {
        let mut root = expr;
        let mut depth = 0;
        while let ExprKind::Index { base, .. } | ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } =
            &root.kind
        {
            if let (ExprKind::Index { index, .. }, ExprKind::Ident(name)) = (&root.kind, &base.kind)
                && self.known_table_element(name, index, root.span)?.is_some()
            {
                break;
            }
            root = base;
            depth += 1;
        }
        if let ExprKind::Ident(name) = &root.kind {
            let is_table = self.lookup_local(name).is_none()
                && !self.capture_map.contains_key(name)
                && matches!(
                    self.mono.lookup_comptime_const(self.mod_id, None, name, root.span)?,
                    Some((Ty::Array { .. }, _))
                );
            if !is_table {
                return Ok(None);
            }
        } else if !matches!(root.kind, ExprKind::Index { .. }) {
            return Ok(None);
        }
        if depth == 0 {
            return Ok(None);
        }
        let local = "__table".to_string();
        let mut place = expr.clone();
        let mut node = &mut place;
        for _ in 0..depth {
            let (ExprKind::Index { base, .. } | ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. }) =
                &mut node.kind
            else {
                unreachable!("walked down above");
            };
            node = base;
        }
        node.kind = ExprKind::Ident(local.clone());
        let binding = ks_syntax::StmtKind::Binding { mutable: false, name: local, ty: None, value: root.clone() };
        let block = Block {
            stmts: vec![ks_syntax::Stmt { kind: binding, span: root.span }],
            tail: Some(Box::new(place)),
            span: expr.span,
        };
        Ok(Some(Expr { kind: ExprKind::Block(block), span: expr.span }))
    }

    fn check_index_expr(
        &mut self,
        expr: &Expr,
        base: &Expr,
        index: &Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if let ExprKind::Ident(name) = &base.kind
            && let Some(known) = self.known_table_element(name, index, span)?
        {
            return Ok(known);
        }
        let base_ty = self.peek_expr_type(base)?;
        let owns_buffer = self.mono.list_elem_ty(&base_ty).is_some()
            || (self.mono.is_deque(&base_ty)
                && matches!(base_ty, Ty::Struct(id) if !self.mono.ty_is_copy(&self.mono.struct_origin[id].2[0])));
        if matches!(base_ty, Ty::Array { .. } | Ty::Slice(_) | Ty::SliceMut(_))
            || (owns_buffer && self.is_place_expr(base)?)
        {
            let place = self.check_place(expr)?;
            let ty = place.ty.clone();
            return Ok(HirExpr {
                kind: HirExprKind::Place(place),
                ty,
                span,
            });
        }
        if let Some(taken) = self.take_from_temporary(base, index, &base_ty, span)? {
            return self.check_expr(&taken, expected);
        }
        if matches!(base_ty, Ty::Struct(_) | Ty::Enum(_)) {
            let trait_key = self.mono.lang_key(LangItem::Index);
            if let Some((fid, _)) = self.mono.instantiate_trait_method(
                &trait_key,
                &base_ty,
                "index",
                Vec::new(),
                span,
            )? {
                let idx_ty = self.mono.fn_sigs[fid].params[1].1.clone();
                let ret_ty = self.mono.fn_sigs[fid].ret_ty.clone();
                let b_val = self.check_expr(base, Some(&base_ty))?;
                let i_val = self.check_expr(index, Some(&idx_ty))?;
                if i_val.ty != idx_ty {
                    return Err(err(
                        format!(
                            "index type mismatch: expected `{}`, found `{}`",
                            idx_ty.display(&self.mono.structs, &self.mono.enums),
                            i_val.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        index.span,
                    ));
                }
                return Ok(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(fid),
                        args: vec![HirArg::Value(b_val), HirArg::Value(i_val)],
                    },
                    ty: ret_ty,
                    span,
                });
            }
        }
        Err(err(
            format!(
                "cannot index type `{}` (implement trait `Index`)",
                base_ty.display(&self.mono.structs, &self.mono.enums)
            ),
            span,
        ))
    }

    fn check_ident_expr(
        &mut self,
        expr: &Expr,
        name: &str,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if self.lookup_local(name).is_some() || self.capture_map.contains_key(name) {
            let place = self.check_place(expr)?;
            let ty = place.ty.clone();
            return Ok(HirExpr {
                kind: HirExprKind::Place(place),
                ty,
                span,
            });
        }
        if let Some(Ty::Comptime(val)) = self.subst.get(name) {
            let ty = val.inferred_ty();
            return Ok(val.to_hir_expr(&ty, span));
        }
        if let Some((cty, cval)) =
            self.mono
                .lookup_comptime_const(self.mod_id, None, name, span)?
        {
            return Ok(cval.to_hir_expr(&cty, span));
        }
        if let Some((item, vidx)) = prelude_variant(name) {
            let (emod, ename) = self.mono.lang_key(item);
            return self.check_unit_enum_variant(emod, &ename, &[], vidx, expected, span);
        }
        if let Some(ename) = self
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
        if let Some((fn_mod, fn_name)) = self.mono.resolve_fn_target(self.mod_id, None, name, span)? {
            let (_, _, def) = self.mono.fn_defs[&(fn_mod, fn_name.clone())];
            if def.generics.is_empty() {
                let fid = self.mono.instantiate_fn(fn_mod, &fn_name, Vec::new(), span)?;
                if let Some(Ty::CFn {
                    params: exp_params,
                    ret: exp_ret,
                }) = expected
                {
                    let sig = &self.mono.fn_sigs[fid];
                    let params_ok = sig.params.len() == exp_params.len()
                        && sig
                            .params
                            .iter()
                            .zip(exp_params.iter())
                            .all(|((conv, ty), ep)| *conv == ks_syntax::ParamConv::Let && ty == ep);
                    if !params_ok || &sig.ret_ty != exp_ret.as_ref() {
                        return Err(err(
                            format!(
                                "FFI error: function `{name}` signature does not match callback type `{}`",
                                expected.unwrap().display(&self.mono.structs, &self.mono.enums)
                            ),
                            span,
                        ));
                    }
                    self.mono.c_abi_fns.insert(fid);
                    return Ok(HirExpr {
                        kind: HirExprKind::CFnPtr(fid),
                        ty: expected.unwrap().clone(),
                        span,
                    });
                }
                if def.is_unsafe {
                    return Err(err(
                        format!(
                            "unsafe operation: cannot use `unsafe fn {fn_name}` as a safe function value (wrap it in a closure with an `unsafe` block instead)"
                        ),
                        span,
                    ));
                }
                if self.mono.fn_sigs[fid].ret_ty == Ty::Never {
                    let mut e = err(format!("`{fn_name}` never returns, so it is no function value"), span);
                    e.hint = Some("call it in a closure".into());
                    return Err(e);
                }
                if let ty @ Ty::CapturePtr { .. } = &self.mono.fn_sigs[fid].ret_ty {
                    let ty = ty.display(&self.mono.structs, &self.mono.enums);
                    return Err(err(
                        format!("`{fn_name}` returns a second-class place (`{ty}`) and cannot be used as a function value"),
                        span,
                    ));
                }
                return Ok(HirExpr {
                    kind: HirExprKind::FnItemLit(fid),
                    ty: Ty::FnItem(fid),
                    span,
                });
            }
        }
        Err(err(format!("undefined variable `{name}`"), span))
    }

    fn check_field_expr(
        &mut self,
        expr: &Expr,
        base: &Expr,
        field: &str,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        // 0. Module-qualified comptime constant: `mod.CONST`
        if let ExprKind::Ident(mname) = &base.kind
            && self.lookup_local(mname).is_none()
            && let Some((cty, cval)) =
                self.mono
                    .lookup_comptime_const(self.mod_id, Some(mname), field, span)?
        {
            return Ok(cval.to_hir_expr(&cty, span));
        }
        // 1. `mod.Enum.Variant` or `Enum.Variant` or `Enum[T].Variant`
        let enum_target: Option<(usize, String, &[TypeArg])> = match &base.kind {
            ExprKind::Ident(ename) => {
                if let Some(ResolvedTypeTarget::Enum(em, en)) =
                    self.mono.resolve_type_target(self.mod_id, None, ename, base.span)?
                {
                    Some((em, en, &[]))
                } else {
                    None
                }
            }
            ExprKind::TypeApp { name, type_args } => {
                if let Some(ResolvedTypeTarget::Enum(em, en)) =
                    self.mono.resolve_type_target(self.mod_id, None, name, base.span)?
                {
                    Some((em, en, type_args.as_slice()))
                } else {
                    None
                }
            }
            ExprKind::Field {
                base: mod_base,
                field: ename,
            } => {
                if let ExprKind::Ident(mname) = &mod_base.kind
                    && self.mono.lookup_imported_mod(self.mod_id, mname).is_some()
                {
                    if let Some(ResolvedTypeTarget::Enum(em, en)) = self.mono.resolve_type_target(
                        self.mod_id,
                        Some(mname),
                        ename,
                        base.span,
                    )? {
                        Some((em, en, &[]))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some((em, ename, type_args)) = enum_target {
            let (_, edef) = self.mono.enum_defs[&(em, ename.clone())];
            let vidx = edef
                .variants
                .iter()
                .position(|v| v.name == field)
                .ok_or_else(|| err(format!("no variant `{field}` on enum `{ename}`"), span))?;
            return self.check_unit_enum_variant(em, &ename, type_args, vidx, expected, span);
        }
        let place = self.check_place(expr)?;
        let ty = place.ty.clone();
        Ok(HirExpr {
            kind: HirExprKind::Place(place),
            ty,
            span,
        })
    }

    fn check_tuple_index_expr(
        &mut self,
        expr: &Expr,
        base: &Expr,
        index: usize,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if self.is_place_expr(base)? {
            let place = self.check_place(expr)?;
            let ty = place.ty.clone();
            return Ok(HirExpr {
                kind: HirExprKind::Place(place),
                ty,
                span,
            });
        }
        let b = self.check_expr(base, None)?;
        let Ty::Tuple(elems) = &b.ty else {
            return Err(err(
                format!(
                    "tuple index `.{index}` on non-tuple type `{}`",
                    b.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        };
        let ety = elems.get(index).cloned().ok_or_else(|| {
            err(
                format!(
                    "tuple index `.{index}` out of bounds for tuple of length {}",
                    elems.len()
                ),
                span,
            )
        })?;
        Ok(HirExpr {
            kind: HirExprKind::TupleIndex {
                base: Box::new(b),
                index,
            },
            ty: ety,
            span,
        })
    }

    fn check_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let is_shift = matches!(op, BinOp::Shl | BinOp::Shr);
        let hint = if is_shift {
            expected
                .filter(|t| t.is_numeric())
                .cloned()
                .or_else(|| self.infer_int_hint(lhs))
        } else {
            expected
                .filter(|t| t.is_numeric() || t.is_simd() || t.is_mask())
                .cloned()
                .or_else(|| self.infer_int_hint(lhs))
                .or_else(|| self.infer_int_hint(rhs))
        };
        let l = self.check_expr(lhs, hint.as_ref())?;
        let is_short_circuit = matches!(op, BinOp::And | BinOp::Or);
        let saved_partial = if is_short_circuit {
            Some(self.partial_moved.clone())
        } else {
            None
        };
        let r = if is_shift && l.ty.is_int() {
            self.check_expr(rhs, None)?
        } else {
            self.check_expr(rhs, Some(&l.ty))?
        };
        if let Some(saved) = saved_partial {
            for (i, saved_set) in saved.iter().enumerate() {
                if self.partial_moved[i] != *saved_set {
                    return Err(err(
                        format!(
                            "cannot partially move field of `{}` on the right-hand side of short-circuit `{op:?}`",
                            self.locals[i].name
                        ),
                        rhs.span,
                    ));
                }
            }
        }
        if l.ty.is_simd() || l.ty.is_mask() {
            return self.check_simd_binary(op, l, r, span);
        }
        if is_shift && l.ty.is_int() {
            if !r.ty.is_int() {
                return Err(err(
                    format!(
                        "shift amount must be an integer, found `{}`",
                        r.ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    rhs.span,
                ));
            }
        } else if l.ty != r.ty {
            return Err(err(
                format!(
                    "binary operator `{op:?}` type mismatch: `{}` vs `{}`",
                    l.ty.display(&self.mono.structs, &self.mono.enums),
                    r.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        }

        // User-defined types (and fat-pointer `Str`) dispatch through prelude operator traits.
        if matches!(l.ty, Ty::Struct(_) | Ty::Enum(_) | Ty::Str) {
            if let Some((op_trait, method_name, swap, negate)) = binop_operator_trait(op) {
                let trait_key = self.mono.lang_key(op_trait);
                let trait_name = op_trait.text();
                if let Some((fid, _)) = self.mono.instantiate_trait_method(
                    &trait_key,
                    &l.ty,
                    method_name,
                    Vec::new(),
                    span,
                )? {
                    let ret_ty = self.mono.fn_sigs[fid].ret_ty.clone();
                    let args = if swap {
                        vec![HirArg::Value(r), HirArg::Value(l)]
                    } else {
                        vec![HirArg::Value(l), HirArg::Value(r)]
                    };
                    let call_expr = HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Fn(fid),
                            args,
                        },
                        ty: ret_ty,
                        span,
                    };
                    if negate {
                        return Ok(HirExpr {
                            kind: HirExprKind::Unary {
                                op: UnaryOp::Not,
                                expr: Box::new(call_expr),
                            },
                            ty: Ty::Bool,
                            span,
                        });
                    }
                    return Ok(call_expr);
                }
                return Err(err(
                    format!(
                        "binary operator `{op:?}` is not implemented for `{}` (implement trait `{trait_name}`)",
                        l.ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    span,
                ));
            }
        }

        // Primitives keep direct LLVM lowering.
        let ty = match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                if !l.ty.is_numeric() {
                    return Err(err("arithmetic operator requires numeric operands", span));
                }
                l.ty.clone()
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                if !l.ty.is_int() && l.ty != Ty::Bool {
                    return Err(err(
                        "bitwise operator requires integer or `bool` operands",
                        span,
                    ));
                }
                l.ty.clone()
            }
            BinOp::Shl | BinOp::Shr => {
                if !l.ty.is_int() {
                    return Err(err("shift operator requires an integer left operand", span));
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
        // Constant-fold compile-time `if` conditions (e.g. from `comptime` parameters),
        // skipping type-checking of the dead branch.
        if hir_expr_is_pure_const(&c) {
            let mut eval =
                crate::comptime::ComptimeEval::new(&self.mono.functions, &self.mono.fn_is_prelude);
            if let Ok(crate::comptime::ComptimeVal::Bool(taken)) =
                eval.eval_expr(&c, &mut Vec::new())
            {
                if taken {
                    let tb = self.check_block(then_block, expected)?;
                    let ty = tb.ty.clone();
                    return Ok(HirExpr {
                        kind: HirExprKind::Block(tb),
                        ty,
                        span,
                    });
                } else if let Some(eb) = else_branch {
                    return self.check_expr(eb, expected);
                } else {
                    return Ok(HirExpr {
                        kind: HirExprKind::UnitLit,
                        ty: Ty::Unit,
                        span,
                    });
                }
            }
        }
        let saved_moved = self.moved.clone();
        let saved_partial = self.partial_moved.clone();
        let prev_branch = self.in_runtime_branch;
        self.in_runtime_branch = true;
        let tb = self.check_block(then_block, expected)?;
        let then_moved = self.moved.clone();
        let then_partial = self.partial_moved.clone();

        let then_div = super::stmts::hir_block_diverges(&tb);
        self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
        for i in 0..saved_partial.len() {
            self.partial_moved[i] = saved_partial[i].clone();
        }
        let (eb, ty) = match else_branch {
            Some(e) => {
                let exp_else = if then_div { expected } else { Some(&tb.ty) };
                let he = self.check_expr(e, exp_else)?;
                let else_div = super::stmts::hir_expr_diverges(&he);
                if !then_div && !else_div && he.ty != tb.ty {
                    self.in_runtime_branch = prev_branch;
                    return Err(err(
                        format!(
                            "`if`/`else` branch mismatch: `{}` vs `{}`",
                            tb.ty.display(&self.mono.structs, &self.mono.enums),
                            he.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        e.span,
                    ));
                }
                let res_ty = if then_div { he.ty.clone() } else { tb.ty.clone() };
                (Some(Box::new(he)), res_ty)
            }
            None => (None, Ty::Unit),
        };
        self.in_runtime_branch = prev_branch;
        let else_div = eb.as_deref().is_some_and(super::stmts::hir_expr_diverges);
        for i in 0..saved_moved.len() {
            self.moved[i] = match (then_div, else_div) {
                (true, false) => self.moved[i],
                (false, true) => then_moved[i],
                _ => then_moved[i] || self.moved[i],
            };
            match (then_div, else_div) {
                (true, false) => {}
                (false, true) => {
                    self.partial_moved[i] = then_partial[i].clone();
                }
                (true, true) => {}
                (false, false) => {
                    if then_partial[i] != self.partial_moved[i] {
                        return Err(err(
                            format!(
                                "cannot partially move field of `{}` on only one branch of `if`",
                                self.locals[i].name
                            ),
                            span,
                        ));
                    }
                }
            }
        }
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
        if self.body_id == PAR_KERNEL_BODY {
            return Err(err("par for error: `return` is not allowed inside `par for`", span));
        }
        if self.in_defer {
            return Err(err(
                "`return` is not allowed inside `defer` or `errdefer`",
                span,
            ));
        }
        let expected_ret = self.ret_ty.clone();
        if expected_ret == Ty::Never {
            return Err(err("`return` in a function that returns `Never`", span));
        }
        let hv = match val {
            Some(e) => {
                let he = self.check_expr(e, Some(&expected_ret))?;
                let he = self.consume_if_non_copy(he)?;
                if he.ty != expected_ret {
                    return Err(err(
                        format!(
                            "return type mismatch: expected `{}`, found `{}`",
                            expected_ret.display(&self.mono.structs, &self.mono.enums),
                            he.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        e.span,
                    ));
                }
                if self.expr_region_taint(&he) > 0 {
                    return Err(err(
                        format!(
                            "region escape: cannot return value of type `{}` allocated in a region",
                            he.ty.display(&self.mono.structs, &self.mono.enums)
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
        let partial_drops = self.snapshot_partial_drops();
        Ok(HirExpr {
            kind: HirExprKind::Return {
                value: hv,
                partial_drops,
            },
            ty: expected_ret,
            span,
        })
    }

    pub(super) fn check_region(
        &mut self,
        name: &str,
        body: &Block,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let reg_sid = self
            .mono
            .lang_struct(LangItem::Region, Vec::new(), span)?;
        let reg_ty = Ty::Struct(reg_sid);
        let tk = self.mono.lang_target(LangItem::Region);
        let (new_fid, _) = self
            .mono
            .instantiate_inherent_method(
                PRELUDE_MOD,
                &tk,
                &reg_ty,
                Vec::new(),
                "__new",
                Vec::new(),
                span,
            )?
            .ok_or_else(|| err("missing internal `Region.__new`", span))?;

        self.region_depth += 1;
        let cur_depth = self.region_depth;
        self.scopes.push(std::collections::HashMap::new());
        let reg_local =
            self.add_local_with_drop(name.to_string(), reg_ty.clone(), true, false, true);
        self.local_region_taint[reg_local] = cur_depth;

        let init_expr = HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Fn(new_fid),
                args: Vec::new(),
            },
            ty: reg_ty,
            span,
        };
        let let_stmt = HirStmt::Let {
            local_id: reg_local,
            value: init_expr,
        };

        let res = self.check_block(body, expected);
        self.scopes.pop();
        self.region_depth -= 1;
        let mut hb = res?;

        if let Some(tail) = &hb.tail {
            let taint = self.expr_region_taint(tail);
            if taint >= cur_depth {
                return Err(err(
                    format!(
                        "region escape: value of type `{}` allocated in region `{name}` cannot escape the region block",
                        tail.ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    tail.span,
                ));
            }
        }

        let ret_ty = hb.ty.clone();
        hb.stmts.insert(0, let_stmt);
        Ok(HirExpr {
            kind: HirExprKind::Block(hb),
            ty: ret_ty,
            span,
        })
    }

    pub(super) fn place_region_taint(&self, place: &HirPlace) -> usize {
        match &place.kind {
            HirPlaceKind::Local(id) | HirPlaceKind::Call { local: id, .. } => {
                self.local_region_taint.get(*id).copied().unwrap_or(0)
            }
            HirPlaceKind::DerefCapture(inner) => {
                if let HirPlaceKind::Field { field_idx, .. } = &inner.kind {
                    self.capture_map
                        .values()
                        .find(|cb| cb.field_idx == *field_idx)
                        .map(|cb| cb.region_taint)
                        .unwrap_or(0)
                } else {
                    self.place_region_taint(inner)
                }
            }
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::Index { base, .. } => self.place_region_taint(base),
        }
    }

    pub(super) fn place_decl_region(&self, place: &HirPlace) -> usize {
        match &place.kind {
            HirPlaceKind::Local(id) | HirPlaceKind::Call { local: id, .. } => {
                self.local_decl_region.get(*id).copied().unwrap_or(0)
            }
            HirPlaceKind::DerefCapture(inner) => {
                if let HirPlaceKind::Field { field_idx, .. } = &inner.kind {
                    self.capture_map
                        .values()
                        .find(|cb| cb.field_idx == *field_idx)
                        .map(|cb| cb.decl_region)
                        .unwrap_or(0)
                } else {
                    self.place_decl_region(inner)
                }
            }
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::Index { base, .. } => self.place_decl_region(base),
        }
    }

    pub(super) fn expr_region_taint(&self, expr: &HirExpr) -> usize {
        if !self.mono.ty_can_carry_region_ref(&expr.ty) {
            return 0;
        }
        match &expr.kind {
            HirExprKind::Place(p) | HirExprKind::MoveField(p) => self.place_region_taint(p),
            HirExprKind::MoveLocal(id) | HirExprKind::AddrOfLocal(id) => {
                self.local_region_taint.get(*id).copied().unwrap_or(0)
            }
            HirExprKind::Call { args, .. } => args
                .iter()
                .map(|a| match a {
                    HirArg::Value(e) => self.expr_region_taint(e),
                    HirArg::Inout(p) => self.place_region_taint(p),
                })
                .max()
                .unwrap_or(0),
            HirExprKind::CallBoxedFn { callee, args } => {
                let mut t = self.expr_region_taint(callee);
                for a in args {
                    t = t.max(self.expr_region_taint(a));
                }
                t
            }
            HirExprKind::Slice { base, .. } => self.expr_region_taint(base),
            HirExprKind::Cast { expr: inner, .. } | HirExprKind::Unary { expr: inner, .. } => {
                self.expr_region_taint(inner)
            }
            HirExprKind::StructLit { fields, .. }
            | HirExprKind::TupleLit(fields)
            | HirExprKind::ArrayLit(fields)
            | HirExprKind::EnumLit { fields, .. }
            | HirExprKind::ClosureLit { fields, .. } => fields
                .iter()
                .map(|f| self.expr_region_taint(f))
                .max()
                .unwrap_or(0),
            HirExprKind::ArrayFilled { value, .. } => self.expr_region_taint(value),
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => b
                .tail
                .as_ref()
                .map(|t| self.expr_region_taint(t))
                .unwrap_or(0),
            HirExprKind::If {
                then_block,
                else_branch,
                ..
            } => {
                let t1 = then_block
                    .tail
                    .as_ref()
                    .map(|t| self.expr_region_taint(t))
                    .unwrap_or(0);
                let t2 = else_branch
                    .as_ref()
                    .map(|eb| self.expr_region_taint(eb))
                    .unwrap_or(0);
                t1.max(t2)
            }
            HirExprKind::Match { arms, .. } => arms
                .iter()
                .map(|a| self.expr_region_taint(&a.body))
                .max()
                .unwrap_or(0),
            HirExprKind::AddrAccess {
                addr_expr,
                closure_expr,
                ..
            } => self
                .expr_region_taint(addr_expr)
                .max(self.expr_region_taint(closure_expr)),
            _ => 0,
        }
    }
}

fn hir_expr_is_pure_const(e: &HirExpr) -> bool {
    match &e.kind {
        HirExprKind::BoolLit(_)
        | HirExprKind::IntLit(_)
        | HirExprKind::U8Lit(_)
        | HirExprKind::UsizeLit(_)
        | HirExprKind::IntVal(_)
        | HirExprKind::FloatLit(_)
        | HirExprKind::CharLit(_)
        | HirExprKind::StrLit(_)
        | HirExprKind::UnitLit => true,
        HirExprKind::Unary { expr, .. } => hir_expr_is_pure_const(expr),
        HirExprKind::Binary { lhs, rhs, .. } => {
            hir_expr_is_pure_const(lhs) && hir_expr_is_pure_const(rhs)
        }
        HirExprKind::Cast { expr, .. } => hir_expr_is_pure_const(expr),
        _ => false,
    }
}

/// A call that does not come back: to a function that returns `Never`, `assert(false)`, an abort.
fn ends_here(e: &HirExpr) -> bool {
    match &e.kind {
        HirExprKind::Call { callee: HirCallee::Builtin(Builtin::Abort), .. } => true,
        HirExprKind::Call { callee: HirCallee::Builtin(Builtin::Assert), args, .. } => {
            matches!(args.first(), Some(HirArg::Value(HirExpr { kind: HirExprKind::BoolLit(false), .. })))
        }
        _ => e.ty == Ty::Never,
    }
}

/// `call`, which does not come back, as an expression of type `ty`. The abort behind it tells
/// later passes that the control flow ends here.
fn never_as(mut call: HirExpr, ty: Ty) -> HirExpr {
    let span = call.span;
    call.ty = Ty::Unit;
    let mut stmts = vec![HirStmt::Expr(call)];
    if !super::stmts::hir_stmt_diverges(&stmts[0]) {
        stmts.push(HirStmt::Expr(HirExpr {
            kind: HirExprKind::Call { callee: HirCallee::Builtin(Builtin::Abort), args: Vec::new() },
            ty: Ty::Unit,
            span,
        }));
    }
    let block = HirBlock { stmts, tail: None, ty: ty.clone(), partial_drops: Vec::new() };
    HirExpr { kind: HirExprKind::Block(block), ty, span }
}

/// True if `ty` is `want` with more marker traits, as `Box[fn() + Sync]` is for `Box[fn()]`.
fn drops_marks(ty: &Ty, want: &Ty) -> bool {
    match (ty, want) {
        (
            Ty::BoxedFn { params, ret, marks: has },
            Ty::BoxedFn { params: want_params, ret: want_ret, marks },
        ) => {
            has != marks
                && params == want_params
                && ret == want_ret
                && (has.sync || !marks.sync)
                && (has.sendable || !marks.sendable)
        }
        _ => false,
    }
}
