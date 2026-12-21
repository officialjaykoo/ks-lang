use std::collections::HashMap;

use inkwell::basic_block::BasicBlock;
use inkwell::module::Linkage;
use inkwell::types::{BasicMetadataTypeEnum, BasicType};
use inkwell::values::{
    BasicMetadataValueEnum, BasicValue, BasicValueEnum, FunctionValue, PointerValue,
};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate};

use ks_mir::{
    AggregateKind, MirArg, MirBody, MirCallee, MirConst, MirRcTarget, MirSliceBase, Operand,
    Place, PlaceElem, Rvalue, StatementKind, TerminatorKind, RETURN_PLACE,
};
use ks_sema::{Builtin, HirFn, RcAccessKind, Ty};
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
        self.lower_mir_fn_with_opts(hir_fn, mir, fn_val, None, false)
    }

    pub(super) fn lower_mir_fn_with_opts(
        &mut self,
        hir_fn: &'a HirFn,
        mir: &MirBody,
        fn_val: FunctionValue<'ctx>,
        name_override: Option<&str>,
        indirect_vec: bool,
    ) -> Result<(), CodegenError> {
        let entry = self.ctx.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);
        let llvm_name = if let Some(ov) = name_override {
            ov
        } else if let Some(ref exp) = hir_fn.export_name {
            exp.as_str()
        } else if hir_fn.name == "main" {
            "__ks_main"
        } else {
            hir_fn.name.as_str()
        };
        if let Some(ref mut dbg) = self.debug {
            let entry_loc = dbg.begin_function(self.ctx, hir_fn, llvm_name, fn_val);
            self.builder.set_current_debug_location(entry_loc);
        }

        self.in_relaxed = mir.relaxed;
        self.list_param_alias_md.clear();
        self.all_list_elem_scopes_md = None;
        self.populate_list_param_alias_md(hir_fn, llvm_name);

        let has_sret = super::types::fn_uses_sret(hir_fn, self.hir)
            || (indirect_vec && super::multiversion::is_simd_or_mask(&hir_fn.ret_ty));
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
                if !mir.is_c_abi
                    && (matches!(decl.conv, Some(ParamConv::Inout))
                        || decl.ty.is_aggregate()
                        || (indirect_vec && super::multiversion::is_simd_or_mask(&decl.ty)))
                {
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
            for (i, decl) in mir.locals.iter().enumerate() {
                let id = i as u32;
                if id == RETURN_PLACE.0 || param_index_by_local.contains_key(&id) {
                    continue;
                }
                if let Some(name) = decl.name.as_deref()
                    && !name.ends_with(".live")
                    && !name.starts_with("__")
                    && name != "lv.guard"
                {
                    dbg.declare_local(
                        self.ctx,
                        self.hir,
                        fn_val,
                        name,
                        &decl.ty,
                        decl.span,
                        mir_locals[i],
                        entry,
                    );
                }
            }
        }

        // Pre-create one LLVM BasicBlock per MIR BasicBlock.
        let mir_bbs: Vec<BasicBlock<'ctx>> = mir
            .blocks
            .iter()
            .enumerate()
            .map(|(i, bb)| {
                let name = bb
                    .label
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("mir.bb{i}"));
                self.ctx.append_basic_block(fn_val, &name)
            })
            .collect();
        let mut reg_ret_bb: Option<BasicBlock<'ctx>> = None;

        self.builder
            .build_unconditional_branch(mir_bbs[0])
            .map_err(b_err)?;

        for (bi, bb_data) in mir.blocks.iter().enumerate() {
            self.builder.position_at_end(mir_bbs[bi]);

            for stmt in &bb_data.statements {
                self.set_debug_loc(stmt.span);
                match &stmt.kind {
                    StatementKind::Assign(dst, rv) => {
                        if let Some((list_place, list_sid, elem_sid, idx_local, unchecked)) =
                            self.split_soa_whole_elem_place(dst, mir)
                        {
                            let val = self.lower_mir_rvalue(
                                rv,
                                &dst.ty,
                                mir,
                                &mir_locals,
                                &borrow_ptr_slots,
                                fn_val,
                            )?;
                            let agg = val.into_struct_value();
                            let (list_ptr, _) = self.mir_place_ptr(
                                &list_place,
                                mir,
                                &mir_locals,
                                &borrow_ptr_slots,
                                fn_val,
                            )?;
                            let idx_val = self.load_mir_index_i64(
                                idx_local,
                                mir,
                                &mir_locals,
                            )?;
                            if !unchecked {
                                self.emit_mir_soa_bounds_check(list_ptr, idx_val, list_sid, elem_sid, fn_val)?;
                            }
                            let nfields = self.hir.structs[elem_sid].fields.len();
                            for fi in 0..nfields {
                                let fptr = self.lower_soa_field_ptr(
                                    list_ptr,
                                    idx_val,
                                    list_sid,
                                    elem_sid,
                                    fi,
                                )?;
                                let llvm_fi = self.struct_field_indices[elem_sid][fi];
                                let fv = self
                                    .builder
                                    .build_extract_value(agg, llvm_fi, "soa.ext")
                                    .map_err(b_err)?;
                                self.builder.build_store(fptr, fv).map_err(b_err)?;
                            }
                        } else if dst.projection.is_empty()
                            && borrow_ptr_slots[dst.local.0 as usize]
                            && matches!(dst.ty, Ty::Ptr(_))
                        {
                            let val = self.lower_mir_rvalue(
                                rv,
                                &dst.ty,
                                mir,
                                &mir_locals,
                                &borrow_ptr_slots,
                                fn_val,
                            )?;
                            self.builder
                                .build_store(mir_locals[dst.local.0 as usize], val)
                                .map_err(b_err)?;
                        } else {
                            let (dst_ptr, dst_align_cap) = self.mir_place_ptr(
                                dst,
                                mir,
                                &mir_locals,
                                &borrow_ptr_slots,
                                fn_val,
                            )?;
                            self.lower_mir_assign_into(
                                dst,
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
                    }
                    StatementKind::BindBorrow { local, place } => {
                        let (src_ptr, _) =
                            self.mir_place_ptr(place, mir, &mir_locals, &borrow_ptr_slots, fn_val)?;
                        self.builder
                            .build_store(mir_locals[local.0 as usize], src_ptr)
                            .map_err(b_err)?;
                    }
                    StatementKind::SimdStore {
                        vec,
                        dst,
                        idx,
                        unchecked,
                        elem,
                        len,
                    } => {
                        let v = self
                            .lower_mir_operand(vec, mir, &mir_locals, &borrow_ptr_slots, fn_val)?
                            .into_vector_value();
                        let (buf_ptr, buf_len) = self.mir_simd_buf_from_place(
                            dst,
                            mir,
                            &mir_locals,
                            &borrow_ptr_slots,
                            fn_val,
                        )?;
                        let idx_v = self
                            .lower_mir_operand(idx, mir, &mir_locals, &borrow_ptr_slots, fn_val)?
                            .into_int_value();
                        if !*unchecked {
                            self.emit_simd_bounds_check(idx_v, buf_len, *len)?;
                        }
                        let elem_ty = self.lower_ty(elem);
                        let ep = unsafe {
                            self.builder
                                .build_in_bounds_gep(elem_ty, buf_ptr, &[idx_v], "simd.step")
                                .map_err(b_err)?
                        };
                        let st = self.builder.build_store(ep, v).map_err(b_err)?;
                        let _ = st.set_alignment(Self::elem_align(elem));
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
                        hir_fn,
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
                        let rbb = *reg_ret_bb.get_or_insert_with(|| {
                            self.ctx.append_basic_block(fn_val, "mir.ret")
                        });
                        self.builder.build_unconditional_branch(rbb).map_err(b_err)?;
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

        if let Some(rbb) = reg_ret_bb {
            self.builder.position_at_end(rbb);
            let rv = self.load_scalarized(
                self.lower_ty(mir.ret_ty()),
                mir_locals[RETURN_PLACE.0 as usize],
            )?;
            self.builder.build_return(Some(&rv)).map_err(b_err)?;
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
        &mut self,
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
        let mut pending_soa: Option<(usize, usize, inkwell::values::IntValue<'ctx>)> = None;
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
                    } else if let Ty::Closure(cid) = cur_ty {
                        let sid = self.hir.closures[cid].env_struct_id;
                        let llvm_fi = self.struct_field_indices[sid][*fi];
                        ptr = self
                            .builder
                            .build_struct_gep(self.struct_types[sid], ptr, llvm_fi, "cfp")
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
                PlaceElem::Index(idx_local) | PlaceElem::IndexUnchecked(idx_local) => {
                    let unchecked = matches!(elem, PlaceElem::IndexUnchecked(_));
                    let idx_val = self.load_mir_index_i64(*idx_local, mir, mir_locals)?;
                    let i64_t = self.ctx.i64_type();
                    if let Ty::Struct(list_sid) = cur_ty
                        && let Some(elem_sid) = self.hir.structs[list_sid].soa_elem
                    {
                        if !unchecked {
                            self.emit_mir_soa_bounds_check(ptr, idx_val, list_sid, elem_sid, fn_val)?;
                        }
                        pending_soa = Some((list_sid, elem_sid, idx_val));
                        cur_ty = Ty::Struct(elem_sid);
                        align_cap = None;
                        continue;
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
                        Ty::Struct(sid)
                            if self.hir.structs[*sid].soa_elem.is_none()
                                && self.hir.structs[*sid].name.starts_with("List__") =>
                        {
                            let list_ty = self.struct_types[*sid];
                            let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                            let ptr_field = self
                                .builder
                                .build_struct_gep(list_ty, ptr, 0, "list.p.ptr")
                                .map_err(b_err)?;
                            let len_field = self
                                .builder
                                .build_struct_gep(list_ty, ptr, 1, "list.l.ptr")
                                .map_err(b_err)?;
                            let dp_val = self
                                .builder
                                .build_load(ptr_t, ptr_field, "list.p")
                                .map_err(b_err)?;
                            let lv_val = self
                                .builder
                                .build_load(i64_t, len_field, "list.len")
                                .map_err(b_err)?;
                            if let Some(all_md) = self.all_list_elem_scopes_md {
                                if let Some(iv) = dp_val.as_instruction_value() {
                                    let _ = iv.set_metadata(all_md, self.noalias_md_kind);
                                }
                                if let Some(iv) = lv_val.as_instruction_value() {
                                    let _ = iv.set_metadata(all_md, self.noalias_md_kind);
                                }
                            }
                            let elem = match &self.hir.structs[*sid].fields[0].1 {
                                Ty::Ptr(inner) => (**inner).clone(),
                                _ => place.ty.clone(),
                            };
                            (dp_val.into_pointer_value(), lv_val.into_int_value(), elem)
                        }
                        other => {
                            return Err(CodegenError(format!(
                                "MIR Index projection on `{other:?}`"
                            )));
                        }
                    };
                    if !unchecked {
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
                    }

                    let llvm_elem = self.lower_ty(&elem_ty);
                    ptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(llvm_elem, data_ptr, &[idx_val], "ep")
                            .map_err(b_err)?
                    };
                    cur_ty = elem_ty;
                    align_cap = None;
                }
                PlaceElem::SoaField(fi) => {
                    let Some((list_sid, elem_sid, idx_val)) = pending_soa.take() else {
                        return Err(CodegenError("MIR SoaField without preceding SoA Index".into()));
                    };
                    ptr = self.lower_soa_field_ptr(ptr, idx_val, list_sid, elem_sid, *fi)?;
                    cur_ty = self.hir.structs[elem_sid].fields[*fi].1.clone();
                    align_cap = None;
                }
                PlaceElem::DerefCapture => {
                    let Ty::CapturePtr { ty: inner, .. } = cur_ty else {
                        return Err(CodegenError(format!(
                            "MIR DerefCapture on non-CapturePtr `{cur_ty:?}`"
                        )));
                    };
                    let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                    ptr = self
                        .builder
                        .build_load(ptr_t, ptr, "cap.deref")
                        .map_err(b_err)?
                        .into_pointer_value();
                    cur_ty = (*inner).clone();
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
        dst_place: &Place,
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
                AggregateKind::Closure(cid) => {
                    let sid = self.hir.closures[*cid].env_struct_id;
                    let sty = self.struct_types[sid];
                    for (fi, op) in operands.iter().enumerate() {
                        let llvm_fi = self.struct_field_indices[sid][fi];
                        let fptr = self
                            .builder
                            .build_struct_gep(sty, dst_ptr, llvm_fi, "cf")
                            .map_err(b_err)?;
                        let fty = mir_operand_ty(op);
                        if *fty != Ty::Unit {
                            let v = self.lower_mir_operand(
                                op,
                                mir,
                                mir_locals,
                                borrow_ptr_slots,
                                fn_val,
                            )?;
                            self.builder.build_store(fptr, v).map_err(b_err)?;
                        }
                    }
                    Ok(())
                }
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
                let val = self.lower_mir_rvalue(rv, dst_ty, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                if *dst_ty != Ty::Unit {
                    if dst_ty.is_aggregate()
                        && !super::types::ty_uses_sret(dst_ty, self.hir)
                        && dst_align_cap.is_none()
                        && dst_place.projection.is_empty()
                    {
                        self.store_scalarized(val, dst_ptr)?;
                    } else {
                        let st = self.builder.build_store(dst_ptr, val).map_err(b_err)?;
                        if let Some(cap) = dst_align_cap
                            && self.ty_align(dst_ty) > u64::from(cap)
                        {
                            let _ = st.set_alignment(cap);
                        }
                        self.attach_mir_place_alias_md(st, dst_place, mir);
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
                // Whole-element gather for `@soa` `List[T]` indexing (`let v = ps[i]`).
                if let Some((list_place, list_sid, elem_sid, idx_local, unchecked)) =
                    self.split_soa_whole_elem_place(p, mir)
                {
                    let (list_ptr, _) = self.mir_place_ptr(
                        &list_place,
                        mir,
                        mir_locals,
                        borrow_ptr_slots,
                        fn_val,
                    )?;
                    let idx_val = self.load_mir_index_i64(idx_local, mir, mir_locals)?;
                    if !unchecked {
                        self.emit_mir_soa_bounds_check(list_ptr, idx_val, list_sid, elem_sid, fn_val)?;
                    }
                    let elem_sty = self.struct_types[elem_sid];
                    let elem_fields = &self.hir.structs[elem_sid].fields;
                    let mut agg = elem_sty.get_undef();
                    for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                        let fptr = self.lower_soa_field_ptr(list_ptr, idx_val, list_sid, elem_sid, fi)?;
                        let llvm_fty = self.lower_ty(fty);
                        let fv = self.builder.build_load(llvm_fty, fptr, "soa.ld").map_err(b_err)?;
                        let llvm_fi = self.struct_field_indices[elem_sid][fi];
                        agg = self
                            .builder
                            .build_insert_value(agg, fv, llvm_fi, "soa.ins")
                            .map_err(b_err)?
                            .into_struct_value();
                    }
                    return Ok(agg.into());
                }
                let (ptr, align_cap) =
                    self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let llvm_ty = self.lower_ty(&p.ty);
                let ld = self.builder.build_load(llvm_ty, ptr, "v").map_err(b_err)?;
                if let Some(iv) = ld.as_instruction_value() {
                    if let Some(cap) = align_cap
                        && self.ty_align(&p.ty) > u64::from(cap)
                    {
                        let _ = iv.set_alignment(cap);
                    }
                    self.attach_mir_place_alias_md(iv, p, mir);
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
            } => {
                let lhs_ty = mir_operand_ty(lhs).clone();
                let rhs_ty = mir_operand_ty(rhs).clone();
                let l = self.lower_mir_operand(lhs, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let r = self.lower_mir_operand(rhs, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let prev = self.in_relaxed;
                self.in_relaxed = *relaxed;
                let res: BasicValueEnum<'ctx> = if lhs_ty.is_simd() || lhs_ty.is_mask() {
                    self.emit_simd_binary_val(*op, &lhs_ty, &rhs_ty, l.into_vector_value(), r)?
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
            Rvalue::BoxClosure { closure_id, env } => {
                let c = &self.hir.closures[*closure_id];
                let env_sid = c.env_struct_id;
                let call_fn = self.resolve_mv_helper(c.call_fn_id);
                let drop_fn = self.get_or_emit_env_drop_fn(env_sid)?;

                let env_ty = Ty::Struct(env_sid);
                let env_sz = self.ty_size_i64(&env_ty);
                let align = self
                    .ctx
                    .i64_type()
                    .const_int(self.ty_align(&env_ty).max(16), false);
                let env_ptr = self
                    .builder
                    .build_call(
                        self.alloc_fns.alloc,
                        &[env_sz.into(), align.into()],
                        "boxfn.env",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let env_val =
                    self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                self.builder.build_store(env_ptr, env_val).map_err(b_err)?;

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
            Rvalue::SimdOp { op, args } => {
                let mut vals = Vec::with_capacity(args.len());
                let mut tys = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.lower_mir_operand(a, mir, mir_locals, borrow_ptr_slots, fn_val)?);
                    tys.push(mir_operand_ty(a).clone());
                }
                self.emit_simd_op_vals(op, &vals, &tys, dst_ty)
            }
            Rvalue::SimdLoad {
                src,
                idx,
                unchecked,
                elem,
                len,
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
                if !*unchecked {
                    self.emit_simd_bounds_check(idx_v, buf_len, *len)?;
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
                    let _ = iv.set_alignment(Self::elem_align(elem));
                }
                Ok(v)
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
            Rvalue::ContainerLen(place) => {
                let (base_ptr, _) =
                    self.mir_place_ptr(place, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let len_val = match &place.ty {
                    Ty::Slice(_) | Ty::SliceMut(_) => {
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
                    Ty::Struct(sid) if self.hir.structs[*sid].name.starts_with("List__") => {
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
                        if let Some(all_md) = self.all_list_elem_scopes_md
                            && let Some(iv) = v.as_instruction_value()
                        {
                            let _ = iv.set_metadata(all_md, self.noalias_md_kind);
                        }
                        v
                    }
                    Ty::Struct(sid) if self.hir.structs[*sid].soa_elem.is_some() => {
                        let elem_sid = self.hir.structs[*sid].soa_elem.unwrap();
                        let list_ty = self.struct_types[*sid];
                        let i64_t = self.ctx.i64_type();
                        let len_fi = self.hir.structs[elem_sid].fields.len() as u32;
                        let len_field = self
                            .builder
                            .build_struct_gep(list_ty, base_ptr, len_fi, "lv.soa.l.ptr")
                            .map_err(b_err)?;
                        let v = self
                            .builder
                            .build_load(i64_t, len_field, "lv.soa.len")
                            .map_err(b_err)?;
                        if let Some(all_md) = self.all_list_elem_scopes_md
                            && let Some(iv) = v.as_instruction_value()
                        {
                            let _ = iv.set_metadata(all_md, self.noalias_md_kind);
                        }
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

    #[allow(clippy::too_many_arguments)]
    fn lower_mir_call(
        &mut self,
        hir_fn: &'a HirFn,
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
                                            && self.split_soa_whole_elem_place(p, mir).is_none()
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

                let is_closure = self.hir.functions[*fid].name.starts_with("__closure_");
                let callee_fv = if self.cur_mv_clone.is_some() && is_closure {
                    self.resolve_mv_helper(*fid)
                } else {
                    self.fn_values[*fid]
                };
                let call = self
                    .builder
                    .build_call(callee_fv, &llvm_args, "call")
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
                Builtin::Abort | Builtin::CompileError => {
                    self.emit_flush_and_trap()?;
                    Ok(())
                }
                Builtin::IoPrint => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let val = self
                        .lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_struct_value();
                    let s_ptr = self
                        .builder
                        .build_extract_value(val, 0, "ps.p")
                        .map_err(b_err)?;
                    let s_len = self
                        .builder
                        .build_extract_value(val, 1, "ps.l")
                        .map_err(b_err)?
                        .into_int_value();
                    let len_i32 = self
                        .builder
                        .build_int_truncate(s_len, self.ctx.i32_type(), "ps.l32")
                        .map_err(b_err)?;
                    let fmt = match self.fmt_str {
                        Some(p) => p,
                        None => {
                            let g = self
                                .builder
                                .build_global_string_ptr("%.*s", "fmt_str")
                                .map_err(b_err)?;
                            let p = g.as_pointer_value();
                            self.fmt_str = Some(p);
                            p
                        }
                    };
                    self.builder
                        .build_call(self.printf, &[fmt.into(), len_i32.into(), s_ptr.into()], "")
                        .map_err(b_err)?;
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::IoPrintln => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let val = self
                        .lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_struct_value();
                    let s_ptr = self
                        .builder
                        .build_extract_value(val, 0, "pln.p")
                        .map_err(b_err)?;
                    let s_len = self
                        .builder
                        .build_extract_value(val, 1, "pln.l")
                        .map_err(b_err)?
                        .into_int_value();
                    let len_i32 = self
                        .builder
                        .build_int_truncate(s_len, self.ctx.i32_type(), "pln.l32")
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
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::ParSetThreads => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let n = self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder
                        .build_call(self.pool_fns.set_threads, &[n.into()], "")
                        .map_err(b_err)?;
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::ParNumThreads => {
                    let c = self
                        .builder
                        .build_call(self.pool_fns.num_threads, &[], "nt")
                        .map_err(b_err)?
                        .try_as_basic_value()
                        .basic()
                        .unwrap();
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, c).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::TaskGroupNew => {
                    let c = self
                        .builder
                        .build_call(self.pool_fns.tg_create, &[], "tg")
                        .map_err(b_err)?
                        .try_as_basic_value()
                        .basic()
                        .unwrap();
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, c).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::TaskGroupWait => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let v = self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder
                        .build_call(self.pool_fns.tg_wait, &[v.into()], "")
                        .map_err(b_err)?;
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::MemSizeOf(ty) => {
                    let v = self.ty_size_i64(ty);
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, v).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::MemAlignOf(ty) => {
                    let v = self.ctx.i64_type().const_int(self.ty_align(ty), false);
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, v).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::TyIsCopy(ty) => {
                    let v = self
                        .ctx
                        .bool_type()
                        .const_int(u64::from(!self.hir.ty_needs_drop(ty)), false);
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, v).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::MemForget(_) => {
                    // Ownership was already consumed in MIR lowering (drop flag cleared).
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                other => {
                    let mut eval_args: Vec<super::EvalArg<'ctx>> = Vec::with_capacity(args.len());
                    for (i, a) in args.iter().enumerate() {
                        match a {
                            MirArg::Inout(p) => {
                                let (ptr, _) = self.mir_place_ptr(
                                    p,
                                    mir,
                                    mir_locals,
                                    borrow_ptr_slots,
                                    fn_val,
                                )?;
                                eval_args.push(super::EvalArg::Ptr(ptr));
                            }
                            MirArg::Operand(op) => {
                                if matches!(other, Builtin::SyncAddrOf(_)) && i == 0 {
                                    let (Operand::Copy(p) | Operand::Move(p)) = op else {
                                        return Err(CodegenError(
                                            "MIR SyncAddrOf expects place operand".into(),
                                        ));
                                    };
                                    let (ptr, _) = self.mir_place_ptr(
                                        p,
                                        mir,
                                        mir_locals,
                                        borrow_ptr_slots,
                                        fn_val,
                                    )?;
                                    eval_args.push(super::EvalArg::Ptr(ptr));
                                } else {
                                    let v = self.lower_mir_operand(
                                        op,
                                        mir,
                                        mir_locals,
                                        borrow_ptr_slots,
                                        fn_val,
                                    )?;
                                    eval_args.push(super::EvalArg::Val(v));
                                }
                            }
                        }
                    }
                    let bargs = super::BuiltinArgs::Mir(&eval_args);
                    let ret_ty = destination.map(|d| d.ty.clone()).unwrap_or(Ty::Unit);
                    let res = match other {
                        Builtin::IoWriteFile => self.lower_io_write_file(bargs)?,
                        Builtin::IoReadFile => self.lower_io_read_file(bargs, &ret_ty)?,
                        Builtin::IoReadLine => self.lower_io_read_line(&ret_ty)?,
                        _ => self.lower_stage2_builtin(other, bargs)?,
                    };
                    if let (Some(dst), Some(val)) = (destination, res) {
                        let (ptr, _) = self.mir_place_ptr(
                            dst,
                            mir,
                            mir_locals,
                            borrow_ptr_slots,
                            fn_val,
                        )?;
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
            },
            MirCallee::BoxedFn(callee_op) => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let bf = self
                    .lower_mir_operand(callee_op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_struct_value();
                let call_ptr = self
                    .builder
                    .build_extract_value(bf, 0, "bf.call")
                    .map_err(b_err)?
                    .into_pointer_value();
                let env_ptr = self
                    .builder
                    .build_extract_value(bf, 2, "bf.env")
                    .map_err(b_err)?
                    .into_pointer_value();

                let ret_ty = destination.map(|d| d.ty.clone()).unwrap_or(Ty::Unit);
                let has_sret = super::types::ty_uses_sret(&ret_ty, self.hir);
                let mut param_tys: Vec<BasicMetadataTypeEnum<'ctx>> =
                    Vec::with_capacity(args.len() + 1 + usize::from(has_sret));
                let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    Vec::with_capacity(args.len() + 1 + usize::from(has_sret));
                if has_sret {
                    let sret_ptr = if let Some(dst) = destination {
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                    } else {
                        self.build_entry_alloca_for_ty(&ret_ty, "bf.sret.discard")?
                    };
                    param_tys.push(ptr_t.into());
                    llvm_args.push(sret_ptr.into());
                }
                param_tys.push(ptr_t.into());
                llvm_args.push(env_ptr.into());

                for a in args {
                    match a {
                        MirArg::Inout(p) => {
                            param_tys.push(ptr_t.into());
                            let (ptr, _) =
                                self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                            llvm_args.push(ptr.into());
                        }
                        MirArg::Operand(op) => {
                            let aty = mir_operand_ty(op).clone();
                            if aty.is_aggregate() {
                                param_tys.push(ptr_t.into());
                                let ptr = match op {
                                    Operand::Copy(p) | Operand::Move(p)
                                        if !has_sret
                                            || destination.is_none_or(|d| d.local != p.local) =>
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
                                        let slot = self.build_entry_alloca_for_ty(&aty, "bf.arg")?;
                                        let v = self.lower_mir_operand(
                                            other,
                                            mir,
                                            mir_locals,
                                            borrow_ptr_slots,
                                            fn_val,
                                        )?;
                                        self.builder.build_store(slot, v).map_err(b_err)?;
                                        slot
                                    }
                                };
                                llvm_args.push(ptr.into());
                            } else {
                                param_tys.push(self.lower_ty(&aty).into());
                                let v = self.lower_mir_operand(
                                    op,
                                    mir,
                                    mir_locals,
                                    borrow_ptr_slots,
                                    fn_val,
                                )?;
                                llvm_args.push(v.into());
                            }
                        }
                    }
                }

                let fn_ty = if has_sret || ret_ty == Ty::Unit {
                    self.ctx.void_type().fn_type(&param_tys, false)
                } else {
                    self.lower_ty(&ret_ty).fn_type(&param_tys, false)
                };
                let call = self
                    .builder
                    .build_indirect_call(fn_ty, call_ptr, &llvm_args, "bf.call")
                    .map_err(b_err)?;
                if !has_sret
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
                }
                Ok(())
            }
            MirCallee::GuardWithMut {
                guard,
                closure_id,
                env,
            } => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let guard_ty = mir_operand_ty(guard).clone();
                let g_val = self
                    .lower_mir_operand(guard, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_struct_value();
                let is_mut_elem = matches!(
                    guard_ty,
                    Ty::Struct(sid) if self.hir.structs[sid].name.starts_with("MutElem__")
                );
                let data_ptr = if is_mut_elem {
                    self.builder
                        .build_extract_value(g_val, 0, "me.p")
                        .map_err(b_err)?
                        .into_pointer_value()
                } else {
                    let data_addr = self
                        .builder
                        .build_extract_value(g_val, 1, "gm.addr")
                        .map_err(b_err)?
                        .into_int_value();
                    self.builder
                        .build_int_to_ptr(data_addr, ptr_t, "gm.p")
                        .map_err(b_err)?
                };

                let cls = &self.hir.closures[*closure_id];
                let env_alloca =
                    self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "gm.env")?;
                let env_val =
                    self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                self.builder.build_store(env_alloca, env_val).map_err(b_err)?;

                let call_hir_fn = &self.hir.functions[cls.call_fn_id];
                let elem_param = &call_hir_fn.params[1];
                let elem_arg: BasicMetadataValueEnum<'ctx> =
                    if matches!(elem_param.conv, ParamConv::Inout) || elem_param.ty.is_aggregate() {
                        data_ptr.into()
                    } else {
                        let elem_llvm_ty = self.lower_ty(&elem_param.ty);
                        self.builder
                            .build_load(elem_llvm_ty, data_ptr, "me.v")
                            .map_err(b_err)?
                            .into()
                    };

                let call_fn = self.resolve_mv_helper(cls.call_fn_id);
                let ret_ty = destination.map(|d| d.ty.clone()).unwrap_or(Ty::Unit);
                if super::types::ty_uses_sret(&ret_ty, self.hir) {
                    let sret_ptr = if let Some(dst) = destination {
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                    } else {
                        self.build_entry_alloca_for_ty(&ret_ty, "gm.sret.discard")?
                    };
                    self.builder
                        .build_call(call_fn, &[sret_ptr.into(), env_alloca.into(), elem_arg], "")
                        .map_err(b_err)?;
                } else {
                    let call = self
                        .builder
                        .build_call(call_fn, &[env_alloca.into(), elem_arg], "")
                        .map_err(b_err)?;
                    if let Some(dst) = destination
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
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::RcAccess {
                rc,
                kind,
                closure_id,
                env,
                inner_ty,
            } => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let i64_t = self.ctx.i64_type();
                let cls = &self.hir.closures[*closure_id];
                let call_fn = self.resolve_mv_helper(cls.call_fn_id);
                let c_ret_ty = &cls.ret_ty;
                let val_offset = self.ty_align(inner_ty).max(16);

                match kind {
                    RcAccessKind::WithRef => {
                        let MirRcTarget::Operand(rc_op) = rc else {
                            unreachable!("RcAccess WithRef requires Operand");
                        };
                        let rc_val = self
                            .lower_mir_operand(rc_op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                            .into_struct_value();
                        let base_addr = self
                            .builder
                            .build_extract_value(rc_val, 0, "rc.addr")
                            .map_err(b_err)?
                            .into_int_value();
                        let data_addr = self
                            .builder
                            .build_int_add(base_addr, i64_t.const_int(val_offset, false), "rc.daddr")
                            .map_err(b_err)?;
                        let data_ptr = self
                            .builder
                            .build_int_to_ptr(data_addr, ptr_t, "rc.dp")
                            .map_err(b_err)?;

                        let env_alloca =
                            self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "rc.env")?;
                        let env_val =
                            self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(env_alloca, env_val).map_err(b_err)?;

                        let arg1: BasicMetadataValueEnum<'ctx> = if inner_ty.is_aggregate() {
                            data_ptr.into()
                        } else {
                            self.builder
                                .build_load(self.lower_ty(inner_ty), data_ptr, "rc.v")
                                .map_err(b_err)?
                                .into()
                        };
                        if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                            let sret_ptr = if let Some(dst) = destination {
                                self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                            } else {
                                self.build_entry_alloca_for_ty(c_ret_ty, "rc.sret.discard")?
                            };
                            self.builder
                                .build_call(call_fn, &[sret_ptr.into(), env_alloca.into(), arg1], "")
                                .map_err(b_err)?;
                        } else {
                            let call = self
                                .builder
                                .build_call(call_fn, &[env_alloca.into(), arg1], "")
                                .map_err(b_err)?;
                            if let Some(dst) = destination
                                && let Some(val) = call.try_as_basic_value().basic()
                            {
                                let (ptr, _) = self.mir_place_ptr(
                                    dst,
                                    mir,
                                    mir_locals,
                                    borrow_ptr_slots,
                                    fn_val,
                                )?;
                                if dst.ty.is_aggregate() {
                                    self.store_scalarized(val, ptr)?;
                                } else {
                                    self.builder.build_store(ptr, val).map_err(b_err)?;
                                }
                            }
                        }
                    }
                    RcAccessKind::GetMut {
                        is_unique_fn,
                        option_enum_id,
                    } => {
                        let MirRcTarget::Place(rc_place) = rc else {
                            unreachable!("RcAccess GetMut requires Place");
                        };
                        let (rc_ptr, _) = self.mir_place_ptr(
                            rc_place,
                            mir,
                            mir_locals,
                            borrow_ptr_slots,
                            fn_val,
                        )?;
                        let uniq_fn = self.fn_values[*is_unique_fn];
                        let is_uniq = self
                            .builder
                            .build_call(uniq_fn, &[rc_ptr.into()], "rc.uniq")
                            .map_err(b_err)?
                            .try_as_basic_value()
                            .basic()
                            .unwrap()
                            .into_int_value();

                        let ety = self.enum_types[*option_enum_id];
                        let opt_slot = if let Some(dst) = destination {
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                        } else {
                            self.build_entry_alloca(ety.into(), "rc.opt")?
                        };
                        let uniq_bb = self.ctx.append_basic_block(fn_val, "rc.uniq.then");
                        let shared_bb = self.ctx.append_basic_block(fn_val, "rc.uniq.else");
                        let merge_bb = self.ctx.append_basic_block(fn_val, "rc.uniq.merge");

                        self.builder
                            .build_conditional_branch(is_uniq, uniq_bb, shared_bb)
                            .map_err(b_err)?;

                        self.builder.position_at_end(uniq_bb);
                        let rc_struct_ty = self.lower_ty(&rc_place.ty).into_struct_type();
                        let ptr_field = self
                            .builder
                            .build_struct_gep(rc_struct_ty, rc_ptr, 0, "rc.pf")
                            .map_err(b_err)?;
                        let base_addr = self
                            .builder
                            .build_load(i64_t, ptr_field, "rc.addr")
                            .map_err(b_err)?
                            .into_int_value();
                        let data_addr = self
                            .builder
                            .build_int_add(base_addr, i64_t.const_int(val_offset, false), "rc.daddr")
                            .map_err(b_err)?;
                        let data_ptr = self
                            .builder
                            .build_int_to_ptr(data_addr, ptr_t, "rc.dp")
                            .map_err(b_err)?;

                        let env_alloca =
                            self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "rc.env")?;
                        let env_val =
                            self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(env_alloca, env_val).map_err(b_err)?;

                        let tag_ptr = self
                            .builder
                            .build_struct_gep(ety, opt_slot, 0, "opt.tag")
                            .map_err(b_err)?;
                        self.builder
                            .build_store(tag_ptr, self.ctx.i32_type().const_int(0, false))
                            .map_err(b_err)?;
                        let payload_ptr = self
                            .builder
                            .build_struct_gep(ety, opt_slot, 1, "opt.pay")
                            .map_err(b_err)?;
                        let vty = self.variant_types[*option_enum_id][0];
                        let fptr = self
                            .builder
                            .build_struct_gep(vty, payload_ptr, 0, "opt.f0")
                            .map_err(b_err)?;
                        if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                            self.builder
                                .build_call(
                                    call_fn,
                                    &[fptr.into(), env_alloca.into(), data_ptr.into()],
                                    "",
                                )
                                .map_err(b_err)?;
                        } else {
                            let call = self
                                .builder
                                .build_call(call_fn, &[env_alloca.into(), data_ptr.into()], "")
                                .map_err(b_err)?;
                            if let Some(rv) = call.try_as_basic_value().basic() {
                                if c_ret_ty.is_aggregate() {
                                    self.store_scalarized(rv, fptr)?;
                                } else {
                                    let st = self.builder.build_store(fptr, rv).map_err(b_err)?;
                                    if self.ty_align(c_ret_ty) > 8 {
                                        let _ = st.set_alignment(8);
                                    }
                                }
                            } else {
                                self.builder
                                    .build_store(fptr, self.ctx.i8_type().const_zero())
                                    .map_err(b_err)?;
                            }
                        }
                        self.builder
                            .build_unconditional_branch(merge_bb)
                            .map_err(b_err)?;

                        self.builder.position_at_end(shared_bb);
                        let tag_ptr2 = self
                            .builder
                            .build_struct_gep(ety, opt_slot, 0, "opt.ntag")
                            .map_err(b_err)?;
                        self.builder
                            .build_store(tag_ptr2, self.ctx.i32_type().const_int(1, false))
                            .map_err(b_err)?;
                        self.builder
                            .build_unconditional_branch(merge_bb)
                            .map_err(b_err)?;

                        self.builder.position_at_end(merge_bb);
                    }
                    RcAccessKind::MakeMut { make_unique_fn } => {
                        let MirRcTarget::Place(rc_place) = rc else {
                            unreachable!("RcAccess MakeMut requires Place");
                        };
                        let (rc_ptr, _) = self.mir_place_ptr(
                            rc_place,
                            mir,
                            mir_locals,
                            borrow_ptr_slots,
                            fn_val,
                        )?;
                        let mu_fn = self.fn_values[*make_unique_fn];
                        self.builder
                            .build_call(mu_fn, &[rc_ptr.into()], "")
                            .map_err(b_err)?;

                        let rc_struct_ty = self.lower_ty(&rc_place.ty).into_struct_type();
                        let ptr_field = self
                            .builder
                            .build_struct_gep(rc_struct_ty, rc_ptr, 0, "rc.pf")
                            .map_err(b_err)?;
                        let base_addr = self
                            .builder
                            .build_load(i64_t, ptr_field, "rc.addr")
                            .map_err(b_err)?
                            .into_int_value();
                        let data_addr = self
                            .builder
                            .build_int_add(base_addr, i64_t.const_int(val_offset, false), "rc.daddr")
                            .map_err(b_err)?;
                        let data_ptr = self
                            .builder
                            .build_int_to_ptr(data_addr, ptr_t, "rc.dp")
                            .map_err(b_err)?;

                        let env_alloca =
                            self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "rc.env")?;
                        let env_val =
                            self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(env_alloca, env_val).map_err(b_err)?;

                        if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                            let sret_ptr = if let Some(dst) = destination {
                                self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                            } else {
                                self.build_entry_alloca_for_ty(c_ret_ty, "rc.sret.discard")?
                            };
                            self.builder
                                .build_call(
                                    call_fn,
                                    &[sret_ptr.into(), env_alloca.into(), data_ptr.into()],
                                    "",
                                )
                                .map_err(b_err)?;
                        } else {
                            let call = self
                                .builder
                                .build_call(call_fn, &[env_alloca.into(), data_ptr.into()], "")
                                .map_err(b_err)?;
                            if let Some(dst) = destination
                                && let Some(val) = call.try_as_basic_value().basic()
                            {
                                let (ptr, _) = self.mir_place_ptr(
                                    dst,
                                    mir,
                                    mir_locals,
                                    borrow_ptr_slots,
                                    fn_val,
                                )?;
                                if dst.ty.is_aggregate() {
                                    self.store_scalarized(val, ptr)?;
                                } else {
                                    self.builder.build_store(ptr, val).map_err(b_err)?;
                                }
                            }
                        }
                    }
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::AddrAccess {
                addr,
                closure_id,
                env,
                inner_ty,
                option_enum_id,
            } => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let i64_t = self.ctx.i64_type();
                let cls = &self.hir.closures[*closure_id];
                let call_fn = self.resolve_mv_helper(cls.call_fn_id);
                let c_ret_ty = &cls.ret_ty;
                let is_inout = self.hir.functions[cls.call_fn_id].params[1].conv == ParamConv::Inout;
                let addr_val = self
                    .lower_mir_operand(addr, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_int_value();

                if let Some(opt_eid) = option_enum_id {
                    let ety = self.enum_types[*opt_eid];
                    let opt_slot = if let Some(dst) = destination {
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                    } else {
                        self.build_entry_alloca(ety.into(), "addr.opt")?
                    };
                    let is_nonnull = self
                        .builder
                        .build_int_compare(IntPredicate::NE, addr_val, i64_t.const_zero(), "addr.nn")
                        .map_err(b_err)?;
                    let some_bb = self.ctx.append_basic_block(fn_val, "addr.some");
                    let none_bb = self.ctx.append_basic_block(fn_val, "addr.none");
                    let merge_bb = self.ctx.append_basic_block(fn_val, "addr.merge");
                    self.builder
                        .build_conditional_branch(is_nonnull, some_bb, none_bb)
                        .map_err(b_err)?;

                    self.builder.position_at_end(some_bb);
                    let data_ptr = self
                        .builder
                        .build_int_to_ptr(addr_val, ptr_t, "addr.dp")
                        .map_err(b_err)?;
                    let env_alloca =
                        self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "addr.env")?;
                    let env_val =
                        self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(env_alloca, env_val).map_err(b_err)?;
                    let arg1: BasicMetadataValueEnum<'ctx> =
                        if is_inout || inner_ty.is_aggregate() {
                            data_ptr.into()
                        } else {
                            self.builder
                                .build_load(self.lower_ty(inner_ty), data_ptr, "addr.v")
                                .map_err(b_err)?
                                .into()
                        };
                    let tag_ptr = self
                        .builder
                        .build_struct_gep(ety, opt_slot, 0, "opt.tag")
                        .map_err(b_err)?;
                    self.builder
                        .build_store(tag_ptr, self.ctx.i32_type().const_int(0, false))
                        .map_err(b_err)?;
                    let payload_ptr = self
                        .builder
                        .build_struct_gep(ety, opt_slot, 1, "opt.pay")
                        .map_err(b_err)?;
                    let vty = self.variant_types[*opt_eid][0];
                    let fptr = self
                        .builder
                        .build_struct_gep(vty, payload_ptr, 0, "opt.f0")
                        .map_err(b_err)?;
                    if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                        self.builder
                            .build_call(call_fn, &[fptr.into(), env_alloca.into(), arg1], "")
                            .map_err(b_err)?;
                    } else {
                        let call = self
                            .builder
                            .build_call(call_fn, &[env_alloca.into(), arg1], "")
                            .map_err(b_err)?;
                        if let Some(rv) = call.try_as_basic_value().basic() {
                            if c_ret_ty.is_aggregate() {
                                self.store_scalarized(rv, fptr)?;
                            } else {
                                let st = self.builder.build_store(fptr, rv).map_err(b_err)?;
                                if self.ty_align(c_ret_ty) > 8 {
                                    let _ = st.set_alignment(8);
                                }
                            }
                        } else {
                            self.builder
                                .build_store(fptr, self.ctx.i8_type().const_zero())
                                .map_err(b_err)?;
                        }
                    }
                    self.builder
                        .build_unconditional_branch(merge_bb)
                        .map_err(b_err)?;

                    self.builder.position_at_end(none_bb);
                    let none_tag_ptr = self
                        .builder
                        .build_struct_gep(ety, opt_slot, 0, "opt.ntag")
                        .map_err(b_err)?;
                    self.builder
                        .build_store(none_tag_ptr, self.ctx.i32_type().const_int(1, false))
                        .map_err(b_err)?;
                    self.builder
                        .build_unconditional_branch(merge_bb)
                        .map_err(b_err)?;

                    self.builder.position_at_end(merge_bb);
                } else {
                    let data_ptr = self
                        .builder
                        .build_int_to_ptr(addr_val, ptr_t, "addr.dp")
                        .map_err(b_err)?;
                    let env_alloca =
                        self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "addr.env")?;
                    let env_val =
                        self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(env_alloca, env_val).map_err(b_err)?;
                    let arg1: BasicMetadataValueEnum<'ctx> =
                        if is_inout || inner_ty.is_aggregate() {
                            data_ptr.into()
                        } else {
                            self.builder
                                .build_load(self.lower_ty(inner_ty), data_ptr, "addr.v")
                                .map_err(b_err)?
                                .into()
                        };
                    if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                        let sret_ptr = if let Some(dst) = destination {
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                        } else {
                            self.build_entry_alloca_for_ty(c_ret_ty, "addr.sret.discard")?
                        };
                        self.builder
                            .build_call(call_fn, &[sret_ptr.into(), env_alloca.into(), arg1], "")
                            .map_err(b_err)?;
                    } else {
                        let call = self
                            .builder
                            .build_call(call_fn, &[env_alloca.into(), arg1], "")
                            .map_err(b_err)?;
                        if let Some(dst) = destination
                            && let Some(val) = call.try_as_basic_value().basic()
                        {
                            let (ptr, _) = self.mir_place_ptr(
                                dst,
                                mir,
                                mir_locals,
                                borrow_ptr_slots,
                                fn_val,
                            )?;
                            if dst.ty.is_aggregate() {
                                self.store_scalarized(val, ptr)?;
                            } else {
                                self.builder.build_store(ptr, val).map_err(b_err)?;
                            }
                        }
                    }
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::ThreadSpawn {
                closure_id,
                env,
                handle_struct_id,
                ret_ty,
            } => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let i64_t = self.ctx.i64_type();
                let cls = &self.hir.closures[*closure_id];
                let env_ty = Ty::Struct(cls.env_struct_id);
                let env_size = self.ty_size_i64(&env_ty);
                let env_align = i64_t.const_int(self.ty_align(&env_ty).max(16), false);
                let env_ptr = self
                    .builder
                    .build_call(
                        self.alloc_fns.alloc,
                        &[env_size.into(), env_align.into()],
                        "env.p",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let env_val =
                    self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                self.builder.build_store(env_ptr, env_val).map_err(b_err)?;

                let res_size = self.ty_size_i64(ret_ty);
                let res_align = i64_t.const_int(self.ty_align(ret_ty).max(16), false);
                let res_ptr = self
                    .builder
                    .build_call(
                        self.alloc_fns.alloc,
                        &[res_size.into(), res_align.into()],
                        "res.p",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();

                let pkt_ty = self.ctx.struct_type(&[ptr_t.into(), ptr_t.into()], false);
                let pkt_size = pkt_ty
                    .size_of()
                    .unwrap_or_else(|| i64_t.const_int(16, false));
                let pkt_ptr = self
                    .builder
                    .build_call(
                        self.alloc_fns.alloc,
                        &[pkt_size.into(), i64_t.const_int(8, false).into()],
                        "pkt.p",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let ep_gep = self
                    .builder
                    .build_struct_gep(pkt_ty, pkt_ptr, 0, "pkt.e")
                    .map_err(b_err)?;
                let rp_gep = self
                    .builder
                    .build_struct_gep(pkt_ty, pkt_ptr, 1, "pkt.r")
                    .map_err(b_err)?;
                self.builder.build_store(ep_gep, env_ptr).map_err(b_err)?;
                self.builder.build_store(rp_gep, res_ptr).map_err(b_err)?;

                let tramp = self.emit_thread_trampoline(*closure_id, Some(ret_ty))?;
                let tramp_ptr = tramp.as_global_value().as_pointer_value();
                let os_handle = self
                    .builder
                    .build_call(
                        self.sync_fns.thread_spawn,
                        &[tramp_ptr.into(), pkt_ptr.into()],
                        "th.h",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();

                let res_addr = self
                    .builder
                    .build_ptr_to_int(res_ptr, i64_t, "res.a")
                    .map_err(b_err)?;
                let h_ty = self.struct_types[*handle_struct_id];
                let mut val = h_ty.get_undef();
                val = self
                    .builder
                    .build_insert_value(val, os_handle, 0, "jh.h")
                    .map_err(b_err)?
                    .into_struct_value();
                val = self
                    .builder
                    .build_insert_value(val, res_addr, 1, "jh.r")
                    .map_err(b_err)?
                    .into_struct_value();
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
            MirCallee::ScopeSpawn {
                scope,
                push_fn_id,
                closure_id,
                env,
            } => {
                let i64_t = self.ctx.i64_type();
                let cls = &self.hir.closures[*closure_id];
                let env_ty = Ty::Struct(cls.env_struct_id);
                let env_size = self.ty_size_i64(&env_ty);
                let env_align = i64_t.const_int(self.ty_align(&env_ty).max(16), false);
                let env_ptr = self
                    .builder
                    .build_call(
                        self.alloc_fns.alloc,
                        &[env_size.into(), env_align.into()],
                        "senv.p",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let env_val =
                    self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                self.builder.build_store(env_ptr, env_val).map_err(b_err)?;

                let tramp = self.emit_thread_trampoline(*closure_id, None)?;
                let tramp_ptr = tramp.as_global_value().as_pointer_value();
                let os_handle = self
                    .builder
                    .build_call(
                        self.sync_fns.thread_spawn,
                        &[tramp_ptr.into(), env_ptr.into()],
                        "sth.h",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();

                let (scope_ptr, _) =
                    self.mir_place_ptr(scope, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let push_fn = self.fn_values[*push_fn_id];
                self.builder
                    .build_call(push_fn, &[scope_ptr.into(), os_handle.into()], "")
                    .map_err(b_err)?;
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::TaskGroupSpawn {
                group,
                closure_id,
                env,
            } => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let i64_t = self.ctx.i64_type();
                let void_t = self.ctx.void_type();
                let cls = &self.hir.closures[*closure_id];
                let env_ty = Ty::Struct(cls.env_struct_id);
                let env_size = self.ty_size_i64(&env_ty);
                let env_align = i64_t.const_int(self.ty_align(&env_ty).max(16), false);
                let env_ptr = self
                    .builder
                    .build_call(
                        self.alloc_fns.alloc,
                        &[env_size.into(), env_align.into()],
                        "tgenv.p",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let env_val =
                    self.lower_mir_operand(env, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                self.builder.build_store(env_ptr, env_val).map_err(b_err)?;

                let tramp_name = self.mv_trampoline_name(format!("__ks_tg_tramp_{closure_id}"));
                let tramp = if let Some(existing) = self.module.get_function(&tramp_name) {
                    existing
                } else {
                    let f = self.module.add_function(
                        &tramp_name,
                        void_t.fn_type(&[ptr_t.into()], false),
                        Some(Linkage::Private),
                    );
                    self.stamp_mv_attrs_if_active(f);
                    let saved_bb = self.builder.get_insert_block();
                    let saved_dbg = self.builder.get_current_debug_location();
                    self.builder.unset_current_debug_location();
                    let entry = self.ctx.append_basic_block(f, "entry");
                    self.builder.position_at_end(entry);
                    let arg = f.get_nth_param(0).unwrap().into_pointer_value();
                    let call_fn = self.resolve_mv_helper(cls.call_fn_id);
                    self.builder
                        .build_call(call_fn, &[arg.into()], "")
                        .map_err(b_err)?;
                    if self.hir.ty_needs_drop(&env_ty) {
                        self.emit_drop_in_place(arg, &env_ty)?;
                    }
                    self.builder
                        .build_call(
                            self.alloc_fns.dealloc,
                            &[arg.into(), env_size.into(), env_align.into()],
                            "",
                        )
                        .map_err(b_err)?;
                    self.builder.build_return(None).map_err(b_err)?;
                    if let Some(bb) = saved_bb {
                        self.builder.position_at_end(bb);
                    }
                    if let Some(loc) = saved_dbg {
                        self.builder.set_current_debug_location(loc);
                    }
                    f
                };

                let tg_val = self
                    .lower_mir_operand(group, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_struct_value();
                let tg_addr = self
                    .builder
                    .build_extract_value(tg_val, 0, "tg.a")
                    .map_err(b_err)?;
                let tramp_ptr = tramp.as_global_value().as_pointer_value();
                self.builder
                    .build_call(
                        self.pool_fns.tg_spawn,
                        &[tg_addr.into(), tramp_ptr.into(), env_ptr.into()],
                        "",
                    )
                    .map_err(b_err)?;
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::ParFor {
                start,
                end,
                grain,
                env_struct_id,
                env_fields,
                kernel_fn_id,
                reduce_init,
                combine_fn_id,
                acc_ty,
            } => {
                let i64_t = self.ctx.i64_type();
                let lo_val =
                    self.lower_mir_operand(start, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let hi_val =
                    self.lower_mir_operand(end, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let grain_val = match grain {
                    Some(g) => self
                        .lower_mir_operand(g, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_int_value(),
                    None => i64_t.const_zero(),
                };
                let env_st = self.struct_types[*env_struct_id];
                let env_alloca =
                    self.build_entry_alloca_for_ty(&Ty::Struct(*env_struct_id), "par.env")?;
                for (i, fop) in env_fields.iter().enumerate() {
                    let llvm_fi = self.struct_field_indices[*env_struct_id][i];
                    let fptr = self
                        .builder
                        .build_struct_gep(env_st, env_alloca, llvm_fi, "pe.f")
                        .map_err(b_err)?;
                    let fv =
                        self.lower_mir_operand(fop, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(fptr, fv).map_err(b_err)?;
                }
                let out_acc = if let (Some(ri), Some(_), Some(aty)) =
                    (reduce_init, combine_fn_id, acc_ty)
                {
                    let acc_llvm_ty = self.lower_ty(aty);
                    let slot = self.build_entry_alloca(acc_llvm_ty, "par.acc")?;
                    let iv =
                        self.lower_mir_operand(ri, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(slot, iv).map_err(b_err)?;
                    Some(slot)
                } else {
                    None
                };
                let res = self.emit_par_for_values(
                    lo_val,
                    hi_val,
                    grain_val,
                    *env_struct_id,
                    env_alloca,
                    *kernel_fn_id,
                    out_acc,
                    *combine_fn_id,
                    acc_ty.as_ref(),
                )?;
                if let (Some(dst), Some(val)) = (destination, res) {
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
                }
                Ok(())
            }
            MirCallee::VectorFor {
                vf_index,
                start,
                end,
                width,
                ..
            } => {
                let start_ty = mir_operand_ty(start).clone();
                let start_v = self
                    .lower_mir_operand(start, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_int_value();
                let end_v = self
                    .lower_mir_operand(end, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_int_value();
                let (hir_var_local, vf_body) = find_vector_for_nth(&hir_fn.body, *vf_index)
                    .ok_or_else(|| {
                        CodegenError(format!("MIR VectorFor #{vf_index} not found in HIR"))
                    })?;
                // Map HIR locals -> MIR local pointers for `lower_vector_for_values`.
                let mut hir_locals = vec![mir_locals[0]; hir_fn.locals.len()];
                let mut hir_borrows = vec![false; hir_fn.locals.len()];
                let mut is_param = vec![false; hir_fn.locals.len()];
                for (i, p) in hir_fn.params.iter().enumerate() {
                    is_param[p.local_id] = true;
                    let mid = mir.params[i].0 as usize;
                    hir_locals[p.local_id] = mir_locals[mid];
                    hir_borrows[p.local_id] = borrow_ptr_slots[mid];
                }
                let mut next_mid = 1 + mir.params.len();
                for hid in 0..hir_fn.locals.len() {
                    if is_param[hid] {
                        continue;
                    }
                    hir_locals[hid] = mir_locals[next_mid];
                    hir_borrows[hid] = borrow_ptr_slots[next_mid];
                    next_mid += 1;
                }
                let saved_locals = std::mem::replace(&mut self.locals, hir_locals);
                let saved_tys = std::mem::replace(
                    &mut self.local_tys,
                    hir_fn.locals.iter().map(|l| l.ty.clone()).collect(),
                );
                let saved_borrows = std::mem::replace(&mut self.borrow_ptr_locals, hir_borrows);
                let saved_drop_flags = std::mem::replace(
                    &mut self.drop_flags,
                    vec![None; hir_fn.locals.len()],
                );
                let vf_res = self.lower_vector_for_values(
                    hir_var_local,
                    start_v,
                    end_v,
                    &start_ty,
                    *width,
                    vf_body,
                );
                self.locals = saved_locals;
                self.local_tys = saved_tys;
                self.borrow_ptr_locals = saved_borrows;
                self.drop_flags = saved_drop_flags;
                vf_res?;
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
        }
    }

    fn attach_mir_place_alias_md(
        &self,
        inst: inkwell::values::InstructionValue<'ctx>,
        place: &Place,
        mir: &MirBody,
    ) {
        if self.list_param_alias_md.is_empty() || place.projection.is_empty() {
            return;
        }
        let Some(param_pos) = mir.params.iter().position(|&pid| pid == place.local) else {
            return;
        };
        let hir_lid = self.hir.functions[mir.fn_id].params[param_pos].local_id;
        let root = match place.projection.as_slice() {
            [PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_), PlaceElem::SoaField(fi), ..] => {
                super::AliasRoot::ParamSoaField(hir_lid, *fi)
            }
            [PlaceElem::Field(fi), PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_), ..] => {
                super::AliasRoot::ParamField(hir_lid, *fi)
            }
            [PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_), ..] => {
                super::AliasRoot::Param(hir_lid)
            }
            _ => return,
        };
        if let Some(&(scope_md, noalias_md)) = self.list_param_alias_md.get(&root) {
            let _ = inst.set_metadata(scope_md, self.alias_scope_md_kind);
            let _ = inst.set_metadata(noalias_md, self.noalias_md_kind);
        }
    }

    fn load_mir_index_i64(
        &self,
        idx_local: ks_mir::LocalId,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
    ) -> Result<inkwell::values::IntValue<'ctx>, CodegenError> {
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
        Ok(idx_val)
    }

    fn emit_mir_soa_bounds_check(
        &self,
        list_ptr: PointerValue<'ctx>,
        idx_val: inkwell::values::IntValue<'ctx>,
        list_sid: usize,
        elem_sid: usize,
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let i64_t = self.ctx.i64_type();
        let list_ty = self.struct_types[list_sid];
        let nfields = self.hir.structs[elem_sid].fields.len();
        let len_fi = self.struct_field_indices[list_sid][nfields];
        let len_ptr = self
            .builder
            .build_struct_gep(list_ty, list_ptr, len_fi, "soa.l.p")
            .map_err(b_err)?;
        let list_len_val = self
            .builder
            .build_load(i64_t, len_ptr, "soa.len")
            .map_err(b_err)?;
        if let Some(all_md) = self.all_list_elem_scopes_md
            && let Some(iv) = list_len_val.as_instruction_value()
        {
            let _ = iv.set_metadata(all_md, self.noalias_md_kind);
        }
        let in_bounds = self
            .builder
            .build_int_compare(IntPredicate::ULT, idx_val, list_len_val.into_int_value(), "soa.ib")
            .map_err(b_err)?;
        let ok_bb = self.ctx.append_basic_block(fn_val, "soa.ok");
        let oob_bb = self.ctx.append_basic_block(fn_val, "soa.oob");
        let br = self
            .builder
            .build_conditional_branch(in_bounds, ok_bb, oob_bb)
            .map_err(b_err)?;
        self.attach_branch_weights(br, 2000, 1);
        self.builder.position_at_end(oob_bb);
        self.emit_flush_and_trap()?;
        self.builder.position_at_end(ok_bb);
        Ok(())
    }

    fn split_soa_whole_elem_place(
        &self,
        place: &Place,
        mir: &MirBody,
    ) -> Option<(Place, usize, usize, ks_mir::LocalId, bool)> {
        let (idx_local, unchecked) = match place.projection.last()? {
            PlaceElem::Index(id) => (*id, false),
            PlaceElem::IndexUnchecked(id) => (*id, true),
            _ => return None,
        };
        let mut cur_ty = mir.locals[place.local.0 as usize].ty.clone();
        let mut active_variant: Option<(usize, usize)> = None;
        for elem in &place.projection[..place.projection.len() - 1] {
            match elem {
                PlaceElem::Downcast(v) => {
                    if let Ty::Enum(eid) = cur_ty {
                        active_variant = Some((eid, *v));
                    }
                }
                PlaceElem::Field(fi) => {
                    if let Some((eid, v)) = active_variant.take() {
                        cur_ty = self.hir.enums[eid].variants[v].fields[*fi].1.clone();
                    } else if let Ty::Struct(sid) = cur_ty {
                        cur_ty = self.hir.structs[sid].fields[*fi].1.clone();
                    } else if let Ty::Closure(cid) = cur_ty {
                        let sid = self.hir.closures[cid].env_struct_id;
                        cur_ty = self.hir.structs[sid].fields[*fi].1.clone();
                    }
                }
                PlaceElem::TupleIndex(ti) => {
                    if let Ty::Tuple(ref es) = cur_ty {
                        cur_ty = es[*ti].clone();
                    }
                }
                PlaceElem::DerefCapture => {
                    if let Ty::CapturePtr { ty, .. } = cur_ty {
                        cur_ty = (*ty).clone();
                    }
                }
                _ => return None,
            }
        }
        let Ty::Struct(list_sid) = cur_ty else {
            return None;
        };
        let elem_sid = self.hir.structs[list_sid].soa_elem?;
        let list_place = Place {
            local: place.local,
            projection: place.projection[..place.projection.len() - 1].to_vec(),
            ty: Ty::Struct(list_sid),
        };
        Some((list_place, list_sid, elem_sid, idx_local, unchecked))
    }

    fn mir_simd_buf_from_place(
        &mut self,
        place: &Place,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(PointerValue<'ctx>, inkwell::values::IntValue<'ctx>), CodegenError> {
        let i64_t = self.ctx.i64_type();
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let (slot, _) = self.mir_place_ptr(place, mir, mir_locals, borrow_ptr_slots, fn_val)?;
        match &place.ty {
            Ty::Slice(_) | Ty::SliceMut(_) => {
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
            other => Err(CodegenError(format!("unsupported MIR SIMD buffer `{other:?}`"))),
        }
    }
}

fn find_vector_for_nth<'a>(
    block: &'a ks_sema::HirBlock,
    target: usize,
) -> Option<(usize, &'a ks_sema::HirBlock)> {
    fn walk_block<'a>(
        block: &'a ks_sema::HirBlock,
        cur: &mut usize,
        target: usize,
    ) -> Option<(usize, &'a ks_sema::HirBlock)> {
        for stmt in &block.stmts {
            match stmt {
                ks_sema::HirStmt::Let { value, .. }
                | ks_sema::HirStmt::Assign { value, .. }
                | ks_sema::HirStmt::Expr(value) => {
                    if let Some(found) = walk_expr(value, cur, target) {
                        return Some(found);
                    }
                }
                ks_sema::HirStmt::For { start, end, body, .. } => {
                    if let Some(found) = walk_expr(start, cur, target)
                        .or_else(|| walk_expr(end, cur, target))
                        .or_else(|| walk_block(body, cur, target))
                    {
                        return Some(found);
                    }
                }
                ks_sema::HirStmt::While { cond, body } => {
                    if let Some(found) = walk_expr(cond, cur, target)
                        .or_else(|| walk_block(body, cur, target))
                    {
                        return Some(found);
                    }
                }
                ks_sema::HirStmt::Loop { body }
                | ks_sema::HirStmt::Defer(body)
                | ks_sema::HirStmt::ErrDefer(body) => {
                    if let Some(found) = walk_block(body, cur, target) {
                        return Some(found);
                    }
                }
                ks_sema::HirStmt::BindBorrow { .. } => {}
            }
        }
        block.tail.as_deref().and_then(|e| walk_expr(e, cur, target))
    }
    fn walk_expr<'a>(
        expr: &'a ks_sema::HirExpr,
        cur: &mut usize,
        target: usize,
    ) -> Option<(usize, &'a ks_sema::HirBlock)> {
        match &expr.kind {
            ks_sema::HirExprKind::VectorFor { var_local, body, .. } => {
                if *cur == target {
                    return Some((*var_local, body));
                }
                *cur += 1;
                None
            }
            ks_sema::HirExprKind::Block(b) | ks_sema::HirExprKind::Relaxed(b) => {
                walk_block(b, cur, target)
            }
            ks_sema::HirExprKind::If { cond, then_block, else_branch } => {
                walk_expr(cond, cur, target)
                    .or_else(|| walk_block(then_block, cur, target))
                    .or_else(|| else_branch.as_deref().and_then(|e| walk_expr(e, cur, target)))
            }
            ks_sema::HirExprKind::Match { scrutinee, arms } => {
                if let Some(found) = walk_expr(scrutinee, cur, target) {
                    return Some(found);
                }
                for a in arms {
                    if let Some(found) = walk_expr(&a.body, cur, target) {
                        return Some(found);
                    }
                }
                None
            }
            _ => None,
        }
    }
    let mut cur = 0;
    walk_block(block, &mut cur, target)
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
