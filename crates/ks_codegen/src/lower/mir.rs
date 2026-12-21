use std::collections::HashMap;

use inkwell::basic_block::BasicBlock;
use inkwell::values::{
    BasicMetadataValueEnum, BasicValueEnum, FunctionValue, PointerValue,
};
use inkwell::{FloatPredicate, IntPredicate};

use ks_mir::{
    MirArg, MirBody, MirCallee, MirConst, Operand, Place, Rvalue, StatementKind, TerminatorKind,
    RETURN_PLACE,
};
use ks_sema::{Builtin, HirFn, Ty};
use ks_syntax::{BinOp, ParamConv, UnaryOp};

use crate::CodegenError;

use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Lowers a single verified `MirBody` (Chunk 1/2: scalars, control flow, direct/builtin calls)
    /// into LLVM IR inside `fn_val`.
    pub(super) fn lower_mir_fn(
        &mut self,
        hir_fn: &'a HirFn,
        mir: &MirBody,
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let entry = self.ctx.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);
        if let Some(ref mut dbg) = self.debug {
            let llvm_name = if let Some(ref exp) = hir_fn.export_name {
                exp.as_str()
            } else if hir_fn.name == "main" {
                "__ks_main"
            } else {
                hir_fn.name.as_str()
            };
            let entry_loc = dbg.begin_function(self.ctx, hir_fn, llvm_name, fn_val);
            self.builder.set_current_debug_location(entry_loc);
        }

        self.in_relaxed = mir.relaxed;

        // Map parameter local index -> LLVM param index.
        let mut param_index_by_local: HashMap<u32, u32> = HashMap::new();
        for (i, &pid) in mir.params.iter().enumerate() {
            param_index_by_local.insert(pid.0, i as u32);
        }

        // Allocate slots for every MIR local (_0 = return place, _1..=_P = params, rest = locals/temps).
        let mut mir_locals: Vec<PointerValue<'ctx>> = Vec::with_capacity(mir.locals.len());
        for (i, decl) in mir.locals.iter().enumerate() {
            let id = i as u32;
            if let Some(&pidx) = param_index_by_local.get(&id) {
                let param_val = fn_val.get_nth_param(pidx).unwrap();
                if !mir.is_c_abi && matches!(decl.conv, Some(ParamConv::Inout)) {
                    mir_locals.push(param_val.into_pointer_value());
                } else {
                    let llvm_ty = self.lower_ty(&decl.ty);
                    let name = decl.name.as_deref().unwrap_or("arg");
                    let ptr = self.builder.build_alloca(llvm_ty, name).map_err(b_err)?;
                    let align = self.ty_align(&decl.ty);
                    if align > 1
                        && let Some(iv) = ptr.as_instruction()
                    {
                        let _ = iv.set_alignment(align as u32);
                    }
                    let st = self.builder.build_store(ptr, param_val).map_err(b_err)?;
                    if align > 1 {
                        let _ = st.set_alignment(align as u32);
                    }
                    mir_locals.push(ptr);
                }
            } else {
                let llvm_ty = self.lower_ty(&decl.ty);
                let name = decl.name.as_deref().unwrap_or("tmp");
                let ptr = self.builder.build_alloca(llvm_ty, name).map_err(b_err)?;
                let align = self.ty_align(&decl.ty);
                if align > 1
                    && let Some(iv) = ptr.as_instruction()
                {
                    let _ = iv.set_alignment(align as u32);
                }
                mir_locals.push(ptr);
            }
        }

        if let Some(ref mut dbg) = self.debug {
            for (i, &pid) in mir.params.iter().enumerate() {
                let decl = &mir.locals[pid.0 as usize];
                let name = decl.name.as_deref().unwrap_or("arg");
                dbg.declare_param(
                    self.ctx,
                    self.hir,
                    fn_val,
                    name,
                    (i + 1) as u32,
                    &decl.ty,
                    hir_fn.span,
                    mir_locals[pid.0 as usize],
                    entry,
                );
            }
        }

        // Pre-create one LLVM BasicBlock per MIR BasicBlock.
        let mir_bbs: Vec<BasicBlock<'ctx>> = (0..mir.blocks.len())
            .map(|i| self.ctx.append_basic_block(fn_val, &format!("mir.bb{i}")))
            .collect();

        self.builder
            .build_unconditional_branch(mir_bbs[0])
            .map_err(b_err)?;

        for (bi, bb_data) in mir.blocks.iter().enumerate() {
            self.builder.position_at_end(mir_bbs[bi]);

            for stmt in &bb_data.statements {
                self.set_debug_loc(stmt.span);
                match &stmt.kind {
                    StatementKind::Assign(dst, rv) => {
                        let dst_ptr = self.mir_place_ptr(dst, &mir_locals)?;
                        let val = self.lower_mir_rvalue(rv, &mir_locals)?;
                        if dst.ty != Ty::Unit {
                            self.builder.build_store(dst_ptr, val).map_err(b_err)?;
                        }
                    }
                    StatementKind::StorageLive(_)
                    | StatementKind::StorageDead(_)
                    | StatementKind::Nop => {}
                    StatementKind::SetDiscriminant { .. } => {
                        return Err(CodegenError(
                            "MIR SetDiscriminant not yet lowered (Chunk 3)".into(),
                        ));
                    }
                }
            }

            let term = bb_data.terminator.as_ref().ok_or_else(|| {
                CodegenError(format!(
                    "MIR block bb{bi} in `{}` missing terminator",
                    mir.name
                ))
            })?;
            self.set_debug_loc(term.span);

            match &term.kind {
                TerminatorKind::Goto { target } => {
                    self.builder
                        .build_unconditional_branch(mir_bbs[target.0 as usize])
                        .map_err(b_err)?;
                }
                TerminatorKind::SwitchInt {
                    discr,
                    targets,
                    otherwise,
                    cold_targets,
                } => {
                    let discr_ty = mir_operand_ty(discr);
                    let discr_val = self.lower_mir_operand(discr, &mir_locals)?.into_int_value();
                    let ow_bb = mir_bbs[otherwise.0 as usize];

                    if *discr_ty == Ty::Bool && targets.len() == 1 && targets[0].0 == 1 {
                        let then_id = targets[0].1;
                        let then_bb = mir_bbs[then_id.0 as usize];
                        let br = self
                            .builder
                            .build_conditional_branch(discr_val, then_bb, ow_bb)
                            .map_err(b_err)?;
                        let then_cold = cold_targets.contains(&then_id);
                        let else_cold = cold_targets.contains(otherwise);
                        if then_cold && !else_cold {
                            self.attach_branch_weights(br, 1, 2000);
                        } else if else_cold && !then_cold {
                            self.attach_branch_weights(br, 2000, 1);
                        }
                    } else {
                        let int_ty = discr_val.get_type();
                        let cases: Vec<_> = targets
                            .iter()
                            .map(|&(v, tid)| {
                                (int_ty.const_int(v as u64, false), mir_bbs[tid.0 as usize])
                            })
                            .collect();
                        self.builder
                            .build_switch(discr_val, ow_bb, &cases)
                            .map_err(b_err)?;
                    }
                }
                TerminatorKind::Call {
                    callee,
                    args,
                    destination,
                    target,
                } => {
                    self.lower_mir_call(callee, args, destination.as_ref(), *target, &mir_locals, &mir_bbs, fn_val)?;
                }
                TerminatorKind::Drop { target, .. } => {
                    self.builder
                        .build_unconditional_branch(mir_bbs[target.0 as usize])
                        .map_err(b_err)?;
                }
                TerminatorKind::Return => {
                    let ret_ty = mir.ret_ty();
                    if *ret_ty == Ty::Unit {
                        self.builder.build_return(None).map_err(b_err)?;
                    } else {
                        let llvm_ret_ty = self.lower_ty(ret_ty);
                        let rv = self
                            .builder
                            .build_load(llvm_ret_ty, mir_locals[RETURN_PLACE.0 as usize], "ret.v")
                            .map_err(b_err)?;
                        self.builder.build_return(Some(&rv)).map_err(b_err)?;
                    }
                }
                TerminatorKind::Abort => {
                    self.emit_flush_and_trap()?;
                }
                TerminatorKind::Unreachable => {
                    self.builder.build_unreachable().map_err(b_err)?;
                }
            }
        }

        if let Some(ref mut dbg) = self.debug {
            self.builder.unset_current_debug_location();
            dbg.end_function();
        }
        Ok(())
    }

    fn mir_place_ptr(
        &self,
        place: &Place,
        mir_locals: &[PointerValue<'ctx>],
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        if !place.projection.is_empty() {
            return Err(CodegenError(
                "MIR place projections not yet lowered (Chunk 3)".into(),
            ));
        }
        Ok(mir_locals[place.local.0 as usize])
    }

    fn lower_mir_operand(
        &mut self,
        op: &Operand,
        mir_locals: &[PointerValue<'ctx>],
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        match op {
            Operand::Copy(p) | Operand::Move(p) => {
                if p.ty == Ty::Unit {
                    return Ok(self.ctx.i8_type().const_zero().into());
                }
                let ptr = self.mir_place_ptr(p, mir_locals)?;
                let llvm_ty = self.lower_ty(&p.ty);
                self.builder.build_load(llvm_ty, ptr, "v").map_err(b_err)
            }
            Operand::Const(c) => self.lower_mir_const(c),
        }
    }

    fn lower_mir_const(&self, c: &MirConst) -> Result<BasicValueEnum<'ctx>, CodegenError> {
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
                let g = self
                    .builder
                    .build_global_string_ptr(s, "mir.str")
                    .map_err(b_err)?;
                let len = self.ctx.i64_type().const_int(s.len() as u64, false);
                self.build_fat_ptr(g.as_pointer_value(), len)
            }
            MirConst::Unit | MirConst::FnItem(_) => Ok(self.ctx.i8_type().const_zero().into()),
            MirConst::CFnPtr(fid) => Ok(self.fn_values[*fid].as_global_value().as_pointer_value().into()),
        }
    }

    fn lower_mir_rvalue(
        &mut self,
        rv: &Rvalue,
        mir_locals: &[PointerValue<'ctx>],
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        match rv {
            Rvalue::Use(op) => self.lower_mir_operand(op, mir_locals),
            Rvalue::UnaryOp {
                op,
                operand,
                relaxed,
            } => {
                let ty = mir_operand_ty(operand).clone();
                let v = self.lower_mir_operand(operand, mir_locals)?;
                let prev = self.in_relaxed;
                self.in_relaxed = *relaxed;
                let res = match op {
                    UnaryOp::Neg => {
                        if ty.is_float() {
                            let fv = self
                                .builder
                                .build_float_neg(v.into_float_value(), "fneg")
                                .map_err(b_err)?;
                            self.apply_relaxed_fmf(fv);
                            fv.into()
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
                };
                self.in_relaxed = prev;
                Ok(res)
            }
            Rvalue::BinaryOp {
                op,
                lhs,
                rhs,
                relaxed,
            } => {
                let lhs_ty = mir_operand_ty(lhs).clone();
                let rhs_ty = mir_operand_ty(rhs).clone();
                let l = self.lower_mir_operand(lhs, mir_locals)?;
                let r = self.lower_mir_operand(rhs, mir_locals)?;
                let prev = self.in_relaxed;
                self.in_relaxed = *relaxed;
                let res: BasicValueEnum<'ctx> = if lhs_ty.is_float() {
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
                    match op {
                        BinOp::Add => self.builder.build_int_add(li, ri, "add").map_err(b_err)?.into(),
                        BinOp::Sub => self.builder.build_int_sub(li, ri, "sub").map_err(b_err)?.into(),
                        BinOp::Mul => self.builder.build_int_mul(li, ri, "mul").map_err(b_err)?.into(),
                        BinOp::Div => if unsigned {
                            self.builder.build_int_unsigned_div(li, ri, "udiv")
                        } else {
                            self.builder.build_int_signed_div(li, ri, "sdiv")
                        }
                        .map_err(b_err)?
                        .into(),
                        BinOp::Rem => if unsigned {
                            self.builder.build_int_unsigned_rem(li, ri, "urem")
                        } else {
                            self.builder.build_int_signed_rem(li, ri, "srem")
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
                let v = self.lower_mir_operand(operand, mir_locals)?;
                self.emit_cast_value(v, &from_ty, to, *kind)
            }
            Rvalue::Ref { place, .. } => Ok(self.mir_place_ptr(place, mir_locals)?.into()),
            Rvalue::Aggregate { .. } | Rvalue::Discriminant(_) => Err(CodegenError(
                "MIR Aggregate/Discriminant not yet lowered (Chunk 3)".into(),
            )),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_mir_call(
        &mut self,
        callee: &MirCallee,
        args: &[MirArg],
        destination: Option<&Place>,
        target: Option<ks_mir::BasicBlockId>,
        mir_locals: &[PointerValue<'ctx>],
        mir_bbs: &[BasicBlock<'ctx>],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        match callee {
            MirCallee::Fn(fid) => {
                let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    Vec::with_capacity(args.len());
                for a in args {
                    match a {
                        MirArg::Operand(op) => {
                            llvm_args.push(self.lower_mir_operand(op, mir_locals)?.into());
                        }
                        MirArg::Inout(p) => {
                            llvm_args.push(self.mir_place_ptr(p, mir_locals)?.into());
                        }
                    }
                }
                let call = self
                    .builder
                    .build_call(self.fn_values[*fid], &llvm_args, "call")
                    .map_err(b_err)?;
                if let Some(dst) = destination
                    && let Some(val) = call.try_as_basic_value().basic()
                {
                    let ptr = self.mir_place_ptr(dst, mir_locals)?;
                    self.builder.build_store(ptr, val).map_err(b_err)?;
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                } else {
                    self.builder.build_unreachable().map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::ExternFn(ef_id) => {
                let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    Vec::with_capacity(args.len());
                for a in args {
                    match a {
                        MirArg::Operand(op) => {
                            llvm_args.push(self.lower_mir_operand(op, mir_locals)?.into());
                        }
                        MirArg::Inout(p) => {
                            llvm_args.push(self.mir_place_ptr(p, mir_locals)?.into());
                        }
                    }
                }
                let call = self
                    .builder
                    .build_call(self.extern_fn_values[*ef_id], &llvm_args, "ecall")
                    .map_err(b_err)?;
                if let Some(dst) = destination
                    && let Some(val) = call.try_as_basic_value().basic()
                {
                    let ptr = self.mir_place_ptr(dst, mir_locals)?;
                    self.builder.build_store(ptr, val).map_err(b_err)?;
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                } else {
                    self.builder.build_unreachable().map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::Builtin(b) => match b {
                Builtin::ColdPath => {
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    } else {
                        self.builder.build_unreachable().map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::Sqrt => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let v = self.lower_mir_operand(op, mir_locals)?;
                    let call = self
                        .builder
                        .build_call(self.llvm_sqrt_f64, &[v.into()], "sqrt")
                        .map_err(b_err)?
                        .try_as_basic_value()
                        .basic()
                        .unwrap();
                    self.apply_relaxed_fmf(call.into_float_value());
                    if let Some(dst) = destination {
                        let ptr = self.mir_place_ptr(dst, mir_locals)?;
                        self.builder.build_store(ptr, call).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::Assert => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let cond = self.lower_mir_operand(op, mir_locals)?.into_int_value();
                    let ok_bb = mir_bbs[target.unwrap().0 as usize];
                    let fail_bb = self.ctx.append_basic_block(fn_val, "assert.fail");
                    let br = self
                        .builder
                        .build_conditional_branch(cond, ok_bb, fail_bb)
                        .map_err(b_err)?;
                    self.attach_branch_weights(br, 2000, 1);
                    self.builder.position_at_end(fail_bb);
                    self.emit_flush_and_trap()?;
                    Ok(())
                }
                Builtin::Abort => {
                    self.emit_flush_and_trap()?;
                    Ok(())
                }
                other => Err(CodegenError(format!(
                    "MIR builtin `{other:?}` not yet lowered"
                ))),
            },
        }
    }
}

fn mir_operand_ty(op: &Operand) -> &Ty {
    match op {
        Operand::Copy(p) | Operand::Move(p) => &p.ty,
        Operand::Const(c) => match c {
            MirConst::Int { ty, .. } | MirConst::UInt { ty, .. } | MirConst::Float { ty, .. } => ty,
            MirConst::Bool(_) => &Ty::Bool,
            MirConst::Char(_) => &Ty::Char,
            MirConst::Str(_) => &Ty::Str,
            MirConst::Unit => &Ty::Unit,
            MirConst::FnItem(_) | MirConst::CFnPtr(_) => &Ty::Unit,
        },
    }
}
