use inkwell::values::{BasicValueEnum, IntValue};
use inkwell::{FloatPredicate, IntPredicate};

use ks_mir::{CastKind, Ty};

use crate::CodegenError;

use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {

    pub(in crate::lower) fn emit_cast_value(
        &mut self,
        v: BasicValueEnum<'ctx>,
        from: &Ty,
        to: &Ty,
        kind: CastKind,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        if from == to {
            return Ok(v);
        }
        // Int/Char -> Float
        if (from.is_int() || *from == Ty::Char) && to.is_float() {
            let ft = self.lower_ty(to).into_float_type();
            return if from.is_signed_int() {
                Ok(self
                    .builder
                    .build_signed_int_to_float(v.into_int_value(), ft, "sitofp")
                    .map_err(b_err)?
                    .into())
            } else {
                Ok(self
                    .builder
                    .build_unsigned_int_to_float(v.into_int_value(), ft, "uitofp")
                    .map_err(b_err)?
                    .into())
            };
        }
        // Float -> Float
        if from.is_float() && to.is_float() {
            let ft = self.lower_ty(to).into_float_type();
            return if *from == Ty::F32 && *to == Ty::F64 {
                Ok(self
                    .builder
                    .build_float_ext(v.into_float_value(), ft, "fpext")
                    .map_err(b_err)?
                    .into())
            } else {
                Ok(self
                    .builder
                    .build_float_trunc(v.into_float_value(), ft, "fptrunc")
                    .map_err(b_err)?
                    .into())
            };
        }
        // Float -> Int/Char. A plain `fptosi` is undefined for what does not fit: only `CastKind::Normal`,
        // behind the check of `try_to_T`, may use it. The others stop at the limits, and NaN is 0.
        if from.is_float() && (to.is_int() || *to == Ty::Char) {
            let fv = v.into_float_value();
            let it = self.lower_ty(to).into_int_type();
            if kind != CastKind::Normal {
                let ft = fv.get_type();
                let f_suffix = if *from == Ty::F32 { "f32" } else { "f64" };
                let i_bits = to.int_bits().unwrap_or(32);
                let op = if to.is_signed_int() { "fptosi" } else { "fptoui" };
                let intr_name = format!("llvm.{op}.sat.i{i_bits}.{f_suffix}");
                let intr = self.module.get_function(&intr_name).unwrap_or_else(|| {
                    self.module
                        .add_function(&intr_name, it.fn_type(&[ft.into()], false), None)
                });
                let res = self
                    .builder
                    .build_call(intr, &[fv.into()], "fp2i.sat")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                return Ok(res);
            }
            return if to.is_signed_int() {
                Ok(self
                    .builder
                    .build_float_to_signed_int(fv, it, "fptosi")
                    .map_err(b_err)?
                    .into())
            } else {
                Ok(self
                    .builder
                    .build_float_to_unsigned_int(fv, it, "fptoui")
                    .map_err(b_err)?
                    .into())
            };
        }
        // Int/Char -> Int/Char
        if let (Some(fb), Some(tb)) = (from.int_bits(), to.int_bits()) {
            let iv = v.into_int_value();
            let dst_t = self.lower_ty(to).into_int_type();
            if tb < fb {
                return Ok(self
                    .builder
                    .build_int_truncate(iv, dst_t, "trunc")
                    .map_err(b_err)?
                    .into());
            } else if tb > fb {
                return if from.is_signed_int() {
                    Ok(self
                        .builder
                        .build_int_s_extend(iv, dst_t, "sext")
                        .map_err(b_err)?
                        .into())
                } else {
                    Ok(self
                        .builder
                        .build_int_z_extend(iv, dst_t, "zext")
                        .map_err(b_err)?
                        .into())
                };
            }
            return Ok(v);
        }
        Ok(v)
    }


    /// `try_to_T`: `None` if the value does not fit. `eval_try_cast` of `ks_sema` is the same at compile time.
    pub(in crate::lower) fn emit_try_cast_value(
        &mut self,
        v: BasicValueEnum<'ctx>,
        from_ty: &Ty,
        to: &Ty,
        option_enum_id: usize,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let from_whole = from_ty.is_int() || *from_ty == Ty::Char;
        let always_fits = from_ty == to
            || from_whole && (*to == Ty::F64 || *to == Ty::F32 && *from_ty != Ty::U128)
            || *from_ty == Ty::F32 && *to == Ty::F64;
        let in_range: IntValue<'ctx> = if always_fits {
            self.ctx.bool_type().const_int(1, false)
        } else if from_whole && (to.is_int() || *to == Ty::Char) {
            let i128_t = self.ctx.i128_type();
            let iv = v.into_int_value();
            let wide = if from_ty.int_bits().unwrap() < 128 {
                if from_ty.is_signed_int() {
                    self.builder.build_int_s_extend(iv, i128_t, "w_sext").map_err(b_err)?
                } else {
                    self.builder.build_int_z_extend(iv, i128_t, "w_zext").map_err(b_err)?
                }
            } else {
                iv
            };
            if *to == Ty::Char {
                let ge0 = if from_ty.is_signed_int() {
                    self.builder
                        .build_int_compare(IntPredicate::SGE, wide, i128_t.const_zero(), "ge0")
                        .map_err(b_err)?
                } else {
                    self.ctx.bool_type().const_int(1, false)
                };
                let le_max = self
                    .builder
                    .build_int_compare(
                        IntPredicate::ULE,
                        wide,
                        i128_t.const_int(0x10FFFF, false),
                        "le_char",
                    )
                    .map_err(b_err)?;
                let lo_sur = self
                    .builder
                    .build_int_compare(
                        IntPredicate::ULT,
                        wide,
                        i128_t.const_int(0xD800, false),
                        "lt_sur",
                    )
                    .map_err(b_err)?;
                let hi_sur = self
                    .builder
                    .build_int_compare(
                        IntPredicate::UGT,
                        wide,
                        i128_t.const_int(0xDFFF, false),
                        "gt_sur",
                    )
                    .map_err(b_err)?;
                let not_sur = self.builder.build_or(lo_sur, hi_sur, "not_sur").map_err(b_err)?;
                let a = self.builder.build_and(ge0, le_max, "c1").map_err(b_err)?;
                self.builder.build_and(a, not_sur, "c_ok").map_err(b_err)?
            } else if *to == Ty::U128 {
                if from_ty.is_signed_int() {
                    self.builder
                        .build_int_compare(IntPredicate::SGE, wide, i128_t.const_zero(), "ge0")
                        .map_err(b_err)?
                } else {
                    self.ctx.bool_type().const_int(1, false)
                }
            } else {
                let (min_i, max_i) = int_bounds_i128(to);
                let min_c = i128_const(self.ctx, min_i);
                let max_c = i128_const(self.ctx, max_i);
                let ge_min = if from_ty.is_signed_int() {
                    self.builder
                        .build_int_compare(IntPredicate::SGE, wide, min_c, "ge_min")
                        .map_err(b_err)?
                } else {
                    self.ctx.bool_type().const_int(1, false)
                };
                let le_max = if from_ty.is_signed_int() {
                    self.builder
                        .build_int_compare(IntPredicate::SLE, wide, max_c, "le_max")
                        .map_err(b_err)?
                } else {
                    let umax = max_i as u128;
                    let umax_c = i128_t.const_int_arbitrary_precision(&[
                        umax as u64,
                        (umax >> 64) as u64,
                    ]);
                    self.builder
                        .build_int_compare(IntPredicate::ULE, wide, umax_c, "ule_max")
                        .map_err(b_err)?
                };
                self.builder.build_and(ge_min, le_max, "in_rng").map_err(b_err)?
            }
        } else if *from_ty == Ty::U128 && *to == Ty::F32 {
            // From here on the nearest `f32` is infinite.
            let end = self.ctx.i128_type().const_int_arbitrary_precision(&[0, (F32_END as u128 >> 64) as u64]);
            self.builder.build_int_compare(IntPredicate::ULT, v.into_int_value(), end, "lt_f32").map_err(b_err)?
        } else if *from_ty == Ty::F64 && *to == Ty::F32 {
            // An infinity stays one and NaN stays NaN; a number must not become infinite.
            let fv = v.into_float_value();
            let at = |f: f64| fv.get_type().const_float(f);
            let tests = [
                (FloatPredicate::ULT, F32_END, "lt_f32"),
                (FloatPredicate::UGT, -F32_END, "gt_f32"),
                (FloatPredicate::OEQ, f64::INFINITY, "inf"),
                (FloatPredicate::OEQ, f64::NEG_INFINITY, "neg_inf"),
            ];
            let mut ok = Vec::new();
            for (pred, bound, name) in tests {
                ok.push(self.builder.build_float_compare(pred, fv, at(bound), name).map_err(b_err)?);
            }
            let finite = self.builder.build_and(ok[0], ok[1], "finite").map_err(b_err)?;
            let infinite = self.builder.build_or(ok[2], ok[3], "infinite").map_err(b_err)?;
            self.builder.build_or(finite, infinite, "f_ok").map_err(b_err)?
        } else if from_ty.is_float()
            && let Some((min_f, end_f)) = to.float_range()
        {
            let fv = v.into_float_value();
            let ft = fv.get_type();
            let ord = self
                .builder
                .build_float_compare(FloatPredicate::ORD, fv, fv, "ord")
                .map_err(b_err)?;
            let ge = self
                .builder
                .build_float_compare(FloatPredicate::OGE, fv, ft.const_float(min_f), "fge")
                .map_err(b_err)?;
            let lt = self
                .builder
                .build_float_compare(FloatPredicate::OLT, fv, ft.const_float(end_f), "flt")
                .map_err(b_err)?;
            let a = self.builder.build_and(ord, ge, "fa").map_err(b_err)?;
            let fits = self.builder.build_and(a, lt, "f_ok").map_err(b_err)?;
            if *to == Ty::Char {
                let below = self.builder.build_float_compare(FloatPredicate::OLT, fv, ft.const_float(0xD800 as f64), "lt_sur");
                let above = self.builder.build_float_compare(FloatPredicate::OGE, fv, ft.const_float(0xE000 as f64), "ge_sur");
                let not_sur = self.builder.build_or(below.map_err(b_err)?, above.map_err(b_err)?, "not_sur").map_err(b_err)?;
                self.builder.build_and(fits, not_sur, "c_ok").map_err(b_err)?
            } else {
                fits
            }
        } else {
            return Err(CodegenError(format!("internal error: no range check for `try_to` from `{from_ty:?}` to `{to:?}`")));
        };

        let ety = self.enum_types[option_enum_id];
        let res_slot = self.build_entry_alloca(ety.into(), "trycast.res")?;
        let fn_val = self.current_fn();
        let ok_bb = self.ctx.append_basic_block(fn_val, "trycast.ok");
        let none_bb = self.ctx.append_basic_block(fn_val, "trycast.none");
        let merge_bb = self.ctx.append_basic_block(fn_val, "trycast.merge");

        self.builder
            .build_conditional_branch(in_range, ok_bb, none_bb)
            .map_err(b_err)?;

        // Some(casted) (variant 0)
        self.builder.position_at_end(ok_bb);
        let casted = self.emit_cast_value(v, from_ty, to, CastKind::Normal)?;
        self.store_enum_variant(option_enum_id, 0, res_slot)?;
        let fptr = self.enum_field_ptr(option_enum_id, 0, 0, res_slot)?;
        self.builder.build_store(fptr, casted).map_err(b_err)?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(b_err)?;

        // None (variant 1)
        self.builder.position_at_end(none_bb);
        self.store_enum_variant(option_enum_id, 1, res_slot)?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(merge_bb);
        let out = self
            .builder
            .build_load(ety, res_slot, "trycast.val")
            .map_err(b_err)?;
        Ok(out)
    }
}

/// 2^128 - 2^103, half a step above the largest `f32`: from here on a number rounds to infinity.
const F32_END: f64 = 340282356779733661637539395458142568448.0;

fn i128_const<'ctx>(ctx: &'ctx inkwell::context::Context, val: i128) -> IntValue<'ctx> {
    let bits = val as u128;
    ctx.i128_type()
        .const_int_arbitrary_precision(&[bits as u64, (bits >> 64) as u64])
}

fn int_bounds_i128(ty: &Ty) -> (i128, i128) {
    match ty {
        Ty::I8 => (i8::MIN as i128, i8::MAX as i128),
        Ty::I16 => (i16::MIN as i128, i16::MAX as i128),
        Ty::I32 => (i32::MIN as i128, i32::MAX as i128),
        Ty::I64 | Ty::Isize => (i64::MIN as i128, i64::MAX as i128),
        Ty::I128 => (i128::MIN, i128::MAX),
        Ty::U8 => (0, u8::MAX as i128),
        Ty::U16 => (0, u16::MAX as i128),
        Ty::U32 => (0, u32::MAX as i128),
        Ty::U64 | Ty::Usize => (0, u64::MAX as i128),
        Ty::U128 => (0, i128::MAX),
        _ => (0, 0),
    }
}
