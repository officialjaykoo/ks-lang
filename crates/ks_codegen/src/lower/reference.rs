use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::types::BasicType;
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, FloatValue, FunctionValue, IntValue, PointerValue};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate};

use ks_mir::{MirRefTy, MirRefVal, MirReferenceCheck, Ty};
use ks_syntax::ParamConv;

use crate::CodegenError;

use super::{b_err, types, Lowerer};

/// Target SIMD vector width (lanes in a 256-bit vector) for a numeric scalar type.
pub fn target_vector_width(ty: &Ty) -> usize {
    match ty {
        Ty::I8 | Ty::U8 => 32,
        Ty::I16 | Ty::U16 => 16,
        Ty::I32 | Ty::U32 | Ty::F32 => 8,
        Ty::I64 | Ty::U64 | Ty::Isize | Ty::Usize | Ty::F64 => 4,
        Ty::I128 | Ty::U128 => 2,
        _ => 4,
    }
}

fn scalar_corpus(ty: &Ty) -> Vec<MirRefVal> {
    match ty {
        Ty::I8 => vec![
            MirRefVal::Int(0),
            MirRefVal::Int(1),
            MirRefVal::Int(-1),
            MirRefVal::Int(i8::MIN as i128),
            MirRefVal::Int(i8::MAX as i128),
        ],
        Ty::I16 => vec![
            MirRefVal::Int(0),
            MirRefVal::Int(1),
            MirRefVal::Int(-1),
            MirRefVal::Int(i16::MIN as i128),
            MirRefVal::Int(i16::MAX as i128),
        ],
        Ty::I32 => vec![
            MirRefVal::Int(0),
            MirRefVal::Int(1),
            MirRefVal::Int(-1),
            MirRefVal::Int(i32::MIN as i128),
            MirRefVal::Int(i32::MAX as i128),
        ],
        Ty::I64 | Ty::Isize => vec![
            MirRefVal::Int(0),
            MirRefVal::Int(1),
            MirRefVal::Int(-1),
            MirRefVal::Int(i64::MIN as i128),
            MirRefVal::Int(i64::MAX as i128),
        ],
        Ty::I128 => vec![
            MirRefVal::Int(0),
            MirRefVal::Int(1),
            MirRefVal::Int(-1),
            MirRefVal::Int(i128::MIN),
            MirRefVal::Int(i128::MAX),
        ],
        Ty::U8 => vec![
            MirRefVal::UInt(0),
            MirRefVal::UInt(1),
            MirRefVal::UInt(u8::MAX as u128),
        ],
        Ty::U16 => vec![
            MirRefVal::UInt(0),
            MirRefVal::UInt(1),
            MirRefVal::UInt(u16::MAX as u128),
        ],
        Ty::U32 => vec![
            MirRefVal::UInt(0),
            MirRefVal::UInt(1),
            MirRefVal::UInt(u32::MAX as u128),
        ],
        Ty::U64 | Ty::Usize => vec![
            MirRefVal::UInt(0),
            MirRefVal::UInt(1),
            MirRefVal::UInt(u64::MAX as u128),
        ],
        Ty::U128 => vec![
            MirRefVal::UInt(0),
            MirRefVal::UInt(1),
            MirRefVal::UInt(u128::MAX),
        ],
        Ty::F32 => vec![
            MirRefVal::F32Bits(0.0f32.to_bits()),
            MirRefVal::F32Bits((-0.0f32).to_bits()),
            MirRefVal::F32Bits(1.0f32.to_bits()),
            MirRefVal::F32Bits(f32::NAN.to_bits()),
            MirRefVal::F32Bits(f32::INFINITY.to_bits()),
            MirRefVal::F32Bits(f32::NEG_INFINITY.to_bits()),
            MirRefVal::F32Bits(1u32), // smallest positive f32 subnormal
        ],
        Ty::F64 => vec![
            MirRefVal::F64Bits(0.0f64.to_bits()),
            MirRefVal::F64Bits((-0.0f64).to_bits()),
            MirRefVal::F64Bits(1.0f64.to_bits()),
            MirRefVal::F64Bits(f64::NAN.to_bits()),
            MirRefVal::F64Bits(f64::INFINITY.to_bits()),
            MirRefVal::F64Bits(f64::NEG_INFINITY.to_bits()),
            MirRefVal::F64Bits(1u64), // smallest positive f64 subnormal
        ],
        _ => Vec::new(),
    }
}

fn finite_float_corpus(ty: &Ty) -> Vec<MirRefVal> {
    match ty {
        Ty::F32 => vec![
            MirRefVal::F32Bits(0.0f32.to_bits()),
            MirRefVal::F32Bits((-0.0f32).to_bits()),
            MirRefVal::F32Bits(1.0f32.to_bits()),
            MirRefVal::F32Bits(1u32),
        ],
        Ty::F64 => vec![
            MirRefVal::F64Bits(0.0f64.to_bits()),
            MirRefVal::F64Bits((-0.0f64).to_bits()),
            MirRefVal::F64Bits(1.0f64.to_bits()),
            MirRefVal::F64Bits(1u64),
        ],
        _ => scalar_corpus(ty),
    }
}

fn seq_lengths(elem: &Ty) -> Vec<usize> {
    let w = target_vector_width(elem);
    let odd = if (w + 1) % 2 == 1 { w + 3 } else { w + 2 };
    let mut lens = vec![0, 1, 2, 3, w, w + 1, odd];
    lens.sort_unstable();
    lens.dedup();
    lens
}

fn param_candidates(rty: &MirRefTy) -> Vec<MirRefVal> {
    match rty {
        MirRefTy::Scalar(ty) => scalar_corpus(ty),
        MirRefTy::List { elem, .. } | MirRefTy::Slice { elem } => {
            let lens = seq_lengths(elem);
            let w = target_vector_width(elem);
            let mut out = Vec::new();
            if elem.is_float() {
                let finite = finite_float_corpus(elem);
                for &len in &lens {
                    let elems = (0..len).map(|i| finite[i % finite.len()].clone()).collect();
                    out.push(MirRefVal::Seq(elems));
                }
                let full = scalar_corpus(elem);
                for &len in &[1usize, w, w + 1] {
                    let elems = (0..len).map(|i| full[i % full.len()].clone()).collect();
                    out.push(MirRefVal::Seq(elems));
                }
            } else {
                let corpus = scalar_corpus(elem);
                for &len in &lens {
                    let elems = (0..len).map(|i| corpus[i % corpus.len()].clone()).collect();
                    out.push(MirRefVal::Seq(elems));
                }
            }
            out
        }
    }
}

/// Builds the deterministic list of input cases for a `@reference` check:
/// - 0 params: 1 empty case.
/// - 1 param: all fixed candidates for that param.
/// - >= 2 params: full Cartesian product when total <= 64; otherwise zipped aligned cases
///   (ensuring equal-length multi-slice/list pairs at every length) plus a one-at-a-time
///   sweep across every parameter, deduplicated.
/// - Appends all author-added `@reference_case(...)` inputs at the end.
pub fn build_reference_cases(check: &MirReferenceCheck) -> Vec<Vec<MirRefVal>> {
    let mut cases: Vec<Vec<MirRefVal>> = Vec::new();
    let pcount = check.params.len();

    if pcount == 0 {
        cases.push(Vec::new());
    } else {
        let per_param: Vec<Vec<MirRefVal>> = check
            .params
            .iter()
            .map(|(_, rty)| param_candidates(rty))
            .collect();

        let total_prod = per_param.iter().try_fold(1usize, |acc, c| acc.checked_mul(c.len()));
        if total_prod.is_some_and(|p| p <= 64) {
            let mut cur = Vec::with_capacity(pcount);
            cartesian_rec(&per_param, 0, &mut cur, &mut cases);
        } else {
            // 1. Zipped aligned cases (covers matching lengths for multi-array functions).
            let max_len = per_param.iter().map(Vec::len).max().unwrap_or(0);
            let mut seen_keys = std::collections::HashSet::new();
            for k in 0..max_len {
                let row: Vec<MirRefVal> = per_param
                    .iter()
                    .map(|c| c[k % c.len()].clone())
                    .collect();
                let key = format_case_inputs(&check.params, &row);
                if seen_keys.insert(key) {
                    cases.push(row);
                }
            }
            // 2. One-at-a-time sweep fixing other params at index 0 (or non-empty len W for arrays).
            let defaults: Vec<usize> = check
                .params
                .iter()
                .enumerate()
                .map(|(i, (_, rty))| match rty {
                    MirRefTy::Scalar(_) => 0,
                    MirRefTy::List { .. } | MirRefTy::Slice { .. } => {
                        if per_param[i].len() > 4 { 4 } else { 0 }
                    }
                })
                .collect();
            for pi in 0..pcount {
                for ci in 0..per_param[pi].len() {
                    let mut row = Vec::with_capacity(pcount);
                    for j in 0..pcount {
                        let idx = if j == pi { ci } else { defaults[j] };
                        row.push(per_param[j][idx].clone());
                    }
                    let key = format_case_inputs(&check.params, &row);
                    if seen_keys.insert(key) {
                        cases.push(row);
                    }
                }
            }
        }
    }

    for extra in &check.extra_cases {
        cases.push(extra.clone());
    }
    cases
}

fn cartesian_rec(
    per_param: &[Vec<MirRefVal>],
    idx: usize,
    cur: &mut Vec<MirRefVal>,
    out: &mut Vec<Vec<MirRefVal>>,
) {
    if idx == per_param.len() {
        out.push(cur.clone());
        return;
    }
    for v in &per_param[idx] {
        cur.push(v.clone());
        cartesian_rec(per_param, idx + 1, cur, out);
        cur.pop();
    }
}

pub fn format_ref_val(val: &MirRefVal) -> String {
    match val {
        MirRefVal::Int(n) => format!("{n}"),
        MirRefVal::UInt(u) => format!("{u}"),
        MirRefVal::F32Bits(b) => {
            let f = f32::from_bits(*b);
            if f.is_nan() {
                "NaN".into()
            } else if f == f32::INFINITY {
                "+inf".into()
            } else if f == f32::NEG_INFINITY {
                "-inf".into()
            } else if *b == 0x8000_0000 {
                "-0.0".into()
            } else {
                format!("{f:?}")
            }
        }
        MirRefVal::F64Bits(b) => {
            let f = f64::from_bits(*b);
            if f.is_nan() {
                "NaN".into()
            } else if f == f64::INFINITY {
                "+inf".into()
            } else if f == f64::NEG_INFINITY {
                "-inf".into()
            } else if *b == 0x8000_0000_0000_0000 {
                "-0.0".into()
            } else {
                format!("{f:?}")
            }
        }
        MirRefVal::Seq(elems) => {
            let inner: Vec<String> = elems.iter().map(format_ref_val).collect();
            format!("[{}]", inner.join(", "))
        }
    }
}

pub fn format_case_inputs(params: &[(ParamConv, MirRefTy)], vals: &[MirRefVal]) -> String {
    let parts: Vec<String> = params
        .iter()
        .zip(vals.iter())
        .map(|(_, v)| format_ref_val(v))
        .collect();
    format!("({})", parts.join(", "))
}

/// Emits `@__ks_ref_run_case_<idx>(i32 %case_idx, i32 %side) -> i32` and
/// `@__ks_ref_run_all_<idx>() -> i32` for every `@reference` check in `mir.reference_checks`.
/// Called ONLY when `test_mode == true`.
pub(super) fn emit_reference_runners<'a, 'ctx>(
    lowerer: &mut Lowerer<'a, 'ctx>,
) -> Result<Vec<(FunctionValue<'ctx>, FunctionValue<'ctx>)>, CodegenError> {
    let mut runners = Vec::with_capacity(lowerer.mir.reference_checks.len());
    for idx in 0..lowerer.mir.reference_checks.len() {
        let check = lowerer.mir.reference_checks[idx].clone();
        let cases = build_reference_cases(&check);
        let case_fn = emit_ref_case_fn(lowerer, idx, &check, &cases)?;
        let all_fn = emit_ref_all_fn(lowerer, idx, &check, cases.len(), case_fn)?;
        runners.push((case_fn, all_fn));
    }
    Ok(runners)
}

fn emit_ref_all_fn<'a, 'ctx>(
    lowerer: &mut Lowerer<'a, 'ctx>,
    check_idx: usize,
    check: &MirReferenceCheck,
    num_cases: usize,
    case_fn: FunctionValue<'ctx>,
) -> Result<FunctionValue<'ctx>, CodegenError> {
    let ctx = lowerer.ctx;
    let i32_t = ctx.i32_type();
    let fn_val = lowerer.module.add_function(
        &format!("__ks_ref_run_all_{check_idx}"),
        i32_t.fn_type(&[], false),
        None,
    );
    let entry = ctx.append_basic_block(fn_val, "entry");
    let hdr = ctx.append_basic_block(fn_val, "loop.hdr");
    let body = ctx.append_basic_block(fn_val, "loop.body");
    let fail = ctx.append_basic_block(fn_val, "loop.fail");
    let ok = ctx.append_basic_block(fn_val, "loop.ok");

    let b = lowerer.builder;
    b.position_at_end(entry);
    let i_ptr = b.build_alloca(i32_t, "k").map_err(b_err)?;
    b.build_store(i_ptr, i32_t.const_zero()).map_err(b_err)?;
    b.build_unconditional_branch(hdr).map_err(b_err)?;

    b.position_at_end(hdr);
    let k = b.build_load(i32_t, i_ptr, "k.v").map_err(b_err)?.into_int_value();
    let cond = b
        .build_int_compare(
            IntPredicate::ULT,
            k,
            i32_t.const_int(num_cases as u64, false),
            "k.lt",
        )
        .map_err(b_err)?;
    b.build_conditional_branch(cond, body, ok).map_err(b_err)?;

    b.position_at_end(body);
    let rc = b
        .build_call(case_fn, &[k.into(), i32_t.const_zero().into()], "rc")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_int_value();
    let failed = b
        .build_int_compare(IntPredicate::NE, rc, i32_t.const_zero(), "rc.ne")
        .map_err(b_err)?;
    let next = b
        .build_int_add(k, i32_t.const_int(1, false), "k.next")
        .map_err(b_err)?;
    b.build_store(i_ptr, next).map_err(b_err)?;
    b.build_conditional_branch(failed, fail, hdr).map_err(b_err)?;

    b.position_at_end(fail);
    b.build_return(Some(&i32_t.const_int(2, false)))
        .map_err(b_err)?;

    b.position_at_end(ok);
    let msg = format!(
        "test @reference {} vs {} ({} cases) ... ok\n",
        check.fast_name, check.ref_name, num_cases
    );
    let g = b.build_global_string_ptr(&msg, "ref.ok").map_err(b_err)?;
    b.build_call(lowerer.printf, &[g.as_pointer_value().into()], "")
        .map_err(b_err)?;
    b.build_return(Some(&i32_t.const_zero())).map_err(b_err)?;

    Ok(fn_val)
}

fn emit_ref_case_fn<'a, 'ctx>(
    lowerer: &mut Lowerer<'a, 'ctx>,
    check_idx: usize,
    check: &MirReferenceCheck,
    cases: &[Vec<MirRefVal>],
) -> Result<FunctionValue<'ctx>, CodegenError> {
    let ctx = lowerer.ctx;
    let i32_t = ctx.i32_type();
    let fn_val = lowerer.module.add_function(
        &format!("__ks_ref_run_case_{check_idx}"),
        i32_t.fn_type(&[i32_t.into(), i32_t.into()], false),
        None,
    );
    let entry = ctx.append_basic_block(fn_val, "entry");
    let default_bb = ctx.append_basic_block(fn_val, "default");

    let case_idx_arg = fn_val.get_nth_param(0).unwrap().into_int_value();
    let side_arg = fn_val.get_nth_param(1).unwrap().into_int_value();

    let mut switch_cases = Vec::with_capacity(cases.len());
    let mut case_bbs = Vec::with_capacity(cases.len());
    for (ci, _) in cases.iter().enumerate() {
        let bb = ctx.append_basic_block(fn_val, &format!("case.{ci}"));
        switch_cases.push((i32_t.const_int(ci as u64, false), bb));
        case_bbs.push(bb);
    }

    lowerer.builder.position_at_end(entry);
    lowerer
        .builder
        .build_switch(case_idx_arg, default_bb, &switch_cases)
        .map_err(b_err)?;

    lowerer.builder.position_at_end(default_bb);
    lowerer
        .builder
        .build_return(Some(&i32_t.const_int(1, false)))
        .map_err(b_err)?;

    let fast_fn_val = lowerer.fns.get(check.fast_fn_id);
    let ref_fn_val = lowerer.fns.get(check.ref_fn_id);
    let fast_sret = types::fn_uses_sret(&lowerer.mir.functions[check.fast_fn_id], lowerer.layouts);
    let ref_sret = types::fn_uses_sret(&lowerer.mir.functions[check.ref_fn_id], lowerer.layouts);

    for (ci, vals) in cases.iter().enumerate() {
        let bb = case_bbs[ci];
        let inputs_str = format_case_inputs(&check.params, vals);

        let bb_inputs = ctx.append_basic_block(fn_val, &format!("c{ci}.inputs"));
        let bb_fast_only = ctx.append_basic_block(fn_val, &format!("c{ci}.fast"));
        let bb_ref_only = ctx.append_basic_block(fn_val, &format!("c{ci}.ref"));
        let bb_both = ctx.append_basic_block(fn_val, &format!("c{ci}.both"));

        lowerer.builder.position_at_end(bb);
        lowerer
            .builder
            .build_switch(
                side_arg,
                bb_both,
                &[
                    (i32_t.const_int(1, false), bb_fast_only),
                    (i32_t.const_int(2, false), bb_ref_only),
                    (i32_t.const_int(3, false), bb_inputs),
                ],
            )
            .map_err(b_err)?;

        // side == 3: print formatted inputs and return 0.
        lowerer.builder.position_at_end(bb_inputs);
        let inp_line = format!("INPUTS:{inputs_str}\n");
        let g_inp = lowerer
            .builder
            .build_global_string_ptr(&inp_line, "ref.inp")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_call(lowerer.printf, &[g_inp.as_pointer_value().into()], "")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_call(lowerer.flush_before_trap, &[], "")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_return(Some(&i32_t.const_zero()))
            .map_err(b_err)?;

        // side == 1: run fast only, print `VALUE:<val>\n`, return 0.
        lowerer.builder.position_at_end(bb_fast_only);
        let f_only_res = emit_call_ref_target(
            lowerer,
            fast_fn_val,
            fast_sret,
            &check.params,
            &check.ret,
            vals,
        )?;
        let g_val_pfx = lowerer
            .builder
            .build_global_string_ptr("VALUE:", "ref.vpfx")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_call(lowerer.printf, &[g_val_pfx.as_pointer_value().into()], "")
            .map_err(b_err)?;
        emit_print_ref_result(lowerer, &check.ret, f_only_res)?;
        let g_nl = lowerer
            .builder
            .build_global_string_ptr("\n", "ref.nl")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_call(lowerer.printf, &[g_nl.as_pointer_value().into()], "")
            .map_err(b_err)?;
        emit_drop_ref_result(lowerer, &check.ret, f_only_res)?;
        lowerer
            .builder
            .build_call(lowerer.flush_before_trap, &[], "")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_return(Some(&i32_t.const_zero()))
            .map_err(b_err)?;

        // side == 2: run ref only, print `VALUE:<val>\n`, return 0.
        lowerer.builder.position_at_end(bb_ref_only);
        let r_only_res = emit_call_ref_target(
            lowerer,
            ref_fn_val,
            ref_sret,
            &check.params,
            &check.ret,
            vals,
        )?;
        let g_val_pfx2 = lowerer
            .builder
            .build_global_string_ptr("VALUE:", "ref.vpfx2")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_call(lowerer.printf, &[g_val_pfx2.as_pointer_value().into()], "")
            .map_err(b_err)?;
        emit_print_ref_result(lowerer, &check.ret, r_only_res)?;
        let g_nl2 = lowerer
            .builder
            .build_global_string_ptr("\n", "ref.nl2")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_call(lowerer.printf, &[g_nl2.as_pointer_value().into()], "")
            .map_err(b_err)?;
        emit_drop_ref_result(lowerer, &check.ret, r_only_res)?;
        lowerer
            .builder
            .build_call(lowerer.flush_before_trap, &[], "")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_return(Some(&i32_t.const_zero()))
            .map_err(b_err)?;

        // side == 0: run both and compare.
        lowerer.builder.position_at_end(bb_both);
        let fast_res = emit_call_ref_target(
            lowerer,
            fast_fn_val,
            fast_sret,
            &check.params,
            &check.ret,
            vals,
        )?;
        let ref_res = emit_call_ref_target(
            lowerer,
            ref_fn_val,
            ref_sret,
            &check.params,
            &check.ret,
            vals,
        )?;
        let eq = emit_compare_ref_results(lowerer, &check.ret, check.tol, fast_res, ref_res)?;

        let bb_ok = ctx.append_basic_block(fn_val, &format!("c{ci}.ok"));
        let bb_mismatch = ctx.append_basic_block(fn_val, &format!("c{ci}.mis"));
        lowerer
            .builder
            .build_conditional_branch(eq, bb_ok, bb_mismatch)
            .map_err(b_err)?;

        lowerer.builder.position_at_end(bb_ok);
        emit_drop_ref_result(lowerer, &check.ret, fast_res)?;
        emit_drop_ref_result(lowerer, &check.ret, ref_res)?;
        lowerer
            .builder
            .build_return(Some(&i32_t.const_zero()))
            .map_err(b_err)?;

        lowerer.builder.position_at_end(bb_mismatch);
        let header = format!(
            "FAIL @reference: {} vs {}\n  inputs: {}\n  {}: ",
            check.fast_name, check.ref_name, inputs_str, check.fast_name
        );
        let g_hdr = lowerer
            .builder
            .build_global_string_ptr(&header, "ref.mis.h")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_call(lowerer.printf, &[g_hdr.as_pointer_value().into()], "")
            .map_err(b_err)?;
        emit_print_ref_result(lowerer, &check.ret, fast_res)?;
        let mid = format!("\n  {}: ", check.ref_name);
        let g_mid = lowerer
            .builder
            .build_global_string_ptr(&mid, "ref.mis.m")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_call(lowerer.printf, &[g_mid.as_pointer_value().into()], "")
            .map_err(b_err)?;
        emit_print_ref_result(lowerer, &check.ret, ref_res)?;
        let g_end = lowerer
            .builder
            .build_global_string_ptr("\n", "ref.mis.e")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_call(lowerer.printf, &[g_end.as_pointer_value().into()], "")
            .map_err(b_err)?;
        emit_drop_ref_result(lowerer, &check.ret, fast_res)?;
        emit_drop_ref_result(lowerer, &check.ret, ref_res)?;
        lowerer
            .builder
            .build_call(lowerer.flush_before_trap, &[], "")
            .map_err(b_err)?;
        lowerer
            .builder
            .build_return(Some(&i32_t.const_int(2, false)))
            .map_err(b_err)?;
    }

    Ok(fn_val)
}

#[derive(Clone, Copy)]
enum RefResult<'ctx> {
    Scalar(BasicValueEnum<'ctx>),
    ListSlot(PointerValue<'ctx>),
}

fn emit_scalar_const<'ctx>(
    ctx: &'ctx Context,
    b: &Builder<'ctx>,
    ty: &Ty,
    val: &MirRefVal,
) -> Result<BasicValueEnum<'ctx>, CodegenError> {
    let v: BasicValueEnum<'ctx> = match (ty, val) {
        (Ty::I8, MirRefVal::Int(n)) => ctx.i8_type().const_int(*n as u8 as u64, false).into(),
        (Ty::I16, MirRefVal::Int(n)) => ctx.i16_type().const_int(*n as u16 as u64, false).into(),
        (Ty::I32, MirRefVal::Int(n)) => ctx.i32_type().const_int(*n as u32 as u64, false).into(),
        (Ty::I64 | Ty::Isize, MirRefVal::Int(n)) => ctx.i64_type().const_int(*n as u64, false).into(),
        (Ty::I128, MirRefVal::Int(n)) => {
            let bits = *n as u128;
            ctx.i128_type()
                .const_int_arbitrary_precision(&[bits as u64, (bits >> 64) as u64])
                .into()
        }
        (Ty::U8, MirRefVal::UInt(u)) => ctx.i8_type().const_int(*u as u64, false).into(),
        (Ty::U16, MirRefVal::UInt(u)) => ctx.i16_type().const_int(*u as u64, false).into(),
        (Ty::U32, MirRefVal::UInt(u)) => ctx.i32_type().const_int(*u as u64, false).into(),
        (Ty::U64 | Ty::Usize, MirRefVal::UInt(u)) => ctx.i64_type().const_int(*u as u64, false).into(),
        (Ty::U128, MirRefVal::UInt(u)) => ctx
            .i128_type()
            .const_int_arbitrary_precision(&[*u as u64, (*u >> 64) as u64])
            .into(),
        (Ty::F32, MirRefVal::F32Bits(bits)) => {
            let iv = ctx.i32_type().const_int(*bits as u64, false);
            b.build_bit_cast(iv, ctx.f32_type(), "ref.f32").map_err(b_err)?
        }
        (Ty::F64, MirRefVal::F64Bits(bits)) => {
            let iv = ctx.i64_type().const_int(*bits, false);
            b.build_bit_cast(iv, ctx.f64_type(), "ref.f64").map_err(b_err)?
        }
        _ => unreachable!("mismatched scalar constant type in @reference"),
    };
    Ok(v)
}

fn emit_seq_buffer<'a, 'ctx>(
    lowerer: &mut Lowerer<'a, 'ctx>,
    elem: &Ty,
    elems: &[MirRefVal],
    heap_alloc: bool,
) -> Result<(PointerValue<'ctx>, IntValue<'ctx>), CodegenError> {
    let ctx = lowerer.ctx;
    let i64_t = ctx.i64_type();
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    let len_v = i64_t.const_int(elems.len() as u64, false);
    if elems.is_empty() {
        return Ok((ptr_t.const_null(), len_v));
    }
    let elem_ty = lowerer.lower_ty(elem);
    let buf_ptr = if heap_alloc {
        let elem_size = elem_ty.size_of().unwrap();
        let total_bytes = lowerer
            .builder
            .build_int_mul(elem_size, len_v, "ref.bytes")
            .map_err(b_err)?;
        // A `List` frees it.
        let align_v = super::runtime::elems_align(lowerer.builder, total_bytes, i64_t.const_int(16, false))?;
        lowerer
            .builder
            .build_call(lowerer.alloc_fns.alloc, &[total_bytes.into(), align_v.into(), lowerer.stop_place()?.into()], "ref.buf")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value()
    } else {
        let arr_ty = elem_ty.array_type(elems.len() as u32);
        lowerer.builder.build_alloca(arr_ty, "ref.arr").map_err(b_err)?
    };
    for (i, ev) in elems.iter().enumerate() {
        let cv = emit_scalar_const(ctx, lowerer.builder, elem, ev)?;
        let idx = i64_t.const_int(i as u64, false);
        let ep = unsafe {
            lowerer
                .builder
                .build_in_bounds_gep(elem_ty, buf_ptr, &[idx], "ref.ep")
                .map_err(b_err)?
        };
        lowerer.builder.build_store(ep, cv).map_err(b_err)?;
    }
    Ok((buf_ptr, len_v))
}

fn emit_call_ref_target<'a, 'ctx>(
    lowerer: &mut Lowerer<'a, 'ctx>,
    target_fn: FunctionValue<'ctx>,
    has_sret: bool,
    params: &[(ParamConv, MirRefTy)],
    ret: &MirRefTy,
    vals: &[MirRefVal],
) -> Result<RefResult<'ctx>, CodegenError> {
    let ctx = lowerer.ctx;
    let mut call_args: Vec<BasicMetadataValueEnum<'ctx>> =
        Vec::with_capacity(params.len() + usize::from(has_sret));

    let sret_slot = if has_sret {
        let MirRefTy::List { struct_id, .. } = ret else {
            unreachable!("only List returns use sret in @reference");
        };
        let slot = lowerer
            .builder
            .build_alloca(lowerer.struct_types[*struct_id], "ref.sret")
            .map_err(b_err)?;
        call_args.push(slot.into());
        Some(slot)
    } else {
        None
    };

    for ((conv, rty), val) in params.iter().zip(vals.iter()) {
        match rty {
            MirRefTy::Scalar(ty) => {
                call_args.push(emit_scalar_const(ctx, lowerer.builder, ty, val)?.into());
            }
            MirRefTy::Slice { elem } => {
                let MirRefVal::Seq(elems) = val else {
                    unreachable!();
                };
                let (buf_ptr, len_v) = emit_seq_buffer(lowerer, elem, elems, false)?;
                let slice_ty = lowerer.lower_ty(&Ty::Slice(Box::new(elem.clone()))).into_struct_type();
                let mut sv = slice_ty.get_undef();
                sv = lowerer
                    .builder
                    .build_insert_value(sv, buf_ptr, 0, "sl.p")
                    .map_err(b_err)?
                    .into_struct_value();
                sv = lowerer
                    .builder
                    .build_insert_value(sv, len_v, 1, "sl.l")
                    .map_err(b_err)?
                    .into_struct_value();
                call_args.push(sv.into());
            }
            MirRefTy::List { elem, struct_id } => {
                let MirRefVal::Seq(elems) = val else {
                    unreachable!();
                };
                let heap_alloc = *conv == ParamConv::Sink;
                let (buf_ptr, len_v) = emit_seq_buffer(lowerer, elem, elems, heap_alloc)?;
                let sty = lowerer.struct_types[*struct_id];
                let slot = lowerer.builder.build_alloca(sty, "ref.list").map_err(b_err)?;
                let p_fi = lowerer.struct_field_indices[*struct_id][0];
                let l_fi = lowerer.struct_field_indices[*struct_id][1];
                let c_fi = lowerer.struct_field_indices[*struct_id][2];
                let p_ptr = lowerer
                    .builder
                    .build_struct_gep(sty, slot, p_fi, "l.p")
                    .map_err(b_err)?;
                let l_ptr = lowerer
                    .builder
                    .build_struct_gep(sty, slot, l_fi, "l.l")
                    .map_err(b_err)?;
                let c_ptr = lowerer
                    .builder
                    .build_struct_gep(sty, slot, c_fi, "l.c")
                    .map_err(b_err)?;
                lowerer.builder.build_store(p_ptr, buf_ptr).map_err(b_err)?;
                lowerer.builder.build_store(l_ptr, len_v).map_err(b_err)?;
                lowerer.builder.build_store(c_ptr, len_v).map_err(b_err)?;
                call_args.push(slot.into());
            }
        }
    }

    let call = lowerer
        .builder
        .build_call(target_fn, &call_args, "ref.call")
        .map_err(b_err)?;

    if let Some(slot) = sret_slot {
        return Ok(RefResult::ListSlot(slot));
    }
    let bv = call.try_as_basic_value().basic().unwrap();
    match ret {
        MirRefTy::Scalar(_) => Ok(RefResult::Scalar(bv)),
        MirRefTy::List { struct_id, .. } => {
            let slot = lowerer
                .builder
                .build_alloca(lowerer.struct_types[*struct_id], "ref.retl")
                .map_err(b_err)?;
            lowerer.builder.build_store(slot, bv).map_err(b_err)?;
            Ok(RefResult::ListSlot(slot))
        }
        MirRefTy::Slice { .. } => unreachable!(),
    }
}

fn emit_drop_ref_result<'a, 'ctx>(
    lowerer: &mut Lowerer<'a, 'ctx>,
    ret: &MirRefTy,
    res: RefResult<'ctx>,
) -> Result<(), CodegenError> {
    if let (MirRefTy::List { struct_id, .. }, RefResult::ListSlot(slot)) = (ret, res) {
        lowerer.emit_drop_in_place(slot, &Ty::Struct(*struct_id))?;
    }
    Ok(())
}

fn emit_compare_scalars<'ctx>(
    ctx: &'ctx Context,
    b: &Builder<'ctx>,
    ty: &Ty,
    tol: Option<f64>,
    a: BasicValueEnum<'ctx>,
    bv: BasicValueEnum<'ctx>,
) -> Result<IntValue<'ctx>, CodegenError> {
    if ty.is_int() {
        return b
            .build_int_compare(
                IntPredicate::EQ,
                a.into_int_value(),
                bv.into_int_value(),
                "ref.ieq",
            )
            .map_err(b_err);
    }
    let af: FloatValue<'ctx> = a.into_float_value();
    let bf: FloatValue<'ctx> = bv.into_float_value();
    let a_nan = b.build_float_compare(FloatPredicate::UNO, af, af, "a.nan").map_err(b_err)?;
    let b_nan = b.build_float_compare(FloatPredicate::UNO, bf, bf, "b.nan").map_err(b_err)?;
    let both_nan = b.build_and(a_nan, b_nan, "both.nan").map_err(b_err)?;

    if let Some(tol_f64) = tol {
        let same_exact = b.build_float_compare(FloatPredicate::OEQ, af, bf, "f.oeq").map_err(b_err)?;
        let diff = b.build_float_sub(af, bf, "f.diff").map_err(b_err)?;
        let neg_diff = b.build_float_neg(diff, "f.ndiff").map_err(b_err)?;
        let zero = af.get_type().const_zero();
        let is_neg = b.build_float_compare(FloatPredicate::OLT, diff, zero, "f.neg").map_err(b_err)?;
        let abs_diff = b
            .build_select(is_neg, neg_diff, diff, "f.abs")
            .map_err(b_err)?
            .into_float_value();
        let tol_v = if *ty == Ty::F32 {
            ctx.f32_type().const_float(tol_f64)
        } else {
            ctx.f64_type().const_float(tol_f64)
        };
        let within = b
            .build_float_compare(FloatPredicate::OLE, abs_diff, tol_v, "f.tol")
            .map_err(b_err)?;
        let eq_or_tol = b.build_or(same_exact, within, "f.ok1").map_err(b_err)?;
        b.build_or(both_nan, eq_or_tol, "f.ok").map_err(b_err)
    } else {
        let int_t = if *ty == Ty::F32 {
            ctx.i32_type()
        } else {
            ctx.i64_type()
        };
        let ab = b.build_bit_cast(af, int_t, "a.bits").map_err(b_err)?.into_int_value();
        let bb = b.build_bit_cast(bf, int_t, "b.bits").map_err(b_err)?.into_int_value();
        let bit_eq = b.build_int_compare(IntPredicate::EQ, ab, bb, "f.beq").map_err(b_err)?;
        b.build_or(both_nan, bit_eq, "f.eq").map_err(b_err)
    }
}

fn emit_compare_ref_results<'a, 'ctx>(
    lowerer: &mut Lowerer<'a, 'ctx>,
    ret: &MirRefTy,
    tol: Option<f64>,
    a: RefResult<'ctx>,
    b_res: RefResult<'ctx>,
) -> Result<IntValue<'ctx>, CodegenError> {
    match (ret, a, b_res) {
        (MirRefTy::Scalar(ty), RefResult::Scalar(av), RefResult::Scalar(bv)) => {
            emit_compare_scalars(lowerer.ctx, lowerer.builder, ty, tol, av, bv)
        }
        (
            MirRefTy::List { elem, struct_id },
            RefResult::ListSlot(ap),
            RefResult::ListSlot(bp),
        ) => {
            let ctx = lowerer.ctx;
            let b = lowerer.builder;
            let i64_t = ctx.i64_type();
            let bool_t = ctx.bool_type();
            let ptr_t = ctx.ptr_type(AddressSpace::default());
            let sty = lowerer.struct_types[*struct_id];
            let p_fi = lowerer.struct_field_indices[*struct_id][0];
            let l_fi = lowerer.struct_field_indices[*struct_id][1];

            let a_len = b
                .build_load(
                    i64_t,
                    b.build_struct_gep(sty, ap, l_fi, "al.p").map_err(b_err)?,
                    "a.len",
                )
                .map_err(b_err)?
                .into_int_value();
            let b_len = b
                .build_load(
                    i64_t,
                    b.build_struct_gep(sty, bp, l_fi, "bl.p").map_err(b_err)?,
                    "b.len",
                )
                .map_err(b_err)?
                .into_int_value();
            let a_data = b
                .build_load(
                    ptr_t,
                    b.build_struct_gep(sty, ap, p_fi, "ad.p").map_err(b_err)?,
                    "a.ptr",
                )
                .map_err(b_err)?
                .into_pointer_value();
            let b_data = b
                .build_load(
                    ptr_t,
                    b.build_struct_gep(sty, bp, p_fi, "bd.p").map_err(b_err)?,
                    "b.ptr",
                )
                .map_err(b_err)?
                .into_pointer_value();

            let fn_val = b.get_insert_block().unwrap().get_parent().unwrap();
            let res_ptr = b.build_alloca(bool_t, "leq.res").map_err(b_err)?;
            let idx_ptr = b.build_alloca(i64_t, "leq.i").map_err(b_err)?;
            b.build_store(res_ptr, bool_t.const_zero()).map_err(b_err)?;
            b.build_store(idx_ptr, i64_t.const_zero()).map_err(b_err)?;

            let len_eq = b
                .build_int_compare(IntPredicate::EQ, a_len, b_len, "len.eq")
                .map_err(b_err)?;
            let loop_hdr = ctx.append_basic_block(fn_val, "leq.hdr");
            let loop_body = ctx.append_basic_block(fn_val, "leq.body");
            let loop_ok = ctx.append_basic_block(fn_val, "leq.ok");
            let done = ctx.append_basic_block(fn_val, "leq.done");
            b.build_conditional_branch(len_eq, loop_hdr, done).map_err(b_err)?;

            b.position_at_end(loop_hdr);
            let i = b.build_load(i64_t, idx_ptr, "i").map_err(b_err)?.into_int_value();
            let more = b.build_int_compare(IntPredicate::ULT, i, a_len, "i.lt").map_err(b_err)?;
            b.build_conditional_branch(more, loop_body, loop_ok).map_err(b_err)?;

            b.position_at_end(loop_body);
            let elem_ty = lowerer.lower_ty(elem);
            let a_ep = unsafe {
                b.build_in_bounds_gep(elem_ty, a_data, &[i], "ae").map_err(b_err)?
            };
            let b_ep = unsafe {
                b.build_in_bounds_gep(elem_ty, b_data, &[i], "be").map_err(b_err)?
            };
            let av = b.build_load(elem_ty, a_ep, "av").map_err(b_err)?;
            let bv = b.build_load(elem_ty, b_ep, "bv").map_err(b_err)?;
            let e_eq = emit_compare_scalars(ctx, b, elem, tol, av, bv)?;
            let next = b.build_int_add(i, i64_t.const_int(1, false), "i.n").map_err(b_err)?;
            b.build_store(idx_ptr, next).map_err(b_err)?;
            b.build_conditional_branch(e_eq, loop_hdr, done).map_err(b_err)?;

            b.position_at_end(loop_ok);
            b.build_store(res_ptr, bool_t.const_all_ones()).map_err(b_err)?;
            b.build_unconditional_branch(done).map_err(b_err)?;

            b.position_at_end(done);
            Ok(b.build_load(bool_t, res_ptr, "leq.v").map_err(b_err)?.into_int_value())
        }
        _ => unreachable!(),
    }
}

fn emit_print_scalar<'a, 'ctx>(
    lowerer: &mut Lowerer<'a, 'ctx>,
    ty: &Ty,
    val: BasicValueEnum<'ctx>,
) -> Result<(), CodegenError> {
    let ctx = lowerer.ctx;
    let b = lowerer.builder;
    let i64_t = ctx.i64_type();
    if ty.is_signed_int() {
        let v64 = if *ty == Ty::I128 {
            b.build_int_truncate(val.into_int_value(), i64_t, "p.tr").map_err(b_err)?
        } else {
            b.build_int_s_extend_or_bit_cast(val.into_int_value(), i64_t, "p.sx")
                .map_err(b_err)?
        };
        let fmt = b.build_global_string_ptr("%lld", "fmt.i").map_err(b_err)?;
        b.build_call(lowerer.printf, &[fmt.as_pointer_value().into(), v64.into()], "")
            .map_err(b_err)?;
    } else if ty.is_unsigned_int() {
        let v64 = if *ty == Ty::U128 {
            b.build_int_truncate(val.into_int_value(), i64_t, "p.utr").map_err(b_err)?
        } else {
            b.build_int_z_extend_or_bit_cast(val.into_int_value(), i64_t, "p.zx")
                .map_err(b_err)?
        };
        let fmt = b.build_global_string_ptr("%llu", "fmt.u").map_err(b_err)?;
        b.build_call(lowerer.printf, &[fmt.as_pointer_value().into(), v64.into()], "")
            .map_err(b_err)?;
    } else {
        let f64_v = if *ty == Ty::F32 {
            b.build_float_ext(val.into_float_value(), ctx.f64_type(), "p.fx")
                .map_err(b_err)?
        } else {
            val.into_float_value()
        };
        let fmt = b.build_global_string_ptr("%.17g", "fmt.f").map_err(b_err)?;
        b.build_call(lowerer.printf, &[fmt.as_pointer_value().into(), f64_v.into()], "")
            .map_err(b_err)?;
    }
    Ok(())
}

fn emit_print_ref_result<'a, 'ctx>(
    lowerer: &mut Lowerer<'a, 'ctx>,
    ret: &MirRefTy,
    res: RefResult<'ctx>,
) -> Result<(), CodegenError> {
    match (ret, res) {
        (MirRefTy::Scalar(ty), RefResult::Scalar(v)) => emit_print_scalar(lowerer, ty, v),
        (MirRefTy::List { elem, struct_id }, RefResult::ListSlot(slot)) => {
            let ctx = lowerer.ctx;
            let b = lowerer.builder;
            let i64_t = ctx.i64_type();
            let ptr_t = ctx.ptr_type(AddressSpace::default());
            let sty = lowerer.struct_types[*struct_id];
            let p_fi = lowerer.struct_field_indices[*struct_id][0];
            let l_fi = lowerer.struct_field_indices[*struct_id][1];

            let len = b
                .build_load(
                    i64_t,
                    b.build_struct_gep(sty, slot, l_fi, "pl.l").map_err(b_err)?,
                    "pl.len",
                )
                .map_err(b_err)?
                .into_int_value();
            let data = b
                .build_load(
                    ptr_t,
                    b.build_struct_gep(sty, slot, p_fi, "pl.p").map_err(b_err)?,
                    "pl.ptr",
                )
                .map_err(b_err)?
                .into_pointer_value();

            let lb = b.build_global_string_ptr("[", "pl.lb").map_err(b_err)?;
            b.build_call(lowerer.printf, &[lb.as_pointer_value().into()], "")
                .map_err(b_err)?;

            let fn_val = b.get_insert_block().unwrap().get_parent().unwrap();
            let idx_ptr = b.build_alloca(i64_t, "pl.i").map_err(b_err)?;
            b.build_store(idx_ptr, i64_t.const_zero()).map_err(b_err)?;

            let hdr = ctx.append_basic_block(fn_val, "pl.hdr");
            let body = ctx.append_basic_block(fn_val, "pl.body");
            let comma = ctx.append_basic_block(fn_val, "pl.comma");
            let elem_bb = ctx.append_basic_block(fn_val, "pl.elem");
            let done = ctx.append_basic_block(fn_val, "pl.done");
            b.build_unconditional_branch(hdr).map_err(b_err)?;

            b.position_at_end(hdr);
            let i = b.build_load(i64_t, idx_ptr, "pi").map_err(b_err)?.into_int_value();
            let more = b.build_int_compare(IntPredicate::ULT, i, len, "pi.lt").map_err(b_err)?;
            b.build_conditional_branch(more, body, done).map_err(b_err)?;

            b.position_at_end(body);
            let gt0 = b
                .build_int_compare(IntPredicate::UGT, i, i64_t.const_zero(), "pi.gt0")
                .map_err(b_err)?;
            b.build_conditional_branch(gt0, comma, elem_bb).map_err(b_err)?;

            b.position_at_end(comma);
            let sep = b.build_global_string_ptr(", ", "pl.sep").map_err(b_err)?;
            b.build_call(lowerer.printf, &[sep.as_pointer_value().into()], "")
                .map_err(b_err)?;
            b.build_unconditional_branch(elem_bb).map_err(b_err)?;

            b.position_at_end(elem_bb);
            let elem_ty = lowerer.lower_ty(elem);
            let ep = unsafe { b.build_in_bounds_gep(elem_ty, data, &[i], "pe").map_err(b_err)? };
            let ev = b.build_load(elem_ty, ep, "pev").map_err(b_err)?;
            emit_print_scalar(lowerer, elem, ev)?;
            let next = b.build_int_add(i, i64_t.const_int(1, false), "pi.n").map_err(b_err)?;
            b.build_store(idx_ptr, next).map_err(b_err)?;
            b.build_unconditional_branch(hdr).map_err(b_err)?;

            b.position_at_end(done);
            let rb = b.build_global_string_ptr("]", "pl.rb").map_err(b_err)?;
            b.build_call(lowerer.printf, &[rb.as_pointer_value().into()], "")
                .map_err(b_err)?;
            Ok(())
        }
        _ => unreachable!(),
    }
}

/// Helper: emits `strcmp` and `atoi` dispatch at the top of `main(argc, argv)` in `test_mode`
/// for `--__ks-ref-all <check_idx>` and `--__ks-ref-case <check_idx> <case_idx> <side>`.
pub(super) fn emit_ref_cli_dispatch<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    argc: IntValue<'ctx>,
    argv: PointerValue<'ctx>,
    runners: &[(FunctionValue<'ctx>, FunctionValue<'ctx>)],
) -> Result<(), CodegenError> {
    if runners.is_empty() {
        return Ok(());
    }
    let i32_t = ctx.i32_type();
    let i64_t = ctx.i64_type();
    let ptr_t = ctx.ptr_type(AddressSpace::default());

    let strcmp = module.get_function("strcmp").unwrap_or_else(|| {
        module.add_function(
            "strcmp",
            i32_t.fn_type(&[ptr_t.into(), ptr_t.into()], false),
            None,
        )
    });
    let atoi = module.get_function("atoi").unwrap_or_else(|| {
        module.add_function("atoi", i32_t.fn_type(&[ptr_t.into()], false), None)
    });

    let fn_val = builder.get_insert_block().unwrap().get_parent().unwrap();
    let check_all_bb = ctx.append_basic_block(fn_val, "ref.cli.all_chk");
    let run_all_bb = ctx.append_basic_block(fn_val, "ref.cli.all");
    let check_case_bb = ctx.append_basic_block(fn_val, "ref.cli.case_chk");
    let run_case_bb = ctx.append_basic_block(fn_val, "ref.cli.case");
    let normal_bb = ctx.append_basic_block(fn_val, "ref.cli.normal");

    let has_3 = builder
        .build_int_compare(IntPredicate::SGE, argc, i32_t.const_int(3, false), "argc.ge3")
        .map_err(b_err)?;
    builder
        .build_conditional_branch(has_3, check_all_bb, normal_bb)
        .map_err(b_err)?;

    // Check `--__ks-ref-all <check_idx>`
    builder.position_at_end(check_all_bb);
    let arg1_ptr = unsafe {
        builder
            .build_in_bounds_gep(ptr_t, argv, &[i64_t.const_int(1, false)], "argv1.p")
            .map_err(b_err)?
    };
    let arg1 = builder
        .build_load(ptr_t, arg1_ptr, "argv1")
        .map_err(b_err)?
        .into_pointer_value();
    let s_all = builder
        .build_global_string_ptr("--__ks-ref-all", "s.ref.all")
        .map_err(b_err)?;
    let cmp_all = builder
        .build_call(strcmp, &[arg1.into(), s_all.as_pointer_value().into()], "cmp.all")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_int_value();
    let is_all = builder
        .build_int_compare(IntPredicate::EQ, cmp_all, i32_t.const_zero(), "is.all")
        .map_err(b_err)?;
    builder
        .build_conditional_branch(is_all, run_all_bb, check_case_bb)
        .map_err(b_err)?;

    builder.position_at_end(run_all_bb);
    let arg2_ptr = unsafe {
        builder
            .build_in_bounds_gep(ptr_t, argv, &[i64_t.const_int(2, false)], "argv2.p")
            .map_err(b_err)?
    };
    let arg2 = builder
        .build_load(ptr_t, arg2_ptr, "argv2")
        .map_err(b_err)?
        .into_pointer_value();
    let idx_all = builder
        .build_call(atoi, &[arg2.into()], "idx.all")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_int_value();
    let def_all = ctx.append_basic_block(fn_val, "ref.all.def");
    let mut all_cases = Vec::with_capacity(runners.len());
    let mut all_bbs = Vec::with_capacity(runners.len());
    for (i, _) in runners.iter().enumerate() {
        let bb = ctx.append_basic_block(fn_val, &format!("ref.all.{i}"));
        all_cases.push((i32_t.const_int(i as u64, false), bb));
        all_bbs.push(bb);
    }
    builder
        .build_switch(idx_all, def_all, &all_cases)
        .map_err(b_err)?;
    for (i, bb) in all_bbs.into_iter().enumerate() {
        builder.position_at_end(bb);
        let rc = builder
            .build_call(runners[i].1, &[], "rc")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_int_value();
        builder.build_return(Some(&rc)).map_err(b_err)?;
    }
    builder.position_at_end(def_all);
    builder
        .build_return(Some(&i32_t.const_int(1, false)))
        .map_err(b_err)?;

    // Check `--__ks-ref-case <check_idx> <case_idx> <side>`
    builder.position_at_end(check_case_bb);
    let has_5 = builder
        .build_int_compare(IntPredicate::SGE, argc, i32_t.const_int(5, false), "argc.ge5")
        .map_err(b_err)?;
    let s_case = builder
        .build_global_string_ptr("--__ks-ref-case", "s.ref.case")
        .map_err(b_err)?;
    let cmp_case = builder
        .build_call(strcmp, &[arg1.into(), s_case.as_pointer_value().into()], "cmp.case")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_int_value();
    let is_case_str = builder
        .build_int_compare(IntPredicate::EQ, cmp_case, i32_t.const_zero(), "is.case")
        .map_err(b_err)?;
    let is_case = builder
        .build_and(has_5, is_case_str, "is.case5")
        .map_err(b_err)?;
    builder
        .build_conditional_branch(is_case, run_case_bb, normal_bb)
        .map_err(b_err)?;

    builder.position_at_end(run_case_bb);
    let load_argv_int = |idx: u64| -> Result<IntValue<'ctx>, CodegenError> {
        let p = unsafe {
            builder
                .build_in_bounds_gep(ptr_t, argv, &[i64_t.const_int(idx, false)], "av.p")
                .map_err(b_err)?
        };
        let s = builder
            .build_load(ptr_t, p, "av.s")
            .map_err(b_err)?
            .into_pointer_value();
        Ok(builder
            .build_call(atoi, &[s.into()], "av.i")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_int_value())
    };
    let c_idx = load_argv_int(2)?;
    let k_idx = load_argv_int(3)?;
    let side_v = load_argv_int(4)?;

    let def_case = ctx.append_basic_block(fn_val, "ref.case.def");
    let mut c_cases = Vec::with_capacity(runners.len());
    let mut c_bbs = Vec::with_capacity(runners.len());
    for (i, _) in runners.iter().enumerate() {
        let bb = ctx.append_basic_block(fn_val, &format!("ref.case.{i}"));
        c_cases.push((i32_t.const_int(i as u64, false), bb));
        c_bbs.push(bb);
    }
    builder
        .build_switch(c_idx, def_case, &c_cases)
        .map_err(b_err)?;
    for (i, bb) in c_bbs.into_iter().enumerate() {
        builder.position_at_end(bb);
        let rc = builder
            .build_call(runners[i].0, &[k_idx.into(), side_v.into()], "rc")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_int_value();
        builder.build_return(Some(&rc)).map_err(b_err)?;
    }
    builder.position_at_end(def_case);
    builder
        .build_return(Some(&i32_t.const_int(1, false)))
        .map_err(b_err)?;

    builder.position_at_end(normal_bb);
    Ok(())
}
