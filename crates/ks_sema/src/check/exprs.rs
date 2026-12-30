use ks_syntax::{BinOp, Block, CallArg, Expr, ExprKind, Span, TypeArg, UnaryOp};

use crate::comptime::ComptimeVal;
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
        self.note_stored_address(&e);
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
            && let Some(known) = self.part_of_constant(expr, expected)?
        {
            return Ok(known);
        }
        match &expr.kind {
            ExprKind::IntLit(v, suffix) => {
                self.check_int_lit(*v, false, suffix.as_deref(), expected, span)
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
                            "cannot move out of indexed or captured place; call `.clone()`",
                            span,
                        ));
                    }
                }
                Ok(val)
            }
            ExprKind::Try(inner) => self.check_try_expr(inner, span),
            ExprKind::Ident(name) => self.check_ident_expr(expr, name, expected, span),
            ExprKind::TypeApp { qualifier, name, type_args } => {
                if qualifier.is_none() && self.names_primitive(name) {
                    return Err(super::mono::built_in_with_args(name, span));
                }
                // Uppercase comptime constant array indexing (`SQUARES[5usize]`) parses as `TypeApp`.
                if type_args.len() == 1
                    && let Some((Ty::Array { elem, len }, ComptimeVal::Array(elems))) =
                        self.mono
                            .lookup_comptime_const(self.mod_id, qualifier.as_deref(), name, span)?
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
            ExprKind::Checked(e) => {
                let index = self.check_expr(e, expected)?;
                self.mark_checked(index.span);
                Ok(index)
            }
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
                    return self.check_marked(args, |this, args| {
                        this.check_enum_variant_ctor(emod, &ename, type_args, vidx, args, expected, span)
                    });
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
                self.check_marked(args, |this, args| this.check_call(None, callee, type_args, args, expected, span))
            }
            ExprKind::MethodCall {
                base,
                method,
                type_args,
                args,
            } => {
                let e = self.check_marked(args, |this, args| this.check_method_call(base, method, type_args, args, expected, span))?;
                if matches!(method.as_str(), "shl" | "shr")
                    && let HirExprKind::Call { args: given, .. } = &e.kind
                    && let ([HirArg::Value(x), HirArg::Value(by)], [written]) = (&given[..], &args[..])
                {
                    self.check_shift(&x.ty, &written.expr, by)?;
                }
                Ok(e)
            }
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
            ExprKind::CancelShield(b) => {
                let hb = self.check_shielded(b, expected, span)?;
                let ty = hb.ty.clone();
                Ok(HirExpr { kind: HirExprKind::Block(hb), ty, span })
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
                if self.body_id == PAR_KERNEL_BODY && self.loops.is_empty() {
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
                self.check_in_loop("break", span)?;
                self.leave_iteration(true, span)?;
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
                if self.body_id != PAR_KERNEL_BODY {
                    self.check_in_loop("continue", span)?;
                }
                self.leave_iteration(false, span)?;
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
        let he = match (&inner.kind, op) {
            (ExprKind::IntLit(v, suffix), UnaryOp::Neg) => {
                self.check_int_lit(*v, true, suffix.as_deref(), expected, inner.span)?
            }
            _ => self.check_expr(inner, expected)?,
        };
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
        self.check_no_exit("?", span)?;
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
        is_negated: bool,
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
        let bits = ty.int_bits().unwrap_or(128);
        let max = if ty.is_signed_int() { (1u128 << (bits - 1)) - u128::from(!is_negated) } else { u128::MAX >> (128 - bits) };
        if v > max {
            return Err(self.out_of_range(v, is_negated, &ty, span));
        }
        let kind = match ty {
            Ty::U8 => HirExprKind::U8Lit(v as u8),
            Ty::Usize => HirExprKind::UsizeLit(v as u64),
            Ty::I64 => HirExprKind::IntLit(v as i64),
            _ => HirExprKind::IntVal(v),
        };
        Ok(HirExpr { kind, ty, span })
    }

    /// The type and value of a constant, a `comptime` parameter or a part of one, if it is known at compile time.
    fn known_part(&mut self, expr: &Expr) -> Result<Option<(Ty, ComptimeVal)>, SemaError> {
        match &expr.kind {
            ExprKind::Ident(name) => {
                if self.lookup_local(name).is_some() || self.capture_map.contains_key(name) {
                    return Ok(None);
                }
                if let Some(Ty::Comptime(val)) = self.subst.get(name) {
                    return Ok(Some((val.inferred_ty(), (**val).clone())));
                }
                self.mono.lookup_comptime_const(self.mod_id, None, name, expr.span)
            }
            ExprKind::Field { base, field } => {
                if let ExprKind::Ident(module) = &base.kind
                    && self.names_module(module)
                {
                    return self.mono.lookup_comptime_const(self.mod_id, Some(module), field, expr.span);
                }
                let Some((Ty::Struct(id), ComptimeVal::Struct { mut fields, .. })) = self.known_part(base)? else {
                    return Ok(None);
                };
                let Some(at) = self.mono.structs[id].fields.iter().position(|(name, _)| name == field) else {
                    return Ok(None);
                };
                self.check_field_visible(id, field, expr.span)?;
                Ok(Some((self.mono.structs[id].fields[at].1.clone(), fields.swap_remove(at))))
            }
            ExprKind::TupleIndex { base, index } => {
                let Some((Ty::Tuple(tys), ComptimeVal::Tuple(vals))) = self.known_part(base)? else {
                    return Ok(None);
                };
                Ok(tys.into_iter().zip(vals).nth(*index))
            }
            ExprKind::Index { base, index } => {
                let Some((Ty::Array { elem, len }, ComptimeVal::Array(mut elems))) = self.known_part(base)? else {
                    return Ok(None);
                };
                let known = super::comptime_eval::eval_comptime_expr(self.mono, self.mod_id, self.subst, index, Some(&Ty::Usize));
                let Some(at) = known.ok().and_then(|(_, v)| v.as_usize()) else {
                    return Ok(None);
                };
                if at < elems.len() {
                    return Ok(Some((*elem, elems.swap_remove(at))));
                }
                let of = if let ExprKind::Ident(name) = &base.kind { format!(" for `{name}`") } else { String::new() };
                Err(err(format!("comptime error: array index {at} out of bounds{of} (len {len})"), expr.span))
            }
            _ => Ok(None),
        }
    }

    /// A part of a constant or of a `comptime` parameter: its value if that is known, or else
    /// `{ let __table = NAME; __table[i].f }`, where `NAME` can also be a known part. Codegen keeps
    /// large constants in static memory.
    fn part_of_constant(&mut self, expr: &Expr, expected: Option<&Ty>) -> Result<Option<HirExpr>, SemaError> {
        let mut root = expr;
        let mut depth = 0;
        loop {
            if let Some((ty, val)) = self.known_part(root)? {
                if depth == 0 {
                    return Ok(Some(val.to_hir_expr(&ty, expr.span)));
                }
                break;
            }
            let (ExprKind::Index { base, .. } | ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. }) = &root.kind else {
                return Ok(None);
            };
            root = base;
            depth += 1;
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
        self.check_expr(&Expr { kind: ExprKind::Block(block), span: expr.span }, expected).map(Some)
    }

    /// Whether `name` stands for a value that is known at compile time, and so for no place.
    pub(super) fn names_constant(&mut self, name: &str, span: Span) -> Result<bool, SemaError> {
        Ok(self.known_part(&Expr { kind: ExprKind::Ident(name.to_string()), span })?.is_some())
    }

    /// The check of the index or bound at `span` is meant.
    fn mark_checked(&mut self, span: Span) {
        self.mono.checked.insert((self.mod_id.checked_sub(1), span));
    }

    /// Checks a call with `args`, of which some may have `checked` in front: the index of a `Simd`
    /// load or store, and what the callee requires something of.
    fn check_marked(
        &mut self,
        args: &[CallArg],
        check: impl FnOnce(&mut Self, &[CallArg]) -> Result<HirExpr, SemaError>,
    ) -> Result<HirExpr, SemaError> {
        if !args.iter().any(|a| matches!(a.expr.kind, ExprKind::Checked(_))) {
            return check(self, args);
        }
        let mut args = args.to_vec();
        let mut marks = Vec::new();
        for a in &mut args {
            if let ExprKind::Checked(value) = a.expr.kind.clone() {
                marks.push((a.expr.span, value.span));
                a.expr = *value;
            }
        }
        let call = check(self, &args)?;
        let made = match &call.kind {
            HirExprKind::Place(p) => p.root_call().unwrap_or(&call),
            _ => &call,
        };
        for (mark, value) in marks {
            // `move` of a value that is no variable leaves only the value, and `x.clone()` of a number is `x`.
            let is_marked = |at: Span| value.start <= at.start && at.end <= value.end;
            let found = match &made.kind {
                HirExprKind::SimdLoad { unchecked: false, idx, .. } | HirExprKind::SimdStore { unchecked: false, idx, .. }
                    if is_marked(idx.span) =>
                {
                    idx.span
                }
                HirExprKind::Call { callee: HirCallee::Fn(f), args } => {
                    let param = args.iter().enumerate().find_map(|(i, a)| match a {
                        HirArg::Value(v) if is_marked(v.span) => Some((i, v.span)),
                        _ => None,
                    });
                    let Some((param, span)) = param else { return Err(unused_checked(mark)) };
                    self.mono.marked_args.push((*f, param, self.mod_id, mark));
                    span
                }
                _ => return Err(unused_checked(mark)),
            };
            self.mark_checked(found);
        }
        Ok(call)
    }

    fn check_index_expr(
        &mut self,
        expr: &Expr,
        base: &Expr,
        index: &Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        // `i64[Str].max_value()`: a name in lower case looks like a list.
        if let ExprKind::Ident(name) = &base.kind
            && self.names_primitive(name)
        {
            return Err(super::mono::built_in_with_args(name, span));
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
                if let ExprKind::Checked(_) = index.kind {
                    self.mono.marked_args.push((fid, 1, self.mod_id, index.span));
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
        if let Some(found) = self.check_fn_value(None, name, expected, span)? {
            return Ok(found);
        }
        Err(err(format!("undefined variable `{name}`"), span))
    }

    /// The function `name` as a value, or `None` if there is none or it has type parameters.
    fn check_fn_value(&mut self, qualifier: Option<&str>, name: &str, expected: Option<&Ty>, span: Span) -> Result<Option<HirExpr>, SemaError> {
        if let Some((fn_mod, fn_name)) = self.mono.resolve_fn_target(self.mod_id, qualifier, name, span)? {
            let (_, _, def) = self.mono.fn_defs[&(fn_mod, fn_name.clone())];
            if def.generics.is_empty() {
                self.check_not_program_start(fn_mod, &fn_name, span)?;
                if def.requires().is_some() {
                    let mut e = err(format!("`{fn_name}` has `requires`, so it cannot be a function value"), span);
                    e.code = "E0047";
                    e.hint = Some("call it in a closure that makes sure of the condition".into());
                    return Err(e);
                }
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
                    return Ok(Some(HirExpr {
                        kind: HirExprKind::CFnPtr(fid),
                        ty: expected.unwrap().clone(),
                        span,
                    }));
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
                self.mono.name_fn_item(fid, fn_mod, &fn_name);
                return Ok(Some(HirExpr {
                    kind: HirExprKind::FnItemLit(fid),
                    ty: Ty::FnItem(fid),
                    span,
                }));
            }
        }
        Ok(None)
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
            && self.names_module(mname)
        {
            if let Some((cty, cval)) = self.mono.lookup_comptime_const(self.mod_id, Some(mname), field, span)? {
                return Ok(cval.to_hir_expr(&cty, span));
            }
            if let Some(found) = self.check_fn_value(Some(mname), field, expected, span)? {
                return Ok(found);
            }
        }
        // 1. `mod.Enum.Variant` or `Enum.Variant` or `Enum[T].Variant`
        let enum_target: Option<(usize, String, &[TypeArg])> = match &base.kind {
            ExprKind::Ident(ename) => {
                if let Some(ResolvedTypeTarget::Enum(em, en)) =
                    self.type_in_expr(None, ename, base.span)?
                {
                    Some((em, en, &[]))
                } else {
                    None
                }
            }
            ExprKind::TypeApp { qualifier, name, type_args } => {
                if let Some(ResolvedTypeTarget::Enum(em, en)) =
                    self.type_in_expr(qualifier.as_deref(), name, base.span)?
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
                    && self.names_module(mname)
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
        // Something behind a view belongs to someone else.
        if let HirExprKind::Place(place) = b.kind {
            let place = HirPlace { kind: HirPlaceKind::TupleIndex { base: Box::new(place), index }, ty: ety.clone(), span };
            return Ok(HirExpr { kind: HirExprKind::Place(place), ty: ety, span });
        }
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
        if let ExprKind::Checked(_) = rhs.kind
            && !l.ty.is_int()
        {
            return Err(unused_checked(rhs.span));
        }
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
                if !self.gone && self.partial_moved[i] != *saved_set {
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
        if is_shift {
            self.check_shift(&l.ty, rhs, &r)?;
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
            let mut e = err(
                format!(
                    "binary operator `{op:?}` type mismatch: `{}` vs `{}`",
                    l.ty.display(&self.mono.structs, &self.mono.enums),
                    r.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            );
            // The `String` becomes a `Str`, which copies nothing.
            let (string, expr) = if l.ty == Ty::Str { (&r.ty, rhs) } else { (&l.ty, lhs) };
            if l.ty == Ty::Str || r.ty == Ty::Str {
                self.text_hint(&mut e, &Ty::Str, string, expr);
            }
            return Err(e);
        }

        // User-defined types (and fat-pointer `Str`) dispatch through prelude operator traits.
        if matches!(l.ty, Ty::Struct(_) | Ty::Enum(_) | Ty::Str | Ty::Tuple(_) | Ty::Array { .. } | Ty::Slice(_) | Ty::SliceMut(_)) {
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
                    // `name == "text"` calls `eq("text", name)`. In `Str.eq`, LLVM uses the length of the
                    // first one for both, and inlines the call as two compares if it is known.
                    let is_text = op_trait == LangItem::Eq && l.ty == Ty::Str && matches!(r.kind, HirExprKind::StrLit(_));
                    let args = if swap || is_text {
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

        self.check_compared(op, &l, &r, span)?;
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
                crate::comptime::ComptimeEval::new(&self.mono.functions, self.mod_id.checked_sub(1));
            if let Ok(ComptimeVal::Bool(taken)) =
                eval.eval_expr(&c, &mut Vec::new())
            {
                self.skips_branch = true;
                if taken {
                    let tb = self.check_block(then_block, expected)?;
                    if else_branch.is_none() {
                        self.check_tail_used(then_block, &tb)?;
                    }
                    let ty = tb.ty.clone();
                    return Ok(HirExpr {
                        kind: HirExprKind::Block(tb),
                        ty,
                        span,
                    });
                } else if let Some(eb) = else_branch {
                    return Ok(HirExpr { span, ..self.check_expr(eb, expected)? });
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
        let tb = match self.check_block(then_block, expected) {
            Ok(tb) => tb,
            Err(e) => {
                // The other branch has its own errors.
                if e.is_reported()
                    && let Some(other) = else_branch
                {
                    self.moved[..saved_moved.len()].copy_from_slice(&saved_moved);
                    self.partial_moved[..saved_partial.len()].clone_from_slice(&saved_partial);
                    self.check_for_errors(other, expected, expected.is_some());
                }
                return Err(e);
            }
        };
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
                self.check_conditions(&c, &he)?;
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
            None => {
                self.check_tail_used(then_block, &tb)?;
                (None, Ty::Unit)
            }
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
                    if !self.gone && then_partial[i] != self.partial_moved[i] {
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

    fn check_in_loop(&self, word: &str, span: Span) -> Result<(), SemaError> {
        if self.loops.len() > self.in_place.as_ref().map_or(0, |of| of.loops) {
            return Ok(());
        }
        let in_closure = self.body_id != 0 || self.in_place.is_some();
        let mut e = err(format!("`{word}` outside of a loop"), span);
        e.code = "E0062";
        e.hint = Some(if in_closure {
            format!("a closure is a function of its own: `{word}` cannot reach a loop around it; return a value and check it there")
        } else {
            "remove it, or write `return` to leave the function".into()
        });
        Err(e)
    }

    fn check_return(&mut self, val: Option<&Expr>, span: Span) -> Result<HirExpr, SemaError> {
        self.check_no_exit("return", span)?;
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
                let he = self.consume_for(he, Some(&expected_ret), e, "return type mismatch")?;
                if he.ty != expected_ret {
                    return Err(self.mismatch("return type mismatch", &expected_ret, &he.ty, e, e.span));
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
        let mut internal = |name: &str| {
            self.mono
                .instantiate_inherent_method(PRELUDE_MOD, &tk, &reg_ty, Vec::new(), name, Vec::new(), span)?
                .map(|(id, _)| id)
                .ok_or_else(|| err(format!("missing internal `Region.{name}`"), span))
        };
        let (new_fid, reset_fid) = (internal("__new")?, internal("__reset")?);
        self.mono.region_fns = Some((new_fid, reset_fid));

        self.region_depth += 1;
        self.opens_region = true;
        self.scopes.push(std::collections::HashMap::new());
        let reg_local =
            self.add_local_with_drop(name.to_string(), reg_ty.clone(), true, false, true);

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

        let ret_ty = hb.ty.clone();
        hb.stmts.insert(0, let_stmt);
        Ok(HirExpr {
            kind: HirExprKind::Block(hb),
            ty: ret_ty,
            span,
        })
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
        | HirExprKind::UnitLit
        | HirExprKind::Call { callee: HirCallee::Builtin(Builtin::TySortKind(_)), .. } => true,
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

/// `checked` in front of an argument or a divisor that no check is about.
pub(super) fn unused_checked(span: Span) -> SemaError {
    let mut e = err("`checked` means nothing here: nothing about this value is checked", span);
    e.code = "E0047";
    e.hint = Some(
        "remove `checked`; in a call it is for the index of `Simd` loads and stores, and for what a function requires something of, \
         and after `/` and `%` for integers"
            .into(),
    );
    e
}
