use std::collections::HashMap;

use ks_syntax::{Expr, ExprKind, ParamConv, Span, UnaryOp};

use crate::comptime::ComptimeVal;
use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::mono::MonoContext;
use super::{err, ModuleError, SemaError};

/// Validates all `@reference(plain_fn [, tol = ...])` and `@reference_case(...)` attributes
/// across all loaded modules, returning `HirReferenceCheck` entries for the root module (`mod_id == 1`).
pub(super) fn resolve_reference_checks(
    mono: &mut MonoContext<'_>,
) -> Result<Vec<HirReferenceCheck>, ModuleError> {
    let specs = std::mem::take(&mut mono.reference_specs);
    let mut checks = Vec::new();

    for spec in specs {
        let to_mod_err = |e: SemaError| ModuleError {
            mod_idx: if spec.mod_id == PRELUDE_MOD {
                None
            } else {
                Some(spec.mod_id - 1)
            },
            code: e.code,
            message: e.message,
            hint: e.hint,
            span: e.span,
            fixes: e.fixes,
        };

        // 1. Resolve fast function.
        let fast_fn_id = mono
            .instantiate_fn(spec.mod_id, &spec.fast_name, Vec::new(), spec.attr_span)
            .map_err(to_mod_err)?;
        let fast_is_relaxed = mono
            .fn_defs
            .get(&(spec.mod_id, spec.fast_name.clone()))
            .is_some_and(|(_, _, def)| def.is_relaxed);

        // 2. Resolve reference function (in same module or imported).
        let Some((ref_mod, ref_fn_name)) = mono
            .resolve_fn_target(spec.mod_id, None, &spec.ref_name, spec.attr_span)
            .map_err(to_mod_err)?
        else {
            return Err(to_mod_err(err(
                format!(
                    "`@reference` target function `{}` not found",
                    spec.ref_name
                ),
                spec.attr_span,
            )));
        };
        if let Some((_, _, ref_def)) = mono.fn_defs.get(&(ref_mod, ref_fn_name.clone()))
            && !ref_def.generics.is_empty()
        {
            return Err(to_mod_err(err(
                format!(
                    "`@reference` target `{}` cannot be generic",
                    spec.ref_name
                ),
                spec.attr_span,
            )));
        }
        if let Some((_, _, ref_def)) = mono.fn_defs.get(&(ref_mod, ref_fn_name.clone()))
            && ref_def.requires().is_some()
        {
            let mut e = err(format!("`@reference` target `{}` cannot have `requires`", spec.ref_name), spec.attr_span);
            e.code = "E0047";
            return Err(to_mod_err(e));
        }
        let ref_fn_id = mono
            .instantiate_fn(ref_mod, &ref_fn_name, Vec::new(), spec.attr_span)
            .map_err(to_mod_err)?;

        // 3. Verify signatures match exactly (param count, conventions, param types, return type).
        let fast_sig = mono.fn_sigs[fast_fn_id].clone();
        let ref_sig = mono.fn_sigs[ref_fn_id].clone();
        if fast_sig.params != ref_sig.params || fast_sig.ret_ty != ref_sig.ret_ty {
            return Err(to_mod_err(err(
                format!(
                    "`@reference` signature mismatch: `{}` has `({}) -> {}` but `{}` has `({}) -> {}`",
                    spec.fast_name,
                    fmt_params(&fast_sig.params, mono),
                    fast_sig.ret_ty.display(&mono.structs, &mono.enums),
                    spec.ref_name,
                    fmt_params(&ref_sig.params, mono),
                    ref_sig.ret_ty.display(&mono.structs, &mono.enums),
                ),
                spec.attr_span,
            )));
        }

        // 4. Verify `@fast_math` functions state a tolerance.
        if fast_is_relaxed && spec.tol.is_none() {
            return Err(to_mod_err(err(
                format!(
                    "`@fast_math` function `{}` with `@reference` requires a tolerance (e.g. `@reference({}, tol = 1e-12)`)",
                    spec.fast_name, spec.ref_name
                ),
                spec.attr_span,
            )));
        }

        // 5. Verify all parameter and return types are supported (numeric scalars and List/Slice of them).
        let mut ref_params = Vec::with_capacity(fast_sig.params.len());
        for (conv, pty) in &fast_sig.params {
            if *conv == ParamConv::Inout {
                return Err(to_mod_err(err(
                    format!(
                        "`@reference` on `{}` does not support `inout` parameters",
                        spec.fast_name
                    ),
                    spec.attr_span,
                )));
            }
            let rty = classify_ref_ty(mono, pty, spec.attr_span, false).map_err(to_mod_err)?;
            ref_params.push((*conv, rty));
        }
        let ref_ret =
            classify_ref_ty(mono, &fast_sig.ret_ty, spec.attr_span, true).map_err(to_mod_err)?;

        // 6. Evaluate author-added `@reference_case(...)` arguments.
        let mut extra_cases = Vec::with_capacity(spec.cases.len());
        for (case_exprs, cspan) in &spec.cases {
            if case_exprs.len() != ref_params.len() {
                return Err(to_mod_err(err(
                    format!(
                        "`@reference_case` on `{}` expects {} argument(s), got {}",
                        spec.fast_name,
                        ref_params.len(),
                        case_exprs.len()
                    ),
                    *cspan,
                )));
            }
            let mut vals = Vec::with_capacity(case_exprs.len());
            for (expr, (_, rty)) in case_exprs.iter().zip(ref_params.iter()) {
                let v = eval_ref_case_expr(mono, spec.mod_id, expr, rty).map_err(to_mod_err)?;
                vals.push(v);
            }
            extra_cases.push(vals);
        }

        // Only emit runtime checks for root-module `@reference` functions (mirrors `@test`).
        if spec.mod_id == 1 {
            checks.push(HirReferenceCheck {
                fast_fn_id,
                ref_fn_id,
                fast_name: spec.fast_name,
                ref_name: spec.ref_name,
                params: ref_params,
                ret: ref_ret,
                tol: spec.tol,
                extra_cases,
            });
        }
    }

    Ok(checks)
}

fn fmt_params(params: &[(ParamConv, Ty)], mono: &MonoContext<'_>) -> String {
    params
        .iter()
        .map(|(conv, ty)| {
            let prefix = match conv {
                ParamConv::Let => "",
                ParamConv::Inout => "inout ",
                ParamConv::Sink => "move ",
                ParamConv::Comptime => "comptime ",
            };
            format!("{prefix}{}", ty.display(&mono.structs, &mono.enums))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn classify_ref_ty(
    mono: &MonoContext<'_>,
    ty: &Ty,
    span: Span,
    is_return: bool,
) -> Result<HirRefTy, SemaError> {
    if ty.is_numeric() {
        return Ok(HirRefTy::Scalar(ty.clone()));
    }
    if let Ty::Slice(elem) = ty {
        if elem.is_numeric() {
            if is_return {
                return Err(err(
                    format!(
                        "`@reference` unsupported return type `{}`; return a numeric scalar or `List[T]`",
                        ty.display(&mono.structs, &mono.enums)
                    ),
                    span,
                ));
            }
            return Ok(HirRefTy::Slice {
                elem: (**elem).clone(),
            });
        }
    }
    if let Ty::Struct(sid) = ty
        && let Some(elem) = mono.list_elem_ty(ty)
        && elem.is_numeric()
    {
        return Ok(HirRefTy::List {
            elem,
            struct_id: *sid,
        });
    }
    Err(err(
        format!(
            "`@reference` unsupported type `{}`; only numeric scalars (ints, f32, f64) and `List`/`Slice` of them are supported",
            ty.display(&mono.structs, &mono.enums)
        ),
        span,
    ))
}

fn eval_ref_case_expr(
    mono: &mut MonoContext<'_>,
    mod_id: usize,
    expr: &Expr,
    expected: &HirRefTy,
) -> Result<HirRefVal, SemaError> {
    match expected {
        HirRefTy::Scalar(ty) => eval_ref_scalar(mono, mod_id, expr, ty),
        HirRefTy::List { elem, .. } | HirRefTy::Slice { elem } => {
            if let ExprKind::ArrayLit(elems) = &expr.kind {
                let mut out = Vec::with_capacity(elems.len());
                for e in elems {
                    out.push(eval_ref_scalar(mono, mod_id, e, elem)?);
                }
                Ok(HirRefVal::Seq(out))
            } else {
                Err(err(
                    format!(
                        "`@reference_case` expects an array literal `[...]` for `{}` parameter",
                        elem.display(&mono.structs, &mono.enums)
                    ),
                    expr.span,
                ))
            }
        }
    }
}

fn check_ref_int_lit(
    mono: &MonoContext<'_>,
    v: u128,
    neg: bool,
    suffix: Option<&str>,
    ty: &Ty,
    span: Span,
) -> Result<HirRefVal, SemaError> {
    if let Some(suf) = suffix {
        let suf_ty = Ty::from_primitive_name(suf)
            .filter(|t| t.is_int())
            .ok_or_else(|| err(format!("unsupported integer suffix `{suf}`"), span))?;
        if &suf_ty != ty {
            return Err(err(
                format!(
                    "`@reference_case` argument type mismatch: expected `{}`, found `{suf}`",
                    ty.display(&mono.structs, &mono.enums)
                ),
                span,
            ));
        }
    }
    if ty.is_signed_int() {
        let max_mag: u128 = match ty {
            Ty::I8 => i8::MAX as u128 + u128::from(neg),
            Ty::I16 => i16::MAX as u128 + u128::from(neg),
            Ty::I32 => i32::MAX as u128 + u128::from(neg),
            Ty::I64 | Ty::Isize => i64::MAX as u128 + u128::from(neg),
            Ty::I128 => i128::MAX as u128 + u128::from(neg),
            _ => unreachable!(),
        };
        if v > max_mag {
            let sign = if neg { "-" } else { "" };
            return Err(err(
                format!(
                    "`@reference_case` integer literal `{sign}{v}` out of range for `{}`",
                    ty.display(&mono.structs, &mono.enums)
                ),
                span,
            ));
        }
        let val = if neg {
            (v as i128).wrapping_neg()
        } else {
            v as i128
        };
        return Ok(HirRefVal::Int(val));
    }
    let max_u: u128 = match ty {
        Ty::U8 => u8::MAX as u128,
        Ty::U16 => u16::MAX as u128,
        Ty::U32 => u32::MAX as u128,
        Ty::U64 | Ty::Usize => u64::MAX as u128,
        Ty::U128 => u128::MAX,
        _ => unreachable!(),
    };
    if neg || v > max_u {
        let sign = if neg { "-" } else { "" };
        return Err(err(
            format!(
                "`@reference_case` integer literal `{sign}{v}` out of range for `{}`",
                ty.display(&mono.structs, &mono.enums)
            ),
            span,
        ));
    }
    Ok(HirRefVal::UInt(v))
}

fn eval_ref_scalar(
    mono: &mut MonoContext<'_>,
    mod_id: usize,
    expr: &Expr,
    ty: &Ty,
) -> Result<HirRefVal, SemaError> {
    // Fast path for literals and negated literals (including `-0.0`, `i64::MIN`, etc.).
    match &expr.kind {
        ExprKind::IntLit(v, suffix) if ty.is_int() => {
            return check_ref_int_lit(mono, *v, false, suffix.as_deref(), ty, expr.span);
        }
        ExprKind::FloatLit(f, suf) if *ty == Ty::F64 && suf.as_deref() != Some("f32") => {
            return Ok(HirRefVal::F64Bits(f.to_bits()));
        }
        ExprKind::FloatLit(f, suf) if *ty == Ty::F32 && suf.as_deref() != Some("f64") => {
            return Ok(HirRefVal::F32Bits((*f as f32).to_bits()));
        }
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => match &inner.kind {
            ExprKind::IntLit(v, suffix) if ty.is_int() => {
                return check_ref_int_lit(mono, *v, true, suffix.as_deref(), ty, expr.span);
            }
            ExprKind::FloatLit(f, suf) if *ty == Ty::F64 && suf.as_deref() != Some("f32") => {
                return Ok(HirRefVal::F64Bits((-*f).to_bits()));
            }
            ExprKind::FloatLit(f, suf) if *ty == Ty::F32 && suf.as_deref() != Some("f64") => {
                return Ok(HirRefVal::F32Bits((-((*f) as f32)).to_bits()));
            }
            _ => {}
        },
        _ => {}
    }

    // Fallback: evaluate constant expressions (e.g., `1.0 / 0.0`, `0.0 / 0.0`, `comptime let`).
    let empty_subst = HashMap::new();
    let (val_ty, cval) =
        super::comptime_eval::eval_comptime_expr(mono, mod_id, &empty_subst, expr, Some(ty))?;
    if &val_ty != ty {
        return Err(err(
            format!(
                "`@reference_case` argument type mismatch: expected `{}`, found `{}`",
                ty.display(&mono.structs, &mono.enums),
                val_ty.display(&mono.structs, &mono.enums)
            ),
            expr.span,
        ));
    }
    match (ty, cval) {
        (t, ComptimeVal::Int { val, .. }) if t.is_signed_int() => Ok(HirRefVal::Int(val)),
        (t, ComptimeVal::UInt { val, .. }) if t.is_unsigned_int() => Ok(HirRefVal::UInt(val)),
        (Ty::F64, ComptimeVal::Float { bits, .. }) => Ok(HirRefVal::F64Bits(bits)),
        (Ty::F32, ComptimeVal::Float { bits, .. }) => {
            Ok(HirRefVal::F32Bits((f64::from_bits(bits) as f32).to_bits()))
        }
        _ => Err(err(
            format!(
                "`@reference_case` argument must be a compile-time `{}` constant",
                ty.display(&mono.structs, &mono.enums)
            ),
            expr.span,
        )),
    }
}
