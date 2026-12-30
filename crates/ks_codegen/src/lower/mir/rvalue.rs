use inkwell::values::{ArrayValue, BasicValue, BasicValueEnum, FunctionValue, PointerValue};
use inkwell::{FloatPredicate, IntPredicate};

use ks_mir::{AggregateKind, MirBody, MirConst, MirSliceBase, Operand, PlaceElem, Rvalue, Why};
use ks_mir::Ty;
use ks_syntax::{BinOp, UnaryOp};

use crate::CodegenError;

use super::proofs::Frame;
use crate::lower::simd::Divisor;
use super::{b_err, mir_operand_ty, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn lower_mir_operand(
        &mut self,
        op: &Operand,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        match op {
            Operand::Copy(p) | Operand::Move(p) => {
                if p.ty == Ty::Unit {
                    // Nothing is read, but the element has to be there.
                    if p.projection.iter().any(|e| matches!(e, PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..))) {
                        self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    }
                    return Ok(self.ctx.i8_type().const_zero().into());
                }
                let ptr =
                    self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let llvm_ty = self.lower_ty(&p.ty);
                let ld = self.builder.build_load(llvm_ty, ptr, "v").map_err(b_err)?;
                if let Some(iv) = ld.as_instruction_value() {
                    self.attach_mir_place_alias_md(iv, p, mir);
                }
                Ok(ld)
            }
            Operand::Const(c) => self.lower_mir_const(c),
        }
    }

    pub(super) fn lower_mir_const(&self, c: &MirConst) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        match c {
            MirConst::Int { val, ty } => {
                let it = self.lower_ty(ty).into_int_type();
                if *ty == Ty::I128 {
                    let bits = *val as u128;
                    Ok(it
                        .const_int_arbitrary_precision(&[bits as u64, (bits >> 64) as u64])
                        .into())
                } else {
                    Ok(it.const_int(*val as u64, true).into())
                }
            }
            MirConst::UInt { val, ty } => {
                let it = self.lower_ty(ty).into_int_type();
                if *ty == Ty::U128 {
                    Ok(it
                        .const_int_arbitrary_precision(&[*val as u64, (*val >> 64) as u64])
                        .into())
                } else {
                    Ok(it.const_int(*val as u64, false).into())
                }
            }
            MirConst::Float { bits, ty } => {
                if *ty == Ty::F32 {
                    let iv = self.ctx.i32_type().const_int(*bits as u32 as u64, false);
                    self.builder
                        .build_bit_cast(iv, self.ctx.f32_type(), "f32.c")
                        .map_err(b_err)
                } else {
                    let iv = self.ctx.i64_type().const_int(*bits, false);
                    self.builder
                        .build_bit_cast(iv, self.ctx.f64_type(), "f64.c")
                        .map_err(b_err)
                }
            }
            MirConst::Bool(b) => Ok(self.ctx.bool_type().const_int(u64::from(*b), false).into()),
            MirConst::Char(ch) => Ok(self.ctx.i32_type().const_int(*ch as u64, false).into()),
            MirConst::Str(s) => {
                let g = if s.contains('\0') {
                    // The builder takes a C string, which ends there.
                    let bytes = self.ctx.const_string(s.as_bytes(), true);
                    let g = self.module.add_global(bytes.get_type(), None, "mir.str");
                    g.set_linkage(inkwell::module::Linkage::Private);
                    g.set_constant(true);
                    g.set_unnamed_addr(true);
                    g.set_alignment(1);
                    g.set_initializer(&bytes);
                    g
                } else {
                    self.builder.build_global_string_ptr(s, "mir.str").map_err(b_err)?
                };
                let len = self.ctx.i64_type().const_int(s.len() as u64, false);
                self.build_fat_ptr(g.as_pointer_value(), len)
            }
            MirConst::Aggregate { kind, parts, ty } => {
                let llvm_ty = self.lower_ty(ty);
                let vals = parts.iter().map(|p| self.lower_mir_const(p)).collect::<Result<Vec<_>, _>>()?;
                match kind {
                    AggregateKind::Array(elem) => {
                        let elem_ty = self.lower_ty(elem);
                        Ok(unsafe { ArrayValue::new_const_array(&elem_ty, &vals) }.into())
                    }
                    AggregateKind::Struct(sid) => {
                        let sty = llvm_ty.into_struct_type();
                        let mut fields: Vec<_> = sty.get_field_types().iter().map(|t| t.const_zero()).collect();
                        for (fi, v) in vals.into_iter().enumerate() {
                            fields[self.struct_field_indices[*sid][fi] as usize] = v;
                        }
                        Ok(sty.const_named_struct(&fields).into())
                    }
                    AggregateKind::Tuple => Ok(llvm_ty.into_struct_type().const_named_struct(&vals).into()),
                    // Without fields there is only the number.
                    AggregateKind::Enum { variant_idx, .. } => {
                        let sty = llvm_ty.into_struct_type();
                        let number = sty.get_field_type_at_index(0).map(|t| t.into_int_type().const_int(*variant_idx as u64, false));
                        Ok(sty.const_named_struct(&[number.ok_or_else(|| CodegenError("enum without a number".into()))?.into()]).into())
                    }
                    AggregateKind::Closure(_) => {
                        Err(CodegenError("MIR constant of a closure".into()))
                    }
                }
            }
            MirConst::Unit | MirConst::FnItem(_) => Ok(self.ctx.i8_type().const_zero().into()),
            MirConst::CFnPtr(fid) => {
                Ok(self.fns.get(*fid).as_global_value().as_pointer_value().into())
            }
        }
    }

    pub(super) fn lower_mir_rvalue(
        &mut self,
        rv: &Rvalue,
        dst_ty: &Ty,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        match rv {
            Rvalue::Use(op) => self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val),
            Rvalue::UnaryOp {
                op,
                operand,
                relaxed,
            } => {
                let ty = mir_operand_ty(operand).clone();
                let v = self.lower_mir_operand(operand, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let prev = self.in_relaxed;
                self.in_relaxed = *relaxed;
                let res = if ty.is_simd() || ty.is_mask() {
                    self.emit_simd_unary_val(*op, &ty, v.into_vector_value())?
                } else {
                    match op {
                        UnaryOp::Neg => {
                            if ty.is_float() {
                                let fv = self
                                    .builder
                                    .build_float_neg(v.into_float_value(), "fneg")
                                    .map_err(b_err)?;
                                self.apply_relaxed_fmf(fv);
                                fv.into()
                            // In `-128i8` the number behind the sign is one too large, and only with it the value fits. That of `i64` is
                            // already the smallest one here.
                            } else if self.checks_overflow()
                                && !matches!(operand, Operand::Const(MirConst::Int { val, .. }) if *val > 0 || *val == i64::MIN.into())
                            {
                                let v = v.into_int_value();
                                self.emit_checked_op(BinOp::Sub, v.get_type().const_zero(), v, ty.is_signed_int())?.into()
                            } else {
                                self.builder
                                    .build_int_neg(v.into_int_value(), "ineg")
                                    .map_err(b_err)?
                                    .into()
                            }
                        }
                        UnaryOp::Not => self
                            .builder
                            .build_not(v.into_int_value(), "not")
                            .map_err(b_err)?
                            .into(),
                    }
                };
                self.in_relaxed = prev;
                Ok(res)
            }
            Rvalue::BinaryOp {
                op,
                lhs,
                rhs,
                relaxed,
                nonzero,
            } => {
                let lhs_ty = mir_operand_ty(lhs).clone();
                let rhs_ty = mir_operand_ty(rhs).clone();
                let l = self.lower_mir_operand(lhs, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let r = self.lower_mir_operand(rhs, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let prev = self.in_relaxed;
                self.in_relaxed = *relaxed;
                let res: BasicValueEnum<'ctx> = if lhs_ty.is_simd() || lhs_ty.is_mask() {
                    self.emit_simd_binary_val(*op, &lhs_ty, &rhs_ty, dst_ty, l.into_vector_value(), r)?
                } else if lhs_ty.is_float() {
                    let lf = l.into_float_value();
                    let rf = r.into_float_value();
                    match op {
                        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                            let fv = match op {
                                BinOp::Add => self.builder.build_float_add(lf, rf, "fadd"),
                                BinOp::Sub => self.builder.build_float_sub(lf, rf, "fsub"),
                                BinOp::Mul => self.builder.build_float_mul(lf, rf, "fmul"),
                                BinOp::Div => self.builder.build_float_div(lf, rf, "fdiv"),
                                BinOp::Rem => self.builder.build_float_rem(lf, rf, "frem"),
                                _ => unreachable!(),
                            }
                            .map_err(b_err)?;
                            self.apply_relaxed_fmf(fv);
                            fv.into()
                        }
                        BinOp::Eq => self.builder.build_float_compare(FloatPredicate::OEQ, lf, rf, "feq").map_err(b_err)?.into(),
                        BinOp::Ne => self.builder.build_float_compare(FloatPredicate::UNE, lf, rf, "fne").map_err(b_err)?.into(),
                        BinOp::Lt => self.builder.build_float_compare(FloatPredicate::OLT, lf, rf, "flt").map_err(b_err)?.into(),
                        BinOp::Le => self.builder.build_float_compare(FloatPredicate::OLE, lf, rf, "fle").map_err(b_err)?.into(),
                        BinOp::Gt => self.builder.build_float_compare(FloatPredicate::OGT, lf, rf, "fgt").map_err(b_err)?.into(),
                        BinOp::Ge => self.builder.build_float_compare(FloatPredicate::OGE, lf, rf, "fge").map_err(b_err)?.into(),
                        _ => unreachable!(),
                    }
                } else if lhs_ty.is_int() || lhs_ty == Ty::Char {
                    let li = l.into_int_value();
                    let ri = r.into_int_value();
                    let unsigned = lhs_ty.is_unsigned_int() || lhs_ty == Ty::Char;
                    let mut by = Divisor { val: ri.into(), is_minus_one: None };
                    if matches!(op, BinOp::Div | BinOp::Rem) {
                        let is_proven = nonzero.is_some();
                        if !is_proven || self.checks_proof(*nonzero) {
                            let claim = nonzero.and_then(|why| match why {
                                Why::Proof(id) => Some(format!("proof {id}: the divisor is 0")),
                                _ => None,
                            });
                            self.claiming(claim, |l| l.emit_divisor_check(ri.into()))?;
                            self.check_proofs(*nonzero, 1, Frame { mir, locals: mir_locals, borrow_ptr_slots, fn_val })?;
                        }
                        let is_positive = match nonzero {
                            Some(Why::Proof(id)) => mir.proofs[*id].is_positive(),
                            why => *why == Some(Why::Positive),
                        };
                        if !unsigned && !is_positive {
                            by = self.emit_safe_divisor(ri.into())?;
                        }
                    }
                    match op {
                        BinOp::Add | BinOp::Sub | BinOp::Mul if self.checks_overflow() => {
                            self.emit_checked_op(*op, li, ri, !unsigned)?.into()
                        }
                        BinOp::Add => self.builder.build_int_add(li, ri, "add").map_err(b_err)?.into(),
                        BinOp::Sub => self.builder.build_int_sub(li, ri, "sub").map_err(b_err)?.into(),
                        BinOp::Mul => self.builder.build_int_mul(li, ri, "mul").map_err(b_err)?.into(),
                        BinOp::Div => if unsigned {
                            self.builder.build_int_unsigned_div(li, ri, "udiv").map_err(b_err)?.into()
                        } else {
                            let quotient = self.builder.build_int_signed_div(li, by.val.into_int_value(), "sdiv").map_err(b_err)?;
                            self.emit_quotient(li.into(), quotient.into(), &by)?
                        },
                        BinOp::Rem => if unsigned {
                            self.builder.build_int_unsigned_rem(li, ri, "urem")
                        } else {
                            self.builder.build_int_signed_rem(li, by.val.into_int_value(), "srem")
                        }
                        .map_err(b_err)?
                        .into(),
                        BinOp::BitAnd => self.builder.build_and(li, ri, "band").map_err(b_err)?.into(),
                        BinOp::BitOr => self.builder.build_or(li, ri, "bor").map_err(b_err)?.into(),
                        BinOp::BitXor => self.builder.build_xor(li, ri, "bxor").map_err(b_err)?.into(),
                        BinOp::Shl => {
                            let shamt = self.lower_shift_amount(li, ri, &lhs_ty, &rhs_ty)?;
                            self.builder.build_left_shift(li, shamt, "shl").map_err(b_err)?.into()
                        }
                        BinOp::Shr => {
                            let shamt = self.lower_shift_amount(li, ri, &lhs_ty, &rhs_ty)?;
                            self.builder
                                .build_right_shift(li, shamt, !unsigned, "shr")
                                .map_err(b_err)?
                                .into()
                        }
                        BinOp::Eq => self.builder.build_int_compare(IntPredicate::EQ, li, ri, "eq").map_err(b_err)?.into(),
                        BinOp::Ne => self.builder.build_int_compare(IntPredicate::NE, li, ri, "ne").map_err(b_err)?.into(),
                        BinOp::Lt => self.builder.build_int_compare(if unsigned { IntPredicate::ULT } else { IntPredicate::SLT }, li, ri, "lt").map_err(b_err)?.into(),
                        BinOp::Le => self.builder.build_int_compare(if unsigned { IntPredicate::ULE } else { IntPredicate::SLE }, li, ri, "le").map_err(b_err)?.into(),
                        BinOp::Gt => self.builder.build_int_compare(if unsigned { IntPredicate::UGT } else { IntPredicate::SGT }, li, ri, "gt").map_err(b_err)?.into(),
                        BinOp::Ge => self.builder.build_int_compare(if unsigned { IntPredicate::UGE } else { IntPredicate::SGE }, li, ri, "ge").map_err(b_err)?.into(),
                        _ => unreachable!(),
                    }
                } else if lhs_ty == Ty::Bool {
                    let lb = l.into_int_value();
                    let rb = r.into_int_value();
                    match op {
                        BinOp::And | BinOp::BitAnd => self.builder.build_and(lb, rb, "and").map_err(b_err)?.into(),
                        BinOp::Or | BinOp::BitOr => self.builder.build_or(lb, rb, "or").map_err(b_err)?.into(),
                        BinOp::BitXor => self.builder.build_xor(lb, rb, "bxor").map_err(b_err)?.into(),
                        BinOp::Eq => self.builder.build_int_compare(IntPredicate::EQ, lb, rb, "eq").map_err(b_err)?.into(),
                        BinOp::Ne => self.builder.build_int_compare(IntPredicate::NE, lb, rb, "ne").map_err(b_err)?.into(),
                        BinOp::Lt => self.builder.build_int_compare(IntPredicate::ULT, lb, rb, "blt").map_err(b_err)?.into(),
                        BinOp::Le => self.builder.build_int_compare(IntPredicate::ULE, lb, rb, "ble").map_err(b_err)?.into(),
                        BinOp::Gt => self.builder.build_int_compare(IntPredicate::UGT, lb, rb, "bgt").map_err(b_err)?.into(),
                        BinOp::Ge => self.builder.build_int_compare(IntPredicate::UGE, lb, rb, "bge").map_err(b_err)?.into(),
                        _ => unreachable!(),
                    }
                } else {
                    return Err(CodegenError(format!(
                        "unsupported MIR binary op on `{lhs_ty:?}`"
                    )));
                };
                self.in_relaxed = prev;
                Ok(res)
            }
            Rvalue::Cast { kind, operand, to } => {
                let from_ty = mir_operand_ty(operand).clone();
                let v = self.lower_mir_operand(operand, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                if let (Ty::Simd { elem: from, len }, Ty::Simd { elem: to, .. }) = (&from_ty, to) {
                    return Ok(self.emit_simd_cast(v.into_vector_value(), from, to, *len, *kind)?.into());
                }
                self.emit_cast_value(v, &from_ty, to, *kind)
            }
            Rvalue::TryCast {
                operand,
                to,
                option_enum_id,
            } => {
                let from_ty = mir_operand_ty(operand).clone();
                let v = self.lower_mir_operand(operand, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                self.emit_try_cast_value(v, &from_ty, to, *option_enum_id)
            }
            Rvalue::Ref { place, .. } => {
                let ptr =
                    self.mir_place_ptr(place, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                Ok(ptr.into())
            }
            Rvalue::Discriminant(place) => {
                let Ty::Enum(eid) = place.ty else {
                    return Err(CodegenError("MIR Discriminant on non-Enum".into()));
                };
                let ptr =
                    self.mir_place_ptr(place, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                Ok(self.load_enum_variant(eid, ptr)?.into())
            }
            Rvalue::Slice { base, start, end, unchecked } => {
                let i64_t = self.ctx.i64_type();
                let i8_t = self.ctx.i8_type();
                let (data_ptr, total_len, elem_ty, is_str) = match base {
                    MirSliceBase::Place(p) => {
                        let Ty::Array { elem, len } = &p.ty else {
                            return Err(CodegenError("MIR Slice Place must be Array".into()));
                        };
                        let arr_ptr =
                            self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        (
                            arr_ptr,
                            i64_t.const_int(*len as u64, false),
                            self.lower_ty(elem),
                            false,
                        )
                    }
                    MirSliceBase::Operand(op) => {
                        let bty = mir_operand_ty(op).clone();
                        let fat = self
                            .lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                            .into_struct_value();
                        let dp = self
                            .builder
                            .build_extract_value(fat, 0, "sl.p")
                            .map_err(b_err)?
                            .into_pointer_value();
                        let lv = self
                            .builder
                            .build_extract_value(fat, 1, "sl.l")
                            .map_err(b_err)?
                            .into_int_value();
                        match bty {
                            Ty::Slice(elem) | Ty::SliceMut(elem) => (dp, lv, self.lower_ty(&elem), false),
                            Ty::Str => (dp, lv, i8_t.into(), true),
                            other => {
                                return Err(CodegenError(format!("MIR Slice on `{other:?}`")));
                            }
                        }
                    }
                };
                let s_val = match start {
                    Some(so) => self
                        .lower_mir_operand(so, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_int_value(),
                    None => i64_t.const_zero(),
                };
                let e_val = match end {
                    Some(eo) => self
                        .lower_mir_operand(eo, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_int_value(),
                    None => total_len,
                };
                if unchecked.is_none() || self.checks_proof(*unchecked) {
                    let s_le_e = self
                        .builder
                        .build_int_compare(IntPredicate::ULE, s_val, e_val, "s_le_e")
                        .map_err(b_err)?;
                    let e_le_len = self
                        .builder
                        .build_int_compare(IntPredicate::ULE, e_val, total_len, "e_le_len")
                        .map_err(b_err)?;
                    let in_bounds = self
                        .builder
                        .build_and(s_le_e, e_le_len, "slice.ok")
                        .map_err(b_err)?;
                    let ok_bb = self.ctx.append_basic_block(fn_val, "slice.ok");
                    let oob_bb = self.ctx.append_basic_block(fn_val, "slice.oob");
                    let br = self
                        .builder
                        .build_conditional_branch(in_bounds, ok_bb, oob_bb)
                        .map_err(b_err)?;
                    self.attach_branch_weights(br, &[2000, 1]);
                    self.builder.position_at_end(oob_bb);
                    self.claiming(Self::in_bounds(*unchecked), |l| {
                        if l.in_hot_loop() {
                            return l.emit_stop("a range is out of bounds", &[]);
                        }
                        l.emit_stop("range %llu..%llu is out of bounds: the length is %llu", &[s_val, e_val, total_len])
                    })?;
                    self.builder.position_at_end(ok_bb);
                    self.check_proofs(*unchecked, 2, Frame { mir, locals: mir_locals, borrow_ptr_slots, fn_val })?;
                }

                if is_str {
                    for bound in [s_val, e_val] {
                        let not_end = self
                            .builder
                            .build_int_compare(IntPredicate::ULT, bound, total_len, "utf8.ne")
                            .map_err(b_err)?;
                        let chk_bb = self.ctx.append_basic_block(fn_val, "utf8.chk");
                        let cont_bb = self.ctx.append_basic_block(fn_val, "utf8.ok");
                        let bad_bb = self.ctx.append_basic_block(fn_val, "utf8.bad");
                        self.builder
                            .build_conditional_branch(not_end, chk_bb, cont_bb)
                            .map_err(b_err)?;
                        self.builder.position_at_end(chk_bb);
                        let bp = unsafe {
                            self.builder
                                .build_in_bounds_gep(i8_t, data_ptr, &[bound], "utf8.bp")
                                .map_err(b_err)?
                        };
                        let b = self
                            .builder
                            .build_load(i8_t, bp, "utf8.b")
                            .map_err(b_err)?
                            .into_int_value();
                        let masked = self
                            .builder
                            .build_and(b, i8_t.const_int(0xC0, false), "utf8.m")
                            .map_err(b_err)?;
                        let is_cont = self
                            .builder
                            .build_int_compare(
                                IntPredicate::EQ,
                                masked,
                                i8_t.const_int(0x80, false),
                                "utf8.cont",
                            )
                            .map_err(b_err)?;
                        self.builder
                            .build_conditional_branch(is_cont, bad_bb, cont_bb)
                            .map_err(b_err)?;
                        self.builder.position_at_end(bad_bb);
                        if self.in_hot_loop() {
                            self.emit_stop("a `Str` cannot start or end inside a character", &[])?;
                        } else {
                            self.emit_stop("byte %llu is inside a character, and a `Str` cannot start or end there", &[bound])?;
                        }
                        self.builder.position_at_end(cont_bb);
                    }
                }

                let new_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_ty, data_ptr, &[s_val], "slice.p")
                        .map_err(b_err)?
                };
                let new_len = self
                    .builder
                    .build_int_sub(e_val, s_val, "slice.len")
                    .map_err(b_err)?;
                self.build_fat_ptr(new_ptr, new_len)
            }
            Rvalue::BoxClosure { closure_id, env } => {
                let c = &self.mir.closures[*closure_id];
                let env_sid = c.env_struct_id;
                let call_fn = self.resolve_mv_helper(c.call_fn_id);
                let drop_fn = self.get_or_emit_env_drop_fn(env_sid)?;

                let env_ty = Ty::Struct(env_sid);
                let env_sz = self.ty_size_i64(&env_ty);
                let align = self
                    .ctx
                    .i64_type()
                    .const_int(self.ty_align(&env_ty).max(16), false);
                let env_ptr = self.call_std_fn(self.memory_fns().alloc, &[env_sz.into(), align.into()])?.expect("an address")
                    .into_pointer_value();
                self.store_operand(env_ptr, env, Frame { mir, locals: mir_locals, borrow_ptr_slots, fn_val })?;

                let call_ptr = call_fn.as_global_value().as_pointer_value();
                let drop_ptr = drop_fn.as_global_value().as_pointer_value();
                let mut bf = self.boxed_fn_type().get_undef();
                bf = self
                    .builder
                    .build_insert_value(bf, call_ptr, 0, "bf.call")
                    .map_err(b_err)?
                    .into_struct_value();
                bf = self
                    .builder
                    .build_insert_value(bf, drop_ptr, 1, "bf.drop")
                    .map_err(b_err)?
                    .into_struct_value();
                bf = self
                    .builder
                    .build_insert_value(bf, env_ptr, 2, "bf.env")
                    .map_err(b_err)?
                    .into_struct_value();
                Ok(bf.into())
            }
            Rvalue::SimdOp { op, args, relaxed } => {
                let mut vals = Vec::with_capacity(args.len());
                let mut tys = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.lower_mir_operand(a, mir, mir_locals, borrow_ptr_slots, fn_val)?);
                    tys.push(mir_operand_ty(a).clone());
                }
                let prev = self.in_relaxed;
                self.in_relaxed = *relaxed;
                let res = self.emit_simd_op_vals(op, &vals, &tys, dst_ty);
                self.in_relaxed = prev;
                res
            }
            Rvalue::SimdLoad {
                src,
                idx,
                unchecked,
                elem,
                len,
                align,
            } => {
                let (buf_ptr, buf_len) = match src {
                    MirSliceBase::Operand(op) => {
                        let sv = self
                            .lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                            .into_struct_value();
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
                        (p, l)
                    }
                    MirSliceBase::Place(p) => {
                        self.mir_simd_buf_from_place(p, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    }
                };
                let idx_v = self
                    .lower_mir_operand(idx, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_int_value();
                if unchecked.is_none() || self.checks_proof(*unchecked) {
                    self.claiming(Self::in_bounds(*unchecked), |l| l.emit_simd_bounds_check(idx_v, buf_len, *len))?;
                    self.check_proofs(*unchecked, 1, Frame { mir, locals: mir_locals, borrow_ptr_slots, fn_val })?;
                }
                let elem_ty = self.lower_ty(elem);
                let ep = unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_ty, buf_ptr, &[idx_v], "simd.ldep")
                        .map_err(b_err)?
                };
                let vty = self.vec_type_for(elem, *len as u32);
                let v = self.builder.build_load(vty, ep, "simd.ld").map_err(b_err)?;
                if let Some(iv) = v.as_instruction_value() {
                    let _ = iv.set_alignment(*align);
                    if let MirSliceBase::Place(p) = src {
                        self.attach_mir_elem_alias_md(iv, p, mir);
                    }
                }
                Ok(v)
            }
            Rvalue::Select { cond, on_true, on_false } => {
                let [cond, a, b] = [cond, on_true, on_false]
                    .map(|op| self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val));
                let (a, b) = (a?, b?);
                match cond? {
                    BasicValueEnum::VectorValue(c) => self.builder.build_select(c, a, b, "sel").map_err(b_err),
                    c => self.builder.build_select(c.into_int_value(), a, b, "sel").map_err(b_err),
                }
            }
            Rvalue::CheckedU64Op { op, lhs, rhs } => {
                let lv = self
                    .lower_mir_operand(lhs, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_int_value();
                let rv = self
                    .lower_mir_operand(rhs, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_int_value();
                let (intr, tag) = match op {
                    ks_mir::CheckedU64Op::Add => ("llvm.uadd.with.overflow.i64", "lv.uadd"),
                    ks_mir::CheckedU64Op::Sub => ("llvm.usub.with.overflow.i64", "lv.usub"),
                    ks_mir::CheckedU64Op::Mul => ("llvm.umul.with.overflow.i64", "lv.umul"),
                };
                let f = self.get_or_declare_u64_ovf_intrinsic(intr);
                let call = self
                    .builder
                    .build_call(f, &[lv.into(), rv.into()], tag)
                    .map_err(b_err)?;
                Ok(call
                    .try_as_basic_value()
                    .basic()
                    .expect("overflow intrinsic returns { i64, i1 }"))
            }
            Rvalue::AtMost { terms, max } => {
                // Factors are small, so no sum leaves 128 bits.
                let wide = self.ctx.i128_type();
                let number = |n: i128| wide.const_int_arbitrary_precision(&[n as u64, (n >> 64) as u64]);
                let mut sum = wide.const_zero();
                for (op, factor) in terms {
                    let v = self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?.into_int_value();
                    let v = self.builder.build_int_z_extend(v, wide, "am.v").map_err(b_err)?;
                    let v = self.builder.build_int_nsw_mul(v, number((*factor).into()), "am.t").map_err(b_err)?;
                    sum = self.builder.build_int_nsw_add(sum, v, "am.sum").map_err(b_err)?;
                }
                let holds = self.builder.build_int_compare(IntPredicate::SLE, sum, number(*max), "am.le").map_err(b_err)?;
                Ok(holds.into())
            }
            Rvalue::ContainerLen(place) => {
                let base_ptr =
                    self.mir_place_ptr(place, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let len_val = match &place.ty {
                    Ty::Array { len, .. } => self.ctx.i64_type().const_int(*len as u64, false).into(),
                    Ty::Str | Ty::Slice(_) | Ty::SliceMut(_) => {
                        let fat_ty = self.fat_ptr_type();
                        let fat = self
                            .builder
                            .build_load(fat_ty, base_ptr, "lv.fat")
                            .map_err(b_err)?
                            .into_struct_value();
                        self.builder
                            .build_extract_value(fat, 1, "lv.len")
                            .map_err(b_err)?
                    }
                    Ty::Struct(sid) if self.mir.is_list(*sid) && self.mir.structs[*sid].soa_elem.is_none() => {
                        let list_ty = self.struct_types[*sid];
                        let i64_t = self.ctx.i64_type();
                        let len_field = self
                            .builder
                            .build_struct_gep(list_ty, base_ptr, 1, "lv.l.ptr")
                            .map_err(b_err)?;
                        let v = self
                            .builder
                            .build_load(i64_t, len_field, "lv.len")
                            .map_err(b_err)?;
                        self.attach_list_header_md(v, &Ty::Struct(*sid));
                        v
                    }
                    Ty::Struct(sid) if self.mir.structs[*sid].soa_elem.is_some() => {
                        let elem_sid = self.mir.structs[*sid].soa_elem.unwrap();
                        let list_ty = self.struct_types[*sid];
                        let i64_t = self.ctx.i64_type();
                        let len_fi = self.mir.structs[elem_sid].fields.len() as u32;
                        let len_field = self
                            .builder
                            .build_struct_gep(list_ty, base_ptr, len_fi, "lv.soa.l.ptr")
                            .map_err(b_err)?;
                        let v = self
                            .builder
                            .build_load(i64_t, len_field, "lv.soa.len")
                            .map_err(b_err)?;
                        self.attach_list_header_md(v, &Ty::Struct(*sid));
                        v
                    }
                    _ => unreachable!("non-container type in ContainerLen"),
                };
                Ok(len_val)
            }
            Rvalue::Aggregate { .. } | Rvalue::Repeat { .. } => {
                unreachable!("Aggregate/Repeat handled in lower_mir_assign_into")
            }
        }
    }
}