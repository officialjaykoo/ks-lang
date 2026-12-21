use inkwell::types::{BasicType, VectorType};
use inkwell::values::{BasicValue, BasicValueEnum, IntValue, PointerValue, VectorValue};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate};
use ks_sema::{HirExpr, HirExprKind, HirPlace, SimdOp, Ty};
use ks_syntax::{BinOp, UnaryOp};

use crate::CodegenError;

use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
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

    pub(super) fn emit_simd_bounds_check(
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
        self.emit_flush_and_trap()?;

        self.builder.position_at_end(ok_bb);
        Ok(())
    }

    fn simd_buf_ptr_len_from_val(
        &mut self,
        src: &'a HirExpr,
    ) -> Result<(PointerValue<'ctx>, IntValue<'ctx>, Option<PointerValue<'ctx>>), CodegenError> {
        let i64_t = self.ctx.i64_type();
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        match &src.ty {
            Ty::Slice(_) | Ty::SliceMut(_) => {
                let sv = self.lower_expr(src)?.unwrap().into_struct_value();
                let p = self
                    .builder
                    .build_extract_value(sv, 0, "simd.sp")
                    .map_err(b_err)?
                    .into_pointer_value();
                let l = self
                    .builder
                    .build_extract_value(sv, 1, "simd.sl")
                    .map_err(b_err)?
                    .into_int_value();
                Ok((p, l, None))
            }
            Ty::Array { len, .. } => {
                let ptr = match &src.kind {
                    HirExprKind::Place(place) => self.lower_place_ptr(place)?,
                    _ => {
                        let slot = self.build_entry_alloca_for_ty(&src.ty, "simd.arr")?;
                        self.lower_expr_into(src, slot)?;
                        slot
                    }
                };
                Ok((ptr, i64_t.const_int(*len as u64, false), None))
            }
            Ty::Struct(sid) => {
                let sty = self.struct_types[*sid];
                let (slot, temp_drop) = match &src.kind {
                    HirExprKind::Place(place) => (self.lower_place_ptr(place)?, None),
                    _ => {
                        let s = self.build_entry_alloca_for_ty(&src.ty, "simd.lst")?;
                        self.lower_expr_into(src, s)?;
                        let td = if self.hir.ty_needs_drop(&src.ty) {
                            Some(s)
                        } else {
                            None
                        };
                        (s, td)
                    }
                };
                let p_fi = self.struct_field_indices[*sid][0];
                let l_fi = self.struct_field_indices[*sid][1];
                let p = self
                    .builder
                    .build_load(
                        ptr_t,
                        self.builder
                            .build_struct_gep(sty, slot, p_fi, "simd.lp")
                            .map_err(b_err)?,
                        "simd.ldp",
                    )
                    .map_err(b_err)?
                    .into_pointer_value();
                let l = self
                    .builder
                    .build_load(
                        i64_t,
                        self.builder
                            .build_struct_gep(sty, slot, l_fi, "simd.ll")
                            .map_err(b_err)?,
                        "simd.ldl",
                    )
                    .map_err(b_err)?
                    .into_int_value();
                Ok((p, l, temp_drop))
            }
            _ => unreachable!("unsupported SIMD load source"),
        }
    }

    fn simd_buf_ptr_len_from_place(
        &mut self,
        place: &'a HirPlace,
    ) -> Result<(PointerValue<'ctx>, IntValue<'ctx>), CodegenError> {
        let i64_t = self.ctx.i64_type();
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let slot = self.lower_place_ptr(place)?;
        match &place.ty {
            Ty::SliceMut(_) => {
                let sty = self.lower_ty(&place.ty).into_struct_type();
                let p = self
                    .builder
                    .build_load(
                        ptr_t,
                        self.builder
                            .build_struct_gep(sty, slot, 0, "simd.mp")
                            .map_err(b_err)?,
                        "simd.mdp",
                    )
                    .map_err(b_err)?
                    .into_pointer_value();
                let l = self
                    .builder
                    .build_load(
                        i64_t,
                        self.builder
                            .build_struct_gep(sty, slot, 1, "simd.ml")
                            .map_err(b_err)?,
                        "simd.mdl",
                    )
                    .map_err(b_err)?
                    .into_int_value();
                Ok((p, l))
            }
            Ty::Array { len, .. } => Ok((slot, i64_t.const_int(*len as u64, false))),
            Ty::Struct(sid) => {
                let sty = self.struct_types[*sid];
                let p_fi = self.struct_field_indices[*sid][0];
                let l_fi = self.struct_field_indices[*sid][1];
                let p = self
                    .builder
                    .build_load(
                        ptr_t,
                        self.builder
                            .build_struct_gep(sty, slot, p_fi, "simd.lp")
                            .map_err(b_err)?,
                        "simd.ldp",
                    )
                    .map_err(b_err)?
                    .into_pointer_value();
                let l = self
                    .builder
                    .build_load(
                        i64_t,
                        self.builder
                            .build_struct_gep(sty, slot, l_fi, "simd.ll")
                            .map_err(b_err)?,
                        "simd.ldl",
                    )
                    .map_err(b_err)?
                    .into_int_value();
                Ok((p, l))
            }
            _ => unreachable!("unsupported SIMD store target"),
        }
    }

    pub(super) fn lower_simd_load(
        &mut self,
        src: &'a HirExpr,
        idx_e: &'a HirExpr,
        unchecked: bool,
        elem: &Ty,
        len: usize,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let (buf_ptr, buf_len, temp_drop) = self.simd_buf_ptr_len_from_val(src)?;
        let idx = self.lower_expr(idx_e)?.unwrap().into_int_value();
        if !unchecked {
            self.emit_simd_bounds_check(idx, buf_len, len)?;
        }
        let elem_ty = self.lower_ty(elem);
        let ep = unsafe {
            self.builder
                .build_in_bounds_gep(elem_ty, buf_ptr, &[idx], "simd.ldep")
                .map_err(b_err)?
        };
        let vty = self.vec_type_for(elem, len as u32);
        let v = self
            .builder
            .build_load(vty, ep, "simd.ld")
            .map_err(b_err)?;
        if let Some(iv) = v.as_instruction_value() {
            let _ = iv.set_alignment(Self::elem_align(elem));
        }
        if let Some(slot) = temp_drop {
            self.emit_drop_in_place(slot, &src.ty)?;
        }
        Ok(v)
    }

    pub(super) fn lower_simd_store(
        &mut self,
        vec_e: &'a HirExpr,
        dst_place: &'a HirPlace,
        idx_e: &'a HirExpr,
        unchecked: bool,
        elem: &Ty,
        len: usize,
    ) -> Result<(), CodegenError> {
        let v = self.lower_expr(vec_e)?.unwrap().into_vector_value();
        let (buf_ptr, buf_len) = self.simd_buf_ptr_len_from_place(dst_place)?;
        let idx = self.lower_expr(idx_e)?.unwrap().into_int_value();
        if !unchecked {
            self.emit_simd_bounds_check(idx, buf_len, len)?;
        }
        let elem_ty = self.lower_ty(elem);
        let ep = unsafe {
            self.builder
                .build_in_bounds_gep(elem_ty, buf_ptr, &[idx], "simd.step")
                .map_err(b_err)?
        };
        let st = self.builder.build_store(ep, v).map_err(b_err)?;
        let _ = st.set_alignment(Self::elem_align(elem));
        Ok(())
    }

    pub(super) fn lower_simd_unary(
        &mut self,
        op: UnaryOp,
        inner: &'a HirExpr,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let v = self.lower_expr(inner)?.unwrap().into_vector_value();
        self.emit_simd_unary_val(op, &inner.ty, v)
    }

    pub(super) fn emit_simd_unary_val(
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

    pub(super) fn lower_simd_binary(
        &mut self,
        op: BinOp,
        lhs: &'a HirExpr,
        rhs: &'a HirExpr,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let lv = self.lower_expr(lhs)?.unwrap().into_vector_value();
        let r_raw = self.lower_expr(rhs)?.unwrap();
        self.emit_simd_binary_val(op, &lhs.ty, &rhs.ty, lv, r_raw)
    }

    pub(super) fn emit_simd_binary_val(
        &mut self,
        op: BinOp,
        lhs_ty: &Ty,
        rhs_ty: &Ty,
        lv: VectorValue<'ctx>,
        r_raw: BasicValueEnum<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let out: VectorValue<'ctx> = match lhs_ty {
            Ty::Mask { len, .. } => {
                let rv = r_raw.into_vector_value();
                let m_i8_ty = self.ctx.i8_type().vec_type(*len as u32);
                match op {
                    BinOp::BitAnd => self.builder.build_and(lv, rv, "mask.and").map_err(b_err)?,
                    BinOp::BitOr => self.builder.build_or(lv, rv, "mask.or").map_err(b_err)?,
                    BinOp::BitXor => self.builder.build_xor(lv, rv, "mask.xor").map_err(b_err)?,
                    BinOp::Eq => {
                        let c = self
                            .builder
                            .build_int_compare(IntPredicate::EQ, lv, rv, "mask.eq")
                            .map_err(b_err)?;
                        self.builder
                            .build_int_s_extend(c, m_i8_ty, "mask.eq8")
                            .map_err(b_err)?
                    }
                    BinOp::Ne => {
                        let c = self
                            .builder
                            .build_int_compare(IntPredicate::NE, lv, rv, "mask.ne")
                            .map_err(b_err)?;
                        self.builder
                            .build_int_s_extend(c, m_i8_ty, "mask.ne8")
                            .map_err(b_err)?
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
                    let m_i8_ty = self.ctx.i8_type().vec_type(w);
                    if elem.is_float() {
                        match op {
                            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                                let fv = match op {
                                    BinOp::Add => self.builder.build_float_add(lv, rv, "simd.fadd"),
                                    BinOp::Sub => self.builder.build_float_sub(lv, rv, "simd.fsub"),
                                    BinOp::Mul => self.builder.build_float_mul(lv, rv, "simd.fmul"),
                                    BinOp::Div => self.builder.build_float_div(lv, rv, "simd.fdiv"),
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
                                self.builder
                                    .build_int_s_extend(cmp, m_i8_ty, "simd.fmask")
                                    .map_err(b_err)?
                            }
                            _ => unreachable!(),
                        }
                    } else {
                        let unsigned = elem.is_unsigned_int();
                        match op {
                            BinOp::Add => self.builder.build_int_add(lv, rv, "simd.add").map_err(b_err)?,
                            BinOp::Sub => self.builder.build_int_sub(lv, rv, "simd.sub").map_err(b_err)?,
                            BinOp::Mul => self.builder.build_int_mul(lv, rv, "simd.mul").map_err(b_err)?,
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
                                self.builder
                                    .build_int_s_extend(cmp, m_i8_ty, "simd.imask")
                                    .map_err(b_err)?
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

    pub(super) fn lower_simd_op(
        &mut self,
        op: &SimdOp,
        args: &'a [HirExpr],
        res_ty: &Ty,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let mut vals = Vec::with_capacity(args.len());
        let mut tys = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.lower_expr(a)?.unwrap());
            tys.push(a.ty.clone());
        }
        self.emit_simd_op_vals(op, &vals, &tys, res_ty)
    }

    pub(super) fn emit_simd_op_vals(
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
                let vty = self.vec_type_for(elem, *len as u32);
                let suf = Self::llvm_elem_suffix(elem);
                let op_name = if elem.is_float() {
                    if *op == SimdOp::Min { "minnum" } else { "maxnum" }
                } else if elem.is_signed_int() {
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
                        SimdOp::ReduceMin if elem.is_float() => "fmin",
                        SimdOp::ReduceMax if elem.is_float() => "fmax",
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
            SimdOp::TableLookup => {
                // Per-16-byte-half lookup: for lane i, half = i & !15; if idx[i] < 16 -> tbl[half + idx[i]], else 0.
                let Ty::Simd { len, .. } = res_ty else {
                    unreachable!()
                };
                let tbl = arg_vals[0].into_vector_value();
                let idx = arg_vals[1].into_vector_value();
                let i8_t = self.ctx.i8_type();
                let w = *len as u32;
                let vty = i8_t.vec_type(w);
                let triple = self.module.get_triple().as_str().to_string_lossy().into_owned();
                let is_x86 = triple.starts_with("x86_64") || triple.starts_with("i686");
                if is_x86 && self.has_avx2 && (*len == 16 || *len == 32) {
                    // Force idx >= 16 to 0x80 so pshufb zeroes out-of-range lanes (matching portable fallback).
                    let lim_v = self.splat_basic(i8_t.const_int(16, false).into(), w)?;
                    let oob = self
                        .builder
                        .build_int_compare(IntPredicate::UGE, idx, lim_v, "tbl.oob")
                        .map_err(b_err)?;
                    let hi_v = self.splat_basic(i8_t.const_int(0x80, false).into(), w)?;
                    let safe_idx = self
                        .builder
                        .build_select(oob, hi_v, idx, "tbl.sidx")
                        .map_err(b_err)?
                        .into_vector_value();
                    let intr = if *len == 16 {
                        "llvm.x86.ssse3.pshuf.b.128"
                    } else {
                        "llvm.x86.avx2.pshuf.b"
                    };
                    Ok(self
                        .simd_intrinsic_binary(intr, vty, tbl, safe_idx, "simd.tbl")?
                        .into())
                } else {
                    // Portable fallback with identical per-16-byte-half semantics.
                    let mut out = vty.const_zero();
                    let limit = i8_t.const_int(16, false);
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
