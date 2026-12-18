//! Internal AVX2 SIMD builtins for stdlib (Stage 3.6; prelude-only).
//!
//! All 256-bit operations are gated on `self.has_avx2` at compile time so a
//! non-AVX2 target never emits `llvm.x86.avx2.*` intrinsics or 256-bit vector
//! ops. Values cross KS-Lang boundaries as `Array[u64|i64, 4]` or
//! `Array[u32|i32, 8]` and convert to/from `<4 x i64>` / `<8 x i32>` via
//! `extractvalue`/`insertelement` (folded away by LLVM SROA/InstCombine).

use inkwell::module::Linkage;
use inkwell::types::{IntType, VectorType};
use inkwell::values::{
    ArrayValue, BasicValue, BasicValueEnum, FunctionValue, GlobalValue, IntValue, VectorValue,
};
use inkwell::{AddressSpace, IntPredicate};
use ks_sema::{Builtin, HirArg};

use crate::CodegenError;

use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    fn get_or_declare_ctpop_i32(&self) -> FunctionValue<'ctx> {
        if let Some(f) = self.module.get_function("llvm.ctpop.i32") {
            return f;
        }
        let i32_t = self.ctx.i32_type();
        self.module
            .add_function("llvm.ctpop.i32", i32_t.fn_type(&[i32_t.into()], false), None)
    }

    fn get_or_declare_avx2_permd(&self) -> FunctionValue<'ctx> {
        if let Some(f) = self.module.get_function("llvm.x86.avx2.permd") {
            return f;
        }
        let v8i32 = self.ctx.i32_type().vec_type(8);
        self.module.add_function(
            "llvm.x86.avx2.permd",
            v8i32.fn_type(&[v8i32.into(), v8i32.into()], false),
            None,
        )
    }

    fn get_or_declare_avx_movmsk_pd_256(&self) -> FunctionValue<'ctx> {
        if let Some(f) = self.module.get_function("llvm.x86.avx.movmsk.pd.256") {
            return f;
        }
        let i32_t = self.ctx.i32_type();
        let v4f64 = self.ctx.f64_type().vec_type(4);
        self.module.add_function(
            "llvm.x86.avx.movmsk.pd.256",
            i32_t.fn_type(&[v4f64.into()], false),
            None,
        )
    }

    fn get_or_declare_avx_movmsk_ps_256(&self) -> FunctionValue<'ctx> {
        if let Some(f) = self.module.get_function("llvm.x86.avx.movmsk.ps.256") {
            return f;
        }
        let i32_t = self.ctx.i32_type();
        let v8f32 = self.ctx.f32_type().vec_type(8);
        self.module.add_function(
            "llvm.x86.avx.movmsk.ps.256",
            i32_t.fn_type(&[v8f32.into()], false),
            None,
        )
    }

    fn get_or_emit_compress_table_64(&self) -> GlobalValue<'ctx> {
        if let Some(g) = self.module.get_global("__ks_avx2_compress_64") {
            return g;
        }
        let i32_t = self.ctx.i32_type();
        let v8i32 = i32_t.vec_type(8);
        let tbl_ty = v8i32.array_type(16);
        let mut entries: Vec<VectorValue<'ctx>> = Vec::with_capacity(16);
        for m in 0u32..16u32 {
            let mut lanes = [0u64; 8];
            let mut out = 0usize;
            for k in 0u32..4u32 {
                if ((m >> k) & 1) != 0 {
                    lanes[out] = (2 * k) as u64;
                    lanes[out + 1] = (2 * k + 1) as u64;
                    out += 2;
                }
            }
            let vals: Vec<IntValue<'ctx>> =
                lanes.iter().map(|&v| i32_t.const_int(v, false)).collect();
            entries.push(VectorType::const_vector(&vals));
        }
        let init = v8i32.const_array(&entries);
        let g = self.module.add_global(tbl_ty, None, "__ks_avx2_compress_64");
        g.set_linkage(Linkage::Private);
        g.set_constant(true);
        g.set_unnamed_addr(true);
        g.set_alignment(32);
        g.set_initializer(&init);
        g
    }

    fn get_or_emit_compress_table_32(&self) -> GlobalValue<'ctx> {
        if let Some(g) = self.module.get_global("__ks_avx2_compress_32") {
            return g;
        }
        let i8_t = self.ctx.i8_type();
        let v8i8 = i8_t.vec_type(8);
        let tbl_ty = v8i8.array_type(256);
        let mut entries: Vec<VectorValue<'ctx>> = Vec::with_capacity(256);
        for m in 0u32..256u32 {
            let mut lanes = [0u64; 8];
            let mut out = 0usize;
            for k in 0u32..8u32 {
                if ((m >> k) & 1) != 0 {
                    lanes[out] = k as u64;
                    out += 1;
                }
            }
            let vals: Vec<IntValue<'ctx>> =
                lanes.iter().map(|&v| i8_t.const_int(v, false)).collect();
            entries.push(VectorType::const_vector(&vals));
        }
        let init = v8i8.const_array(&entries);
        let g = self.module.add_global(tbl_ty, None, "__ks_avx2_compress_32");
        g.set_linkage(Linkage::Private);
        g.set_constant(true);
        g.set_unnamed_addr(true);
        g.set_alignment(8);
        g.set_initializer(&init);
        g
    }

    fn get_or_emit_compress_table_64_right(&self) -> GlobalValue<'ctx> {
        if let Some(g) = self.module.get_global("__ks_avx2_compress_64_right") {
            return g;
        }
        let i32_t = self.ctx.i32_type();
        let v8i32 = i32_t.vec_type(8);
        let tbl_ty = v8i32.array_type(16);
        let mut entries: Vec<VectorValue<'ctx>> = Vec::with_capacity(16);
        for m in 0u32..16u32 {
            let mut lanes = [0u64; 8];
            let cnt = m.count_ones() as usize;
            let mut out = (4 - cnt) * 2;
            for k in 0u32..4u32 {
                if ((m >> k) & 1) != 0 {
                    lanes[out] = (2 * k) as u64;
                    lanes[out + 1] = (2 * k + 1) as u64;
                    out += 2;
                }
            }
            let vals: Vec<IntValue<'ctx>> =
                lanes.iter().map(|&v| i32_t.const_int(v, false)).collect();
            entries.push(VectorType::const_vector(&vals));
        }
        let init = v8i32.const_array(&entries);
        let g = self
            .module
            .add_global(tbl_ty, None, "__ks_avx2_compress_64_right");
        g.set_linkage(Linkage::Private);
        g.set_constant(true);
        g.set_unnamed_addr(true);
        g.set_alignment(32);
        g.set_initializer(&init);
        g
    }

    fn get_or_emit_compress_table_32_right(&self) -> GlobalValue<'ctx> {
        if let Some(g) = self.module.get_global("__ks_avx2_compress_32_right") {
            return g;
        }
        let i8_t = self.ctx.i8_type();
        let v8i8 = i8_t.vec_type(8);
        let tbl_ty = v8i8.array_type(256);
        let mut entries: Vec<VectorValue<'ctx>> = Vec::with_capacity(256);
        for m in 0u32..256u32 {
            let mut lanes = [0u64; 8];
            let cnt = m.count_ones() as usize;
            let mut out = 8 - cnt;
            for k in 0u32..8u32 {
                if ((m >> k) & 1) != 0 {
                    lanes[out] = k as u64;
                    out += 1;
                }
            }
            let vals: Vec<IntValue<'ctx>> =
                lanes.iter().map(|&v| i8_t.const_int(v, false)).collect();
            entries.push(VectorType::const_vector(&vals));
        }
        let init = v8i8.const_array(&entries);
        let g = self
            .module
            .add_global(tbl_ty, None, "__ks_avx2_compress_32_right");
        g.set_linkage(Linkage::Private);
        g.set_constant(true);
        g.set_unnamed_addr(true);
        g.set_alignment(8);
        g.set_initializer(&init);
        g
    }

    fn array_to_vec(
        &self,
        arr: ArrayValue<'ctx>,
        elem_ty: IntType<'ctx>,
        lanes: u32,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let i32_t = self.ctx.i32_type();
        let mut vec = elem_ty.vec_type(lanes).get_undef();
        for i in 0..lanes {
            let elem = self
                .builder
                .build_extract_value(arr, i, "a2v.e")
                .map_err(b_err)?;
            vec = self
                .builder
                .build_insert_element(vec, elem, i32_t.const_int(i as u64, false), "a2v.i")
                .map_err(b_err)?;
        }
        Ok(vec)
    }

    fn vec_to_array(
        &self,
        vec: VectorValue<'ctx>,
        elem_ty: IntType<'ctx>,
        lanes: u32,
    ) -> Result<ArrayValue<'ctx>, CodegenError> {
        let i32_t = self.ctx.i32_type();
        let mut arr = elem_ty.array_type(lanes).get_undef();
        for i in 0..lanes {
            let elem = self
                .builder
                .build_extract_element(vec, i32_t.const_int(i as u64, false), "v2a.e")
                .map_err(b_err)?;
            arr = self
                .builder
                .build_insert_value(arr, elem, i, "v2a.i")
                .map_err(b_err)?
                .into_array_value();
        }
        Ok(arr)
    }

    fn lower_arg_vec(
        &mut self,
        arg: &'a HirArg,
        elem_ty: IntType<'ctx>,
        lanes: u32,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let HirArg::Value(e) = arg else {
            unreachable!();
        };
        let arr = self.lower_expr(e)?.unwrap().into_array_value();
        self.array_to_vec(arr, elem_ty, lanes)
    }

    fn trap_for_no_avx2(
        &self,
        ret: Option<BasicValueEnum<'ctx>>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        self.builder
            .build_call(self.llvm_trap, &[], "")
            .map_err(b_err)?;
        Ok(ret)
    }

    pub(super) fn lower_simd_builtin(
        &mut self,
        builtin: &Builtin,
        args: &'a [HirArg],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let i32_t = self.ctx.i32_type();
        let i64_t = self.ctx.i64_type();
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());

        match builtin {
            Builtin::SimdHasAvx2 => {
                let v = self
                    .ctx
                    .bool_type()
                    .const_int(u64::from(self.has_avx2), false);
                return Ok(Some(v.into()));
            }
            Builtin::PopcntU32 => {
                let HirArg::Value(x_e) = &args[0] else {
                    unreachable!();
                };
                let x = self.lower_expr(x_e)?.unwrap().into_int_value();
                let ctpop = self.get_or_declare_ctpop_i32();
                let res = self
                    .builder
                    .build_call(ctpop, &[x.into()], "popcnt")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                return Ok(Some(res));
            }
            _ => {}
        }

        // Compile-time AVX2 gate: non-AVX2 targets never emit 256-bit vector ops
        // or `llvm.x86.avx2.*` intrinsics.
        if !self.has_avx2 {
            let zero_ret: Option<BasicValueEnum<'ctx>> = match builtin {
                Builtin::SimdStoreU64x4
                | Builtin::SimdStoreI64x4
                | Builtin::SimdStoreU32x8
                | Builtin::SimdStoreI32x8 => None,
                Builtin::SimdMovemaskU64x4
                | Builtin::SimdMovemaskI64x4
                | Builtin::SimdMovemaskU32x8
                | Builtin::SimdMovemaskI32x8 => Some(i32_t.const_zero().into()),
                Builtin::SimdCompressStoreU64x4
                | Builtin::SimdCompressStoreI64x4
                | Builtin::SimdCompressStoreU32x8
                | Builtin::SimdCompressStoreI32x8
                | Builtin::SimdCompressStoreRightU64x4
                | Builtin::SimdCompressStoreRightI64x4
                | Builtin::SimdCompressStoreRightU32x8
                | Builtin::SimdCompressStoreRightI32x8 => Some(i64_t.const_zero().into()),
                Builtin::SimdLoadU64x4
                | Builtin::SimdLoadI64x4
                | Builtin::SimdSplatU64x4
                | Builtin::SimdSplatI64x4
                | Builtin::SimdCmpLtU64x4
                | Builtin::SimdCmpLtI64x4
                | Builtin::SimdBlendU64x4
                | Builtin::SimdBlendI64x4
                | Builtin::SimdPermuteU64x4
                | Builtin::SimdPermuteI64x4
                | Builtin::SimdMinU64x4
                | Builtin::SimdMaxU64x4
                | Builtin::SimdMinI64x4
                | Builtin::SimdMaxI64x4 => Some(i64_t.array_type(4).const_zero().into()),
                _ => Some(i32_t.array_type(8).const_zero().into()),
            };
            return self.trap_for_no_avx2(zero_ret);
        }

        match builtin {
            // Unaligned 256-bit loads
            Builtin::SimdLoadU64x4 | Builtin::SimdLoadI64x4 => {
                let HirArg::Value(p_e) = &args[0] else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "simd.lp")
                    .map_err(b_err)?;
                let vty = i64_t.vec_type(4);
                let ld = self.builder.build_load(vty, ptr, "simd.ld").map_err(b_err)?;
                if let Some(inst) = ld.as_instruction_value() {
                    let _ = inst.set_alignment(1);
                }
                let arr = self.vec_to_array(ld.into_vector_value(), i64_t, 4)?;
                Ok(Some(arr.into()))
            }
            Builtin::SimdLoadU32x8 | Builtin::SimdLoadI32x8 => {
                let HirArg::Value(p_e) = &args[0] else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "simd.lp")
                    .map_err(b_err)?;
                let vty = i32_t.vec_type(8);
                let ld = self.builder.build_load(vty, ptr, "simd.ld").map_err(b_err)?;
                if let Some(inst) = ld.as_instruction_value() {
                    let _ = inst.set_alignment(1);
                }
                let arr = self.vec_to_array(ld.into_vector_value(), i32_t, 8)?;
                Ok(Some(arr.into()))
            }

            // Unaligned 256-bit stores
            Builtin::SimdStoreU64x4 | Builtin::SimdStoreI64x4 => {
                let HirArg::Value(p_e) = &args[0] else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let vec = self.lower_arg_vec(&args[1], i64_t, 4)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "simd.sp")
                    .map_err(b_err)?;
                let st = self.builder.build_store(ptr, vec).map_err(b_err)?;
                let _ = st.set_alignment(1);
                Ok(None)
            }
            Builtin::SimdStoreU32x8 | Builtin::SimdStoreI32x8 => {
                let HirArg::Value(p_e) = &args[0] else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let vec = self.lower_arg_vec(&args[1], i32_t, 8)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "simd.sp")
                    .map_err(b_err)?;
                let st = self.builder.build_store(ptr, vec).map_err(b_err)?;
                let _ = st.set_alignment(1);
                Ok(None)
            }

            // Broadcast (splat)
            Builtin::SimdSplatU64x4 | Builtin::SimdSplatI64x4 => {
                let HirArg::Value(x_e) = &args[0] else {
                    unreachable!();
                };
                let x = self.lower_expr(x_e)?.unwrap().into_int_value();
                let vty = i64_t.vec_type(4);
                let ins = self
                    .builder
                    .build_insert_element(vty.get_undef(), x, i32_t.const_zero(), "splat0")
                    .map_err(b_err)?;
                let splat = self
                    .builder
                    .build_shuffle_vector(ins, vty.get_undef(), i32_t.vec_type(4).const_zero(), "splat")
                    .map_err(b_err)?;
                let arr = self.vec_to_array(splat, i64_t, 4)?;
                Ok(Some(arr.into()))
            }
            Builtin::SimdSplatU32x8 | Builtin::SimdSplatI32x8 => {
                let HirArg::Value(x_e) = &args[0] else {
                    unreachable!();
                };
                let x = self.lower_expr(x_e)?.unwrap().into_int_value();
                let vty = i32_t.vec_type(8);
                let ins = self
                    .builder
                    .build_insert_element(vty.get_undef(), x, i32_t.const_zero(), "splat0")
                    .map_err(b_err)?;
                let splat = self
                    .builder
                    .build_shuffle_vector(ins, vty.get_undef(), i32_t.vec_type(8).const_zero(), "splat")
                    .map_err(b_err)?;
                let arr = self.vec_to_array(splat, i32_t, 8)?;
                Ok(Some(arr.into()))
            }

            // Lane compare (<) to all-1s / all-0s mask
            Builtin::SimdCmpLtU64x4 | Builtin::SimdCmpLtI64x4 => {
                let pred = if matches!(builtin, Builtin::SimdCmpLtU64x4) {
                    IntPredicate::ULT
                } else {
                    IntPredicate::SLT
                };
                let a = self.lower_arg_vec(&args[0], i64_t, 4)?;
                let b = self.lower_arg_vec(&args[1], i64_t, 4)?;
                let cmp = self
                    .builder
                    .build_int_compare(pred, a, b, "simd.lt")
                    .map_err(b_err)?;
                let mask = self
                    .builder
                    .build_int_s_extend(cmp, i64_t.vec_type(4), "simd.mask")
                    .map_err(b_err)?;
                let arr = self.vec_to_array(mask, i64_t, 4)?;
                Ok(Some(arr.into()))
            }
            Builtin::SimdCmpLtU32x8 | Builtin::SimdCmpLtI32x8 => {
                let pred = if matches!(builtin, Builtin::SimdCmpLtU32x8) {
                    IntPredicate::ULT
                } else {
                    IntPredicate::SLT
                };
                let a = self.lower_arg_vec(&args[0], i32_t, 8)?;
                let b = self.lower_arg_vec(&args[1], i32_t, 8)?;
                let cmp = self
                    .builder
                    .build_int_compare(pred, a, b, "simd.lt")
                    .map_err(b_err)?;
                let mask = self
                    .builder
                    .build_int_s_extend(cmp, i32_t.vec_type(8), "simd.mask")
                    .map_err(b_err)?;
                let arr = self.vec_to_array(mask, i32_t, 8)?;
                Ok(Some(arr.into()))
            }

            // Blend / select: sign bit of `mask` picks `b_true` (1) or `a_false` (0)
            Builtin::SimdBlendU64x4 | Builtin::SimdBlendI64x4 => {
                let mask = self.lower_arg_vec(&args[0], i64_t, 4)?;
                let a_false = self.lower_arg_vec(&args[1], i64_t, 4)?;
                let b_true = self.lower_arg_vec(&args[2], i64_t, 4)?;
                let cond = self
                    .builder
                    .build_int_compare(IntPredicate::SLT, mask, i64_t.vec_type(4).const_zero(), "simd.msb")
                    .map_err(b_err)?;
                let sel = self
                    .builder
                    .build_select(cond, b_true, a_false, "simd.blend")
                    .map_err(b_err)?
                    .into_vector_value();
                let arr = self.vec_to_array(sel, i64_t, 4)?;
                Ok(Some(arr.into()))
            }
            Builtin::SimdBlendU32x8 | Builtin::SimdBlendI32x8 => {
                let mask = self.lower_arg_vec(&args[0], i32_t, 8)?;
                let a_false = self.lower_arg_vec(&args[1], i32_t, 8)?;
                let b_true = self.lower_arg_vec(&args[2], i32_t, 8)?;
                let cond = self
                    .builder
                    .build_int_compare(IntPredicate::SLT, mask, i32_t.vec_type(8).const_zero(), "simd.msb")
                    .map_err(b_err)?;
                let sel = self
                    .builder
                    .build_select(cond, b_true, a_false, "simd.blend")
                    .map_err(b_err)?
                    .into_vector_value();
                let arr = self.vec_to_array(sel, i32_t, 8)?;
                Ok(Some(arr.into()))
            }

            // Min / Max
            Builtin::SimdMinU64x4
            | Builtin::SimdMaxU64x4
            | Builtin::SimdMinI64x4
            | Builtin::SimdMaxI64x4 => {
                let pred = match builtin {
                    Builtin::SimdMinU64x4 => IntPredicate::ULT,
                    Builtin::SimdMaxU64x4 => IntPredicate::UGT,
                    Builtin::SimdMinI64x4 => IntPredicate::SLT,
                    Builtin::SimdMaxI64x4 => IntPredicate::SGT,
                    _ => unreachable!(),
                };
                let a = self.lower_arg_vec(&args[0], i64_t, 4)?;
                let b = self.lower_arg_vec(&args[1], i64_t, 4)?;
                let cond = self
                    .builder
                    .build_int_compare(pred, a, b, "simd.mm")
                    .map_err(b_err)?;
                let res = self
                    .builder
                    .build_select(cond, a, b, "simd.minmax")
                    .map_err(b_err)?
                    .into_vector_value();
                let arr = self.vec_to_array(res, i64_t, 4)?;
                Ok(Some(arr.into()))
            }
            Builtin::SimdMinU32x8
            | Builtin::SimdMaxU32x8
            | Builtin::SimdMinI32x8
            | Builtin::SimdMaxI32x8 => {
                let pred = match builtin {
                    Builtin::SimdMinU32x8 => IntPredicate::ULT,
                    Builtin::SimdMaxU32x8 => IntPredicate::UGT,
                    Builtin::SimdMinI32x8 => IntPredicate::SLT,
                    Builtin::SimdMaxI32x8 => IntPredicate::SGT,
                    _ => unreachable!(),
                };
                let a = self.lower_arg_vec(&args[0], i32_t, 8)?;
                let b = self.lower_arg_vec(&args[1], i32_t, 8)?;
                let cond = self
                    .builder
                    .build_int_compare(pred, a, b, "simd.mm")
                    .map_err(b_err)?;
                let res = self
                    .builder
                    .build_select(cond, a, b, "simd.minmax")
                    .map_err(b_err)?
                    .into_vector_value();
                let arr = self.vec_to_array(res, i32_t, 8)?;
                Ok(Some(arr.into()))
            }

            // Movemask (MSB of each lane -> bitmask in u32) via vmovmskpd / vmovmskps
            Builtin::SimdMovemaskU64x4 | Builtin::SimdMovemaskI64x4 => {
                let mask = self.lower_arg_vec(&args[0], i64_t, 4)?;
                let v4f64 = self.ctx.f64_type().vec_type(4);
                let as_f64 = self
                    .builder
                    .build_bit_cast(mask, v4f64, "simd.m4f")
                    .map_err(b_err)?;
                let movmsk = self.get_or_declare_avx_movmsk_pd_256();
                let m32 = self
                    .builder
                    .build_call(movmsk, &[as_f64.into()], "simd.m32")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                Ok(Some(m32))
            }
            Builtin::SimdMovemaskU32x8 | Builtin::SimdMovemaskI32x8 => {
                let mask = self.lower_arg_vec(&args[0], i32_t, 8)?;
                let v8f32 = self.ctx.f32_type().vec_type(8);
                let as_f32 = self
                    .builder
                    .build_bit_cast(mask, v8f32, "simd.m8f")
                    .map_err(b_err)?;
                let movmsk = self.get_or_declare_avx_movmsk_ps_256();
                let m32 = self
                    .builder
                    .build_call(movmsk, &[as_f32.into()], "simd.m32")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                Ok(Some(m32))
            }

            // Variable permute by index vector via AVX2 `vpermd` (`llvm.x86.avx2.permd`)
            Builtin::SimdPermuteU64x4 | Builtin::SimdPermuteI64x4 => {
                let v = self.lower_arg_vec(&args[0], i64_t, 4)?;
                let idx4 = self.lower_arg_vec(&args[1], i32_t, 4)?;
                let one4 = VectorType::const_vector(&[
                    i32_t.const_int(1, false),
                    i32_t.const_int(1, false),
                    i32_t.const_int(1, false),
                    i32_t.const_int(1, false),
                ]);
                let lo_idx = self
                    .builder
                    .build_int_add(idx4, idx4, "p64.lo")
                    .map_err(b_err)?;
                let hi_idx = self
                    .builder
                    .build_or(lo_idx, one4, "p64.hi")
                    .map_err(b_err)?;
                let interleave = VectorType::const_vector(&[
                    i32_t.const_int(0, false),
                    i32_t.const_int(4, false),
                    i32_t.const_int(1, false),
                    i32_t.const_int(5, false),
                    i32_t.const_int(2, false),
                    i32_t.const_int(6, false),
                    i32_t.const_int(3, false),
                    i32_t.const_int(7, false),
                ]);
                let idx8 = self
                    .builder
                    .build_shuffle_vector(lo_idx, hi_idx, interleave, "p64.idx8")
                    .map_err(b_err)?;
                let v8 = self
                    .builder
                    .build_bit_cast(v, i32_t.vec_type(8), "p64.v8")
                    .map_err(b_err)?
                    .into_vector_value();
                let permd = self.get_or_declare_avx2_permd();
                let perm8 = self
                    .builder
                    .build_call(permd, &[v8.into(), idx8.into()], "p64.res8")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_vector_value();
                let perm4 = self
                    .builder
                    .build_bit_cast(perm8, i64_t.vec_type(4), "p64.res4")
                    .map_err(b_err)?
                    .into_vector_value();
                let arr = self.vec_to_array(perm4, i64_t, 4)?;
                Ok(Some(arr.into()))
            }
            Builtin::SimdPermuteU32x8 | Builtin::SimdPermuteI32x8 => {
                let v = self.lower_arg_vec(&args[0], i32_t, 8)?;
                let idx = self.lower_arg_vec(&args[1], i32_t, 8)?;
                let permd = self.get_or_declare_avx2_permd();
                let perm = self
                    .builder
                    .build_call(permd, &[v.into(), idx.into()], "p32.res")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_vector_value();
                let arr = self.vec_to_array(perm, i32_t, 8)?;
                Ok(Some(arr.into()))
            }

            // Compress-store (emulated on AVX2 via static permute table + `vpermd` + unaligned store)
            Builtin::SimdCompressStoreU64x4
            | Builtin::SimdCompressStoreI64x4
            | Builtin::SimdCompressStoreRightU64x4
            | Builtin::SimdCompressStoreRightI64x4 => {
                let is_right = matches!(
                    builtin,
                    Builtin::SimdCompressStoreRightU64x4 | Builtin::SimdCompressStoreRightI64x4
                );
                let (HirArg::Value(p_e), HirArg::Value(m_e)) = (&args[0], &args[2]) else {
                    unreachable!();
                };
                let raw_addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let addr = if is_right {
                    self.builder
                        .build_int_sub(raw_addr, i64_t.const_int(32, false), "cs64.raddr")
                        .map_err(b_err)?
                } else {
                    raw_addr
                };
                let v = self.lower_arg_vec(&args[1], i64_t, 4)?;
                let mask = self.lower_expr(m_e)?.unwrap().into_int_value();
                let m4 = self
                    .builder
                    .build_and(mask, i32_t.const_int(0xF, false), "cs64.m4")
                    .map_err(b_err)?;
                let m64 = self
                    .builder
                    .build_int_z_extend(m4, i64_t, "cs64.idx")
                    .map_err(b_err)?;
                let tbl = if is_right {
                    self.get_or_emit_compress_table_64_right()
                } else {
                    self.get_or_emit_compress_table_64()
                };
                let v8i32 = i32_t.vec_type(8);
                let entry_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(
                            v8i32.array_type(16),
                            tbl.as_pointer_value(),
                            &[i64_t.const_zero(), m64],
                            "cs64.tp",
                        )
                        .map_err(b_err)?
                };
                let perm_idx = self
                    .builder
                    .build_load(v8i32, entry_ptr, "cs64.perm")
                    .map_err(b_err)?
                    .into_vector_value();
                let v8 = self
                    .builder
                    .build_bit_cast(v, v8i32, "cs64.v8")
                    .map_err(b_err)?
                    .into_vector_value();
                let permd = self.get_or_declare_avx2_permd();
                let compacted8 = self
                    .builder
                    .build_call(permd, &[v8.into(), perm_idx.into()], "cs64.c8")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_vector_value();
                let dst = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "cs64.dst")
                    .map_err(b_err)?;
                let st = self.builder.build_store(dst, compacted8).map_err(b_err)?;
                let _ = st.set_alignment(1);
                let ctpop = self.get_or_declare_ctpop_i32();
                let cnt32 = self
                    .builder
                    .build_call(ctpop, &[m4.into()], "cs64.cnt32")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();
                let cnt = self
                    .builder
                    .build_int_z_extend(cnt32, i64_t, "cs64.cnt")
                    .map_err(b_err)?;
                Ok(Some(cnt.into()))
            }
            Builtin::SimdCompressStoreU32x8
            | Builtin::SimdCompressStoreI32x8
            | Builtin::SimdCompressStoreRightU32x8
            | Builtin::SimdCompressStoreRightI32x8 => {
                let is_right = matches!(
                    builtin,
                    Builtin::SimdCompressStoreRightU32x8 | Builtin::SimdCompressStoreRightI32x8
                );
                let (HirArg::Value(p_e), HirArg::Value(m_e)) = (&args[0], &args[2]) else {
                    unreachable!();
                };
                let raw_addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let addr = if is_right {
                    self.builder
                        .build_int_sub(raw_addr, i64_t.const_int(32, false), "cs32.raddr")
                        .map_err(b_err)?
                } else {
                    raw_addr
                };
                let v = self.lower_arg_vec(&args[1], i32_t, 8)?;
                let mask = self.lower_expr(m_e)?.unwrap().into_int_value();
                let m8 = self
                    .builder
                    .build_and(mask, i32_t.const_int(0xFF, false), "cs32.m8")
                    .map_err(b_err)?;
                let m64 = self
                    .builder
                    .build_int_z_extend(m8, i64_t, "cs32.idx")
                    .map_err(b_err)?;
                let tbl = if is_right {
                    self.get_or_emit_compress_table_32_right()
                } else {
                    self.get_or_emit_compress_table_32()
                };
                let v8i8 = self.ctx.i8_type().vec_type(8);
                let entry_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(
                            v8i8.array_type(256),
                            tbl.as_pointer_value(),
                            &[i64_t.const_zero(), m64],
                            "cs32.tp",
                        )
                        .map_err(b_err)?
                };
                let perm8 = self
                    .builder
                    .build_load(v8i8, entry_ptr, "cs32.perm8")
                    .map_err(b_err)?
                    .into_vector_value();
                let perm32 = self
                    .builder
                    .build_int_z_extend(perm8, i32_t.vec_type(8), "cs32.perm32")
                    .map_err(b_err)?;
                let permd = self.get_or_declare_avx2_permd();
                let compacted = self
                    .builder
                    .build_call(permd, &[v.into(), perm32.into()], "cs32.c")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_vector_value();
                let dst = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "cs32.dst")
                    .map_err(b_err)?;
                let st = self.builder.build_store(dst, compacted).map_err(b_err)?;
                let _ = st.set_alignment(1);
                let ctpop = self.get_or_declare_ctpop_i32();
                let cnt32 = self
                    .builder
                    .build_call(ctpop, &[m8.into()], "cs32.cnt32")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();
                let cnt = self
                    .builder
                    .build_int_z_extend(cnt32, i64_t, "cs32.cnt")
                    .map_err(b_err)?;
                Ok(Some(cnt.into()))
            }

            _ => unreachable!("unexpected builtin in lower_simd_builtin: {builtin:?}"),
        }
    }
}
