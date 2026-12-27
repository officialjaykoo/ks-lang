use inkwell::module::Linkage;
use inkwell::values::{FunctionValue, GlobalValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::{AggregateKind, Builtin, MirArg, MirBody, MirConst, Operand, Place, PlaceElem, Rvalue};
use ks_mir::{ListPart, ListRoot, Ty, Why};

use crate::CodegenError;

use super::super::types::{llvm_natural_align, ty_abi_size_align};
use super::proofs::Frame;
use super::{b_err, mir_operand_ty, Lowerer};
use crate::lower::EvalArg;

/// Arrays up to this many bytes are copied by element, which keeps them in registers.
const MAX_ARRAY_BY_ELEMENT: u32 = 32;

/// No other value of more bytes is loaded either. LLVM splits a load of a whole value into one for
/// each number in it, and the time it takes for them grows faster than their count.
const MAX_LOADED: u32 = 128;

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
        Ok(Some(self.static_value(&table, &ty)?))
    }

    /// Static memory that holds a constant.
    fn static_value(&self, c: &MirConst, ty: &Ty) -> Result<GlobalValue<'ctx>, CodegenError> {
        let init = self.lower_mir_const(c)?;
        let g = self.module.add_global(self.lower_ty(ty), None, "mir.table");
        g.set_linkage(Linkage::Private);
        g.set_constant(true);
        g.set_unnamed_addr(true);
        g.set_alignment(self.ty_align(ty) as u32);
        g.set_initializer(&init);
        Ok(g)
    }

    /// The address of a place, which is aligned to its type.
    pub(super) fn mir_place_ptr(
        &mut self,
        place: &Place,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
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
                        ptr = self.enum_field_ptr(eid, vidx, *fi, ptr)?;
                        cur_ty = self.mir.enums[eid].variants[vidx].fields[*fi].1.clone();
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
                PlaceElem::Index(idx_local) | PlaceElem::IndexUnchecked(idx_local, _) => {
                    let unchecked = match elem {
                        // LLVM takes from this compare how often a loop over an array can run at
                        // most, and unrolls small ones. It does not see that from the proof, and an
                        // `llvm.assume` is gone by then.
                        PlaceElem::IndexUnchecked(_, Why::Proof(id)) => {
                            !(matches!(cur_ty, Ty::Array { .. }) && mir.proofs[*id].is_deep())
                        }
                        PlaceElem::IndexUnchecked(..) => true,
                        _ => false,
                    };
                    let why = if let PlaceElem::IndexUnchecked(_, why) = elem { Some(*why) } else { None };
                    let unchecked = unchecked && !self.checks_proof(why);
                    self.check_proofs(why, 1, Frame { mir, locals: mir_locals, borrow_ptr_slots, fn_val })?;
                    let idx_val = self.load_mir_index_i64(*idx_local, mir, mir_locals)?;
                    let i64_t = self.ctx.i64_type();
                    if let Ty::Struct(list_sid) = cur_ty
                        && let Some(elem_sid) = self.mir.structs[list_sid].soa_elem
                    {
                        if !unchecked {
                            self.claiming(Self::in_bounds(why), |l| {
                                l.emit_mir_soa_bounds_check(ptr, idx_val, list_sid, elem_sid, fn_val)
                            })?;
                        }
                        pending_soa = Some((list_sid, elem_sid, idx_val));
                        cur_ty = Ty::Struct(elem_sid);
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
                        self.claiming(Self::in_bounds(why), |l| l.emit_index_check(idx_val, len_val, fn_val))?;
                    }

                    let llvm_elem = self.lower_ty(&elem_ty);
                    ptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(llvm_elem, data_ptr, &[idx_val], "ep")
                            .map_err(b_err)?
                    };
                    cur_ty = elem_ty;
                }
                PlaceElem::SoaField(fi) => {
                    let Some((list_sid, elem_sid, idx_val)) = pending_soa.take() else {
                        return Err(CodegenError("MIR SoaField without preceding SoA Index".into()));
                    };
                    ptr = self.lower_soa_field_ptr(ptr, idx_val, list_sid, elem_sid, *fi)?;
                    cur_ty = self.mir.structs[elem_sid].fields[*fi].1.clone();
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
                }
                other => {
                    return Err(CodegenError(format!(
                        "MIR projection `{other:?}` not yet lowered"
                    )));
                }
            }
        }

        Ok(ptr)
    }

    #[allow(clippy::too_many_arguments)]
    /// True for an array of more than `MAX_ARRAY_BY_ELEMENT` bytes, and for what has one in it.
    /// Whether values of this type go from place to place with one copy of memory, and are never
    /// loaded as a whole.
    pub(in crate::lower) fn moves_in_memory(&self, ty: &Ty) -> bool {
        if !ty.is_aggregate() {
            return false;
        }
        let size = ty_abi_size_align(ty, self.layouts).0;
        size > MAX_LOADED || (size > MAX_ARRAY_BY_ELEMENT && self.has_large_array(ty))
    }

    fn has_large_array(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Array { .. } => ty_abi_size_align(ty, self.layouts).0 > MAX_ARRAY_BY_ELEMENT,
            Ty::Struct(s) => self.mir.structs[*s].fields.iter().any(|(_, t)| self.has_large_array(t)),
            Ty::Tuple(ts) => ts.iter().any(|t| self.has_large_array(t)),
            _ => false,
        }
    }

    /// Copies a value between two places that are apart, or the same.
    pub(in crate::lower) fn copy_in_memory(
        &self,
        to: PointerValue<'ctx>,
        from: PointerValue<'ctx>,
        ty: &Ty,
    ) -> Result<(), CodegenError> {
        if self.moves_in_memory(ty) {
            let align = llvm_natural_align(ty, self.layouts);
            self.builder.build_memcpy(to, align, from, align, self.ty_size_i64(ty)).map_err(b_err)?;
        } else {
            let v = self.builder.build_load(self.lower_ty(ty), from, "v").map_err(b_err)?;
            self.builder.build_store(to, v).map_err(b_err)?;
        }
        Ok(())
    }

    /// Where a value that `moves_in_memory` is.
    fn large_operand_ptr(&mut self, op: &Operand, f: Frame<'_, 'ctx>) -> Result<PointerValue<'ctx>, CodegenError> {
        match op {
            Operand::Copy(p) | Operand::Move(p) => self.mir_place_ptr(p, f.mir, f.locals, f.borrow_ptr_slots, f.fn_val),
            Operand::Const(c) => Ok(self.static_value(c, mir_operand_ty(op))?.as_pointer_value()),
        }
    }

    /// Writes an operand to memory that is apart from it, or the same.
    pub(super) fn store_operand(
        &mut self,
        to: PointerValue<'ctx>,
        op: &Operand,
        f: Frame<'_, 'ctx>,
    ) -> Result<(), CodegenError> {
        let ty = mir_operand_ty(op);
        if self.moves_in_memory(ty) {
            let from = self.large_operand_ptr(op, f)?;
            return self.copy_in_memory(to, from, ty);
        }
        let v = self.lower_mir_operand(op, f.mir, f.locals, f.borrow_ptr_slots, f.fn_val)?;
        self.builder.build_store(to, v).map_err(b_err)?;
        Ok(())
    }

    /// Reads an operand before something is written over it: a large one into a temporary.
    fn read_operand(&mut self, op: &Operand, f: Frame<'_, 'ctx>) -> Result<EvalArg<'ctx>, CodegenError> {
        let ty = mir_operand_ty(op);
        if self.moves_in_memory(ty) {
            let temp = self.build_entry_alloca_for_ty(ty, "part")?;
            self.store_operand(temp, op, f)?;
            return Ok(EvalArg::Ptr(temp));
        }
        Ok(EvalArg::Val(self.lower_mir_operand(op, f.mir, f.locals, f.borrow_ptr_slots, f.fn_val)?))
    }

    /// Writes what `read_operand` read.
    fn store_read(&self, to: PointerValue<'ctx>, read: EvalArg<'ctx>, ty: &Ty) -> Result<(), CodegenError> {
        match read {
            EvalArg::Ptr(from) => self.copy_in_memory(to, from, ty),
            EvalArg::Val(v) => self.builder.build_store(to, v).map(|_| ()).map_err(b_err),
        }
    }

    /// Reads or writes a value that `moves_in_memory` through a pointer. False if `builtin` is
    /// something else.
    pub(super) fn lower_large_access(
        &mut self,
        builtin: &Builtin,
        args: &[MirArg],
        destination: Option<&Place>,
        f: Frame<'_, 'ctx>,
    ) -> Result<bool, CodegenError> {
        let (ty, has_index, written) = match builtin {
            Builtin::PtrReadAt(ty) | Builtin::MemRead(ty) | Builtin::PtrReadUnaligned(ty) => (ty, true, None),
            Builtin::PtrRead(ty) => (ty, false, None),
            Builtin::PtrWriteAt(ty) | Builtin::MemWrite(ty) => (ty, true, Some(2)),
            Builtin::PtrWrite(ty) => (ty, false, Some(1)),
            _ => return Ok(false),
        };
        if !self.moves_in_memory(ty) {
            return Ok(false);
        }
        let operand = |i: usize| match &args[i] {
            MirArg::Operand(op) => op,
            MirArg::Inout(_) => unreachable!("an operand"),
        };
        let value = |l: &mut Self, i: usize| {
            l.lower_mir_operand(operand(i), f.mir, f.locals, f.borrow_ptr_slots, f.fn_val)
        };
        let base = value(self, 0)?;
        let mut at = if base.is_int_value() {
            let ptr_t = self.ctx.ptr_type(AddressSpace::default());
            self.builder.build_int_to_ptr(base.into_int_value(), ptr_t, "p").map_err(b_err)?
        } else {
            base.into_pointer_value()
        };
        let unaligned = matches!(builtin, Builtin::PtrReadUnaligned(_));
        if has_index {
            let index = value(self, 1)?.into_int_value();
            let unit = if unaligned { self.ctx.i8_type().into() } else { self.lower_ty(ty) };
            at = unsafe { self.builder.build_in_bounds_gep(unit, at, &[index], "ep").map_err(b_err)? };
        }
        if let Some(i) = written {
            self.store_operand(at, operand(i), f)?;
        } else if let Some(dst) = destination {
            let to = self.mir_place_ptr(dst, f.mir, f.locals, f.borrow_ptr_slots, f.fn_val)?;
            if unaligned {
                let align = llvm_natural_align(ty, self.layouts);
                self.builder.build_memcpy(to, align, at, 1, self.ty_size_i64(ty)).map_err(b_err)?;
            } else {
                self.copy_in_memory(to, at, ty)?;
            }
        }
        Ok(true)
    }

    pub(super) fn lower_mir_assign_into(
        &mut self,
        dst_place: &Place,
        dst_ptr: PointerValue<'ctx>,
        dst_ty: &Ty,
        rv: &Rvalue,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let frame = Frame { mir, locals: mir_locals, borrow_ptr_slots, fn_val };
        match rv {
            // One copy instead of a load and a store for each element.
            Rvalue::Use(Operand::Copy(src) | Operand::Move(src))
                if self.moves_in_memory(&src.ty) =>
            {
                let src_ptr = self.mir_place_ptr(src, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                let align = llvm_natural_align(dst_ty, self.layouts);
                let size = self.ty_size_i64(dst_ty);
                if self.in_place.share(dst_place, src) {
                    self.builder.build_memmove(dst_ptr, align, src_ptr, align, size).map_err(b_err)?;
                } else {
                    self.builder.build_memcpy(dst_ptr, align, src_ptr, align, size).map_err(b_err)?;
                }
                Ok(())
            }
            Rvalue::Use(op @ Operand::Const(_)) if self.moves_in_memory(mir_operand_ty(op)) => self.store_operand(dst_ptr, op, frame),
            Rvalue::Aggregate { kind, operands } => match kind {
                AggregateKind::Array(elem_ty) => {
                    if let Some(table) = self.static_table(elem_ty, operands)? {
                        let align = llvm_natural_align(dst_ty, self.layouts);
                        let size = self.ty_size_i64(dst_ty);
                        self.builder
                            .build_memcpy(dst_ptr, align, table.as_pointer_value(), align, size)
                            .map_err(b_err)?;
                        return Ok(());
                    }
                    let llvm_elem = self.lower_ty(elem_ty);
                    let i64_t = self.ctx.i64_type();
                    // An element can be made of others that lie where the new ones go.
                    let is_part = |op: &Operand| {
                        matches!(op, Operand::Copy(p) | Operand::Move(p) if self.in_place.share(dst_place, p))
                    };
                    let mut loaded = Vec::new();
                    if operands.iter().any(is_part) {
                        for op in operands {
                            loaded.push(self.read_operand(op, frame)?);
                        }
                    }
                    for (i, op) in operands.iter().enumerate() {
                        let idx = i64_t.const_int(i as u64, false);
                        let ep = unsafe {
                            self.builder
                                .build_in_bounds_gep(llvm_elem, dst_ptr, &[idx], "ae")
                                .map_err(b_err)?
                        };
                        if let Some(read) = loaded.get(i) {
                            if *elem_ty != Ty::Unit {
                                self.store_read(ep, *read, elem_ty)?;
                            }
                        } else if *elem_ty != Ty::Unit {
                            self.store_operand(ep, op, frame)?;
                        } else {
                            self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        }
                    }
                    Ok(())
                }
                AggregateKind::Struct(_) | AggregateKind::Tuple | AggregateKind::Closure(_) | AggregateKind::Enum { .. } => {
                    let is_enum = matches!(kind, AggregateKind::Enum { .. });
                    let part = |i: usize, op: &Operand| {
                        let mut part = dst_place.clone();
                        part.projection.extend(match kind {
                            AggregateKind::Tuple => vec![PlaceElem::TupleIndex(i)],
                            AggregateKind::Enum { variant_idx, .. } => {
                                vec![PlaceElem::Downcast(*variant_idx), PlaceElem::Field(i)]
                            }
                            _ => vec![PlaceElem::Field(i)],
                        });
                        part.ty = mir_operand_ty(op).clone();
                        part
                    };
                    // Some may be there already.
                    let is_there = |l: &Self, i: usize, op: &Operand| {
                        matches!(op, Operand::Copy(p) | Operand::Move(p) if l.in_place.same(&part(i, op), p))
                    };
                    let operands: Vec<(usize, &Operand)> =
                        operands.iter().enumerate().filter(|(i, op)| !is_there(self, *i, op)).collect();
                    // The new value can have its tag and fields where the operands are.
                    let is_part = |l: &Self, op: &Operand| {
                        matches!(op, Operand::Copy(p) | Operand::Move(p)
                            if l.in_place.share(dst_place, p) || (is_enum && borrow_ptr_slots[p.local.0 as usize]))
                    };
                    let mut loaded = Vec::new();
                    if operands.iter().any(|(_, op)| is_part(self, op)) {
                        for (_, op) in &operands {
                            loaded.push(self.read_operand(op, frame)?);
                        }
                    }
                    if let AggregateKind::Enum { enum_id, variant_idx } = kind {
                        self.store_enum_variant(*enum_id, *variant_idx, dst_ptr)?;
                    }
                    for (n, &(i, op)) in operands.iter().enumerate() {
                        let ptr = match kind {
                            AggregateKind::Enum { enum_id, variant_idx } => {
                                self.enum_field_ptr(*enum_id, *variant_idx, i, dst_ptr)?
                            }
                            AggregateKind::Tuple => {
                                let ty = self.lower_ty(dst_ty).into_struct_type();
                                self.builder.build_struct_gep(ty, dst_ptr, i as u32, "tf").map_err(b_err)?
                            }
                            AggregateKind::Struct(_) | AggregateKind::Closure(_) => {
                                let sid = match kind {
                                    AggregateKind::Closure(c) => self.mir.closures[*c].env_struct_id,
                                    AggregateKind::Struct(s) => *s,
                                    _ => unreachable!(),
                                };
                                let (ty, field) = (self.struct_types[sid], self.struct_field_indices[sid][i]);
                                self.builder.build_struct_gep(ty, dst_ptr, field, "sf").map_err(b_err)?
                            }
                            AggregateKind::Array(_) => unreachable!("above"),
                        };
                        let is_stored = is_enum || *mir_operand_ty(op) != Ty::Unit;
                        if let Some(read) = loaded.get(n) {
                            if is_stored {
                                self.store_read(ptr, *read, mir_operand_ty(op))?;
                            }
                        } else if is_stored {
                            self.store_operand(ptr, op, frame)?;
                        } else {
                            self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        }
                    }
                    Ok(())
                }
            },
            Rvalue::Repeat { operand, len } => {
                let elem_ty = mir_operand_ty(operand).clone();
                let v = match operand {
                    // No copy, unless the first element could lie over it.
                    Operand::Copy(p) | Operand::Move(p)
                        if self.moves_in_memory(&elem_ty) && self.in_place.share(dst_place, p) =>
                    {
                        self.read_operand(operand, frame)?
                    }
                    _ if self.moves_in_memory(&elem_ty) => EvalArg::Ptr(self.large_operand_ptr(operand, frame)?),
                    _ => self.read_operand(operand, frame)?,
                };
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
                            self.store_read(ep, v, &elem_ty)?;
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
                        self.store_read(ep, v, &elem_ty)?;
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
                        && !super::types::ty_uses_sret(dst_ty, self.layouts)
                        && dst_place.projection.is_empty()
                    {
                        self.store_scalarized(val, dst_ptr)?;
                    } else {
                        let st = self.builder.build_store(dst_ptr, val).map_err(b_err)?;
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
            [PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..), PlaceElem::SoaField(f), rest @ ..] => {
                (ListPart::SoaField(*f), rest)
            }
            [PlaceElem::Field(f), PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..), rest @ ..] => {
                (ListPart::Field(*f), rest)
            }
            [PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..), rest @ ..] => {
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
        elem.projection.push(PlaceElem::Index(ks_mir::RETURN_PLACE));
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
                (PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..), Ty::Array { elem, .. }) => elem,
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

    /// Goes on if `idx` is less than `len`, and stops the program if not.
    pub(super) fn emit_index_check(
        &self,
        idx: inkwell::values::IntValue<'ctx>,
        len: inkwell::values::IntValue<'ctx>,
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let in_bounds = self.builder.build_int_compare(IntPredicate::ULT, idx, len, "idx.ok").map_err(b_err)?;
        let ok_bb = self.ctx.append_basic_block(fn_val, "idx.ok");
        let oob_bb = self.ctx.append_basic_block(fn_val, "idx.oob");
        let br = self.builder.build_conditional_branch(in_bounds, ok_bb, oob_bb).map_err(b_err)?;
        self.attach_branch_weights(br, &[2000, 1]);
        self.builder.position_at_end(oob_bb);
        self.emit_index_stop(idx, len)?;
        self.builder.position_at_end(ok_bb);
        Ok(())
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
        self.attach_branch_weights(br, &[2000, 1]);
        self.builder.position_at_end(oob_bb);
        self.emit_index_stop(idx_val, list_len_val.into_int_value())?;
        self.builder.position_at_end(ok_bb);
        Ok(())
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
        let slot = self.mir_place_ptr(place, mir, mir_locals, borrow_ptr_slots, fn_val)?;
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