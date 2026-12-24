use std::cmp::Ordering;

use inkwell::types::{BasicType, BasicTypeEnum, VectorType};
use inkwell::values::{AsValueRef, BasicValue, BasicValueEnum, IntValue, VectorValue};
use inkwell::{FloatPredicate, IntPredicate};
use ks_mir::{CastKind, SimdOp, Ty};
use ks_syntax::{BinOp, UnaryOp};

use crate::CodegenError;

use super::{b_err, Lowerer};

/// What an integer division divides by, so that LLVM defines it.
pub(in crate::lower) struct Divisor<'ctx> {
    pub(in crate::lower) val: BasicValueEnum<'ctx>,
    /// Where the divisor of the program is -1, for one that may be.
    pub(in crate::lower) is_minus_one: Option<BasicValueEnum<'ctx>>,
}

/// Allows `x`, a float operation, to join another one in a fused one.
fn contract(x: VectorValue<'_>) -> VectorValue<'_> {
    if let Some(i) = x.as_instruction_value() {
        unsafe {
            llvm_sys::core::LLVMSetFastMathFlags(i.as_value_ref(), llvm_sys::LLVMFastMathAllowContract);
        }
    }
    x
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(in crate::lower) fn vec_type_for(&self, ty: &Ty, w: u32) -> VectorType<'ctx> {
        match self.lower_ty(ty) {
            BasicTypeEnum::FloatType(ft) => ft.vec_type(w),
            BasicTypeEnum::IntType(it) => it.vec_type(w),
            _ => unreachable!("non-primitive SIMD element type"),
        }
    }

    pub(in crate::lower) fn splat_basic(
        &self,
        val: BasicValueEnum<'ctx>,
        w: u32,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let i32_t = self.ctx.i32_type();
        let zero = i32_t.const_zero();
        let vty = match val.get_type() {
            BasicTypeEnum::FloatType(ft) => ft.vec_type(w),
            BasicTypeEnum::IntType(it) => it.vec_type(w),
            _ => unreachable!(),
        };
        let ins = self
            .builder
            .build_insert_element(vty.get_poison(), val, zero, "splat.ins")
            .map_err(b_err)?;
        let mask_elems: Vec<IntValue<'ctx>> = (0..w).map(|_| zero).collect();
        let mask = VectorType::const_vector(&mask_elems);
        self.builder
            .build_shuffle_vector(ins, vty.get_poison(), mask, "splat")
            .map_err(b_err)
    }

    pub(in crate::lower) fn apply_relaxed_fmf_vec(&self, val: VectorValue<'ctx>) {
        if !self.in_relaxed {
            return;
        }
        if let Some(iv) = val.as_instruction_value() {
            unsafe {
                let vref = iv.as_value_ref();
                if llvm_sys::core::LLVMCanValueUseFastMathFlags(vref) != 0 {
                    llvm_sys::core::LLVMSetFastMathFlags(
                        vref,
                        llvm_sys::LLVMFastMathAllowReassoc | llvm_sys::LLVMFastMathAllowContract,
                    );
                }
            }
        }
    }

    /// `1 / sqrt(v)` for `f64` lanes: the 12-bit `f32` estimate of `rsqrtps` (SSE, so on every
    /// x86-64), then one third-order step, which leaves a relative error of about 1.2e-10.
    /// Other CPUs divide by the exact root.
    fn approx_recip_sqrt(&self, v: VectorValue<'ctx>) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let vty = v.get_type();
        let splat = |c| self.f64_splat(vty, c);
        if !cfg!(target_arch = "x86_64") {
            let name = format!("llvm.sqrt.v{}f64", vty.get_size());
            let root = self.simd_intrinsic_unary(&name, vty, v, "rsqrt.root")?;
            return Ok(self.builder.build_float_div(splat(1.0), root, "rsqrt").map_err(b_err)?.into());
        }
        let mul = |a, b| self.builder.build_float_mul(a, b, "rsqrt.mul").map(contract).map_err(b_err);
        let sub = |a, b| self.builder.build_float_sub(a, b, "rsqrt.sub").map(contract).map_err(b_err);
        let x = self.f32_estimate(v, "llvm.x86.sse.rsqrt.ps")?;
        // y = v * x * x is close to 1; the result is x * (3/8 y^2 - 5/4 y + 15/8).
        let y = mul(mul(v, x)?, x)?;
        let a = mul(mul(y, splat(0.375))?, y)?;
        let b = sub(mul(y, splat(1.25))?, splat(1.875))?;
        Ok(mul(x, sub(a, b)?)?.into())
    }

    /// `1 / v` for `f64` lanes: the 12-bit `f32` estimate of `rcpps` with an error `e`, then one
    /// third-order step, `x * (1 + e + e^2)`, which leaves `e^3`: a relative error of about 5e-11.
    /// Other CPUs divide.
    fn approx_recip(&self, v: VectorValue<'ctx>) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let one = self.f64_splat(v.get_type(), 1.0);
        if !cfg!(target_arch = "x86_64") {
            return Ok(self.builder.build_float_div(one, v, "rcp").map_err(b_err)?.into());
        }
        let mul = |a, b| self.builder.build_float_mul(a, b, "rcp.mul").map(contract).map_err(b_err);
        let add = |a, b| self.builder.build_float_add(a, b, "rcp.add").map(contract).map_err(b_err);
        let x = self.f32_estimate(v, "llvm.x86.sse.rcp.ps")?;
        let vx = mul(v, x)?;
        let e = contract(self.builder.build_float_sub(one, vx, "rcp.e").map_err(b_err)?);
        let ee = add(mul(e, e)?, e)?;
        Ok(add(mul(x, ee)?, x)?.into())
    }

    fn f64_splat(&self, vty: VectorType<'ctx>, c: f64) -> VectorValue<'ctx> {
        VectorType::const_vector(&vec![self.ctx.f64_type().const_float(c); vty.get_size() as usize])
    }

    /// The estimate of an SSE instruction for four `f32` lanes, for all lanes of the `f64` vector `v`.
    fn f32_estimate(&self, v: VectorValue<'ctx>, instruction: &str) -> Result<VectorValue<'ctx>, CodegenError> {
        let vty = v.get_type();
        let len = vty.get_size();
        /// Lanes of the instruction.
        const EST: u32 = 4;
        let f32_t = self.ctx.f32_type();
        let i32_t = self.ctx.i32_type();
        let lanes = |from: u32, n: u32, of: u32| {
            let idx: Vec<_> = (from..from + n)
                .map(|i| if i < of { i32_t.const_int(i as u64, false) } else { i32_t.get_undef() })
                .collect();
            VectorType::const_vector(&idx)
        };
        let est_t = f32_t.vec_type(EST);
        let narrow = self
            .builder
            .build_float_trunc(v, f32_t.vec_type(len), "est.f32")
            .map_err(b_err)?;
        let mut parts = Vec::new();
        for from in (0..len).step_by(EST as usize) {
            let part = self
                .builder
                .build_shuffle_vector(narrow, narrow.get_type().get_poison(), lanes(from, EST, len), "est.part")
                .map_err(b_err)?;
            parts.push(self.simd_intrinsic_unary(instruction, est_t, part, "est")?);
        }
        while parts.len() > 1 {
            let n = parts[0].get_type().get_size() * 2;
            parts = parts
                .chunks(2)
                .map(|p| self.builder.build_shuffle_vector(p[0], p[1], lanes(0, n, n), "est.join").map_err(b_err))
                .collect::<Result<_, _>>()?;
        }
        let mut est = parts[0];
        if len < EST {
            est = self
                .builder
                .build_shuffle_vector(est, est_t.get_poison(), lanes(0, len, EST), "est.low")
                .map_err(b_err)?;
        }
        self.builder.build_float_ext(est, vty, "est.f64").map_err(b_err)
    }

    fn simd_intrinsic_unary(
        &self,
        name: &str,
        vty: inkwell::types::VectorType<'ctx>,
        v: VectorValue<'ctx>,
        res_name: &str,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let fn_val = self.module.get_function(name).unwrap_or_else(|| {
            self.module
                .add_function(name, vty.fn_type(&[vty.into()], false), None)
        });
        let call = self
            .builder
            .build_call(fn_val, &[v.into()], res_name)
            .map_err(b_err)?;
        Ok(call
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_vector_value())
    }

    fn simd_intrinsic_binary(
        &self,
        name: &str,
        vty: inkwell::types::VectorType<'ctx>,
        a: VectorValue<'ctx>,
        b: VectorValue<'ctx>,
        res_name: &str,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let fn_val = self.module.get_function(name).unwrap_or_else(|| {
            self.module
                .add_function(name, vty.fn_type(&[vty.into(), vty.into()], false), None)
        });
        let call = self
            .builder
            .build_call(fn_val, &[a.into(), b.into()], res_name)
            .map_err(b_err)?;
        Ok(call
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_vector_value())
    }

    /// `b < a ? b : a`, or with `>` for the larger one: one `minpd`. A NaN in `b` is not taken, and
    /// one in `a` stays.
    fn float_pick_fast(
        &self,
        smaller: bool,
        a: BasicValueEnum<'ctx>,
        b: BasicValueEnum<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let is_better = self.float_compare(if smaller { FloatPredicate::OLT } else { FloatPredicate::OGT }, b, a)?;
        self.pick(is_better, b, a)
    }

    /// The smaller or the larger one: a number before a NaN, and `a` if they are equal, which 0.0 and
    /// -0.0 are. LLVM's `minnum` leaves open which zero it is, and `minimumnum` takes 8 instructions.
    fn float_pick(
        &self,
        smaller: bool,
        a: BasicValueEnum<'ctx>,
        b: BasicValueEnum<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let best = self.float_pick_fast(smaller, a, b)?;
        let best = self.keep_apart(best)?;
        let is_nan = self.float_compare(FloatPredicate::UNO, a, a)?;
        self.pick(is_nan, b, best)
    }

    /// `v`, which LLVM may not take apart. On x86 it would join the two conditions of `float_pick`, and
    /// so replace `minpd` with a comparison, an `or` and a blend.
    fn keep_apart(&self, v: BasicValueEnum<'ctx>) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        if !self.module.get_triple().as_str().to_string_lossy().starts_with("x86_64") {
            return Ok(v);
        }
        let (name, len) = match v {
            BasicValueEnum::VectorValue(v) => (v.get_type().get_element_type(), v.get_type().get_size()),
            v => (v.get_type(), 0),
        };
        let elem = if name == self.ctx.f32_type().into() { "f32" } else { "f64" };
        let name = if len == 0 { format!("llvm.arithmetic.fence.{elem}") } else { format!("llvm.arithmetic.fence.v{len}{elem}") };
        let ty = v.get_type();
        let fence = self.module.get_function(&name).unwrap_or_else(|| self.module.add_function(&name, ty.fn_type(&[ty.into()], false), None));
        let v = self.builder.build_call(fence, &[v.into()], "simd.keep").map_err(b_err)?;
        Ok(v.try_as_basic_value().basic().expect("a value"))
    }

    /// `float_pick` of all lanes, from the first to the last. The rule gives the same for any
    /// grouping that keeps the order, so this joins neighbours: LLVM's own reduction goes lane by
    /// lane as soon as there may be a NaN.
    fn reduce_pick(&self, smaller: bool, all: VectorValue<'ctx>) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let i32_t = self.ctx.i32_type();
        let lanes = all.get_type().get_size();
        let BasicTypeEnum::FloatType(elem) = all.get_type().get_element_type() else { unreachable!("lanes of floats") };
        let bytes = if elem == self.ctx.f32_type() { 4 } else { 8 };
        // Infinity, which no number is worse than, takes the place of each NaN. Then all of it is `minpd`.
        let worst = if smaller { elem.const_float(f64::INFINITY) } else { elem.const_float(f64::NEG_INFINITY) };
        let worst_lanes = self.splat_basic(worst.into(), lanes)?;
        let mut v = self.float_pick_fast(smaller, worst_lanes.into(), all.into())?.into_vector_value();
        // Swaps inside of 16 bytes are cheap.
        let near = (16 / bytes).min(lanes);
        let mut step = 1;
        while step < near {
            let other: Vec<_> = (0..lanes).map(|i| i32_t.const_int((i ^ step).into(), false)).collect();
            let other = VectorType::const_vector(&other);
            let other = self.builder.build_shuffle_vector(v, v.get_type().get_poison(), other, "simd.near").map_err(b_err)?;
            v = self.float_pick_fast(smaller, v.into(), other.into())?.into_vector_value();
            step *= 2;
        }
        let lane = |i: u32| self.builder.build_extract_element(v, i32_t.const_int(i.into(), false), "simd.part").map_err(b_err);
        let mut parts = (0..lanes).step_by(near as usize).map(lane).collect::<Result<Vec<_>, _>>()?;
        while parts.len() > 1 {
            parts = parts.chunks(2).map(|p| self.float_pick_fast(smaller, p[0], p[1])).collect::<Result<_, _>>()?;
        }
        // Infinity is the result if a lane had it, but if all of them are NaN, it is NaN.
        let start = self.builder.get_insert_block().expect("a block");
        let fn_val = self.current_fn();
        let none_bb = self.ctx.append_basic_block(fn_val, "simd.no_number");
        let end_bb = self.ctx.append_basic_block(fn_val, "simd.reduced");
        let is_worst = self.float_compare(FloatPredicate::OEQ, parts[0], worst.into())?.into_int_value();
        let br = self.builder.build_conditional_branch(is_worst, none_bb, end_bb).map_err(b_err)?;
        self.attach_branch_weights(br, &[1, 2000]);
        self.builder.position_at_end(none_bb);
        let same = self.builder.build_float_compare(FloatPredicate::OEQ, all, worst_lanes, "simd.worst").map_err(b_err)?;
        let bits = self.ctx.custom_width_int_type(std::num::NonZeroU32::new(lanes).expect("lanes")).expect("a type");
        let same = self.builder.build_bit_cast(same, bits, "simd.bits").map_err(b_err)?.into_int_value();
        let any = self.builder.build_int_compare(IntPredicate::NE, same, bits.const_zero(), "simd.any").map_err(b_err)?;
        let nan = self.builder.build_extract_element(all, i32_t.const_zero(), "simd.nan").map_err(b_err)?;
        let rare = self.pick(any.into(), worst.into(), nan)?;
        self.builder.build_unconditional_branch(end_bb).map_err(b_err)?;
        self.builder.position_at_end(end_bb);
        let res = self.builder.build_phi(elem, "simd.red").map_err(b_err)?;
        res.add_incoming(&[(&parts[0], start), (&rare, none_bb)]);
        Ok(res.as_basic_value())
    }

    fn float_compare(
        &self,
        op: FloatPredicate,
        a: BasicValueEnum<'ctx>,
        b: BasicValueEnum<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        Ok(match (a, b) {
            (BasicValueEnum::VectorValue(a), BasicValueEnum::VectorValue(b)) => {
                self.builder.build_float_compare(op, a, b, "simd.cmp").map_err(b_err)?.into()
            }
            _ => self.builder.build_float_compare(op, a.into_float_value(), b.into_float_value(), "simd.cmp").map_err(b_err)?.into(),
        })
    }

    fn pick(
        &self,
        cond: BasicValueEnum<'ctx>,
        yes: BasicValueEnum<'ctx>,
        no: BasicValueEnum<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        match cond {
            BasicValueEnum::VectorValue(c) => self.builder.build_select(c, yes, no, "simd.pick"),
            c => self.builder.build_select(c.into_int_value(), yes, no, "simd.pick"),
        }
        .map_err(b_err)
    }

    fn llvm_elem_suffix(ty: &Ty) -> &'static str {
        match ty {
            Ty::I8 | Ty::U8 => "i8",
            Ty::I16 | Ty::U16 => "i16",
            Ty::I32 | Ty::U32 => "i32",
            Ty::I64 | Ty::U64 => "i64",
            Ty::F32 => "f32",
            Ty::F64 => "f64",
            _ => unreachable!("unsupported SIMD element type"),
        }
    }

    pub(in crate::lower) fn emit_simd_bounds_check(
        &mut self,
        idx: IntValue<'ctx>,
        buf_len: IntValue<'ctx>,
        vec_len: usize,
    ) -> Result<(), CodegenError> {
        let i64_t = self.ctx.i64_type();
        let n_v = i64_t.const_int(vec_len as u64, false);
        let idx_le_len = self
            .builder
            .build_int_compare(IntPredicate::ULE, idx, buf_len, "simd.ile")
            .map_err(b_err)?;
        let rem = self
            .builder
            .build_int_sub(buf_len, idx, "simd.rem")
            .map_err(b_err)?;
        let rem_ok = self
            .builder
            .build_int_compare(IntPredicate::UGE, rem, n_v, "simd.rok")
            .map_err(b_err)?;
        let ok = self
            .builder
            .build_and(idx_le_len, rem_ok, "simd.ok")
            .map_err(b_err)?;

        let fn_val = self.current_fn();
        let ok_bb = self.ctx.append_basic_block(fn_val, "simd.ok_bb");
        let trap_bb = self.ctx.append_basic_block(fn_val, "simd.oob");
        self.builder
            .build_conditional_branch(ok, ok_bb, trap_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(trap_bb);
        if self.in_hot_loop() {
            self.emit_stop(&format!("an index is out of bounds for {vec_len} elements"), &[])?;
        } else {
            self.emit_stop(&format!("index %llu is out of bounds for {vec_len} elements: the length is %llu"), &[idx, buf_len])?;
        }

        self.builder.position_at_end(ok_bb);
        Ok(())
    }



    pub(in crate::lower) fn emit_simd_unary_val(
        &mut self,
        op: UnaryOp,
        inner_ty: &Ty,
        v: VectorValue<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let out = match (inner_ty, op) {
            (Ty::Simd { elem, .. }, UnaryOp::Neg) => {
                if elem.is_float() {
                    let fv = self.builder.build_float_neg(v, "simd.fneg").map_err(b_err)?;
                    self.apply_relaxed_fmf_vec(fv);
                    fv
                } else {
                    self.builder.build_int_neg(v, "simd.ineg").map_err(b_err)?
                }
            }
            (Ty::Simd { .. } | Ty::Mask { .. }, UnaryOp::Not) => {
                self.builder.build_not(v, "simd.not").map_err(b_err)?
            }
            _ => unreachable!("unsupported SIMD unary op"),
        };
        Ok(out.into())
    }


    /// Stops the program if `by`, a number or a vector, is or has a 0: a division by it is undefined
    /// in LLVM.
    pub(in crate::lower) fn emit_divisor_check(&mut self, by: BasicValueEnum<'ctx>) -> Result<(), CodegenError> {
        let is_zero = match by {
            BasicValueEnum::VectorValue(v) => {
                let zero = v.get_type().const_zero();
                let lanes = self.builder.build_int_compare(IntPredicate::EQ, v, zero, "div.zero").map_err(b_err)?;
                let lane_count = std::num::NonZero::new(v.get_type().get_size()).expect("a vector has lanes");
                let bits = self.ctx.custom_width_int_type(lane_count).map_err(|e| CodegenError(e.to_string()))?;
                let bits = self.builder.build_bit_cast(lanes, bits, "div.zeros").map_err(b_err)?.into_int_value();
                self.builder.build_int_compare(IntPredicate::NE, bits, bits.get_type().const_zero(), "div.any").map_err(b_err)?
            }
            _ => {
                let v = by.into_int_value();
                self.builder.build_int_compare(IntPredicate::EQ, v, v.get_type().const_zero(), "div.zero").map_err(b_err)?
            }
        };
        if is_zero.get_zero_extended_constant() == Some(0) {
            return Ok(());
        }
        let fn_val = self.builder.get_insert_block().and_then(|b| b.get_parent()).expect("a block in a function");
        let ok_bb = self.ctx.append_basic_block(fn_val, "div.ok");
        let zero_bb = self.ctx.append_basic_block(fn_val, "div.by0");
        let br = self.builder.build_conditional_branch(is_zero, zero_bb, ok_bb).map_err(b_err)?;
        self.attach_branch_weights(br, &[1, 2000]);
        self.builder.position_at_end(zero_bb);
        self.emit_stop("division by zero", &[])?;
        self.builder.position_at_end(ok_bb);
        Ok(())
    }

    /// `by` with 1 for -1. The least number divided by -1 is undefined in LLVM, and wraps here, as
    /// `-x` does.
    pub(in crate::lower) fn emit_safe_divisor(&mut self, by: BasicValueEnum<'ctx>) -> Result<Divisor<'ctx>, CodegenError> {
        if let BasicValueEnum::VectorValue(v) = by {
            let elem = v.get_type().get_element_type().into_int_type();
            let splat = |n| VectorType::const_vector(&vec![n; v.get_type().get_size() as usize]);
            let (one, minus_one) = (splat(elem.const_int(1, false)), splat(elem.const_all_ones()));
            let is = self.builder.build_int_compare(IntPredicate::EQ, v, minus_one, "div.neg1").map_err(b_err)?;
            let val = self.builder.build_select(is, one, v, "div.by").map_err(b_err)?;
            return Ok(Divisor { val, is_minus_one: Some(is.into()) });
        }
        let v = by.into_int_value();
        if v.get_sign_extended_constant().is_some_and(|n| n != -1) {
            return Ok(Divisor { val: by, is_minus_one: None });
        }
        let is = self.builder.build_int_compare(IntPredicate::EQ, v, v.get_type().const_all_ones(), "div.neg1").map_err(b_err)?;
        let val = self.builder.build_select(is, v.get_type().const_int(1, false), v, "div.by").map_err(b_err)?;
        Ok(Divisor { val, is_minus_one: Some(is.into()) })
    }

    /// The quotient of `x` and what `by` was made of, where `quotient` is the one with `by`.
    pub(in crate::lower) fn emit_quotient(
        &mut self,
        x: BasicValueEnum<'ctx>,
        quotient: BasicValueEnum<'ctx>,
        by: &Divisor<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        match (by.is_minus_one, x) {
            (None, _) => Ok(quotient),
            (Some(is), BasicValueEnum::VectorValue(x)) => {
                let neg = self.builder.build_int_neg(x, "div.neg").map_err(b_err)?;
                self.builder.build_select(is.into_vector_value(), neg, quotient.into_vector_value(), "div.q").map_err(b_err)
            }
            (Some(is), x) => {
                let neg = self.builder.build_int_neg(x.into_int_value(), "div.neg").map_err(b_err)?;
                self.builder.build_select(is.into_int_value(), neg, quotient.into_int_value(), "div.q").map_err(b_err)
            }
        }
    }

    pub(in crate::lower) fn emit_simd_binary_val(
        &mut self,
        op: BinOp,
        lhs_ty: &Ty,
        rhs_ty: &Ty,
        res_ty: &Ty,
        lv: VectorValue<'ctx>,
        r_raw: BasicValueEnum<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        // `Simd[bool, W]` holds the bits of a comparison as they are, a `Mask` widens them.
        let flags = |b: &Self, cmp: VectorValue<'ctx>, name: &str| {
            if res_ty.is_simd() {
                return Ok(cmp);
            }
            let wide = b.ctx.i8_type().vec_type(cmp.get_type().get_size());
            b.builder.build_int_s_extend(cmp, wide, name).map_err(b_err)
        };
        let out: VectorValue<'ctx> = match lhs_ty {
            Ty::Mask { .. } => {
                let rv = r_raw.into_vector_value();
                match op {
                    BinOp::BitAnd => self.builder.build_and(lv, rv, "mask.and").map_err(b_err)?,
                    BinOp::BitOr => self.builder.build_or(lv, rv, "mask.or").map_err(b_err)?,
                    BinOp::BitXor => self.builder.build_xor(lv, rv, "mask.xor").map_err(b_err)?,
                    BinOp::Eq => {
                        let c = self
                            .builder
                            .build_int_compare(IntPredicate::EQ, lv, rv, "mask.eq")
                            .map_err(b_err)?;
                        flags(self, c, "mask.eq8")?
                    }
                    BinOp::Ne => {
                        let c = self
                            .builder
                            .build_int_compare(IntPredicate::NE, lv, rv, "mask.ne")
                            .map_err(b_err)?;
                        flags(self, c, "mask.ne8")?
                    }
                    _ => unreachable!("unsupported Mask binary op"),
                }
            }
            Ty::Simd { elem, len } => {
                let w = *len as u32;
                if matches!(op, BinOp::Shl | BinOp::Shr) {
                    let elem_bits = elem.int_bits().unwrap();
                    let lane_ty = self.lower_ty(elem).into_int_type();
                    let shamt = if r_raw.is_vector_value() {
                        r_raw.into_vector_value()
                    } else {
                        let rs = r_raw.into_int_value();
                        let rhs_bits = rhs_ty.int_bits().unwrap();
                        let resized = if rhs_bits < elem_bits {
                            self.builder
                                .build_int_z_extend(rs, lane_ty, "simd.shz")
                                .map_err(b_err)?
                        } else if rhs_bits > elem_bits {
                            self.builder
                                .build_int_truncate(rs, lane_ty, "simd.sht")
                                .map_err(b_err)?
                        } else {
                            rs
                        };
                        self.splat_basic(resized.into(), w)?
                    };
                    let mask_scalar = lane_ty.const_int((elem_bits - 1) as u64, false);
                    let mask_vec = self.splat_basic(mask_scalar.into(), w)?;
                    let safe_sh = self
                        .builder
                        .build_and(shamt, mask_vec, "simd.shmask")
                        .map_err(b_err)?;
                    if op == BinOp::Shl {
                        self.builder
                            .build_left_shift(lv, safe_sh, "simd.shl")
                            .map_err(b_err)?
                    } else {
                        self.builder
                            .build_right_shift(lv, safe_sh, elem.is_signed_int(), "simd.shr")
                            .map_err(b_err)?
                    }
                } else {
                    let rv = r_raw.into_vector_value();
                    if elem.is_float() {
                        match op {
                            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                                let fv = match op {
                                    BinOp::Add => self.builder.build_float_add(lv, rv, "simd.fadd"),
                                    BinOp::Sub => self.builder.build_float_sub(lv, rv, "simd.fsub"),
                                    BinOp::Mul => self.builder.build_float_mul(lv, rv, "simd.fmul"),
                                    BinOp::Div => self.builder.build_float_div(lv, rv, "simd.fdiv"),
                                    BinOp::Rem => self.builder.build_float_rem(lv, rv, "simd.frem"),
                                    _ => unreachable!(),
                                }
                                .map_err(b_err)?;
                                self.apply_relaxed_fmf_vec(fv);
                                fv
                            }
                            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                                let pred = match op {
                                    BinOp::Eq => FloatPredicate::OEQ,
                                    BinOp::Ne => FloatPredicate::UNE,
                                    BinOp::Lt => FloatPredicate::OLT,
                                    BinOp::Le => FloatPredicate::OLE,
                                    BinOp::Gt => FloatPredicate::OGT,
                                    BinOp::Ge => FloatPredicate::OGE,
                                    _ => unreachable!(),
                                };
                                let cmp = self
                                    .builder
                                    .build_float_compare(pred, lv, rv, "simd.fcmp")
                                    .map_err(b_err)?;
                                flags(self, cmp, "simd.fmask")?
                            }
                            _ => unreachable!(),
                        }
                    } else {
                        let unsigned = elem.is_unsigned_int();
                        let mut by = Divisor { val: rv.into(), is_minus_one: None };
                        if matches!(op, BinOp::Div | BinOp::Rem) {
                            self.emit_divisor_check(rv.into())?;
                            if !unsigned {
                                by = self.emit_safe_divisor(rv.into())?;
                            }
                        }
                        match op {
                            BinOp::Add => self.builder.build_int_add(lv, rv, "simd.add").map_err(b_err)?,
                            BinOp::Sub => self.builder.build_int_sub(lv, rv, "simd.sub").map_err(b_err)?,
                            BinOp::Mul => self.builder.build_int_mul(lv, rv, "simd.mul").map_err(b_err)?,
                            BinOp::Div if unsigned => {
                                self.builder.build_int_unsigned_div(lv, rv, "simd.udiv").map_err(b_err)?
                            }
                            BinOp::Div => {
                                let by_lanes = by.val.into_vector_value();
                                let quotient = self.builder.build_int_signed_div(lv, by_lanes, "simd.sdiv").map_err(b_err)?;
                                self.emit_quotient(lv.into(), quotient.into(), &by)?.into_vector_value()
                            }
                            BinOp::Rem if unsigned => {
                                self.builder.build_int_unsigned_rem(lv, rv, "simd.urem").map_err(b_err)?
                            }
                            BinOp::Rem => self.builder.build_int_signed_rem(lv, by.val.into_vector_value(), "simd.srem").map_err(b_err)?,
                            BinOp::BitAnd => self.builder.build_and(lv, rv, "simd.band").map_err(b_err)?,
                            BinOp::BitOr => self.builder.build_or(lv, rv, "simd.bor").map_err(b_err)?,
                            BinOp::BitXor => self.builder.build_xor(lv, rv, "simd.bxor").map_err(b_err)?,
                            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                                let pred = match op {
                                    BinOp::Eq => IntPredicate::EQ,
                                    BinOp::Ne => IntPredicate::NE,
                                    BinOp::Lt if unsigned => IntPredicate::ULT,
                                    BinOp::Lt => IntPredicate::SLT,
                                    BinOp::Le if unsigned => IntPredicate::ULE,
                                    BinOp::Le => IntPredicate::SLE,
                                    BinOp::Gt if unsigned => IntPredicate::UGT,
                                    BinOp::Gt => IntPredicate::SGT,
                                    BinOp::Ge if unsigned => IntPredicate::UGE,
                                    BinOp::Ge => IntPredicate::SGE,
                                    _ => unreachable!(),
                                };
                                let cmp = self
                                    .builder
                                    .build_int_compare(pred, lv, rv, "simd.icmp")
                                    .map_err(b_err)?;
                                flags(self, cmp, "simd.imask")?
                            }
                            _ => unreachable!(),
                        }
                    }
                }
            }
            _ => unreachable!("non-SIMD operand in lower_simd_binary"),
        };
        Ok(out.into())
    }


    /// `emit_cast_value` in each lane.
    pub(in crate::lower) fn emit_simd_cast(
        &self,
        v: VectorValue<'ctx>,
        from: &Ty,
        to: &Ty,
        len: usize,
        kind: CastKind,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let b = &self.builder;
        let dst = self.vec_type_for(to, len as u32);
        if from.is_int() && to.is_float() {
            return if from.is_signed_int() {
                b.build_signed_int_to_float(v, dst, "simd.sitofp")
            } else {
                b.build_unsigned_int_to_float(v, dst, "simd.uitofp")
            }
            .map_err(b_err);
        }
        if from.is_float() && to.is_float() {
            return if *to == Ty::F64 {
                b.build_float_ext(v, dst, "simd.fpext")
            } else {
                b.build_float_trunc(v, dst, "simd.fptrunc")
            }
            .map_err(b_err);
        }
        if from.is_float() {
            let op = if to.is_signed_int() { "fptosi" } else { "fptoui" };
            if kind == CastKind::Truncated {
                let bits = to.int_bits().unwrap();
                let float = if *from == Ty::F32 { "f32" } else { "f64" };
                let name = format!("llvm.{op}.sat.v{len}i{bits}.v{len}{float}");
                let f = self.module.get_function(&name).unwrap_or_else(|| {
                    self.module.add_function(&name, dst.fn_type(&[v.get_type().into()], false), None)
                });
                let call = b.build_call(f, &[v.into()], "simd.fp2i").map_err(b_err)?;
                return Ok(call.try_as_basic_value().basic().unwrap().into_vector_value());
            }
            return if to.is_signed_int() {
                b.build_float_to_signed_int(v, dst, "simd.fptosi")
            } else {
                b.build_float_to_unsigned_int(v, dst, "simd.fptoui")
            }
            .map_err(b_err);
        }
        let width = |t: &Ty| if *t == Ty::Bool { 1 } else { t.int_bits().unwrap() };
        match width(to).cmp(&width(from)) {
            Ordering::Less => b.build_int_truncate(v, dst, "simd.trunc").map_err(b_err),
            Ordering::Greater if from.is_signed_int() => b.build_int_s_extend(v, dst, "simd.sext").map_err(b_err),
            Ordering::Greater => b.build_int_z_extend(v, dst, "simd.zext").map_err(b_err),
            Ordering::Equal => Ok(v),
        }
    }

    pub(in crate::lower) fn emit_simd_op_vals(
        &mut self,
        op: &SimdOp,
        arg_vals: &[BasicValueEnum<'ctx>],
        arg_tys: &[Ty],
        res_ty: &Ty,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let i32_t = self.ctx.i32_type();
        match op {
            SimdOp::Splat => {
                let Ty::Simd { len, .. } = res_ty else {
                    unreachable!()
                };
                let scalar = arg_vals[0];
                Ok(self.splat_basic(scalar, *len as u32)?.into())
            }
            SimdOp::From => {
                let Ty::Simd { elem, len } = res_ty else {
                    unreachable!()
                };
                let vty = self.vec_type_for(elem, *len as u32);
                let mut vec = vty.get_poison();
                for (i, &lane) in arg_vals.iter().enumerate() {
                    vec = self
                        .builder
                        .build_insert_element(vec, lane, i32_t.const_int(i as u64, false), "simd.ins")
                        .map_err(b_err)?;
                }
                Ok(vec.into())
            }
            SimdOp::Get(idx) => {
                let v = arg_vals[0].into_vector_value();
                self.builder
                    .build_extract_element(v, i32_t.const_int(*idx as u64, false), "simd.get")
                    .map_err(b_err)
            }
            SimdOp::Set(idx) => {
                let v = arg_vals[0].into_vector_value();
                let lane = arg_vals[1];
                Ok(self
                    .builder
                    .build_insert_element(v, lane, i32_t.const_int(*idx as u64, false), "simd.set")
                    .map_err(b_err)?
                    .into())
            }
            SimdOp::Min | SimdOp::Max => {
                let Ty::Simd { elem, len } = res_ty else {
                    unreachable!()
                };
                let a = arg_vals[0].into_vector_value();
                let b = arg_vals[1].into_vector_value();
                if elem.is_float() {
                    return self.float_pick(*op == SimdOp::Min, a.into(), b.into());
                }
                let vty = self.vec_type_for(elem, *len as u32);
                let suf = Self::llvm_elem_suffix(elem);
                let op_name = if elem.is_signed_int() {
                    if *op == SimdOp::Min { "smin" } else { "smax" }
                } else if *op == SimdOp::Min {
                    "umin"
                } else {
                    "umax"
                };
                let name = format!("llvm.{op_name}.v{len}{suf}");
                Ok(self
                    .simd_intrinsic_binary(&name, vty, a, b, "simd.mm")?
                    .into())
            }
            SimdOp::MinFast | SimdOp::MaxFast => self.float_pick_fast(*op == SimdOp::MinFast, arg_vals[0], arg_vals[1]),
            SimdOp::Abs => {
                let Ty::Simd { elem, len } = res_ty else {
                    unreachable!()
                };
                let v = arg_vals[0].into_vector_value();
                if elem.is_unsigned_int() {
                    return Ok(v.into());
                }
                let vty = self.vec_type_for(elem, *len as u32);
                let suf = Self::llvm_elem_suffix(elem);
                if elem.is_float() {
                    let name = format!("llvm.fabs.v{len}{suf}");
                    Ok(self.simd_intrinsic_unary(&name, vty, v, "simd.fabs")?.into())
                } else {
                    let name = format!("llvm.abs.v{len}{suf}");
                    let bool_t = self.ctx.bool_type();
                    let fn_val = self.module.get_function(&name).unwrap_or_else(|| {
                        self.module.add_function(
                            &name,
                            vty.fn_type(&[vty.into(), bool_t.into()], false),
                            None,
                        )
                    });
                    let call = self
                        .builder
                        .build_call(fn_val, &[v.into(), bool_t.const_zero().into()], "simd.abs")
                        .map_err(b_err)?;
                    Ok(call.try_as_basic_value().basic().unwrap())
                }
            }
            SimdOp::Sqrt | SimdOp::Floor | SimdOp::Ceil | SimdOp::Round => {
                let Ty::Simd { elem, len } = res_ty else {
                    unreachable!()
                };
                let v = arg_vals[0].into_vector_value();
                let vty = self.vec_type_for(elem, *len as u32);
                let suf = Self::llvm_elem_suffix(elem);
                let intr = match op {
                    SimdOp::Sqrt => "sqrt",
                    SimdOp::Floor => "floor",
                    SimdOp::Ceil => "ceil",
                    SimdOp::Round => "round",
                    _ => unreachable!(),
                };
                let name = format!("llvm.{intr}.v{len}{suf}");
                let res = self.simd_intrinsic_unary(&name, vty, v, "simd.math")?;
                self.apply_relaxed_fmf_vec(res);
                Ok(res.into())
            }
            SimdOp::ApproxRecipSqrt => self.approx_recip_sqrt(arg_vals[0].into_vector_value()),
            SimdOp::ApproxRecip => self.approx_recip(arg_vals[0].into_vector_value()),
            SimdOp::MulAdd => {
                let Ty::Simd { elem, len } = res_ty else {
                    unreachable!()
                };
                let a = arg_vals[0].into_vector_value();
                let b = arg_vals[1].into_vector_value();
                let c = arg_vals[2].into_vector_value();
                let vty = self.vec_type_for(elem, *len as u32);
                let suf = Self::llvm_elem_suffix(elem);
                let name = format!("llvm.fma.v{len}{suf}");
                let fn_val = self.module.get_function(&name).unwrap_or_else(|| {
                    self.module.add_function(
                        &name,
                        vty.fn_type(&[vty.into(), vty.into(), vty.into()], false),
                        None,
                    )
                });
                let call = self
                    .builder
                    .build_call(fn_val, &[a.into(), b.into(), c.into()], "simd.fma")
                    .map_err(b_err)?;
                let res = call
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_vector_value();
                self.apply_relaxed_fmf_vec(res);
                Ok(res.into())
            }
            SimdOp::ReduceMin | SimdOp::ReduceMax if matches!(&arg_tys[0], Ty::Simd { elem, .. } if elem.is_float()) => {
                self.reduce_pick(*op == SimdOp::ReduceMin, arg_vals[0].into_vector_value())
            }
            SimdOp::Sum | SimdOp::Product | SimdOp::ReduceMin | SimdOp::ReduceMax => {
                let Ty::Simd { elem, len } = &arg_tys[0] else {
                    unreachable!()
                };
                let v = arg_vals[0].into_vector_value();
                let vty = self.vec_type_for(elem, *len as u32);
                let elem_ty = self.lower_ty(elem);
                let suf = Self::llvm_elem_suffix(elem);
                if elem.is_float() && matches!(op, SimdOp::Sum | SimdOp::Product) {
                    let (intr, seed) = if *op == SimdOp::Sum {
                        let s = if **elem == Ty::F32 {
                            self.ctx.f32_type().const_float(-0.0).into()
                        } else {
                            self.ctx.f64_type().const_float(-0.0).into()
                        };
                        ("fadd", s)
                    } else {
                        let s = if **elem == Ty::F32 {
                            self.ctx.f32_type().const_float(1.0).into()
                        } else {
                            self.ctx.f64_type().const_float(1.0).into()
                        };
                        ("fmul", s)
                    };
                    let name = format!("llvm.vector.reduce.{intr}.v{len}{suf}");
                    let fn_val = self.module.get_function(&name).unwrap_or_else(|| {
                        self.module.add_function(
                            &name,
                            elem_ty.fn_type(&[elem_ty.into(), vty.into()], false),
                            None,
                        )
                    });
                    let call = self
                        .builder
                        .build_call(fn_val, &[seed, v.into()], "simd.redf")
                        .map_err(b_err)?;
                    let rv = call
                        .try_as_basic_value()
                        .basic()
                        .unwrap()
                        .into_float_value();
                    if self.in_relaxed {
                        self.apply_relaxed_fmf(rv);
                    }
                    Ok(rv.into())
                } else {
                    let intr = match op {
                        SimdOp::Sum => "add",
                        SimdOp::Product => "mul",
                        SimdOp::ReduceMin if elem.is_signed_int() => "smin",
                        SimdOp::ReduceMax if elem.is_signed_int() => "smax",
                        SimdOp::ReduceMin => "umin",
                        SimdOp::ReduceMax => "umax",
                        _ => unreachable!(),
                    };
                    let name = format!("llvm.vector.reduce.{intr}.v{len}{suf}");
                    let fn_val = self.module.get_function(&name).unwrap_or_else(|| {
                        self.module
                            .add_function(&name, elem_ty.fn_type(&[vty.into()], false), None)
                    });
                    let call = self
                        .builder
                        .build_call(fn_val, &[v.into()], "simd.red")
                        .map_err(b_err)?;
                    Ok(call.try_as_basic_value().basic().unwrap())
                }
            }
            SimdOp::Shuffle(indices) => {
                let Ty::Simd { elem, len } = res_ty else {
                    unreachable!()
                };
                let v = arg_vals[0].into_vector_value();
                let vty = self.vec_type_for(elem, *len as u32);
                let mask_vals: Vec<IntValue<'ctx>> = indices
                    .iter()
                    .map(|&i| i32_t.const_int(i as u64, false))
                    .collect();
                let mask = VectorType::const_vector(&mask_vals);
                Ok(self
                    .builder
                    .build_shuffle_vector(v, vty.get_poison(), mask, "simd.shuf")
                    .map_err(b_err)?
                    .into())
            }
            SimdOp::TableLookup | SimdOp::TableLookupFast => {
                // Per-16-byte-half lookup: for lane i, half = i & !15; if idx[i] < 16 -> tbl[half + idx[i]], else 0.
                // The fast one is `pshufb`: if idx[i] < 128 -> tbl[half + (idx[i] & 15)], else 0.
                let fast = matches!(op, SimdOp::TableLookupFast);
                let Ty::Simd { len, .. } = res_ty else {
                    unreachable!()
                };
                let tbl = arg_vals[0].into_vector_value();
                let idx = arg_vals[1].into_vector_value();
                let i8_t = self.ctx.i8_type();
                let w = *len as u32;
                let vty = i8_t.vec_type(w);
                let is_x86 = self.module.get_triple().as_str().to_string_lossy().starts_with("x86_64");
                if is_x86 && (self.has_avx2 || self.has_ssse3) {
                    // `pshufb` gives 0 for an index with the highest bit set, and else takes the lowest 4
                    // bits. With 0x70 added, but at most 0xff, 0 to 15 keep these, and all above have the
                    // highest one.
                    let idx = if fast {
                        idx
                    } else {
                        let add = self.splat_basic(i8_t.const_int(0x70, false).into(), w)?;
                        self.simd_intrinsic_binary(&format!("llvm.uadd.sat.v{w}i8"), vty, idx, add, "tbl.idx")?
                    };
                    if w == 32 && self.has_avx2 {
                        return Ok(self.simd_intrinsic_binary("llvm.x86.avx2.pshuf.b", vty, tbl, idx, "simd.tbl")?.into());
                    }
                    let lanes = |from: u32, to: u32| {
                        VectorType::const_vector(&(from..to).map(|i| i32_t.const_int(i.into(), false)).collect::<Vec<_>>())
                    };
                    let look_up = |from: u32| {
                        let half = |v: VectorValue<'ctx>| {
                            self.builder.build_shuffle_vector(v, vty.get_poison(), lanes(from, from + 16), "tbl.half").map_err(b_err)
                        };
                        self.simd_intrinsic_binary("llvm.x86.ssse3.pshuf.b.128", i8_t.vec_type(16), half(tbl)?, half(idx)?, "simd.tbl")
                    };
                    let low = look_up(0)?;
                    if w == 16 {
                        return Ok(low.into());
                    }
                    let both = self.builder.build_shuffle_vector(low, look_up(16)?, lanes(0, 32), "simd.tbl");
                    Ok(both.map_err(b_err)?.into())
                } else {
                    // Portable fallback with identical per-16-byte-half semantics.
                    let mut out = vty.const_zero();
                    let limit = i8_t.const_int(if fast { 128 } else { 16 }, false);
                    for i in 0..*len {
                        let half_base = (i & !15) as u64;
                        let lane_i = i32_t.const_int(i as u64, false);
                        let iv = self
                            .builder
                            .build_extract_element(idx, lane_i, "tbl.i")
                            .map_err(b_err)?
                            .into_int_value();
                        let in_range = self
                            .builder
                            .build_int_compare(IntPredicate::ULT, iv, limit, "tbl.ok")
                            .map_err(b_err)?;
                        let masked_lo = self
                            .builder
                            .build_and(iv, i8_t.const_int(15, false), "tbl.lo")
                            .map_err(b_err)?;
                        let lo_i32 = self
                            .builder
                            .build_int_z_extend(masked_lo, i32_t, "tbl.i32")
                            .map_err(b_err)?;
                        let tbl_idx = if half_base == 0 {
                            lo_i32
                        } else {
                            self.builder
                                .build_int_add(lo_i32, i32_t.const_int(half_base, false), "tbl.hi")
                                .map_err(b_err)?
                        };
                        let val = self
                            .builder
                            .build_extract_element(tbl, tbl_idx, "tbl.v")
                            .map_err(b_err)?
                            .into_int_value();
                        let chosen = self
                            .builder
                            .build_select(in_range, val, i8_t.const_zero(), "tbl.c")
                            .map_err(b_err)?;
                        out = self
                            .builder
                            .build_insert_element(out, chosen, lane_i, "tbl.ins")
                            .map_err(b_err)?;
                    }
                    Ok(out.into())
                }
            }
            SimdOp::MaskAny if arg_tys[0].is_simd() => {
                let m = arg_vals[0].into_vector_value();
                let lanes = std::num::NonZeroU32::new(m.get_type().get_size()).unwrap();
                let int_t = self.ctx.custom_width_int_type(lanes).map_err(b_err)?;
                let bits = self.builder.build_bit_cast(m, int_t, "simd.bits").map_err(b_err)?.into_int_value();
                let any = self.builder.build_int_compare(IntPredicate::NE, bits, int_t.const_zero(), "simd.any");
                Ok(any.map_err(b_err)?.into())
            }
            SimdOp::MaskAny | SimdOp::MaskAll => {
                let Ty::Mask { len, .. } = &arg_tys[0] else {
                    unreachable!()
                };
                let m8 = arg_vals[0].into_vector_value();
                let bool_t = self.ctx.bool_type();
                let mty = bool_t.vec_type(*len as u32);
                let m1 = self
                    .builder
                    .build_int_truncate(m8, mty, "mask.i1")
                    .map_err(b_err)?;
                let intr = if *op == SimdOp::MaskAny { "or" } else { "and" };
                let name = format!("llvm.vector.reduce.{intr}.v{len}i1");
                let fn_val = self.module.get_function(&name).unwrap_or_else(|| {
                    self.module
                        .add_function(&name, bool_t.fn_type(&[mty.into()], false), None)
                });
                let call = self
                    .builder
                    .build_call(fn_val, &[m1.into()], "mask.red")
                    .map_err(b_err)?;
                Ok(call.try_as_basic_value().basic().unwrap())
            }
            SimdOp::MaskSelect => {
                let Ty::Mask { len, .. } = &arg_tys[0] else {
                    unreachable!()
                };
                let m8 = arg_vals[0].into_vector_value();
                let m1 = self
                    .builder
                    .build_int_truncate(m8, self.ctx.bool_type().vec_type(*len as u32), "mask.i1")
                    .map_err(b_err)?;
                let a = arg_vals[1].into_vector_value();
                let b = arg_vals[2].into_vector_value();
                self.builder
                    .build_select(m1, a, b, "mask.sel")
                    .map_err(b_err)
            }
            SimdOp::MaskToBitmask => {
                let Ty::Mask { len, .. } = &arg_tys[0] else {
                    unreachable!()
                };
                let m8 = arg_vals[0].into_vector_value();
                let m1 = self
                    .builder
                    .build_int_truncate(m8, self.ctx.bool_type().vec_type(*len as u32), "mask.i1")
                    .map_err(b_err)?;
                let int_t = self
                    .ctx
                    .custom_width_int_type(std::num::NonZeroU32::new(*len as u32).unwrap())
                    .map_err(b_err)?;
                let bits = self
                    .builder
                    .build_bit_cast(m1, int_t, "mask.bits")
                    .map_err(b_err)?
                    .into_int_value();
                if *len < 64 {
                    Ok(self
                        .builder
                        .build_int_z_extend(bits, self.ctx.i64_type(), "mask.u64")
                        .map_err(b_err)?
                        .into())
                } else {
                    Ok(bits.into())
                }
            }
        }
    }
}
