use ks_syntax::{ArgMark, BinOp, CallArg, Expr, ExprKind, Span, TypeArg, UnaryOp};

use crate::hir::*;

use crate::check::mono::MonoContext;
use crate::check::{err, similar, FnChecker, SemaError};

/// Validates a `Simd[T, N]` or `Mask[T, N]` element type and lane count.
pub(in crate::check) fn validate_simd_params(
    mono: &MonoContext<'_>,
    kind_name: &str,
    elem: &Ty,
    len: usize,
    span: Span,
) -> Result<(), SemaError> {
    if !elem.is_simd_elem() {
        let shown = elem.display(&mono.structs, &mono.enums);
        let mut e = err(
            format!(
                "`{kind_name}` element type `{shown}` is not supported; use `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `f32`, or `f64`"
            ),
            span,
        );
        if mono.is_stand_in(elem) {
            e.hint = Some("only types with the bound `SimdElem` can be in a `Simd`: write `[T: SimdElem]`".into());
        }
        return Err(e);
    }
    if !(2..=64).contains(&len) || !len.is_power_of_two() {
        return Err(err(
            format!(
                "`{kind_name}` lane count must be a compile-time power of two in 2..=64, got {len}"
            ),
            span,
        ));
    }
    Ok(())
}

impl<'a, 'm> FnChecker<'a, 'm> {
    fn resolve_simd_type_args(
        &mut self,
        kind_name: &str,
        type_args: &[TypeArg],
        span: Span,
    ) -> Result<(Ty, usize), SemaError> {
        if type_args.len() != 2 {
            return Err(err(
                format!("`{kind_name}` expects 2 arguments: `{kind_name}[T, N]`"),
                span,
            ));
        }
        let elem = match &type_args[0] {
            TypeArg::Type(t) => self.mono.resolve_type(self.mod_id, t, self.subst)?,
            TypeArg::ConstInt(_, s) => {
                return Err(err(
                    format!("first argument to `{kind_name}` must be a type"),
                    *s,
                ));
            }
            TypeArg::ConstExpr(e) => {
                return Err(err(
                    format!("first argument to `{kind_name}` must be a type"),
                    e.span,
                ));
            }
        };
        let len = self
            .mono
            .resolve_array_len(self.mod_id, &type_args[1], self.subst)?;
        validate_simd_params(self.mono, kind_name, &elem, len, span)?;
        Ok((elem, len))
    }

    fn eval_const_lane_index(
        &mut self,
        expr: &Expr,
        len: usize,
        op_name: &str,
    ) -> Result<usize, SemaError> {
        let idx = match &expr.kind {
            ExprKind::IntLit(v, _) => usize::try_from(*v).map_err(|_| {
                err(
                    format!("`{op_name}` index {v} out of range for lane count {len}"),
                    expr.span,
                )
            })?,
            _ => {
                let (_, cv) = crate::check::comptime_eval::eval_comptime_expr(
                    self.mono,
                    self.mod_id,
                    self.subst,
                    expr,
                    Some(&Ty::Usize),
                )
                .map_err(|_| {
                    err(
                        format!("`{op_name}` index must be a compile-time integer constant"),
                        expr.span,
                    )
                })?;
                cv.as_usize().ok_or_else(|| {
                    err(
                        format!("`{op_name}` index must be a non-negative integer constant"),
                        expr.span,
                    )
                })?
            }
        };
        if idx >= len {
            return Err(err(
                format!("`{op_name}` lane index {idx} out of range for length {len} (expected 0..{len})"),
                expr.span,
            ));
        }
        Ok(idx)
    }

    pub(in crate::check) fn check_simd_assoc_method(
        &mut self,
        type_args: &[TypeArg],
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let (elem, len) = self.resolve_simd_type_args("Simd", type_args, span)?;
        super::check_no_inout(args)?;
        let vec_ty = Ty::Simd {
            elem: Box::new(elem.clone()),
            len,
        };
        match method {
            "splat" => {
                if args.len() != 1 {
                    return Err(err(
                        format!("`Simd.splat` expects 1 argument, got {}", args.len()),
                        span,
                    ));
                }
                let v = self.check_expr(&args[0].expr, Some(&elem))?;
                if v.ty != elem {
                    return Err(err(
                        format!(
                            "`Simd.splat` expects `{}`, found `{}`",
                            elem.display(&self.mono.structs, &self.mono.enums),
                            v.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::Splat,
                        args: vec![v],
                    },
                    ty: vec_ty,
                    span,
                })
            }
            "from" => {
                if args.len() != len {
                    return Err(err(
                        format!(
                            "`Simd[{}, {}].from` expects {} lane arguments, got {}",
                            elem.display(&self.mono.structs, &self.mono.enums),
                            len,
                            len,
                            args.len()
                        ),
                        span,
                    ));
                }
                let mut lanes = Vec::with_capacity(len);
                for a in args {
                    let v = self.check_expr(&a.expr, Some(&elem))?;
                    if v.ty != elem {
                        return Err(err(
                            format!(
                                "`Simd.from` expects lane type `{}`, found `{}`",
                                elem.display(&self.mono.structs, &self.mono.enums),
                                v.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            a.span,
                        ));
                    }
                    lanes.push(v);
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::From,
                        args: lanes,
                    },
                    ty: vec_ty,
                    span,
                })
            }
            "load" | "load_unchecked" => {
                let unchecked = method == "load_unchecked";
                if unchecked && !self.in_unsafe {
                    return Err(err(
                        "`Simd.load_unchecked` requires an `unsafe` block",
                        span,
                    ));
                }
                if args.len() != 2 {
                    return Err(err(
                        format!(
                            "`Simd.{method}` expects 2 arguments (source, index), got {}",
                            args.len()
                        ),
                        span,
                    ));
                }
                let src = self.check_expr(&args[0].expr, None)?;
                let src_elem = match &src.ty {
                    Ty::Slice(e) | Ty::SliceMut(e) | Ty::Array { elem: e, .. } => {
                        Some((**e).clone())
                    }
                    Ty::Struct(_) => self.mono.list_elem_ty(&src.ty),
                    _ => None,
                };
                match src_elem {
                    Some(e) if e == elem => {}
                    Some(e) => {
                        return Err(err(
                            format!(
                                "`Simd.{method}` element type mismatch: expected `{}`, found `{}`",
                                elem.display(&self.mono.structs, &self.mono.enums),
                                e.display(&self.mono.structs, &self.mono.enums)
                            ),
                            args[0].span,
                        ));
                    }
                    None => {
                        return Err(err(
                            format!(
                                "`Simd.{method}` expects `List[T]`, `Slice[T]`, `SliceMut[T]`, or `Array[T, M]`, found `{}`",
                                src.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            args[0].span,
                        ));
                    }
                }
                let idx = self.check_expr(&args[1].expr, Some(&Ty::Usize))?;
                if idx.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "`Simd.{method}` index must be `usize`, found `{}`",
                            idx.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[1].span,
                    ));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdLoad {
                        src: Box::new(src),
                        idx: Box::new(idx),
                        unchecked,
                        elem,
                        len,
                    },
                    ty: vec_ty,
                    span,
                })
            }
            _ => {
                let on = format!("Simd[{}, {len}]", self.show(&elem));
                let mut e = err(format!("no associated function `{method}` on `{on}`"), span);
                e.hint = Some(similar::hint(method, &on, similar::SIMD_FUNCTIONS));
                Err(e)
            }
        }
    }

    pub(in crate::check) fn check_simd_instance_method(
        &mut self,
        base: &Expr,
        elem: Ty,
        len: usize,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let vec_ty = Ty::Simd {
            elem: Box::new(elem.clone()),
            len,
        };
        let recv = self.check_expr(base, Some(&vec_ty))?;
        if similar::SIMD_METHODS.contains(&method) && method != "store" {
            super::check_no_inout(args)?;
        }
        match method {
            "store" | "store_unchecked" => {
                let unchecked = method == "store_unchecked";
                if unchecked && !self.in_unsafe {
                    return Err(err(
                        "`Simd.store_unchecked` requires an `unsafe` block",
                        span,
                    ));
                }
                if args.len() != 2 {
                    return Err(err(
                        format!(
                            "`Simd.{method}` expects 2 arguments (&dst, index), got {}",
                            args.len()
                        ),
                        span,
                    ));
                }
                if args[0].mark != ArgMark::Inout {
                    return Err(err(
                        format!("`Simd.{method}` first argument must be marked `&` (inout)"),
                        args[0].span,
                    ));
                }
                super::check_no_inout(&args[1..])?;
                let dst_place = self.check_inout_place(&args[0])?;
                let dst_elem = match &dst_place.ty {
                    Ty::SliceMut(e) | Ty::Array { elem: e, .. } => Some((**e).clone()),
                    Ty::Struct(_) => self.mono.list_elem_ty(&dst_place.ty),
                    _ => None,
                };
                match dst_elem {
                    Some(e) if e == elem => {}
                    Some(e) => {
                        return Err(err(
                            format!(
                                "`Simd.{method}` element type mismatch: expected `{}`, found `{}`",
                                elem.display(&self.mono.structs, &self.mono.enums),
                                e.display(&self.mono.structs, &self.mono.enums)
                            ),
                            args[0].span,
                        ));
                    }
                    None => {
                        return Err(err(
                            format!(
                                "`Simd.{method}` expects `inout List[T]`, `inout SliceMut[T]`, or `inout Array[T, M]`, found `{}`",
                                dst_place.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            args[0].span,
                        ));
                    }
                }
                let idx = self.check_expr(&args[1].expr, Some(&Ty::Usize))?;
                if idx.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "`Simd.{method}` index must be `usize`, found `{}`",
                            idx.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[1].span,
                    ));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdStore {
                        vec: Box::new(recv),
                        dst_place,
                        idx: Box::new(idx),
                        unchecked,
                        elem,
                        len,
                    },
                    ty: Ty::Unit,
                    span,
                })
            }
            "get" => {
                if args.len() != 1 {
                    return Err(err(
                        format!("`Simd.get` expects 1 constant index argument, got {}", args.len()),
                        span,
                    ));
                }
                let idx = self.eval_const_lane_index(&args[0].expr, len, "Simd.get")?;
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::Get(idx),
                        args: vec![recv],
                    },
                    ty: elem,
                    span,
                })
            }
            "set" => {
                if args.len() != 2 {
                    return Err(err(
                        format!(
                            "`Simd.set` expects 2 arguments (const_index, value), got {}",
                            args.len()
                        ),
                        span,
                    ));
                }
                let idx = self.eval_const_lane_index(&args[0].expr, len, "Simd.set")?;
                let val = self.check_expr(&args[1].expr, Some(&elem))?;
                if val.ty != elem {
                    return Err(err(
                        format!(
                            "`Simd.set` expects value of type `{}`, found `{}`",
                            elem.display(&self.mono.structs, &self.mono.enums),
                            val.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[1].span,
                    ));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::Set(idx),
                        args: vec![recv, val],
                    },
                    ty: vec_ty,
                    span,
                })
            }
            "min" | "max" | "min_fast" | "max_fast" => {
                if method.ends_with("_fast") && !matches!(&vec_ty, Ty::Simd { elem, .. } if elem.is_float()) {
                    let plain = method.trim_end_matches("_fast");
                    return Err(err(format!("`Simd.{method}` is for floats: `{plain}` of integers is as fast"), span));
                }
                if args.len() != 1 {
                    return Err(err(
                        format!("`Simd.{method}` expects 1 argument, got {}", args.len()),
                        span,
                    ));
                }
                let other = self.check_expr(&args[0].expr, Some(&vec_ty))?;
                if other.ty != vec_ty {
                    return Err(err(
                        format!(
                            "`Simd.{method}` expects `{}`, found `{}`",
                            vec_ty.display(&self.mono.structs, &self.mono.enums),
                            other.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
                let op = match method {
                    "min" => SimdOp::Min,
                    "max" => SimdOp::Max,
                    "min_fast" => SimdOp::MinFast,
                    _ => SimdOp::MaxFast,
                };
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op,
                        args: vec![recv, other],
                    },
                    ty: vec_ty,
                    span,
                })
            }
            "abs" => {
                if !args.is_empty() {
                    return Err(err("`Simd.abs` takes no arguments", span));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::Abs,
                        args: vec![recv],
                    },
                    ty: vec_ty,
                    span,
                })
            }
            "approx_recip_sqrt" | "approx_recip" => {
                if elem != Ty::F64 {
                    return Err(err(
                        format!(
                            "`Simd.{method}` requires the element type `f64`, found `{}`",
                            elem.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                if !args.is_empty() {
                    return Err(err(format!("`Simd.{method}` takes no arguments"), span));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: if method == "approx_recip" { SimdOp::ApproxRecip } else { SimdOp::ApproxRecipSqrt },
                        args: vec![recv],
                    },
                    ty: vec_ty,
                    span,
                })
            }
            "sqrt" | "floor" | "ceil" | "round" => {
                if !elem.is_float() {
                    return Err(err(
                        format!(
                            "`Simd.{method}` requires a floating-point element type (`f32` or `f64`), found `{}`",
                            elem.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                if !args.is_empty() {
                    return Err(err(format!("`Simd.{method}` takes no arguments"), span));
                }
                let op = match method {
                    "sqrt" => SimdOp::Sqrt,
                    "floor" => SimdOp::Floor,
                    "ceil" => SimdOp::Ceil,
                    "round" => SimdOp::Round,
                    _ => unreachable!(),
                };
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op,
                        args: vec![recv],
                    },
                    ty: vec_ty,
                    span,
                })
            }
            "mul_add" => {
                if !elem.is_float() {
                    return Err(err(
                        format!(
                            "`Simd.mul_add` requires a floating-point element type (`f32` or `f64`), found `{}`",
                            elem.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                if args.len() != 2 {
                    return Err(err(
                        format!("`Simd.mul_add` expects 2 arguments (b, c), got {}", args.len()),
                        span,
                    ));
                }
                let b = self.check_expr(&args[0].expr, Some(&vec_ty))?;
                let c = self.check_expr(&args[1].expr, Some(&vec_ty))?;
                if b.ty != vec_ty || c.ty != vec_ty {
                    return Err(err(
                        format!(
                            "`Simd.mul_add` expects two `{}` arguments",
                            vec_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::MulAdd,
                        args: vec![recv, b, c],
                    },
                    ty: vec_ty,
                    span,
                })
            }
            "sum" | "product" | "reduce_min" | "reduce_max" => {
                if !args.is_empty() {
                    return Err(err(format!("`Simd.{method}` takes no arguments"), span));
                }
                let op = match method {
                    "sum" => SimdOp::Sum,
                    "product" => SimdOp::Product,
                    "reduce_min" => SimdOp::ReduceMin,
                    "reduce_max" => SimdOp::ReduceMax,
                    _ => unreachable!(),
                };
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op,
                        args: vec![recv],
                    },
                    ty: elem,
                    span,
                })
            }
            "shuffle" => {
                if args.len() != len {
                    return Err(err(
                        format!(
                            "`Simd.shuffle` expects {len} constant lane indices, got {}",
                            args.len()
                        ),
                        span,
                    ));
                }
                let mut indices = Vec::with_capacity(len);
                for a in args {
                    indices.push(self.eval_const_lane_index(&a.expr, len, "Simd.shuffle")?);
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::Shuffle(indices),
                        args: vec![recv],
                    },
                    ty: vec_ty,
                    span,
                })
            }
            "table_lookup_16" | "table_lookup_16_fast" => {
                if elem != Ty::U8 || (len != 16 && len != 32) {
                    return Err(err(
                        format!(
                            "`Simd.{method}` is only supported on `Simd[u8, 16]` and `Simd[u8, 32]`, found `{}`",
                            vec_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                if args.len() != 1 {
                    return Err(err(
                        format!(
                            "`Simd.{method}` expects 1 index vector argument, got {}",
                            args.len()
                        ),
                        span,
                    ));
                }
                let op = if method == "table_lookup_16" { SimdOp::TableLookup } else { SimdOp::TableLookupFast };
                let idx = self.check_expr(&args[0].expr, Some(&vec_ty))?;
                if idx.ty != vec_ty {
                    return Err(err(
                        format!(
                            "`Simd.{method}` expects `{}`, found `{}`",
                            vec_ty.display(&self.mono.structs, &self.mono.enums),
                            idx.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op,
                        args: vec![recv, idx],
                    },
                    ty: vec_ty,
                    span,
                })
            }
            _ => {
                let on = self.show(&vec_ty);
                let mut e = err(format!("no method `{method}` on `{on}`"), span);
                e.hint = Some(similar::hint(method, &on, similar::SIMD_METHODS));
                Err(e)
            }
        }
    }

    pub(in crate::check) fn check_mask_instance_method(
        &mut self,
        base: &Expr,
        elem: Ty,
        len: usize,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let mask_ty = Ty::Mask {
            elem: Box::new(elem.clone()),
            len,
        };
        let vec_ty = Ty::Simd {
            elem: Box::new(elem),
            len,
        };
        let recv = self.check_expr(base, Some(&mask_ty))?;
        if similar::MASK_METHODS.contains(&method) {
            super::check_no_inout(args)?;
        }
        match method {
            "any" => {
                if !args.is_empty() {
                    return Err(err("`Mask.any` takes no arguments", span));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::MaskAny,
                        args: vec![recv],
                    },
                    ty: Ty::Bool,
                    span,
                })
            }
            "all" => {
                if !args.is_empty() {
                    return Err(err("`Mask.all` takes no arguments", span));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::MaskAll,
                        args: vec![recv],
                    },
                    ty: Ty::Bool,
                    span,
                })
            }
            "to_bitmask" => {
                if !args.is_empty() {
                    return Err(err("`Mask.to_bitmask` takes no arguments", span));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::MaskToBitmask,
                        args: vec![recv],
                    },
                    ty: Ty::U64,
                    span,
                })
            }
            "select" => {
                if args.len() != 2 {
                    return Err(err(
                        format!("`Mask.select` expects 2 arguments (a, b), got {}", args.len()),
                        span,
                    ));
                }
                let a = self.check_expr(&args[0].expr, Some(&vec_ty))?;
                let b = self.check_expr(&args[1].expr, Some(&vec_ty))?;
                if a.ty != vec_ty || b.ty != vec_ty {
                    return Err(err(
                        format!(
                            "`Mask.select` expects two `{}` arguments",
                            vec_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                Ok(HirExpr {
                    kind: HirExprKind::SimdOp {
                        op: SimdOp::MaskSelect,
                        args: vec![recv, a, b],
                    },
                    ty: vec_ty,
                    span,
                })
            }
            _ => {
                let on = self.show(&mask_ty);
                let mut e = err(format!("no method `{method}` on `{on}`"), span);
                e.hint = Some(similar::hint(method, &on, similar::MASK_METHODS));
                Err(e)
            }
        }
    }

    pub(in crate::check) fn check_simd_unary(
        &self,
        op: UnaryOp,
        inner: HirExpr,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let ty = inner.ty.clone();
        match (&ty, op) {
            (Ty::Simd { elem, .. }, UnaryOp::Neg) if elem.is_float() || elem.is_signed_int() => {
                Ok(HirExpr {
                    kind: HirExprKind::Unary {
                        op,
                        expr: Box::new(inner),
                    },
                    ty,
                    span,
                })
            }
            (Ty::Simd { elem, .. }, UnaryOp::Not) if elem.is_int() => Ok(HirExpr {
                kind: HirExprKind::Unary {
                    op,
                    expr: Box::new(inner),
                },
                ty,
                span,
            }),
            (Ty::Mask { .. }, UnaryOp::Not) => Ok(HirExpr {
                kind: HirExprKind::Unary {
                    op,
                    expr: Box::new(inner),
                },
                ty,
                span,
            }),
            _ => Err(err(
                format!(
                    "unary operator `{op:?}` is not supported on `{}`",
                    ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            )),
        }
    }

    pub(in crate::check) fn check_simd_binary(
        &self,
        op: BinOp,
        l: HirExpr,
        r: HirExpr,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        // Only what `@derive` makes has all in one place.
        if l.span == span && r.span == span {
            let mut e = err(format!("`@derive` cannot compare a field of type `{}`", self.show(&l.ty)), span);
            e.hint = Some("write the `impl` for the type: `(a == b).all()` says whether all lanes are equal".into());
            return Err(e);
        }
        match &l.ty {
            Ty::Simd { elem, len } => {
                let len = *len;
                let elem = (**elem).clone();
                if matches!(op, BinOp::Shl | BinOp::Shr) {
                    if !elem.is_int() {
                        return Err(err(
                            "SIMD shift operator requires an integer element type",
                            span,
                        ));
                    }
                    let ok_rhs = r.ty == l.ty || r.ty.is_int();
                    if !ok_rhs {
                        return Err(err(
                            format!(
                                "SIMD shift amount must be `{}` or an integer scalar, found `{}`",
                                l.ty.display(&self.mono.structs, &self.mono.enums),
                                r.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            span,
                        ));
                    }
                    return Ok(HirExpr {
                        ty: l.ty.clone(),
                        kind: HirExprKind::Binary {
                            op,
                            lhs: Box::new(l),
                            rhs: Box::new(r),
                        },
                        span,
                    });
                }
                if l.ty != r.ty {
                    return Err(err(
                        format!(
                            "SIMD binary operator `{op:?}` type mismatch: `{}` vs `{}`",
                            l.ty.display(&self.mono.structs, &self.mono.enums),
                            r.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                let res_ty = match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul => l.ty.clone(),
                    BinOp::Div if elem.is_float() => l.ty.clone(),
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor if elem.is_int() => l.ty.clone(),
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        Ty::Mask {
                            elem: Box::new(elem),
                            len,
                        }
                    }
                    _ => {
                        return Err(err(
                            format!(
                                "binary operator `{op:?}` is not supported on `{}`",
                                l.ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            span,
                        ));
                    }
                };
                Ok(HirExpr {
                    kind: HirExprKind::Binary {
                        op,
                        lhs: Box::new(l),
                        rhs: Box::new(r),
                    },
                    ty: res_ty,
                    span,
                })
            }
            Ty::Mask { .. } => {
                if l.ty != r.ty {
                    return Err(err(
                        format!(
                            "Mask binary operator `{op:?}` type mismatch: `{}` vs `{}`",
                            l.ty.display(&self.mono.structs, &self.mono.enums),
                            r.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                match op {
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Eq | BinOp::Ne => {
                        Ok(HirExpr {
                            ty: l.ty.clone(),
                            kind: HirExprKind::Binary {
                                op,
                                lhs: Box::new(l),
                                rhs: Box::new(r),
                            },
                            span,
                        })
                    }
                    _ => Err(err(
                        format!(
                            "binary operator `{op:?}` is not supported on `{}`",
                            l.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    )),
                }
            }
            _ => unreachable!(),
        }
    }
}
