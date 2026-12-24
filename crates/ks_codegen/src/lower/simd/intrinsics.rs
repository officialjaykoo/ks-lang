//! Internal AVX2 SIMD builtins for stdlib (Stage 3.6; prelude-only).
//!
//! All 256-bit operations are gated on `self.has_avx2` at compile time so a
//! non-AVX2 target never emits `llvm.x86.avx2.*` intrinsics or 256-bit vector
//! ops. Values cross KS-Lang boundaries as `Array[u64|i64, 4]` or
//! `Array[u32|i32, 8]` and convert to/from `<4 x i64>` / `<8 x i32>` via
//! `extractvalue`/`insertelement` (folded away by LLVM SROA/InstCombine).

use inkwell::types::IntType;
use inkwell::values::{
    ArrayValue, BasicValue, BasicValueEnum, FunctionValue, VectorValue,
};
use inkwell::AddressSpace;
use ks_mir::Builtin;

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
        args: super::BuiltinArgs<'_, 'ctx>,
        idx: usize,
        elem_ty: IntType<'ctx>,
        lanes: u32,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let arr = self.eval_builtin_val(args, idx)?.into_array_value();
        self.array_to_vec(arr, elem_ty, lanes)
    }

    fn trap_for_no_avx2(
        &self,
        ret: Option<BasicValueEnum<'ctx>>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        self.emit_stop_and_go_on("this CPU has no AVX2", &[])?;
        Ok(ret)
    }

    pub(in crate::lower) fn lower_simd_builtin(
        &mut self,
        builtin: &Builtin,
        args: super::BuiltinArgs<'_, 'ctx>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let i32_t = self.ctx.i32_type();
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
                let x = self.eval_builtin_val(args, 0)?.into_int_value();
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
                Builtin::SimdStoreU32x8 => None,
                _ => Some(i32_t.array_type(8).const_zero().into()),
            };
            return self.trap_for_no_avx2(zero_ret);
        }

        match builtin {
            Builtin::SimdLoadU32x8 => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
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

            Builtin::SimdStoreU32x8 => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let vec = self.lower_arg_vec(args, 1, i32_t, 8)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "simd.sp")
                    .map_err(b_err)?;
                let st = self.builder.build_store(ptr, vec).map_err(b_err)?;
                let _ = st.set_alignment(1);
                Ok(None)
            }






            Builtin::SimdPermuteU32x8 => {
                let v = self.lower_arg_vec(args, 0, i32_t, 8)?;
                let idx = self.lower_arg_vec(args, 1, i32_t, 8)?;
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


            _ => unreachable!("unexpected builtin in lower_simd_builtin: {builtin:?}"),
        }
    }
}
