use inkwell::module::Linkage;
use inkwell::values::{FunctionValue, GlobalValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::{AggregateKind, MirBody, MirConst, Operand, Place, PlaceElem, Rvalue};
use ks_mir::{ListPart, ListRoot, Ty};

use crate::CodegenError;

use super::super::types::ty_abi_size_align;
use super::{b_err, mir_operand_ty, Lowerer};

/// Arrays up to this many bytes are copied by element, which keeps them in registers.
const MAX_ARRAY_BY_ELEMENT: u32 = 32;

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Static memory that holds the array made of `operands`, if they are constants and many.
    fn static_table(&self, elem_ty: &Ty, operands: &[Operand]) -> Result<Option<GlobalValue<'ctx>>, CodegenError> {
        let parts: Option<Vec<MirConst>> = (operands.iter())
            .map(|op| if let Operand::Const(c) = op { Some(c.clone()) } else { None })
            .collect();
        let ty = Ty::Array { elem: Box::new(elem_ty.clone()), len: operands.len() };
        let Some(parts) = parts else {
            return Ok(None);
        };
        let table = MirConst::Aggregate { kind: AggregateKind::Array(elem_ty.clone()), parts, ty: ty.clone() };
        if table.leaves() < MirConst::STATIC_LEAVES {
            return Ok(None);
        }
        let init = self.lower_mir_const(&table)?;
        let g = self.module.add_global(self.lower_ty(&ty), None, "mir.table");
        g.set_linkage(Linkage::Private);
        g.set_constant(true);
        g.set_unnamed_addr(true);
        g.set_alignment(self.ty_align(&ty) as u32);
        g.set_initializer(&init);
        Ok(Some(g))
    }

    /// Resolves a MIR `Place` to `(ptr, optional_max_align)` where `Some(8)` indicates an enum
    /// payload pointer whose ABI alignment is capped at 8 bytes.
    pub(super) fn mir_place_ptr(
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
                        cur_ty = self.mir.enums[eid].variants[vidx].fields[*fi].1.clone();
                        align_cap = Some(8);
                    } else if let Ty::Struct(sid) = cur_ty {
                        let llvm_fi = self.struct_field_indices[sid][*fi];
                        ptr = self
                            .builder
                            .build_struct_gep(self.struct_types[sid], ptr, llvm_fi, "fp")
                            .map_err(b_err)?;
                        cur_ty = self.mir.structs[sid].fields[*fi].1.clone();
                    } else if let Ty::Closure(cid) = cur_ty {
                        let sid = self.mir.closures[cid].env_struct_id;
                        let llvm_fi = self.struct_field_indices[sid][*fi];
                        ptr = self
                            .builder
                            .build_struct_gep(self.struct_types[sid], ptr, llvm_fi, "cfp")
                            .map_err(b_err)?;
                        cur_ty = self.mir.structs[sid].fields[*fi].1.clone();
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
                        && let Some(elem_sid) = self.mir.structs[list_sid].soa_elem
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
                            if self.mir.structs[*sid].soa_elem.is_none()
                                && self.mir.is_list(*sid) =>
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
                            self.attach_list_header_md(dp_val, &cur_ty);
                            self.attach_list_header_md(lv_val, &cur_ty);
                            let elem = match &self.mir.structs[*sid].fields[0].1 {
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
                    cur_ty = self.mir.structs[elem_sid].fields[*fi].1.clone();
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
    pub(super) fn lower_mir_assign_into(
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
            // One copy instead of a load and a store for each element.
            Rvalue::Use(Operand::Copy(src) | Operand::Move(src))
                if matches!(src.ty, Ty::Array { .. }) && ty_abi_size_align(&src.ty, self.mir).0 > MAX_ARRAY_BY_ELEMENT =>
            {
                let (src_ptr, src_align_cap) = self.mir_place_ptr(src, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let align = self.ty_align(dst_ty) as u32;
                let capped = |cap: Option<u32>| cap.map_or(align, |c| c.min(align));
                let size = self.ty_size_i64(dst_ty);
                self.builder
                    .build_memcpy(dst_ptr, capped(dst_align_cap), src_ptr, capped(src_align_cap), size)
                    .map_err(b_err)?;
                Ok(())
            }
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
                    if let Some(table) = self.static_table(elem_ty, operands)? {
                        let align = self.ty_align(dst_ty) as u32;
                        let size = self.ty_size_i64(dst_ty);
                        let dst_align = dst_align_cap.map_or(align, |cap| cap.min(align));
                        self.builder
                            .build_memcpy(dst_ptr, dst_align, table.as_pointer_value(), align, size)
                            .map_err(b_err)?;
                        return Ok(());
                    }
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
                    let sid = self.mir.closures[*cid].env_struct_id;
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
                        && !super::types::ty_uses_sret(dst_ty, self.mir)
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

    pub(super) fn attach_mir_place_alias_md(
        &self,
        inst: inkwell::values::InstructionValue<'ctx>,
        place: &Place,
        mir: &MirBody,
    ) {
        if self.list_param_alias_md.is_empty() || place.projection.is_empty() {
            return;
        }
        let (part, rest) = match place.projection.as_slice() {
            [PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_), PlaceElem::SoaField(f), rest @ ..] => {
                (ListPart::SoaField(*f), rest)
            }
            [PlaceElem::Field(f), PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_), rest @ ..] => {
                (ListPart::Field(*f), rest)
            }
            [PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_), rest @ ..] => {
                (ListPart::Whole, rest)
            }
            _ => return,
        };
        let root = ListRoot { local: place.local, part };
        if let Some(list) = mir.exclusive_lists.iter().find(|l| l.root == root)
            && self.stays_in_buffer(&list.ty, part, rest)
        {
            self.attach_list_elem_md(inst, root);
        }
    }

    /// `attach_mir_place_alias_md` for an access to elements of `list`.
    pub(super) fn attach_mir_elem_alias_md(
        &self,
        inst: inkwell::values::InstructionValue<'ctx>,
        list: &Place,
        mir: &MirBody,
    ) {
        if matches!(list.ty, Ty::Slice(_) | Ty::SliceMut(_)) {
            return;
        }
        let mut elem = list.clone();
        elem.projection.push(PlaceElem::IndexUnchecked(ks_mir::RETURN_PLACE));
        self.attach_mir_place_alias_md(inst, &elem, mir);
    }

    /// True if `rest`, applied to an element of `list`, does not follow a pointer out of it.
    fn stays_in_buffer(&self, list: &Ty, part: ListPart, rest: &[PlaceElem]) -> bool {
        let structs = &self.mir.structs;
        let Ty::Struct(sid) = list else {
            return false;
        };
        let field = match part {
            ListPart::SoaField(f) => f,
            ListPart::Whole | ListPart::Field(_) => 0,
        };
        let Ty::Ptr(elem) = &structs[*sid].fields[field].1 else {
            return false;
        };
        let mut ty: &Ty = &**elem;
        let mut variant = None;
        for e in rest {
            ty = match (e, ty) {
                (PlaceElem::Field(f), Ty::Struct(sid)) => &structs[*sid].fields[*f].1,
                (PlaceElem::Field(f), Ty::Enum(eid)) => match variant.take() {
                    Some(v) => {
                        let v: usize = v;
                        &self.mir.enums[*eid].variants[v].fields[*f].1
                    }
                    None => return false,
                },
                (PlaceElem::TupleIndex(i), Ty::Tuple(elems)) => &elems[*i],
                (PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_), Ty::Array { elem, .. }) => elem,
                (PlaceElem::Downcast(v), Ty::Enum(_)) => {
                    variant = Some(*v);
                    ty
                }
                _ => return false,
            };
        }
        true
    }

    pub(super) fn load_mir_index_i64(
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

    pub(super) fn emit_mir_soa_bounds_check(
        &self,
        list_ptr: PointerValue<'ctx>,
        idx_val: inkwell::values::IntValue<'ctx>,
        list_sid: usize,
        elem_sid: usize,
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let i64_t = self.ctx.i64_type();
        let list_ty = self.struct_types[list_sid];
        let nfields = self.mir.structs[elem_sid].fields.len();
        let len_fi = self.struct_field_indices[list_sid][nfields];
        let len_ptr = self
            .builder
            .build_struct_gep(list_ty, list_ptr, len_fi, "soa.l.p")
            .map_err(b_err)?;
        let list_len_val = self
            .builder
            .build_load(i64_t, len_ptr, "soa.len")
            .map_err(b_err)?;
        self.attach_list_header_md(list_len_val, &Ty::Struct(list_sid));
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

    pub(super) fn split_soa_whole_elem_place(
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
                        cur_ty = self.mir.enums[eid].variants[v].fields[*fi].1.clone();
                    } else if let Ty::Struct(sid) = cur_ty {
                        cur_ty = self.mir.structs[sid].fields[*fi].1.clone();
                    } else if let Ty::Closure(cid) = cur_ty {
                        let sid = self.mir.closures[cid].env_struct_id;
                        cur_ty = self.mir.structs[sid].fields[*fi].1.clone();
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
        let elem_sid = self.mir.structs[list_sid].soa_elem?;
        let list_place = Place {
            local: place.local,
            projection: place.projection[..place.projection.len() - 1].to_vec(),
            ty: Ty::Struct(list_sid),
        };
        Some((list_place, list_sid, elem_sid, idx_local, unchecked))
    }

    pub(super) fn mir_simd_buf_from_place(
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

    /// Loads field `field_idx`'s data pointer from an `@soa` `List[T]` and GEPs to element `idx_val`.
    pub(in crate::lower) fn lower_soa_field_ptr(
        &mut self,
        list_ptr: PointerValue<'ctx>,
        idx_val: inkwell::values::IntValue<'ctx>,
        list_sid: usize,
        elem_sid: usize,
        field_idx: usize,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        let list_ty = self.struct_types[list_sid];
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let ptr_field = self
            .builder
            .build_struct_gep(list_ty, list_ptr, field_idx as u32, "soa.p.ptr")
            .map_err(b_err)?;
        let data_ptr_val = self
            .builder
            .build_load(ptr_t, ptr_field, "soa.p")
            .map_err(b_err)?;
        self.attach_list_header_md(data_ptr_val, &Ty::Struct(list_sid));
        let data_ptr = data_ptr_val.into_pointer_value();
        let elem_field_ty = self.lower_ty(&self.mir.structs[elem_sid].fields[field_idx].1);
        unsafe {
            self.builder
                .build_in_bounds_gep(elem_field_ty, data_ptr, &[idx_val], "soa.elem")
                .map_err(b_err)
        }
    }
}