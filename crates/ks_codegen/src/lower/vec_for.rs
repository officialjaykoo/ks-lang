use std::collections::HashMap;

use inkwell::types::{BasicTypeEnum, VectorType};
use inkwell::values::{
    AsValueRef, BasicValue, BasicValueEnum, IntValue, PointerValue, VectorValue,
};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate};

use ks_sema::{
    Builtin, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirPlace, HirPlaceKind, HirStmt, Ty,
};
use ks_syntax::{AssignOp, BinOp, UnaryOp};

use crate::CodegenError;

use super::{b_err, Lowerer};

struct VecCtx<'ctx> {
    width: u32,
    iv_local: usize,
    iv_scalar_ptr: PointerValue<'ctx>,
    vec_locals: HashMap<usize, (PointerValue<'ctx>, VectorType<'ctx>, Ty)>,
    cur_mask: Option<VectorValue<'ctx>>,
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn lower_vector_for(
        &mut self,
        var_local: usize,
        start: &'a HirExpr,
        end: &'a HirExpr,
        width: usize,
        body: &'a HirBlock,
    ) -> Result<(), CodegenError> {
        let w = width as u32;
        let i64_t = self.ctx.i64_type();
        let start_v = self.lower_expr(start)?.unwrap().into_int_value();
        let end_v = self.lower_expr(end)?.unwrap().into_int_value();

        // Compute `vec_end = start + ((end - start) & !(W - 1))` if `start < end` else `start`.
        let has_iters = self
            .builder
            .build_int_compare(IntPredicate::SLT, start_v, end_v, "vf.has")
            .map_err(b_err)?;
        let raw_len = self
            .builder
            .build_int_sub(end_v, start_v, "vf.len")
            .map_err(b_err)?;
        let len = self
            .builder
            .build_select(has_iters, raw_len, i64_t.const_zero(), "vf.clen")
            .map_err(b_err)?
            .into_int_value();
        let mask_const = i64_t.const_int(!(width as u64 - 1), false);
        let vec_len = self
            .builder
            .build_and(len, mask_const, "vf.vlen")
            .map_err(b_err)?;
        let vec_end = self
            .builder
            .build_int_add(start_v, vec_len, "vf.vend")
            .map_err(b_err)?;

        let iv_scalar_ptr = self.build_entry_alloca(i64_t.into(), "vf.iv")?;
        self.builder
            .build_store(iv_scalar_ptr, start_v)
            .map_err(b_err)?;

        let iv_vty = i64_t.vec_type(w);
        let iv_vec_ptr = self.build_entry_alloca(iv_vty.into(), "vf.iv.vec")?;
        let mut vctx = VecCtx {
            width: w,
            iv_local: var_local,
            iv_scalar_ptr,
            vec_locals: HashMap::new(),
            cur_mask: None,
        };
        vctx.vec_locals
            .insert(var_local, (iv_vec_ptr, iv_vty, start.ty.clone()));

        // Pre-allocate vector slots for all inner locals declared inside `body`.
        self.alloc_vec_locals_in_block(body, &mut vctx)?;

        // Constant lane ramp <0, 1, ..., W-1>
        let ramp_vals: Vec<IntValue<'ctx>> = (0..w)
            .map(|k| i64_t.const_int(k as u64, false))
            .collect();
        let lane_ramp = VectorType::const_vector(&ramp_vals);

        let fn_val = self.current_fn();
        let hdr = self.ctx.append_basic_block(fn_val, "vfor.hdr");
        let body_bb = self.ctx.append_basic_block(fn_val, "vfor.body");
        let tail_bb = self.ctx.append_basic_block(fn_val, "vfor.tail");

        self.builder
            .build_unconditional_branch(hdr)
            .map_err(b_err)?;

        self.builder.position_at_end(hdr);
        let cur_iv = self
            .builder
            .build_load(i64_t, iv_scalar_ptr, "iv")
            .map_err(b_err)?
            .into_int_value();
        let cond = self
            .builder
            .build_int_compare(IntPredicate::SLT, cur_iv, vec_end, "vf.cond")
            .map_err(b_err)?;
        self.builder
            .build_conditional_branch(cond, body_bb, tail_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(body_bb);
        let iv_splat = self.splat_basic(cur_iv.into(), w)?;
        let iv_vec = self
            .builder
            .build_int_add(iv_splat, lane_ramp, "iv.lanes")
            .map_err(b_err)?;
        self.builder.build_store(iv_vec_ptr, iv_vec).map_err(b_err)?;

        self.lower_vec_block(body, &mut vctx)?;

        if !self.current_block_terminated() {
            let next_iv = self
                .builder
                .build_int_add(cur_iv, i64_t.const_int(width as u64, false), "iv.next")
                .map_err(b_err)?;
            self.builder
                .build_store(iv_scalar_ptr, next_iv)
                .map_err(b_err)?;
            self.builder
                .build_unconditional_branch(hdr)
                .map_err(b_err)?;
        }

        // Scalar tail loop: `vec_end..end_v`
        self.builder.position_at_end(tail_bb);
        self.lower_for_values(var_local, vec_end, end_v, &start.ty, None, false, body)?;
        Ok(())
    }

    fn alloc_vec_locals_in_block(
        &mut self,
        block: &'a HirBlock,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<(), CodegenError> {
        for stmt in &block.stmts {
            match stmt {
                HirStmt::Let { local_id, .. } => {
                    let ty = self.local_tys[*local_id].clone();
                    let vty = self.vec_type_for(&ty, vctx.width);
                    let ptr = self.build_entry_alloca(vty.into(), "vloc")?;
                    vctx.vec_locals.insert(*local_id, (ptr, vty, ty));
                }
                HirStmt::For {
                    var_local, body, ..
                } => {
                    let ty = self.local_tys[*var_local].clone();
                    let vty = self.vec_type_for(&ty, vctx.width);
                    let ptr = self.build_entry_alloca(vty.into(), "vfor.inner")?;
                    vctx.vec_locals.insert(*var_local, (ptr, vty, ty));
                    self.alloc_vec_locals_in_block(body, vctx)?;
                }
                HirStmt::While { body, .. } => self.alloc_vec_locals_in_block(body, vctx)?,
                HirStmt::Expr(e) => self.alloc_vec_locals_in_expr(e, vctx)?,
                _ => {}
            }
        }
        if let Some(t) = &block.tail {
            self.alloc_vec_locals_in_expr(t, vctx)?;
        }
        Ok(())
    }

    fn alloc_vec_locals_in_expr(
        &mut self,
        expr: &'a HirExpr,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<(), CodegenError> {
        match &expr.kind {
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
                self.alloc_vec_locals_in_block(b, vctx)
            }
            HirExprKind::If {
                then_block,
                else_branch,
                ..
            } => {
                self.alloc_vec_locals_in_block(then_block, vctx)?;
                if let Some(eb) = else_branch {
                    self.alloc_vec_locals_in_expr(eb, vctx)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn elem_align(ty: &Ty) -> u32 {
        match ty {
            Ty::F64 | Ty::I64 | Ty::U64 | Ty::Usize | Ty::Isize => 8,
            Ty::F32 | Ty::I32 | Ty::U32 => 4,
            Ty::I16 | Ty::U16 => 2,
            _ => 1,
        }
    }

    fn vec_type_for(&self, ty: &Ty, w: u32) -> VectorType<'ctx> {
        match self.lower_ty(ty) {
            BasicTypeEnum::FloatType(ft) => ft.vec_type(w),
            BasicTypeEnum::IntType(it) => it.vec_type(w),
            _ => unreachable!("non-primitive type in vector for"),
        }
    }

    fn splat_basic(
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

    fn apply_relaxed_fmf_vec(&self, val: VectorValue<'ctx>) {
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

    fn lower_vec_block(
        &mut self,
        block: &'a HirBlock,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<Option<VectorValue<'ctx>>, CodegenError> {
        for stmt in &block.stmts {
            self.lower_vec_stmt(stmt, vctx)?;
        }
        if let Some(t) = &block.tail {
            self.lower_vec_expr(t, vctx)
        } else {
            Ok(None)
        }
    }

    fn lower_vec_stmt(
        &mut self,
        stmt: &'a HirStmt,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<(), CodegenError> {
        match stmt {
            HirStmt::Let { local_id, value } => {
                let val = self.lower_vec_expr(value, vctx)?.unwrap();
                let (ptr, _, _) = vctx.vec_locals[local_id];
                self.builder.build_store(ptr, val).map_err(b_err)?;
            }
            HirStmt::Assign { target, op, value } => {
                let rhs = self.lower_vec_expr(value, vctx)?.unwrap();
                match &target.kind {
                    HirPlaceKind::Local(id) => {
                        let (ptr, vty, _) = vctx.vec_locals[id];
                        let old = self
                            .builder
                            .build_load(vty, ptr, "vcur")
                            .map_err(b_err)?
                            .into_vector_value();
                        let new_val = if *op == AssignOp::Assign {
                            rhs
                        } else {
                            self.lower_vec_compound_op(*op, &target.ty, old, rhs)?
                        };
                        let final_val = if let Some(mask) = vctx.cur_mask {
                            self.builder
                                .build_select(mask, new_val, old, "vsel")
                                .map_err(b_err)?
                                .into_vector_value()
                        } else {
                            new_val
                        };
                        self.builder.build_store(ptr, final_val).map_err(b_err)?;
                    }
                    HirPlaceKind::Index { base, index } => {
                        let (elem_ptr, vty) =
                            self.lower_vec_unit_stride_ptr(base, index, &target.ty, vctx)?;
                        let align = Self::elem_align(&target.ty);
                        let new_val = if *op == AssignOp::Assign {
                            rhs
                        } else {
                            let old_v = self
                                .builder
                                .build_load(vty, elem_ptr, "vld.cur")
                                .map_err(b_err)?;
                            if let Some(iv) = old_v.as_instruction_value() {
                                let _ = iv.set_alignment(align);
                            }
                            self.lower_vec_compound_op(
                                *op,
                                &target.ty,
                                old_v.into_vector_value(),
                                rhs,
                            )?
                        };
                        let st = self.builder.build_store(elem_ptr, new_val).map_err(b_err)?;
                        let _ = st.set_alignment(align);
                        self.attach_place_alias_md(st, target);
                    }
                    _ => unreachable!(),
                }
            }
            HirStmt::For {
                var_local,
                start,
                end,
                body,
            } => {
                let s_val = self.lower_expr(start)?.unwrap().into_int_value();
                let e_val = self.lower_expr(end)?.unwrap().into_int_value();
                let int_t = self.lower_ty(&start.ty).into_int_type();
                let k_ptr = self.build_entry_alloca(int_t.into(), "vinner.k")?;
                self.builder.build_store(k_ptr, s_val).map_err(b_err)?;

                let fn_val = self.current_fn();
                let hdr = self.ctx.append_basic_block(fn_val, "vinner.hdr");
                let body_bb = self.ctx.append_basic_block(fn_val, "vinner.body");
                let exit = self.ctx.append_basic_block(fn_val, "vinner.exit");

                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;
                self.builder.position_at_end(hdr);
                let cur = self
                    .builder
                    .build_load(int_t, k_ptr, "vk")
                    .map_err(b_err)?
                    .into_int_value();
                let cmp = self
                    .builder
                    .build_int_compare(IntPredicate::SLT, cur, e_val, "vk.c")
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(cmp, body_bb, exit)
                    .map_err(b_err)?;

                self.builder.position_at_end(body_bb);
                let (vptr, _, _) = vctx.vec_locals[var_local];
                let splat_k = self.splat_basic(cur.into(), vctx.width)?;
                self.builder.build_store(vptr, splat_k).map_err(b_err)?;
                self.lower_vec_block(body, vctx)?;
                let next = self
                    .builder
                    .build_int_add(cur, int_t.const_int(1, false), "vk.next")
                    .map_err(b_err)?;
                self.builder.build_store(k_ptr, next).map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;
                self.builder.position_at_end(exit);
            }
            HirStmt::While { cond, body } => {
                let w = vctx.width;
                let bool_vty = self.ctx.bool_type().vec_type(w);
                let active_ptr = self.build_entry_alloca(bool_vty.into(), "vw.active")?;
                let init_active = match vctx.cur_mask {
                    Some(m) => m,
                    None => {
                        let t = self.ctx.bool_type().const_all_ones();
                        self.splat_basic(t.into(), w)?
                    }
                };
                self.builder
                    .build_store(active_ptr, init_active)
                    .map_err(b_err)?;

                let fn_val = self.current_fn();
                let hdr = self.ctx.append_basic_block(fn_val, "vw.hdr");
                let body_bb = self.ctx.append_basic_block(fn_val, "vw.body");
                let exit = self.ctx.append_basic_block(fn_val, "vw.exit");

                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;

                self.builder.position_at_end(hdr);
                let active = self
                    .builder
                    .build_load(bool_vty, active_ptr, "vw.a")
                    .map_err(b_err)?
                    .into_vector_value();
                let c_vec = self.lower_vec_expr(cond, vctx)?.unwrap();
                let next_active = self
                    .builder
                    .build_and(active, c_vec, "vw.next")
                    .map_err(b_err)?;
                self.builder
                    .build_store(active_ptr, next_active)
                    .map_err(b_err)?;
                let mask_int_t = self
                    .ctx
                    .custom_width_int_type(std::num::NonZeroU32::new(w).unwrap())
                    .unwrap();
                let mask_bits = self
                    .builder
                    .build_bit_cast(next_active, mask_int_t, "vw.bits")
                    .map_err(b_err)?
                    .into_int_value();
                let any_active = self
                    .builder
                    .build_int_compare(
                        IntPredicate::NE,
                        mask_bits,
                        mask_int_t.const_zero(),
                        "vw.any",
                    )
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(any_active, body_bb, exit)
                    .map_err(b_err)?;

                self.builder.position_at_end(body_bb);
                let saved_mask = vctx.cur_mask;
                vctx.cur_mask = Some(next_active);
                self.lower_vec_block(body, vctx)?;
                vctx.cur_mask = saved_mask;
                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;

                self.builder.position_at_end(exit);
            }
            HirStmt::Expr(e) => {
                let _ = self.lower_vec_expr(e, vctx)?;
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn lower_vec_compound_op(
        &self,
        op: AssignOp,
        ty: &Ty,
        l: VectorValue<'ctx>,
        r: VectorValue<'ctx>,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        if ty.is_float() {
            let v = match op {
                AssignOp::AddAssign => self.builder.build_float_add(l, r, "vfadd"),
                AssignOp::SubAssign => self.builder.build_float_sub(l, r, "vfsub"),
                AssignOp::MulAssign => self.builder.build_float_mul(l, r, "vfmul"),
                AssignOp::DivAssign => self.builder.build_float_div(l, r, "vfdiv"),
                AssignOp::Assign => unreachable!(),
            }
            .map_err(b_err)?;
            self.apply_relaxed_fmf_vec(v);
            Ok(v)
        } else {
            let v = match op {
                AssignOp::AddAssign => self.builder.build_int_add(l, r, "vadd"),
                AssignOp::SubAssign => self.builder.build_int_sub(l, r, "vsub"),
                AssignOp::MulAssign => self.builder.build_int_mul(l, r, "vmul"),
                AssignOp::DivAssign => {
                    if ty.is_unsigned_int() {
                        self.builder.build_int_unsigned_div(l, r, "vudiv")
                    } else {
                        self.builder.build_int_signed_div(l, r, "vsdiv")
                    }
                }
                AssignOp::Assign => unreachable!(),
            }
            .map_err(b_err)?;
            Ok(v)
        }
    }

    fn lower_vec_expr(
        &mut self,
        expr: &'a HirExpr,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<Option<VectorValue<'ctx>>, CodegenError> {
        let w = vctx.width;
        match &expr.kind {
            HirExprKind::IntLit(v) => {
                let c = self.ctx.i64_type().const_int(*v as u64, true);
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::U8Lit(v) => {
                let c = self.ctx.i8_type().const_int(*v as u64, false);
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::UsizeLit(v) => {
                let c = self.ctx.i64_type().const_int(*v, false);
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::IntVal(v) => {
                let it = self.lower_ty(&expr.ty).into_int_type();
                let c = it.const_int(*v as u64, expr.ty.is_signed_int());
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::FloatLit(v) => {
                let ft = self.lower_ty(&expr.ty).into_float_type();
                let c = ft.const_float(*v);
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::BoolLit(v) => {
                let c = self.ctx.bool_type().const_int(*v as u64, false);
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::UnitLit => Ok(None),
            HirExprKind::Place(place) => match &place.kind {
                HirPlaceKind::Local(id) => {
                    if let Some(&(ptr, vty, _)) = vctx.vec_locals.get(id) {
                        Ok(Some(
                            self.builder
                                .build_load(vty, ptr, "vld")
                                .map_err(b_err)?
                                .into_vector_value(),
                        ))
                    } else {
                        let ptr = self.lower_place_ptr(place)?;
                        let lty = self.lower_ty(&place.ty);
                        let sc = self.builder.build_load(lty, ptr, "uld").map_err(b_err)?;
                        Ok(Some(self.splat_basic(sc, w)?))
                    }
                }
                HirPlaceKind::Index { base, index } => {
                    if self.expr_is_uniform_for_vec(index, vctx) {
                        let ptr = self.lower_place_ptr(place)?;
                        let lty = self.lower_ty(&place.ty);
                        let sc = self.builder.build_load(lty, ptr, "uld.i").map_err(b_err)?;
                        Ok(Some(self.splat_basic(sc, w)?))
                    } else {
                        let (elem_ptr, vty) =
                            self.lower_vec_unit_stride_ptr(base, index, &place.ty, vctx)?;
                        let v = self
                            .builder
                            .build_load(vty, elem_ptr, "vld.i")
                            .map_err(b_err)?;
                        if let Some(iv) = v.as_instruction_value() {
                            let _ = iv.set_alignment(Self::elem_align(&place.ty));
                            self.attach_place_alias_md(iv, place);
                        }
                        Ok(Some(v.into_vector_value()))
                    }
                }
                _ => unreachable!(),
            },
            HirExprKind::Unary { op, expr: inner } => {
                let v = self.lower_vec_expr(inner, vctx)?.unwrap();
                match op {
                    UnaryOp::Neg => {
                        if inner.ty.is_float() {
                            let fv = self.builder.build_float_neg(v, "vfneg").map_err(b_err)?;
                            self.apply_relaxed_fmf_vec(fv);
                            Ok(Some(fv))
                        } else {
                            Ok(Some(self.builder.build_int_neg(v, "vineg").map_err(b_err)?))
                        }
                    }
                    UnaryOp::Not => Ok(Some(self.builder.build_not(v, "vnot").map_err(b_err)?)),
                }
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                let lv = self.lower_vec_expr(lhs, vctx)?.unwrap();
                let rv = self.lower_vec_expr(rhs, vctx)?.unwrap();
                if lhs.ty.is_float() {
                    let out = match op {
                        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                            let fv = match op {
                                BinOp::Add => self.builder.build_float_add(lv, rv, "vfadd"),
                                BinOp::Sub => self.builder.build_float_sub(lv, rv, "vfsub"),
                                BinOp::Mul => self.builder.build_float_mul(lv, rv, "vfmul"),
                                BinOp::Div => self.builder.build_float_div(lv, rv, "vfdiv"),
                                BinOp::Rem => self.builder.build_float_rem(lv, rv, "vfrem"),
                                _ => unreachable!(),
                            }
                            .map_err(b_err)?;
                            self.apply_relaxed_fmf_vec(fv);
                            fv
                        }
                        BinOp::Eq => self
                            .builder
                            .build_float_compare(FloatPredicate::OEQ, lv, rv, "vfeq")
                            .map_err(b_err)?,
                        BinOp::Ne => self
                            .builder
                            .build_float_compare(FloatPredicate::UNE, lv, rv, "vfne")
                            .map_err(b_err)?,
                        BinOp::Lt => self
                            .builder
                            .build_float_compare(FloatPredicate::OLT, lv, rv, "vflt")
                            .map_err(b_err)?,
                        BinOp::Le => self
                            .builder
                            .build_float_compare(FloatPredicate::OLE, lv, rv, "vfle")
                            .map_err(b_err)?,
                        BinOp::Gt => self
                            .builder
                            .build_float_compare(FloatPredicate::OGT, lv, rv, "vfgt")
                            .map_err(b_err)?,
                        BinOp::Ge => self
                            .builder
                            .build_float_compare(FloatPredicate::OGE, lv, rv, "vfge")
                            .map_err(b_err)?,
                        _ => unreachable!(),
                    };
                    Ok(Some(out))
                } else if lhs.ty == Ty::Bool {
                    let out = match op {
                        BinOp::And => self.builder.build_and(lv, rv, "vand").map_err(b_err)?,
                        BinOp::Or => self.builder.build_or(lv, rv, "vor").map_err(b_err)?,
                        BinOp::Eq => self
                            .builder
                            .build_int_compare(IntPredicate::EQ, lv, rv, "vbeq")
                            .map_err(b_err)?,
                        BinOp::Ne => self
                            .builder
                            .build_int_compare(IntPredicate::NE, lv, rv, "vbne")
                            .map_err(b_err)?,
                        _ => unreachable!(),
                    };
                    Ok(Some(out))
                } else {
                    let unsigned = lhs.ty.is_unsigned_int();
                    let out = match op {
                        BinOp::Add => self.builder.build_int_add(lv, rv, "vadd").map_err(b_err)?,
                        BinOp::Sub => self.builder.build_int_sub(lv, rv, "vsub").map_err(b_err)?,
                        BinOp::Mul => self.builder.build_int_mul(lv, rv, "vmul").map_err(b_err)?,
                        BinOp::Div => {
                            if unsigned {
                                self.builder
                                    .build_int_unsigned_div(lv, rv, "vudiv")
                                    .map_err(b_err)?
                            } else {
                                self.builder
                                    .build_int_signed_div(lv, rv, "vsdiv")
                                    .map_err(b_err)?
                            }
                        }
                        BinOp::Rem => {
                            if unsigned {
                                self.builder
                                    .build_int_unsigned_rem(lv, rv, "vurem")
                                    .map_err(b_err)?
                            } else {
                                self.builder
                                    .build_int_signed_rem(lv, rv, "vsrem")
                                    .map_err(b_err)?
                            }
                        }
                        BinOp::Eq => self
                            .builder
                            .build_int_compare(IntPredicate::EQ, lv, rv, "vieq")
                            .map_err(b_err)?,
                        BinOp::Ne => self
                            .builder
                            .build_int_compare(IntPredicate::NE, lv, rv, "vine")
                            .map_err(b_err)?,
                        BinOp::Lt => self
                            .builder
                            .build_int_compare(
                                if unsigned {
                                    IntPredicate::ULT
                                } else {
                                    IntPredicate::SLT
                                },
                                lv,
                                rv,
                                "vilt",
                            )
                            .map_err(b_err)?,
                        BinOp::Le => self
                            .builder
                            .build_int_compare(
                                if unsigned {
                                    IntPredicate::ULE
                                } else {
                                    IntPredicate::SLE
                                },
                                lv,
                                rv,
                                "vile",
                            )
                            .map_err(b_err)?,
                        BinOp::Gt => self
                            .builder
                            .build_int_compare(
                                if unsigned {
                                    IntPredicate::UGT
                                } else {
                                    IntPredicate::SGT
                                },
                                lv,
                                rv,
                                "vigt",
                            )
                            .map_err(b_err)?,
                        BinOp::Ge => self
                            .builder
                            .build_int_compare(
                                if unsigned {
                                    IntPredicate::UGE
                                } else {
                                    IntPredicate::SGE
                                },
                                lv,
                                rv,
                                "vige",
                            )
                            .map_err(b_err)?,
                        _ => unreachable!(),
                    };
                    Ok(Some(out))
                }
            }
            HirExprKind::Cast {
                expr: inner,
                to,
                kind,
            } => {
                let v = self.lower_vec_expr(inner, vctx)?.unwrap();
                let dst_vty = self.vec_type_for(to, w);
                let out = match (&inner.ty, to, kind) {
                    (a, b, _) if a == b => v,
                    (a, b, _) if a.is_int() && b.is_float() => {
                        if a.is_unsigned_int() {
                            self.builder
                                .build_unsigned_int_to_float(v, dst_vty, "vuitofp")
                                .map_err(b_err)?
                        } else {
                            self.builder
                                .build_signed_int_to_float(v, dst_vty, "vsitofp")
                                .map_err(b_err)?
                        }
                    }
                    (a, b, _) if a.is_float() && b.is_int() => {
                        if b.is_unsigned_int() {
                            self.builder
                                .build_float_to_unsigned_int(v, dst_vty, "vfptoui")
                                .map_err(b_err)?
                        } else {
                            self.builder
                                .build_float_to_signed_int(v, dst_vty, "vfptosi")
                                .map_err(b_err)?
                        }
                    }
                    (Ty::F32, Ty::F64, _) => {
                        self.builder.build_float_ext(v, dst_vty, "vfpext").map_err(b_err)?
                    }
                    (Ty::F64, Ty::F32, _) => self
                        .builder
                        .build_float_trunc(v, dst_vty, "vfptrunc")
                        .map_err(b_err)?,
                    (Ty::Bool, b, _) if b.is_int() => {
                        self.builder.build_int_z_extend(v, dst_vty, "vbzext").map_err(b_err)?
                    }
                    (a, b, _) if a.is_int() && b.is_int() => {
                        let ab = a.int_bits().unwrap_or(64);
                        let bb = b.int_bits().unwrap_or(64);
                        if bb > ab {
                            if a.is_unsigned_int() {
                                self.builder
                                    .build_int_z_extend(v, dst_vty, "vzext")
                                    .map_err(b_err)?
                            } else {
                                self.builder
                                    .build_int_s_extend(v, dst_vty, "vsext")
                                    .map_err(b_err)?
                            }
                        } else if bb < ab {
                            self.builder
                                .build_int_truncate(v, dst_vty, "vtrunc")
                                .map_err(b_err)?
                        } else {
                            v
                        }
                    }
                    _ => v,
                };
                Ok(Some(out))
            }
            HirExprKind::Call {
                callee: HirCallee::Builtin(Builtin::Sqrt),
                args,
            } => {
                let HirArg::Value(arg_e) = &args[0] else {
                    unreachable!()
                };
                let v = self.lower_vec_expr(arg_e, vctx)?.unwrap();
                let vty = self.vec_type_for(&arg_e.ty, w);
                let intr_name = if arg_e.ty == Ty::F32 {
                    format!("llvm.sqrt.v{w}f32")
                } else {
                    format!("llvm.sqrt.v{w}f64")
                };
                let fn_val = self.module.get_function(&intr_name).unwrap_or_else(|| {
                    self.module.add_function(
                        &intr_name,
                        vty.fn_type(&[vty.into()], false),
                        None,
                    )
                });
                let call = self
                    .builder
                    .build_call(fn_val, &[v.into()], "vsqrt")
                    .map_err(b_err)?;
                Ok(Some(
                    call.try_as_basic_value().basic().unwrap().into_vector_value(),
                ))
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let c_vec = self.lower_vec_expr(cond, vctx)?.unwrap();
                let saved_mask = vctx.cur_mask;
                let then_mask = match saved_mask {
                    Some(m) => self.builder.build_and(m, c_vec, "vif.tm").map_err(b_err)?,
                    None => c_vec,
                };
                vctx.cur_mask = Some(then_mask);
                let tv = self.lower_vec_block(then_block, vctx)?;
                let ev = if let Some(eb) = else_branch {
                    let not_c = self.builder.build_not(c_vec, "vif.nc").map_err(b_err)?;
                    let else_mask = match saved_mask {
                        Some(m) => self.builder.build_and(m, not_c, "vif.em").map_err(b_err)?,
                        None => not_c,
                    };
                    vctx.cur_mask = Some(else_mask);
                    self.lower_vec_expr(eb, vctx)?
                } else {
                    None
                };
                vctx.cur_mask = saved_mask;
                if let (Some(t), Some(e)) = (tv, ev) {
                    Ok(Some(
                        self.builder
                            .build_select(c_vec, t, e, "vif.sel")
                            .map_err(b_err)?
                            .into_vector_value(),
                    ))
                } else {
                    Ok(None)
                }
            }
            HirExprKind::Block(b) => self.lower_vec_block(b, vctx),
            HirExprKind::Relaxed(b) => {
                let prev = self.in_relaxed;
                self.in_relaxed = true;
                let res = self.lower_vec_block(b, vctx);
                self.in_relaxed = prev;
                res
            }
            _ => unreachable!("unverified expression in vector for"),
        }
    }

    fn expr_is_uniform_for_vec(&self, expr: &HirExpr, vctx: &VecCtx<'ctx>) -> bool {
        match &expr.kind {
            HirExprKind::Place(p) => match &p.kind {
                HirPlaceKind::Local(id) => !vctx.vec_locals.contains_key(id),
                HirPlaceKind::Index { index, .. } => self.expr_is_uniform_for_vec(index, vctx),
                _ => true,
            },
            HirExprKind::Binary { lhs, rhs, .. } => {
                self.expr_is_uniform_for_vec(lhs, vctx) && self.expr_is_uniform_for_vec(rhs, vctx)
            }
            HirExprKind::Unary { expr: e, .. } | HirExprKind::Cast { expr: e, .. } => {
                self.expr_is_uniform_for_vec(e, vctx)
            }
            _ => true,
        }
    }

    /// Evaluates a unit-stride index (`iv`, `base + iv`, or `iv + base`) at lane 0,
    /// performs a single vector bounds check `idx0 + W <= len`, and returns the element pointer + vector type.
    fn lower_vec_unit_stride_ptr(
        &mut self,
        base: &'a HirPlace,
        index: &'a HirExpr,
        elem_ty: &Ty,
        vctx: &VecCtx<'ctx>,
    ) -> Result<(PointerValue<'ctx>, VectorType<'ctx>), CodegenError> {
        let i64_t = self.ctx.i64_type();
        let iv0 = self
            .builder
            .build_load(i64_t, vctx.iv_scalar_ptr, "iv0")
            .map_err(b_err)?
            .into_int_value();
        let idx0 = match &index.kind {
            HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(id),
                ..
            }) if *id == vctx.iv_local => iv0,
            HirExprKind::Binary {
                op: BinOp::Add,
                lhs,
                rhs,
            } => {
                let l_is_iv = matches!(
                    &lhs.kind,
                    HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::Local(id),
                        ..
                    }) if *id == vctx.iv_local
                );
                let off = if l_is_iv {
                    self.lower_expr(rhs)?.unwrap().into_int_value()
                } else {
                    self.lower_expr(lhs)?.unwrap().into_int_value()
                };
                self.builder.build_int_add(off, iv0, "vidx0").map_err(b_err)?
            }
            _ => unreachable!(),
        };

        let base_ptr = self.lower_place_ptr(base)?;
        let (data_ptr, len_val) = match &base.ty {
            Ty::Array { len, .. } => (base_ptr, i64_t.const_int(*len as u64, false)),
            Ty::Slice(_) | Ty::SliceMut(_) => {
                let fat_ty = self.fat_ptr_type();
                let fat = self
                    .builder
                    .build_load(fat_ty, base_ptr, "vsl.fat")
                    .map_err(b_err)?
                    .into_struct_value();
                let dp = self
                    .builder
                    .build_extract_value(fat, 0, "vsl.p")
                    .map_err(b_err)?
                    .into_pointer_value();
                let sl = self
                    .builder
                    .build_extract_value(fat, 1, "vsl.l")
                    .map_err(b_err)?
                    .into_int_value();
                (dp, sl)
            }
            Ty::Struct(sid) if self.hir.structs[*sid].name.starts_with("List__") => {
                let list_ty = self.struct_types[*sid];
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let pf = self
                    .builder
                    .build_struct_gep(list_ty, base_ptr, 0, "vl.p.ptr")
                    .map_err(b_err)?;
                let lf = self
                    .builder
                    .build_struct_gep(list_ty, base_ptr, 1, "vl.l.ptr")
                    .map_err(b_err)?;
                let dp = self
                    .builder
                    .build_load(ptr_t, pf, "vl.p")
                    .map_err(b_err)?
                    .into_pointer_value();
                let ll = self
                    .builder
                    .build_load(i64_t, lf, "vl.l")
                    .map_err(b_err)?
                    .into_int_value();
                (dp, ll)
            }
            _ => unreachable!(),
        };

        let end_idx = self
            .builder
            .build_int_add(idx0, i64_t.const_int(vctx.width as u64, false), "vidx.end")
            .map_err(b_err)?;
        let in_bounds = self
            .builder
            .build_int_compare(IntPredicate::ULE, end_idx, len_val, "v.ib")
            .map_err(b_err)?;
        let fn_val = self.current_fn();
        let ok_bb = self.ctx.append_basic_block(fn_val, "v.ok");
        let oob_bb = self.ctx.append_basic_block(fn_val, "v.oob");
        self.builder
            .build_conditional_branch(in_bounds, ok_bb, oob_bb)
            .map_err(b_err)?;
        self.builder.position_at_end(oob_bb);
        self.builder.build_call(self.llvm_trap, &[], "").map_err(b_err)?;
        self.builder.build_unreachable().map_err(b_err)?;
        self.builder.position_at_end(ok_bb);

        let elem_llvm_ty = self.lower_ty(elem_ty);
        let elem_ptr = unsafe {
            self.builder
                .build_in_bounds_gep(elem_llvm_ty, data_ptr, &[idx0], "velem")
                .map_err(b_err)?
        };
        let vty = self.vec_type_for(elem_ty, vctx.width);
        Ok((elem_ptr, vty))
    }
}
