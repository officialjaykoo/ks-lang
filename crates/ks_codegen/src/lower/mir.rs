use std::collections::HashMap;

use inkwell::basic_block::BasicBlock;
use inkwell::values::{
    BasicMetadataValueEnum, BasicValue, BasicValueEnum, FunctionValue, PointerValue,
};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate};

use ks_mir::{
    AggregateKind, MirArg, MirBody, MirCallee, MirConst, MirSliceBase, Operand, Place, PlaceElem,
    Rvalue, StatementKind, TerminatorKind, RETURN_PLACE,
};
use ks_sema::{Builtin, HirFn, Ty};
use ks_syntax::{BinOp, ParamConv, UnaryOp};

use crate::CodegenError;

use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Lowers a single verified `MirBody` (Chunk 1+2: scalars, control flow, direct/builtin calls,
    /// non-drop aggregates, `Match`, `Try`, `TryCast`, `Slice`, `BindBorrow`, `sret`/16B returns)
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

        let has_sret = super::types::fn_uses_sret(hir_fn, self.hir);
        let has_reg_agg_ret =
            !has_sret && !hir_fn.is_c_abi && hir_fn.export_name.is_none() && hir_fn.ret_ty.is_aggregate();
        let p_off = u32::from(has_sret);

        // Map parameter local index -> LLVM param index.
        let mut param_index_by_local: HashMap<u32, u32> = HashMap::new();
        for (i, &pid) in mir.params.iter().enumerate() {
            param_index_by_local.insert(pid.0, i as u32 + p_off);
        }

        // Allocate slots for every MIR local (_0 = return place, _1..=_P = params, rest = locals/temps).
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let mut mir_locals: Vec<PointerValue<'ctx>> = Vec::with_capacity(mir.locals.len());
        let mut borrow_ptr_slots: Vec<bool> = Vec::with_capacity(mir.locals.len());

        for (i, decl) in mir.locals.iter().enumerate() {
            let id = i as u32;
            if id == RETURN_PLACE.0 && has_sret {
                mir_locals.push(fn_val.get_nth_param(0).unwrap().into_pointer_value());
                borrow_ptr_slots.push(false);
            } else if let Some(&pidx) = param_index_by_local.get(&id) {
                borrow_ptr_slots.push(false);
                let param_val = fn_val.get_nth_param(pidx).unwrap();
                if !mir.is_c_abi && (matches!(decl.conv, Some(ParamConv::Inout)) || decl.ty.is_aggregate()) {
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
            } else if decl.is_param_ptr {
                // `BindBorrow` local holds an indirect pointer to the borrowed place.
                borrow_ptr_slots.push(true);
                let name = decl.name.as_deref().unwrap_or("borrow");
                let ptr = self.builder.build_alloca(ptr_t, name).map_err(b_err)?;
                mir_locals.push(ptr);
            } else {
                borrow_ptr_slots.push(false);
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
                        let (dst_ptr, dst_align_cap) =
                            self.mir_place_ptr(dst, mir, &mir_locals, &borrow_ptr_slots, fn_val)?;
                        self.lower_mir_assign_into(
                            dst_ptr,
                            &dst.ty,
                            dst_align_cap,
                            rv,
                            mir,
                            &mir_locals,
                            &borrow_ptr_slots,
                            fn_val,
                        )?;
                    }
                    StatementKind::BindBorrow { local, place } => {
                        let (src_ptr, _) =
                            self.mir_place_ptr(place, mir, &mir_locals, &borrow_ptr_slots, fn_val)?;
                        self.builder
                            .build_store(mir_locals[local.0 as usize], src_ptr)
                            .map_err(b_err)?;
                    }
                    StatementKind::StorageLive(_)
                    | StatementKind::StorageDead(_)
                    | StatementKind::Nop => {}
                    StatementKind::SetDiscriminant { place, variant_idx } => {
                        let (p, _) =
                            self.mir_place_ptr(place, mir, &mir_locals, &borrow_ptr_slots, fn_val)?;
                        if let Ty::Enum(eid) = place.ty {
                            let tag_p = self
                                .builder
                                .build_struct_gep(self.enum_types[eid], p, 0, "tag")
                                .map_err(b_err)?;
                            self.builder
                                .build_store(
                                    tag_p,
                                    self.ctx.i32_type().const_int(*variant_idx as u64, false),
                                )
                                .map_err(b_err)?;
                        }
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
                    let discr_val = self
                        .lower_mir_operand(discr, mir, &mir_locals, &borrow_ptr_slots, fn_val)?
                        .into_int_value();
                    let ow_bb = mir_bbs[otherwise.0 as usize];

                    let int_ty = discr_val.get_type();
                    let make_const = |v: u128| {
                        if int_ty.get_bit_width() == 128 {
                            int_ty.const_int_arbitrary_precision(&[v as u64, (v >> 64) as u64])
                        } else {
                            int_ty.const_int(v as u64, false)
                        }
                    };
                    if targets.len() == 1 {
                        let (tval, then_id) = targets[0];
                        let then_bb = mir_bbs[then_id.0 as usize];
                        let cond = if *discr_ty == Ty::Bool && tval == 1 {
                            discr_val
                        } else {
                            self.builder
                                .build_int_compare(
                                    IntPredicate::EQ,
                                    discr_val,
                                    make_const(tval),
                                    "sw.eq",
                                )
                                .map_err(b_err)?
                        };
                        let br = self
                            .builder
                            .build_conditional_branch(cond, then_bb, ow_bb)
                            .map_err(b_err)?;
                        let then_cold = cold_targets.contains(&then_id);
                        let else_cold = cold_targets.contains(otherwise);
                        if then_cold && !else_cold {
                            self.attach_branch_weights(br, 1, 2000);
                        } else if else_cold && !then_cold {
                            self.attach_branch_weights(br, 2000, 1);
                        }
                    } else {
                        let cases: Vec<_> = targets
                            .iter()
                            .map(|&(v, tid)| (make_const(v), mir_bbs[tid.0 as usize]))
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
                    self.lower_mir_call(
                        callee,
                        args,
                        destination.as_ref(),
                        *target,
                        mir,
                        &mir_locals,
                        &borrow_ptr_slots,
                        &mir_bbs,
                        fn_val,
                    )?;
                }
                TerminatorKind::Drop { place, target } => {
                    if self.hir.ty_needs_drop(&place.ty) {
                        let (ptr, _) = self.mir_place_ptr(
                            place,
                            mir,
                            &mir_locals,
                            &borrow_ptr_slots,
                            fn_val,
                        )?;
                        self.emit_drop_in_place(ptr, &place.ty)?;
                    }
                    self.builder
                        .build_unconditional_branch(mir_bbs[target.0 as usize])
                        .map_err(b_err)?;
                }
                TerminatorKind::Return => {
                    let ret_ty = mir.ret_ty();
                    if has_sret || *ret_ty == Ty::Unit {
                        self.builder.build_return(None).map_err(b_err)?;
                    } else if has_reg_agg_ret {
                        let rv = self.load_scalarized(
                            self.lower_ty(ret_ty),
                            mir_locals[RETURN_PLACE.0 as usize],
                        )?;
                        self.builder.build_return(Some(&rv)).map_err(b_err)?;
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

    /// Resolves a MIR `Place` to `(ptr, optional_max_align)` where `Some(8)` indicates an enum
    /// payload pointer whose ABI alignment is capped at 8 bytes.
    fn mir_place_ptr(
        &self,
        place: &Place,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(PointerValue<'ctx>, Option<u32>), CodegenError> {
        let lid = place.local.0 as usize;
        let mut ptr = mir_locals[lid];
        if borrow_ptr_slots[lid] {
            let ptr_t = self.ctx.ptr_type(AddressSpace::default());
            ptr = self
                .builder
                .build_load(ptr_t, ptr, "bptr")
                .map_err(b_err)?
                .into_pointer_value();
        }
        let mut cur_ty = mir.locals[lid].ty.clone();
        let mut active_variant: Option<(usize, usize)> = None;
        let mut align_cap: Option<u32> = None;

        for elem in &place.projection {
            match elem {
                PlaceElem::Downcast(vidx) => {
                    let Ty::Enum(eid) = cur_ty else {
                        return Err(CodegenError("MIR Downcast on non-Enum place".into()));
                    };
                    active_variant = Some((eid, *vidx));
                }
                PlaceElem::Field(fi) => {
                    if let Some((eid, vidx)) = active_variant.take() {
                        let pay_ptr = self
                            .builder
                            .build_struct_gep(self.enum_types[eid], ptr, 1, "payload")
                            .map_err(b_err)?;
                        let vty = self.variant_types[eid][vidx];
                        ptr = self
                            .builder
                            .build_struct_gep(vty, pay_ptr, *fi as u32, "vf")
                            .map_err(b_err)?;
                        cur_ty = self.hir.enums[eid].variants[vidx].fields[*fi].1.clone();
                        align_cap = Some(8);
                    } else if let Ty::Struct(sid) = cur_ty {
                        let llvm_fi = self.struct_field_indices[sid][*fi];
                        ptr = self
                            .builder
                            .build_struct_gep(self.struct_types[sid], ptr, llvm_fi, "fp")
                            .map_err(b_err)?;
                        cur_ty = self.hir.structs[sid].fields[*fi].1.clone();
                    } else {
                        return Err(CodegenError(format!(
                            "MIR Field projection on `{cur_ty:?}`"
                        )));
                    }
                }
                PlaceElem::TupleIndex(ti) => {
                    let Ty::Tuple(ref elems) = cur_ty else {
                        return Err(CodegenError(format!(
                            "MIR TupleIndex on `{cur_ty:?}`"
                        )));
                    };
                    let tty = self.lower_ty(&cur_ty).into_struct_type();
                    ptr = self
                        .builder
                        .build_struct_gep(tty, ptr, *ti as u32, "tp")
                        .map_err(b_err)?;
                    cur_ty = elems[*ti].clone();
                }
                PlaceElem::Index(idx_local) => {
                    let idx_ty = &mir.locals[idx_local.0 as usize].ty;
                    let idx_llvm_ty = self.lower_ty(idx_ty);
                    let mut idx_val = self
                        .builder
                        .build_load(idx_llvm_ty, mir_locals[idx_local.0 as usize], "idx")
                        .map_err(b_err)?
                        .into_int_value();
                    let i64_t = self.ctx.i64_type();
                    if idx_val.get_type().get_bit_width() < 64 {
                        idx_val = if idx_ty.is_signed_int() {
                            self.builder
                                .build_int_s_extend(idx_val, i64_t, "idx.sx")
                                .map_err(b_err)?
                        } else {
                            self.builder
                                .build_int_z_extend(idx_val, i64_t, "idx.zx")
                                .map_err(b_err)?
                        };
                    }
                    let (data_ptr, len_val, elem_ty) = match &cur_ty {
                        Ty::Array { elem, len } => (
                            ptr,
                            i64_t.const_int(*len as u64, false),
                            (**elem).clone(),
                        ),
                        Ty::Slice(elem) | Ty::SliceMut(elem) => {
                            let fat_ty = self.lower_ty(&cur_ty);
                            let fat = self
                                .builder
                                .build_load(fat_ty, ptr, "sl.fat")
                                .map_err(b_err)?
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
                            (dp, lv, (**elem).clone())
                        }
                        other => {
                            return Err(CodegenError(format!(
                                "MIR Index projection on `{other:?}`"
                            )));
                        }
                    };
                    let in_bounds = self
                        .builder
                        .build_int_compare(IntPredicate::ULT, idx_val, len_val, "idx.ok")
                        .map_err(b_err)?;
                    let ok_bb = self.ctx.append_basic_block(fn_val, "idx.ok");
                    let oob_bb = self.ctx.append_basic_block(fn_val, "idx.oob");
                    let br = self
                        .builder
                        .build_conditional_branch(in_bounds, ok_bb, oob_bb)
                        .map_err(b_err)?;
                    self.attach_branch_weights(br, 2000, 1);
                    self.builder.position_at_end(oob_bb);
                    self.emit_flush_and_trap()?;
                    self.builder.position_at_end(ok_bb);

                    let llvm_elem = self.lower_ty(&elem_ty);
                    ptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(llvm_elem, data_ptr, &[idx_val], "ep")
                            .map_err(b_err)?
                    };
                    cur_ty = elem_ty;
                    align_cap = None;
                }
                other => {
                    return Err(CodegenError(format!(
                        "MIR projection `{other:?}` not yet lowered"
                    )));
                }
            }
        }

        Ok((ptr, align_cap))
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_mir_assign_into(
        &mut self,
        dst_ptr: PointerValue<'ctx>,
        dst_ty: &Ty,
        dst_align_cap: Option<u32>,
        rv: &Rvalue,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        match rv {
            Rvalue::Aggregate { kind, operands } => match kind {
                AggregateKind::Struct(sid) => {
                    let sty = self.struct_types[*sid];
                    for (fi, op) in operands.iter().enumerate() {
                        let llvm_fi = self.struct_field_indices[*sid][fi];
                        let fptr = self
                            .builder
                            .build_struct_gep(sty, dst_ptr, llvm_fi, "sf")
                            .map_err(b_err)?;
                        let fty = mir_operand_ty(op);
                        if *fty != Ty::Unit {
                            let v = self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                            self.builder.build_store(fptr, v).map_err(b_err)?;
                        }
                    }
                    Ok(())
                }
                AggregateKind::Tuple => {
                    let tty = self.lower_ty(dst_ty).into_struct_type();
                    for (ti, op) in operands.iter().enumerate() {
                        let tptr = self
                            .builder
                            .build_struct_gep(tty, dst_ptr, ti as u32, "tf")
                            .map_err(b_err)?;
                        let fty = mir_operand_ty(op);
                        if *fty != Ty::Unit {
                            let v = self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                            self.builder.build_store(tptr, v).map_err(b_err)?;
                        }
                    }
                    Ok(())
                }
                AggregateKind::Array(elem_ty) => {
                    let llvm_elem = self.lower_ty(elem_ty);
                    let i64_t = self.ctx.i64_type();
                    for (i, op) in operands.iter().enumerate() {
                        let idx = i64_t.const_int(i as u64, false);
                        let ep = unsafe {
                            self.builder
                                .build_in_bounds_gep(llvm_elem, dst_ptr, &[idx], "ae")
                                .map_err(b_err)?
                        };
                        if *elem_ty != Ty::Unit {
                            let v = self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                            self.builder.build_store(ep, v).map_err(b_err)?;
                        }
                    }
                    Ok(())
                }
                AggregateKind::Enum {
                    enum_id,
                    variant_idx,
                } => {
                    let ety = self.enum_types[*enum_id];
                    let tag_p = self
                        .builder
                        .build_struct_gep(ety, dst_ptr, 0, "tag")
                        .map_err(b_err)?;
                    self.builder
                        .build_store(
                            tag_p,
                            self.ctx.i32_type().const_int(*variant_idx as u64, false),
                        )
                        .map_err(b_err)?;
                    if !operands.is_empty() {
                        let pay_p = self
                            .builder
                            .build_struct_gep(ety, dst_ptr, 1, "payload")
                            .map_err(b_err)?;
                        let vty = self.variant_types[*enum_id][*variant_idx];
                        for (fi, op) in operands.iter().enumerate() {
                            let fty = mir_operand_ty(op).clone();
                            let fptr = self
                                .builder
                                .build_struct_gep(vty, pay_p, fi as u32, "vf")
                                .map_err(b_err)?;
                            let v = self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                            let st = self.builder.build_store(fptr, v).map_err(b_err)?;
                            if self.ty_align(&fty) > 8 {
                                let _ = st.set_alignment(8);
                            }
                        }
                    }
                    Ok(())
                }
                AggregateKind::Closure(_) => Err(CodegenError(
                    "MIR Closure aggregate not yet lowered (Chunk 4)".into(),
                )),
            },
            Rvalue::Repeat { operand, len } => {
                let elem_ty = mir_operand_ty(operand).clone();
                let v = self.lower_mir_operand(operand, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                if elem_ty != Ty::Unit && *len > 0 {
                    let llvm_elem = self.lower_ty(&elem_ty);
                    let i64_t = self.ctx.i64_type();
                    if *len <= 16 {
                        for i in 0..*len {
                            let idx = i64_t.const_int(i as u64, false);
                            let ep = unsafe {
                                self.builder
                                    .build_in_bounds_gep(llvm_elem, dst_ptr, &[idx], "re")
                                    .map_err(b_err)?
                            };
                            self.builder.build_store(ep, v).map_err(b_err)?;
                        }
                    } else {
                        let idx_slot = self.build_entry_alloca(i64_t.into(), "rep.i")?;
                        self.builder
                            .build_store(idx_slot, i64_t.const_zero())
                            .map_err(b_err)?;
                        let hdr = self.ctx.append_basic_block(fn_val, "rep.hdr");
                        let body = self.ctx.append_basic_block(fn_val, "rep.body");
                        let done = self.ctx.append_basic_block(fn_val, "rep.done");
                        self.builder.build_unconditional_branch(hdr).map_err(b_err)?;
                        self.builder.position_at_end(hdr);
                        let i_v = self
                            .builder
                            .build_load(i64_t, idx_slot, "ri")
                            .map_err(b_err)?
                            .into_int_value();
                        let more = self
                            .builder
                            .build_int_compare(
                                IntPredicate::ULT,
                                i_v,
                                i64_t.const_int(*len as u64, false),
                                "ri.lt",
                            )
                            .map_err(b_err)?;
                        self.builder
                            .build_conditional_branch(more, body, done)
                            .map_err(b_err)?;
                        self.builder.position_at_end(body);
                        let ep = unsafe {
                            self.builder
                                .build_in_bounds_gep(llvm_elem, dst_ptr, &[i_v], "re")
                                .map_err(b_err)?
                        };
                        self.builder.build_store(ep, v).map_err(b_err)?;
                        let next = self
                            .builder
                            .build_int_add(i_v, i64_t.const_int(1, false), "ri.n")
                            .map_err(b_err)?;
                        self.builder.build_store(idx_slot, next).map_err(b_err)?;
                        self.builder.build_unconditional_branch(hdr).map_err(b_err)?;
                        self.builder.position_at_end(done);
                    }
                }
                Ok(())
            }
            _ => {
                let val = self.lower_mir_rvalue(rv, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                if *dst_ty != Ty::Unit {
                    let st = self.builder.build_store(dst_ptr, val).map_err(b_err)?;
                    if let Some(cap) = dst_align_cap
                        && self.ty_align(dst_ty) > u64::from(cap)
                    {
                        let _ = st.set_alignment(cap);
                    }
                }
                Ok(())
            }
        }
    }

    fn lower_mir_operand(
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
                    return Ok(self.ctx.i8_type().const_zero().into());
                }
                let (ptr, align_cap) =
                    self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let llvm_ty = self.lower_ty(&p.ty);
                let ld = self.builder.build_load(llvm_ty, ptr, "v").map_err(b_err)?;
                if let Some(cap) = align_cap
                    && self.ty_align(&p.ty) > u64::from(cap)
                    && let Some(iv) = ld.as_instruction_value()
                {
                    let _ = iv.set_alignment(cap);
                }
                Ok(ld)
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
            MirConst::CFnPtr(fid) => {
                Ok(self.fn_values[*fid].as_global_value().as_pointer_value().into())
            }
        }
    }

    fn lower_mir_rvalue(
        &mut self,
        rv: &Rvalue,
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
                let l = self.lower_mir_operand(lhs, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let r = self.lower_mir_operand(rhs, mir, mir_locals, borrow_ptr_slots, fn_val)?;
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
                let v = self.lower_mir_operand(operand, mir, mir_locals, borrow_ptr_slots, fn_val)?;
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
                let (ptr, _) =
                    self.mir_place_ptr(place, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                Ok(ptr.into())
            }
            Rvalue::Discriminant(place) => {
                let Ty::Enum(eid) = place.ty else {
                    return Err(CodegenError("MIR Discriminant on non-Enum".into()));
                };
                let (ptr, _) =
                    self.mir_place_ptr(place, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let tag_p = self
                    .builder
                    .build_struct_gep(self.enum_types[eid], ptr, 0, "tagp")
                    .map_err(b_err)?;
                self.builder
                    .build_load(self.ctx.i32_type(), tag_p, "tag")
                    .map_err(b_err)
            }
            Rvalue::Slice { base, start, end } => {
                let i64_t = self.ctx.i64_type();
                let i8_t = self.ctx.i8_type();
                let (data_ptr, total_len, elem_ty, is_str) = match base {
                    MirSliceBase::Place(p) => {
                        let Ty::Array { elem, len } = &p.ty else {
                            return Err(CodegenError("MIR Slice Place must be Array".into()));
                        };
                        let (arr_ptr, _) =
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
                self.attach_branch_weights(br, 2000, 1);
                self.builder.position_at_end(oob_bb);
                self.emit_flush_and_trap()?;
                self.builder.position_at_end(ok_bb);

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
                        self.emit_flush_and_trap()?;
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
            Rvalue::Aggregate { .. } | Rvalue::Repeat { .. } => {
                unreachable!("Aggregate/Repeat handled in lower_mir_assign_into")
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_mir_call(
        &mut self,
        callee: &MirCallee,
        args: &[MirArg],
        destination: Option<&Place>,
        target: Option<ks_mir::BasicBlockId>,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        mir_bbs: &[BasicBlock<'ctx>],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        match callee {
            MirCallee::Fn(fid) => {
                let callee_fn = &self.hir.functions[*fid];
                let callee_sret = super::types::fn_uses_sret(callee_fn, self.hir);
                let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    Vec::with_capacity(args.len() + usize::from(callee_sret));

                if callee_sret {
                    let sret_ptr = if let Some(dst) = destination {
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?
                            .0
                    } else {
                        self.build_entry_alloca_for_ty(&callee_fn.ret_ty, "mir.sret.discard")?
                    };
                    llvm_args.push(sret_ptr.into());
                }

                for (param, a) in callee_fn.params.iter().zip(args.iter()) {
                    match a {
                        MirArg::Inout(p) => {
                            let (ptr, _) =
                                self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                            llvm_args.push(ptr.into());
                        }
                        MirArg::Operand(op) => {
                            if !callee_fn.is_c_abi && param.ty.is_aggregate() {
                                let ptr = match op {
                                    Operand::Copy(p) | Operand::Move(p)
                                        if matches!(param.conv, ParamConv::Let)
                                            && (!callee_sret
                                                || destination.is_none_or(|d| d.local != p.local)) =>
                                    {
                                        self.mir_place_ptr(
                                            p,
                                            mir,
                                            mir_locals,
                                            borrow_ptr_slots,
                                            fn_val,
                                        )?
                                        .0
                                    }
                                    other => {
                                        let slot = self.build_entry_alloca_for_ty(
                                            &param.ty,
                                            "mir.arg.agg",
                                        )?;
                                        let val = self.lower_mir_operand(
                                            other,
                                            mir,
                                            mir_locals,
                                            borrow_ptr_slots,
                                            fn_val,
                                        )?;
                                        self.builder.build_store(slot, val).map_err(b_err)?;
                                        slot
                                    }
                                };
                                llvm_args.push(ptr.into());
                            } else {
                                llvm_args.push(
                                    self.lower_mir_operand(
                                        op,
                                        mir,
                                        mir_locals,
                                        borrow_ptr_slots,
                                        fn_val,
                                    )?
                                    .into(),
                                );
                            }
                        }
                    }
                }

                let call = self
                    .builder
                    .build_call(self.fn_values[*fid], &llvm_args, "call")
                    .map_err(b_err)?;
                if !callee_sret
                    && let Some(dst) = destination
                    && let Some(val) = call.try_as_basic_value().basic()
                {
                    let (ptr, _) =
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    if dst.ty.is_aggregate() {
                        self.store_scalarized(val, ptr)?;
                    } else {
                        self.builder.build_store(ptr, val).map_err(b_err)?;
                    }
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
                            llvm_args.push(
                                self.lower_mir_operand(
                                    op,
                                    mir,
                                    mir_locals,
                                    borrow_ptr_slots,
                                    fn_val,
                                )?
                                .into(),
                            );
                        }
                        MirArg::Inout(p) => {
                            let (ptr, _) =
                                self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                            llvm_args.push(ptr.into());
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
                    let (ptr, _) =
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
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
                    let v =
                        self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    let call = self
                        .builder
                        .build_call(self.llvm_sqrt_f64, &[v.into()], "sqrt")
                        .map_err(b_err)?
                        .try_as_basic_value()
                        .basic()
                        .unwrap();
                    self.apply_relaxed_fmf(call.into_float_value());
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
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
                    let cond = self
                        .lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_int_value();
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
                Builtin::SliceLen(_) | Builtin::SliceMutLen(_) | Builtin::StrLen => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let fat = self
                        .lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_struct_value();
                    let len = self
                        .builder
                        .build_extract_value(fat, 1, "fat.len")
                        .map_err(b_err)?;
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, len).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::AllocCount | Builtin::DeallocCount => {
                    let i64_t = self.ctx.i64_type();
                    let global = if matches!(b, Builtin::AllocCount) {
                        self.alloc_fns.alloc_calls
                    } else {
                        self.alloc_fns.dealloc_calls
                    };
                    let val: BasicValueEnum<'ctx> = if let Some(g) = global {
                        let inst = self
                            .builder
                            .build_load(i64_t, g.as_pointer_value(), "acnt")
                            .map_err(b_err)?;
                        let iv = inst.as_instruction_value().unwrap();
                        let _ = iv.set_alignment(8);
                        iv.set_atomic_ordering(inkwell::AtomicOrdering::Acquire)
                            .map_err(b_err)?;
                        inst
                    } else {
                        i64_t.const_zero().into()
                    };
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, val).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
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
