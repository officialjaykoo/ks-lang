use inkwell::values::{BasicValueEnum, IntValue};
use inkwell::{FloatPredicate, IntPredicate};

use ks_sema::{CastKind, HirArg, HirExpr, Ty};

use crate::CodegenError;

use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn lower_cast(
        &mut self,
        inner: &'a HirExpr,
        to: &Ty,
        kind: CastKind,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let v = self.lower_expr(inner)?.unwrap();
        let res = self.emit_cast_value(v, &inner.ty, to, kind)?;
        Ok(Some(res))
    }

    pub(super) fn emit_cast_value(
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
        // Float -> Int/Char (with saturating clamp for CastKind::Truncated)
        if from.is_float() && (to.is_int() || *to == Ty::Char) {
            let fv = v.into_float_value();
            let it = self.lower_ty(to).into_int_type();
            if kind == CastKind::Truncated {
                let ft = fv.get_type();
                let (min_f, max_f) = float_bounds_for_int(to);
                let is_nan = self
                    .builder
                    .build_float_compare(FloatPredicate::UNO, fv, fv, "isnan")
                    .map_err(b_err)?;
                let zero_f = ft.const_float(0.0);
                let fv_no_nan = self
                    .builder
                    .build_select(is_nan, zero_f, fv, "no_nan")
                    .map_err(b_err)?
                    .into_float_value();
                let lo_c = ft.const_float(min_f);
                let hi_c = ft.const_float(max_f);
                let below = self
                    .builder
                    .build_float_compare(FloatPredicate::OLT, fv_no_nan, lo_c, "below")
                    .map_err(b_err)?;
                let c1 = self
                    .builder
                    .build_select(below, lo_c, fv_no_nan, "cl_lo")
                    .map_err(b_err)?
                    .into_float_value();
                let above = self
                    .builder
                    .build_float_compare(FloatPredicate::OGT, c1, hi_c, "above")
                    .map_err(b_err)?;
                let clamped = self
                    .builder
                    .build_select(above, hi_c, c1, "cl_hi")
                    .map_err(b_err)?
                    .into_float_value();
                return if to.is_signed_int() {
                    Ok(self
                        .builder
                        .build_float_to_signed_int(clamped, it, "fptosi")
                        .map_err(b_err)?
                        .into())
                } else {
                    Ok(self
                        .builder
                        .build_float_to_unsigned_int(clamped, it, "fptoui")
                        .map_err(b_err)?
                        .into())
                };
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

    /// Lowers `x.try_to_T()` -> `Option[T]` (`Some(casted)` if in range, `None` otherwise).
    pub(super) fn lower_try_cast(
        &mut self,
        inner: &'a HirExpr,
        to: &Ty,
        option_enum_id: usize,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let v = self.lower_expr(inner)?.unwrap();
        let in_range: IntValue<'ctx> = if inner.ty.is_int() && (to.is_int() || *to == Ty::Char) {
            let i128_t = self.ctx.i128_type();
            let iv = v.into_int_value();
            let wide = if inner.ty.int_bits().unwrap() < 128 {
                if inner.ty.is_signed_int() {
                    self.builder.build_int_s_extend(iv, i128_t, "w_sext").map_err(b_err)?
                } else {
                    self.builder.build_int_z_extend(iv, i128_t, "w_zext").map_err(b_err)?
                }
            } else {
                iv
            };
            if *to == Ty::Char {
                let ge0 = if inner.ty.is_signed_int() {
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
            } else {
                let (min_i, max_i) = int_bounds_i128(to);
                let min_c = i128_const(self.ctx, min_i);
                let max_c = i128_const(self.ctx, max_i);
                let ge_min = if inner.ty.is_signed_int() {
                    self.builder
                        .build_int_compare(IntPredicate::SGE, wide, min_c, "ge_min")
                        .map_err(b_err)?
                } else {
                    self.ctx.bool_type().const_int(1, false)
                };
                let le_max = if inner.ty.is_signed_int() {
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
        } else if inner.ty.is_float() && to.is_int() {
            let fv = v.into_float_value();
            let ft = fv.get_type();
            let (min_f, max_f) = float_bounds_for_int(to);
            let ord = self
                .builder
                .build_float_compare(FloatPredicate::ORD, fv, fv, "ord")
                .map_err(b_err)?;
            let ge = self
                .builder
                .build_float_compare(FloatPredicate::OGE, fv, ft.const_float(min_f), "fge")
                .map_err(b_err)?;
            let le = self
                .builder
                .build_float_compare(FloatPredicate::OLE, fv, ft.const_float(max_f), "fle")
                .map_err(b_err)?;
            let a = self.builder.build_and(ord, ge, "fa").map_err(b_err)?;
            self.builder.build_and(a, le, "f_ok").map_err(b_err)?
        } else {
            self.ctx.bool_type().const_int(1, false)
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
        let casted = self.emit_cast_value(v, &inner.ty, to, CastKind::Normal)?;
        let tag_ptr = self
            .builder
            .build_struct_gep(ety, res_slot, 0, "tc.tag")
            .map_err(b_err)?;
        self.builder
            .build_store(tag_ptr, self.ctx.i32_type().const_int(0, false))
            .map_err(b_err)?;
        let pay_ptr = self
            .builder
            .build_struct_gep(ety, res_slot, 1, "tc.pay")
            .map_err(b_err)?;
        let vty = self.variant_types[option_enum_id][0];
        let fptr = self
            .builder
            .build_struct_gep(vty, pay_ptr, 0, "tc.f")
            .map_err(b_err)?;
        self.builder.build_store(fptr, casted).map_err(b_err)?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(b_err)?;

        // None (variant 1)
        self.builder.position_at_end(none_bb);
        let tag_ptr2 = self
            .builder
            .build_struct_gep(ety, res_slot, 0, "tc.ntag")
            .map_err(b_err)?;
        self.builder
            .build_store(tag_ptr2, self.ctx.i32_type().const_int(1, false))
            .map_err(b_err)?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(merge_bb);
        let out = self
            .builder
            .build_load(ety, res_slot, "trycast.val")
            .map_err(b_err)?;
        Ok(Some(out))
    }

    /// Allocates a temporary NUL-terminated C string from a fat-pointer `Str` (`{ ptr, i64 }`).
    fn build_cstr_from_str(
        &mut self,
        s_fat: BasicValueEnum<'ctx>,
    ) -> Result<inkwell::values::PointerValue<'ctx>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let i8_t = self.ctx.i8_type();
        let sv = s_fat.into_struct_value();
        let s_ptr = self
            .builder
            .build_extract_value(sv, 0, "cs.p")
            .map_err(b_err)?
            .into_pointer_value();
        let s_len = self
            .builder
            .build_extract_value(sv, 1, "cs.l")
            .map_err(b_err)?
            .into_int_value();
        let alloc_sz = self
            .builder
            .build_int_add(s_len, i64_t.const_int(1, false), "cs.sz")
            .map_err(b_err)?;
        let buf = self
            .builder
            .build_call(self.malloc, &[alloc_sz.into()], "cs.buf")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        self.builder
            .build_memcpy(buf, 1, s_ptr, 1, s_len)
            .map_err(b_err)?;
        let nul_ptr = unsafe {
            self.builder
                .build_in_bounds_gep(i8_t, buf, &[s_len], "cs.nul")
                .map_err(b_err)?
        };
        self.builder
            .build_store(nul_ptr, i8_t.const_zero())
            .map_err(b_err)?;
        Ok(buf)
    }

    pub(super) fn lower_io_println(
        &mut self,
        args: &'a [HirArg],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let HirArg::Value(s_e) = &args[0] else {
            unreachable!()
        };
        let s = self.lower_expr(s_e)?.unwrap().into_struct_value();
        let s_ptr = self
            .builder
            .build_extract_value(s, 0, "pl.p")
            .map_err(b_err)?;
        let s_len = self
            .builder
            .build_extract_value(s, 1, "pl.l")
            .map_err(b_err)?
            .into_int_value();
        let len_i32 = self
            .builder
            .build_int_truncate(s_len, self.ctx.i32_type(), "pl.l32")
            .map_err(b_err)?;
        let fmt = match self.fmt_str_ln {
            Some(p) => p,
            None => {
                let g = self
                    .builder
                    .build_global_string_ptr("%.*s\n", "fmt_str_ln")
                    .map_err(b_err)?;
                let p = g.as_pointer_value();
                self.fmt_str_ln = Some(p);
                p
            }
        };
        self.builder
            .build_call(self.printf, &[fmt.into(), len_i32.into(), s_ptr.into()], "")
            .map_err(b_err)?;
        Ok(None)
    }

    pub(super) fn lower_io_write_file(
        &mut self,
        args: &'a [HirArg],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let HirArg::Value(p_e) = &args[0] else {
            unreachable!()
        };
        let HirArg::Value(c_e) = &args[1] else {
            unreachable!()
        };
        let path_fat = self.lower_expr(p_e)?.unwrap();
        let content_fat = self.lower_expr(c_e)?.unwrap().into_struct_value();
        let cpath = self.build_cstr_from_str(path_fat)?;

        let i64_t = self.ctx.i64_type();
        let mode = self
            .builder
            .build_global_string_ptr("wb", "mode_wb")
            .map_err(b_err)?;
        let fp = self
            .builder
            .build_call(self.fopen, &[cpath.into(), mode.as_pointer_value().into()], "fp")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        self.builder
            .build_call(self.free, &[cpath.into()], "")
            .map_err(b_err)?;

        let is_null = self
            .builder
            .build_int_compare(
                IntPredicate::EQ,
                self.builder.build_ptr_to_int(fp, i64_t, "fpi").map_err(b_err)?,
                i64_t.const_zero(),
                "fp_null",
            )
            .map_err(b_err)?;
        let fn_val = self.current_fn();
        let err_bb = self.ctx.append_basic_block(fn_val, "wf.err");
        let ok_bb = self.ctx.append_basic_block(fn_val, "wf.ok");
        let merge_bb = self.ctx.append_basic_block(fn_val, "wf.merge");
        let res_slot = self.build_entry_alloca(self.ctx.bool_type().into(), "wf.res")?;

        self.builder
            .build_conditional_branch(is_null, err_bb, ok_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(err_bb);
        self.builder
            .build_store(res_slot, self.ctx.bool_type().const_zero())
            .map_err(b_err)?;
        self.builder.build_unconditional_branch(merge_bb).map_err(b_err)?;

        self.builder.position_at_end(ok_bb);
        let c_ptr = self
            .builder
            .build_extract_value(content_fat, 0, "wf.cp")
            .map_err(b_err)?;
        let c_len = self
            .builder
            .build_extract_value(content_fat, 1, "wf.cl")
            .map_err(b_err)?;
        self.builder
            .build_call(
                self.fwrite,
                &[c_ptr.into(), i64_t.const_int(1, false).into(), c_len.into(), fp.into()],
                "",
            )
            .map_err(b_err)?;
        self.builder
            .build_call(self.fclose, &[fp.into()], "")
            .map_err(b_err)?;
        self.builder
            .build_store(res_slot, self.ctx.bool_type().const_int(1, false))
            .map_err(b_err)?;
        self.builder.build_unconditional_branch(merge_bb).map_err(b_err)?;

        self.builder.position_at_end(merge_bb);
        let out = self
            .builder
            .build_load(self.ctx.bool_type(), res_slot, "wf.val")
            .map_err(b_err)?;
        Ok(Some(out))
    }

    pub(super) fn lower_io_read_file(
        &mut self,
        args: &'a [HirArg],
        ret_ty: &Ty,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let HirArg::Value(p_e) = &args[0] else {
            unreachable!()
        };
        let Ty::Enum(res_eid) = *ret_ty else {
            unreachable!()
        };
        let path_fat = self.lower_expr(p_e)?.unwrap();
        let cpath = self.build_cstr_from_str(path_fat)?;
        let i32_t = self.ctx.i32_type();
        let i64_t = self.ctx.i64_type();
        let i8_t = self.ctx.i8_type();

        let mode = self
            .builder
            .build_global_string_ptr("rb", "mode_rb")
            .map_err(b_err)?;
        let fp = self
            .builder
            .build_call(self.fopen, &[cpath.into(), mode.as_pointer_value().into()], "fp")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        self.builder
            .build_call(self.free, &[cpath.into()], "")
            .map_err(b_err)?;

        let is_null = self
            .builder
            .build_int_compare(
                IntPredicate::EQ,
                self.builder.build_ptr_to_int(fp, i64_t, "fpi").map_err(b_err)?,
                i64_t.const_zero(),
                "fp_null",
            )
            .map_err(b_err)?;

        let ety = self.enum_types[res_eid];
        let res_slot = self.build_entry_alloca(ety.into(), "rf.res")?;
        let fn_val = self.current_fn();
        let err_bb = self.ctx.append_basic_block(fn_val, "rf.err");
        let ok_bb = self.ctx.append_basic_block(fn_val, "rf.ok");
        let merge_bb = self.ctx.append_basic_block(fn_val, "rf.merge");

        self.builder
            .build_conditional_branch(is_null, err_bb, ok_bb)
            .map_err(b_err)?;

        // Err(IoError.NotFound) -> Result tag 1, IoError tag 0
        self.builder.position_at_end(err_bb);
        let tag_ptr = self.builder.build_struct_gep(ety, res_slot, 0, "rf.etag").map_err(b_err)?;
        self.builder.build_store(tag_ptr, i32_t.const_int(1, false)).map_err(b_err)?;
        let pay_ptr = self.builder.build_struct_gep(ety, res_slot, 1, "rf.epay").map_err(b_err)?;
        let evty = self.variant_types[res_eid][1];
        let efptr = self.builder.build_struct_gep(evty, pay_ptr, 0, "rf.ef").map_err(b_err)?;
        let Ty::Enum(io_eid) = self.hir.enums[res_eid].variants[1].fields[0].1 else {
            unreachable!()
        };
        let io_ety = self.enum_types[io_eid];
        let io_tag = self.builder.build_struct_gep(io_ety, efptr, 0, "rf.iotag").map_err(b_err)?;
        self.builder.build_store(io_tag, i32_t.const_zero()).map_err(b_err)?;
        self.builder.build_unconditional_branch(merge_bb).map_err(b_err)?;

        // Ok(buf) -> fseek(SEEK_END=2), ftell, fseek(SEEK_SET=0), malloc(sz+1), fread, buf[sz]=0, fclose
        self.builder.position_at_end(ok_bb);
        self.builder
            .build_call(
                self.fseek,
                &[fp.into(), i64_t.const_zero().into(), i32_t.const_int(2, false).into()],
                "",
            )
            .map_err(b_err)?;
        let sz = self
            .builder
            .build_call(self.ftell, &[fp.into()], "sz")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_int_value();
        self.builder
            .build_call(
                self.fseek,
                &[fp.into(), i64_t.const_zero().into(), i32_t.const_zero().into()],
                "",
            )
            .map_err(b_err)?;
        let alloc_sz = self
            .builder
            .build_int_add(sz, i64_t.const_int(1, false), "asz")
            .map_err(b_err)?;
        let buf = self
            .builder
            .build_call(self.malloc, &[alloc_sz.into()], "buf")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        self.builder
            .build_call(
                self.fread,
                &[buf.into(), i64_t.const_int(1, false).into(), sz.into(), fp.into()],
                "",
            )
            .map_err(b_err)?;
        let end_ptr = unsafe {
            self.builder
                .build_in_bounds_gep(i8_t, buf, &[sz], "endp")
                .map_err(b_err)?
        };
        self.builder.build_store(end_ptr, i8_t.const_zero()).map_err(b_err)?;
        self.builder.build_call(self.fclose, &[fp.into()], "").map_err(b_err)?;

        let otag_ptr = self.builder.build_struct_gep(ety, res_slot, 0, "rf.otag").map_err(b_err)?;
        self.builder.build_store(otag_ptr, i32_t.const_zero()).map_err(b_err)?;
        let opay_ptr = self.builder.build_struct_gep(ety, res_slot, 1, "rf.opay").map_err(b_err)?;
        let ovty = self.variant_types[res_eid][0];
        let ofptr = self.builder.build_struct_gep(ovty, opay_ptr, 0, "rf.of").map_err(b_err)?;
        let str_fat = self.build_fat_ptr(buf, sz)?;
        self.builder.build_store(ofptr, str_fat).map_err(b_err)?;
        self.builder.build_unconditional_branch(merge_bb).map_err(b_err)?;

        self.builder.position_at_end(merge_bb);
        let out = self.builder.build_load(ety, res_slot, "rf.val").map_err(b_err)?;
        Ok(Some(out))
    }

    /// Portable stdin line reader using `getchar()` into a 4096-byte buffer (works on both
    /// Windows MinGW and Linux glibc with no `stdin` ABI/macro dependency).
    pub(super) fn lower_io_read_line(
        &mut self,
        ret_ty: &Ty,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let Ty::Enum(res_eid) = *ret_ty else {
            unreachable!()
        };
        let i8_t = self.ctx.i8_type();
        let i32_t = self.ctx.i32_type();
        let i64_t = self.ctx.i64_type();
        let buf = self
            .builder
            .build_call(self.malloc, &[i64_t.const_int(4096, false).into()], "lbuf")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        let idx_slot = self.build_entry_alloca(i64_t.into(), "rl.idx")?;
        self.builder.build_store(idx_slot, i64_t.const_zero()).map_err(b_err)?;

        let fn_val = self.current_fn();
        let loop_bb = self.ctx.append_basic_block(fn_val, "rl.loop");
        let store_bb = self.ctx.append_basic_block(fn_val, "rl.store");
        let done_bb = self.ctx.append_basic_block(fn_val, "rl.done");
        self.builder.build_unconditional_branch(loop_bb).map_err(b_err)?;

        self.builder.position_at_end(loop_bb);
        let cur_idx = self
            .builder
            .build_load(i64_t, idx_slot, "rli")
            .map_err(b_err)?
            .into_int_value();
        let has_room = self
            .builder
            .build_int_compare(IntPredicate::ULT, cur_idx, i64_t.const_int(4095, false), "room")
            .map_err(b_err)?;
        let ch = self
            .builder
            .build_call(self.getchar, &[], "ch")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_int_value();
        let not_eof = self
            .builder
            .build_int_compare(IntPredicate::NE, ch, i32_t.const_int((-1i32) as u64, true), "neof")
            .map_err(b_err)?;
        let not_nl = self
            .builder
            .build_int_compare(IntPredicate::NE, ch, i32_t.const_int(b'\n' as u64, false), "nnl")
            .map_err(b_err)?;
        let c1 = self.builder.build_and(has_room, not_eof, "rc1").map_err(b_err)?;
        let cont = self.builder.build_and(c1, not_nl, "rc2").map_err(b_err)?;
        self.builder
            .build_conditional_branch(cont, store_bb, done_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(store_bb);
        let ch_i8 = self.builder.build_int_truncate(ch, i8_t, "ch8").map_err(b_err)?;
        let p = unsafe {
            self.builder
                .build_in_bounds_gep(i8_t, buf, &[cur_idx], "lp")
                .map_err(b_err)?
        };
        self.builder.build_store(p, ch_i8).map_err(b_err)?;
        let next_idx = self
            .builder
            .build_int_add(cur_idx, i64_t.const_int(1, false), "rli.n")
            .map_err(b_err)?;
        self.builder.build_store(idx_slot, next_idx).map_err(b_err)?;
        self.builder.build_unconditional_branch(loop_bb).map_err(b_err)?;

        self.builder.position_at_end(done_bb);
        let end_idx = self
            .builder
            .build_load(i64_t, idx_slot, "rl.end")
            .map_err(b_err)?
            .into_int_value();
        let end_p = unsafe {
            self.builder
                .build_in_bounds_gep(i8_t, buf, &[end_idx], "lendp")
                .map_err(b_err)?
        };
        self.builder.build_store(end_p, i8_t.const_zero()).map_err(b_err)?;

        let ety = self.enum_types[res_eid];
        let res_slot = self.build_entry_alloca(ety.into(), "rl.res")?;
        let otag_ptr = self.builder.build_struct_gep(ety, res_slot, 0, "rl.otag").map_err(b_err)?;
        self.builder.build_store(otag_ptr, i32_t.const_zero()).map_err(b_err)?;
        let opay_ptr = self.builder.build_struct_gep(ety, res_slot, 1, "rl.opay").map_err(b_err)?;
        let ovty = self.variant_types[res_eid][0];
        let ofptr = self.builder.build_struct_gep(ovty, opay_ptr, 0, "rl.of").map_err(b_err)?;
        let str_fat = self.build_fat_ptr(buf, end_idx)?;
        self.builder.build_store(ofptr, str_fat).map_err(b_err)?;
        let out = self.builder.build_load(ety, res_slot, "rl.val").map_err(b_err)?;
        Ok(Some(out))
    }
}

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

fn float_bounds_for_int(ty: &Ty) -> (f64, f64) {
    match ty {
        Ty::I8 => (i8::MIN as f64, i8::MAX as f64),
        Ty::I16 => (i16::MIN as f64, i16::MAX as f64),
        Ty::I32 => (i32::MIN as f64, i32::MAX as f64),
        Ty::I64 | Ty::Isize => (i64::MIN as f64, i64::MAX as f64),
        Ty::I128 => (i128::MIN as f64, i128::MAX as f64),
        Ty::U8 => (0.0, u8::MAX as f64),
        Ty::U16 => (0.0, u16::MAX as f64),
        Ty::U32 | Ty::Char => (0.0, u32::MAX as f64),
        Ty::U64 | Ty::Usize => (0.0, u64::MAX as f64),
        Ty::U128 => (0.0, u128::MAX as f64),
        _ => (0.0, 0.0),
    }
}
