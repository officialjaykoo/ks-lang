use inkwell::values::{
    BasicMetadataValueEnum, BasicValue, BasicValueEnum, IntValue, PointerValue,
};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate};

use ks_sema::{
    Builtin, HirArg, HirCallee, HirExpr, HirExprKind, HirPlace, HirPlaceKind, Ty,
};
use ks_syntax::{BinOp, UnaryOp};

use crate::CodegenError;


use super::drop::CleanupItem;
use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn lower_place_ptr(
        &mut self,
        place: &'a HirPlace,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        match &place.kind {
            HirPlaceKind::Local(id) => {
                if self.borrow_ptr_locals[*id] {
                    let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                    Ok(self
                        .builder
                        .build_load(ptr_t, self.locals[*id], "borrow.p")
                        .map_err(b_err)?
                        .into_pointer_value())
                } else {
                    Ok(self.locals[*id])
                }
            }
            HirPlaceKind::DerefCapture(inner) => {
                let slot_ptr = self.lower_place_ptr(inner)?;
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                Ok(self
                    .builder
                    .build_load(ptr_t, slot_ptr, "cap.deref")
                    .map_err(b_err)?
                    .into_pointer_value())
            }
            HirPlaceKind::Field { base, field_idx } => {
                // Direct SoA field projection: `ps[i].f` projects straight into field `f`'s array
                // without materializing or touching any other field of the struct.
                if let HirPlaceKind::Index {
                    base: list_place,
                    index,
                } = &base.kind
                    && let Ty::Struct(list_sid) = list_place.ty
                    && let Some(elem_sid) = self.hir.structs[list_sid].soa_elem
                {
                    let (list_ptr, idx_val) =
                        self.lower_soa_list_checked_idx(list_place, index, list_sid, elem_sid)?;
                    return self.lower_soa_field_ptr(list_ptr, idx_val, list_sid, elem_sid, *field_idx);
                }
                let base_ptr = self.lower_place_ptr(base)?;
                let sid = match base.ty {
                    Ty::Struct(sid) => sid,
                    Ty::Closure(cid) => self.hir.closures[cid].env_struct_id,
                    _ => unreachable!(),
                };
                let llvm_fi = self.struct_field_indices[sid][*field_idx];
                self.builder
                    .build_struct_gep(self.struct_types[sid], base_ptr, llvm_fi, "field")
                    .map_err(b_err)
            }
            HirPlaceKind::TupleIndex { base, index } => {
                let base_ptr = self.lower_place_ptr(base)?;
                let tup_ty = self.lower_ty(&base.ty).into_struct_type();
                self.builder
                    .build_struct_gep(tup_ty, base_ptr, *index as u32, "tup")
                    .map_err(b_err)
            }
            HirPlaceKind::Index { base, index } => {
                let base_ptr = self.lower_place_ptr(base)?;
                let idx_val = self.lower_expr(index)?.unwrap().into_int_value();
                match &base.ty {
                    Ty::Array { len, .. } => {
                        let arr_ty = self.lower_ty(&base.ty);
                        if !self.bounds_env.is_array_index_proven(base, index, *len) {
                            let i64_t = self.ctx.i64_type();
                            let in_bounds = self
                                .builder
                                .build_int_compare(
                                    IntPredicate::ULT,
                                    idx_val,
                                    i64_t.const_int(*len as u64, false),
                                    "in_bounds",
                                )
                                .map_err(b_err)?;
                            let fn_val = self.current_fn();
                            let ok_bb = self.ctx.append_basic_block(fn_val, "idx.ok");
                            let oob_bb = self.ctx.append_basic_block(fn_val, "idx.oob");
                            self.builder
                                .build_conditional_branch(in_bounds, ok_bb, oob_bb)
                                .map_err(b_err)?;

                            self.builder.position_at_end(oob_bb);
                            self.emit_flush_and_trap()?;

                            self.builder.position_at_end(ok_bb);
                        }
                        let zero = self.ctx.i64_type().const_zero();
                        unsafe {
                            self.builder
                                .build_in_bounds_gep(arr_ty, base_ptr, &[zero, idx_val], "elem")
                                .map_err(b_err)
                        }
                    }
                    Ty::Slice(elem) | Ty::SliceMut(elem) => {
                        let fat_ty = self.fat_ptr_type();
                        let fat = self
                            .builder
                            .build_load(fat_ty, base_ptr, "sl.fat")
                            .map_err(b_err)?
                            .into_struct_value();
                        let data_ptr = self
                            .builder
                            .build_extract_value(fat, 0, "sl.p")
                            .map_err(b_err)?
                            .into_pointer_value();
                        if !self.bounds_env.is_container_index_proven(base, index) {
                            let sl_len = self
                                .builder
                                .build_extract_value(fat, 1, "sl.l")
                                .map_err(b_err)?
                                .into_int_value();
                            let in_bounds = self
                                .builder
                                .build_int_compare(IntPredicate::ULT, idx_val, sl_len, "sl.ib")
                                .map_err(b_err)?;
                            let fn_val = self.current_fn();
                            let ok_bb = self.ctx.append_basic_block(fn_val, "sl.ok");
                            let oob_bb = self.ctx.append_basic_block(fn_val, "sl.oob");
                            self.builder
                                .build_conditional_branch(in_bounds, ok_bb, oob_bb)
                                .map_err(b_err)?;
                            self.builder.position_at_end(oob_bb);
                            self.emit_flush_and_trap()?;
                            self.builder.position_at_end(ok_bb);
                        }
                        let elem_ty = self.lower_ty(elem);
                        unsafe {
                            self.builder
                                .build_in_bounds_gep(elem_ty, data_ptr, &[idx_val], "sl.elem")
                                .map_err(b_err)
                        }
                    }
                    Ty::Struct(sid) if self.hir.structs[*sid].soa_elem.is_some() => {
                        return Err(CodegenError(
                            "internal error: cannot take contiguous element pointer into `@soa` `List[T]`".into(),
                        ));
                    }
                    Ty::Struct(sid) if self.hir.structs[*sid].name.starts_with("List__") => {
                        let list_ty = self.struct_types[*sid];
                        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                        let data_ptr = if self.bounds_env.is_container_index_proven(base, index) {
                            let ptr_field = self
                                .builder
                                .build_struct_gep(list_ty, base_ptr, 0, "list.p.ptr")
                                .map_err(b_err)?;
                            let data_ptr_val = self
                                .builder
                                .build_load(ptr_t, ptr_field, "list.p")
                                .map_err(b_err)?;
                            if let Some(all_md) = self.all_list_elem_scopes_md
                                && let Some(iv) = data_ptr_val.as_instruction_value()
                            {
                                let _ = iv.set_metadata(all_md, self.noalias_md_kind);
                            }
                            data_ptr_val.into_pointer_value()
                        } else {
                            let i64_t = self.ctx.i64_type();
                            let ptr_field = self
                                .builder
                                .build_struct_gep(list_ty, base_ptr, 0, "list.p.ptr")
                                .map_err(b_err)?;
                            let len_field = self
                                .builder
                                .build_struct_gep(list_ty, base_ptr, 1, "list.l.ptr")
                                .map_err(b_err)?;
                            let data_ptr_val = self
                                .builder
                                .build_load(ptr_t, ptr_field, "list.p")
                                .map_err(b_err)?;
                            let list_len_val = self
                                .builder
                                .build_load(i64_t, len_field, "list.len")
                                .map_err(b_err)?;
                            if let Some(all_md) = self.all_list_elem_scopes_md {
                                if let Some(iv) = data_ptr_val.as_instruction_value() {
                                    let _ = iv.set_metadata(all_md, self.noalias_md_kind);
                                }
                                if let Some(iv) = list_len_val.as_instruction_value() {
                                    let _ = iv.set_metadata(all_md, self.noalias_md_kind);
                                }
                            }
                            let data_ptr = data_ptr_val.into_pointer_value();
                            let list_len = list_len_val.into_int_value();
                            let in_bounds = self
                                .builder
                                .build_int_compare(IntPredicate::ULT, idx_val, list_len, "list.ib")
                                .map_err(b_err)?;
                            let fn_val = self.current_fn();
                            let ok_bb = self.ctx.append_basic_block(fn_val, "list.ok");
                            let oob_bb = self.ctx.append_basic_block(fn_val, "list.oob");
                            self.builder
                                .build_conditional_branch(in_bounds, ok_bb, oob_bb)
                                .map_err(b_err)?;
                            self.builder.position_at_end(oob_bb);
                            self.emit_flush_and_trap()?;
                            self.builder.position_at_end(ok_bb);
                            data_ptr
                        };
                        let elem_ty = self.lower_ty(&place.ty);
                        unsafe {
                            self.builder
                                .build_in_bounds_gep(elem_ty, data_ptr, &[idx_val], "list.elem")
                                .map_err(b_err)
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
    }

    /// Evaluates `(list_ptr, idx_val)` for an `@soa` `List[T]` and emits a single bounds check `idx < len`
    /// unless proven in bounds by `bounds_env`.
    pub(super) fn lower_soa_list_checked_idx(
        &mut self,
        list_place: &'a HirPlace,
        index: &'a HirExpr,
        list_sid: usize,
        elem_sid: usize,
    ) -> Result<(PointerValue<'ctx>, IntValue<'ctx>), CodegenError> {
        let list_ptr = self.lower_place_ptr(list_place)?;
        let idx_val = self.lower_expr(index)?.unwrap().into_int_value();
        if !self.bounds_env.is_container_index_proven(list_place, index) {
            let list_ty = self.struct_types[list_sid];
            let i64_t = self.ctx.i64_type();
            let len_fi = self.hir.structs[elem_sid].fields.len() as u32;
            let len_field = self
                .builder
                .build_struct_gep(list_ty, list_ptr, len_fi, "soa.len.ptr")
                .map_err(b_err)?;
            let list_len_val = self
                .builder
                .build_load(i64_t, len_field, "soa.len")
                .map_err(b_err)?;
            if let Some(all_md) = self.all_list_elem_scopes_md
                && let Some(iv) = list_len_val.as_instruction_value()
            {
                let _ = iv.set_metadata(all_md, self.noalias_md_kind);
            }
            let list_len = list_len_val.into_int_value();
            let in_bounds = self
                .builder
                .build_int_compare(IntPredicate::ULT, idx_val, list_len, "soa.ib")
                .map_err(b_err)?;
            let fn_val = self.current_fn();
            let ok_bb = self.ctx.append_basic_block(fn_val, "soa.ok");
            let oob_bb = self.ctx.append_basic_block(fn_val, "soa.oob");
            self.builder
                .build_conditional_branch(in_bounds, ok_bb, oob_bb)
                .map_err(b_err)?;
            self.builder.position_at_end(oob_bb);
            self.emit_flush_and_trap()?;
            self.builder.position_at_end(ok_bb);
        }
        Ok((list_ptr, idx_val))
    }

    /// Loads field `field_idx`'s data pointer from an `@soa` `List[T]` and GEPs to element `idx_val`.
    pub(super) fn lower_soa_field_ptr(
        &mut self,
        list_ptr: PointerValue<'ctx>,
        idx_val: IntValue<'ctx>,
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
        if let Some(all_md) = self.all_list_elem_scopes_md
            && let Some(iv) = data_ptr_val.as_instruction_value()
        {
            let _ = iv.set_metadata(all_md, self.noalias_md_kind);
        }
        let data_ptr = data_ptr_val.into_pointer_value();
        let elem_field_ty = self.lower_ty(&self.hir.structs[elem_sid].fields[field_idx].1);
        unsafe {
            self.builder
                .build_in_bounds_gep(elem_field_ty, data_ptr, &[idx_val], "soa.elem")
                .map_err(b_err)
        }
    }

    pub(super) fn lower_expr_into(
        &mut self,
        expr: &'a HirExpr,
        dst: PointerValue<'ctx>,
    ) -> Result<(), CodegenError> {
        match &expr.kind {
            HirExprKind::StructLit { struct_id, fields } => {
                let sty = self.struct_types[*struct_id];
                for (i, f) in fields.iter().enumerate() {
                    let llvm_fi = self.struct_field_indices[*struct_id][i];
                    let fptr = self
                        .builder
                        .build_struct_gep(sty, dst, llvm_fi, "f")
                        .map_err(b_err)?;
                    self.lower_expr_into(f, fptr)?;
                }
                Ok(())
            }
            HirExprKind::ClosureLit { closure_id, fields } => {
                let sid = self.hir.closures[*closure_id].env_struct_id;
                let sty = self.struct_types[sid];
                for (i, f) in fields.iter().enumerate() {
                    let llvm_fi = self.struct_field_indices[sid][i];
                    let fptr = self
                        .builder
                        .build_struct_gep(sty, dst, llvm_fi, "cap")
                        .map_err(b_err)?;
                    self.lower_expr_into(f, fptr)?;
                }
                Ok(())
            }
            HirExprKind::EnumLit {
                enum_id,
                variant_idx,
                fields,
            } => self.lower_enum_lit_into(*enum_id, *variant_idx, fields, dst),
            HirExprKind::TupleLit(elems) => {
                let tup_ty = self.lower_ty(&expr.ty).into_struct_type();
                for (i, e) in elems.iter().enumerate() {
                    let eptr = self
                        .builder
                        .build_struct_gep(tup_ty, dst, i as u32, "t")
                        .map_err(b_err)?;
                    self.lower_expr_into(e, eptr)?;
                }
                Ok(())
            }
            HirExprKind::ArrayLit(elems) => {
                let arr_ty = self.lower_ty(&expr.ty);
                let zero = self.ctx.i64_type().const_zero();
                for (i, e) in elems.iter().enumerate() {
                    let idx = self.ctx.i64_type().const_int(i as u64, false);
                    let eptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(arr_ty, dst, &[zero, idx], "e")
                            .map_err(b_err)?
                    };
                    self.lower_expr_into(e, eptr)?;
                }
                Ok(())
            }
            HirExprKind::ArrayFilled { value, len } => {
                let val = self.lower_expr(value)?.unwrap();
                let arr_ty = self.lower_ty(&expr.ty);
                let i64_t = self.ctx.i64_type();
                let idx_ptr = self.build_entry_alloca(i64_t.into(), "fill.i")?;
                self.builder
                    .build_store(idx_ptr, i64_t.const_zero())
                    .map_err(b_err)?;

                let fn_val = self.current_fn();
                let hdr = self.ctx.append_basic_block(fn_val, "fill.hdr");
                let body = self.ctx.append_basic_block(fn_val, "fill.body");
                let exit = self.ctx.append_basic_block(fn_val, "fill.exit");

                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;
                self.builder.position_at_end(hdr);
                let cur = self
                    .builder
                    .build_load(i64_t, idx_ptr, "fi")
                    .map_err(b_err)?
                    .into_int_value();
                let cond = self
                    .builder
                    .build_int_compare(
                        IntPredicate::ULT,
                        cur,
                        i64_t.const_int(*len as u64, false),
                        "fcond",
                    )
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(cond, body, exit)
                    .map_err(b_err)?;

                self.builder.position_at_end(body);
                let eptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(arr_ty, dst, &[i64_t.const_zero(), cur], "fe")
                        .map_err(b_err)?
                };
                self.builder.build_store(eptr, val).map_err(b_err)?;
                let next = self
                    .builder
                    .build_int_add(cur, i64_t.const_int(1, false), "fi.next")
                    .map_err(b_err)?;
                self.builder.build_store(idx_ptr, next).map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;

                self.builder.position_at_end(exit);
                Ok(())
            }
            HirExprKind::Call {
                callee: HirCallee::Fn(fid),
                args,
            } if super::types::fn_uses_sret(&self.hir.functions[*fid], self.hir) => {
                self.lower_fn_call_into(*fid, args, Some(dst))?;
                Ok(())
            }
            _ => {
                if let Some(v) = self.lower_expr(expr)?
                    && expr.ty != Ty::Unit
                {
                    if expr.ty.is_aggregate() && !super::types::ty_uses_sret(&expr.ty, self.hir) {
                        self.store_scalarized(v, dst)?;
                    } else {
                        self.builder.build_store(dst, v).map_err(b_err)?;
                    }
                }
                Ok(())
            }
        }
    }

    pub(super) fn lower_expr(
        &mut self,
        expr: &'a HirExpr,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        self.set_debug_loc(expr.span);
        match &expr.kind {
            HirExprKind::IntLit(v) => {
                let it = self.lower_ty(&expr.ty).into_int_type();
                Ok(Some(it.const_int(*v as u64, expr.ty.is_signed_int()).into()))
            }
            HirExprKind::U8Lit(v) => {
                Ok(Some(self.ctx.i8_type().const_int(*v as u64, false).into()))
            }
            HirExprKind::UsizeLit(v) => Ok(Some(self.ctx.i64_type().const_int(*v, false).into())),
            HirExprKind::IntVal(v) => {
                let it = self.lower_ty(&expr.ty).into_int_type();
                let val = if expr.ty.int_bits() == Some(128) {
                    it.const_int_arbitrary_precision(&[*v as u64, (*v >> 64) as u64])
                } else {
                    it.const_int(*v as u64, expr.ty.is_signed_int())
                };
                Ok(Some(val.into()))
            }
            HirExprKind::FloatLit(v) => {
                let ft = self.lower_ty(&expr.ty).into_float_type();
                Ok(Some(ft.const_float(*v).into()))
            }
            HirExprKind::BoolLit(v) => Ok(Some(
                self.ctx.bool_type().const_int(*v as u64, false).into(),
            )),
            HirExprKind::CharLit(c) => {
                Ok(Some(self.ctx.i32_type().const_int(*c as u64, false).into()))
            }
            HirExprKind::StrLit(s) => {
                let g = self
                    .builder
                    .build_global_string_ptr(s, "str")
                    .map_err(b_err)?;
                let len = self.ctx.i64_type().const_int(s.len() as u64, false);
                Ok(Some(self.build_fat_ptr(g.as_pointer_value(), len)?))
            }
            HirExprKind::UnitLit => Ok(None),
            HirExprKind::Place(p) => {
                // Whole-element gather for `@soa` `List[T]` indexing (`let v = ps[i]`).
                if let HirPlaceKind::Index {
                    base: list_place,
                    index,
                } = &p.kind
                    && let Ty::Struct(list_sid) = list_place.ty
                    && let Some(elem_sid) = self.hir.structs[list_sid].soa_elem
                {
                    let (list_ptr, idx_val) =
                        self.lower_soa_list_checked_idx(list_place, index, list_sid, elem_sid)?;
                    let elem_sty = self.struct_types[elem_sid];
                    let elem_fields = &self.hir.structs[elem_sid].fields;
                    let mut agg = elem_sty.get_undef();
                    for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                        let fptr =
                            self.lower_soa_field_ptr(list_ptr, idx_val, list_sid, elem_sid, fi)?;
                        let llvm_fty = self.lower_ty(fty);
                        let fv = self.builder.build_load(llvm_fty, fptr, "soa.ld").map_err(b_err)?;
                        if let Some(iv) = fv.as_instruction_value()
                            && let HirPlaceKind::Local(lid) = list_place.kind
                            && let Some(&(scope_md, noalias_md)) =
                                self.list_param_alias_md.get(&super::AliasRoot::ParamSoaField(lid, fi))
                        {
                            let _ = iv.set_metadata(scope_md, self.alias_scope_md_kind);
                            let _ = iv.set_metadata(noalias_md, self.noalias_md_kind);
                        }
                        let llvm_fi = self.struct_field_indices[elem_sid][fi];
                        agg = self
                            .builder
                            .build_insert_value(agg, fv, llvm_fi, "soa.ins")
                            .map_err(b_err)?
                            .into_struct_value();
                    }
                    return Ok(Some(agg.into()));
                }
                let ptr = self.lower_place_ptr(p)?;
                let ty = self.lower_ty(&p.ty);
                let val = self.builder.build_load(ty, ptr, "ld").map_err(b_err)?;
                if let Some(iv) = val.as_instruction_value() {
                    self.attach_place_alias_md(iv, p);
                }
                Ok(Some(val))
            }
            HirExprKind::MoveLocal(id) => {
                let ptr = self.locals[*id];
                let ty = self.lower_ty(&expr.ty);
                let val = self.builder.build_load(ty, ptr, "mv").map_err(b_err)?;
                self.set_drop_flag(*id, false)?;
                Ok(Some(val))
            }
            HirExprKind::MoveField(p) => {
                let ptr = self.lower_place_ptr(p)?;
                let ty = self.lower_ty(&p.ty);
                let val = self.builder.build_load(ty, ptr, "mv.f").map_err(b_err)?;
                if let Some(iv) = val.as_instruction_value() {
                    self.attach_place_alias_md(iv, p);
                }
                Ok(Some(val))
            }
            HirExprKind::AddrOfLocal(id) => Ok(Some(self.locals[*id].into())),
            HirExprKind::FnItemLit(_) => Ok(Some(self.ctx.i8_type().const_zero().into())),
            HirExprKind::CFnPtr(fid) => {
                Ok(Some(self.fn_values[*fid].as_global_value().as_pointer_value().into()))
            }
            HirExprKind::BoxClosure {
                closure_id,
                closure_expr,
            } => self.lower_box_closure(*closure_id, closure_expr),
            HirExprKind::CallBoxedFn { callee, args } => {
                self.lower_call_boxed_fn(callee, args, &expr.ty)
            }
            HirExprKind::ThreadSpawn {
                closure_id,
                closure_expr,
                handle_struct_id,
                ret_ty,
            } => self.lower_thread_spawn(*closure_id, closure_expr, *handle_struct_id, ret_ty),
            HirExprKind::ScopeSpawn {
                scope_expr,
                push_fn_id,
                closure_id,
                closure_expr,
            } => self.lower_scope_spawn(scope_expr, *push_fn_id, *closure_id, closure_expr),
            HirExprKind::TaskGroupSpawn {
                group_expr,
                closure_id,
                closure_expr,
            } => self.lower_task_group_spawn(group_expr, *closure_id, closure_expr),
            HirExprKind::GuardWithMut {
                guard_expr,
                closure_id,
                closure_expr,
            } => self.lower_guard_with_mut(guard_expr, *closure_id, closure_expr, &expr.ty),
            HirExprKind::RcAccess {
                rc_expr,
                kind,
                closure_id,
                closure_expr,
                inner_ty,
            } => self.lower_rc_access(rc_expr, kind, *closure_id, closure_expr, inner_ty, &expr.ty),
            HirExprKind::AddrAccess {
                addr_expr,
                closure_id,
                closure_expr,
                inner_ty,
                option_enum_id,
            } => self.lower_addr_access(
                addr_expr,
                *closure_id,
                closure_expr,
                inner_ty,
                *option_enum_id,
            ),
            HirExprKind::VectorFor {
                var_local,
                start,
                end,
                width,
                body,
            } => {
                self.lower_vector_for(*var_local, start, end, *width, body)?;
                Ok(None)
            }
            HirExprKind::ParFor {
                start,
                end,
                grain,
                env_struct_id,
                env_fields,
                kernel_fn_id,
                reduce_init,
                combine_fn_id,
                acc_ty,
            } => self.lower_par_for(
                start,
                end,
                grain.as_deref(),
                *env_struct_id,
                env_fields,
                *kernel_fn_id,
                reduce_init.as_deref(),
                *combine_fn_id,
                acc_ty.as_ref(),
            ),
            HirExprKind::Slice { base, start, end } => {
                self.lower_slice(base, start.as_deref(), end.as_deref())
            }
            HirExprKind::StructLit { .. }
            | HirExprKind::ClosureLit { .. }
            | HirExprKind::EnumLit { .. }
            | HirExprKind::TupleLit(_)
            | HirExprKind::ArrayLit(_)
            | HirExprKind::ArrayFilled { .. } => {
                let ty = self.lower_ty(&expr.ty);
                let tmp = self.build_entry_alloca_for_ty(&expr.ty, "lit")?;
                self.lower_expr_into(expr, tmp)?;
                let val = if expr.ty.is_aggregate()
                    && !super::types::ty_uses_sret(&expr.ty, self.hir)
                {
                    self.load_scalarized(ty, tmp)?
                } else {
                    self.builder.build_load(ty, tmp, "lit.val").map_err(b_err)?
                };
                Ok(Some(val))
            }
            HirExprKind::TupleIndex { base, index } => {
                let base_ty = self.lower_ty(&base.ty).into_struct_type();
                let tmp = self.build_entry_alloca(base_ty.into(), "tup.tmp")?;
                self.lower_expr_into(base, tmp)?;
                let eptr = self
                    .builder
                    .build_struct_gep(base_ty, tmp, *index as u32, "tup.e")
                    .map_err(b_err)?;
                let ety = self.lower_ty(&expr.ty);
                let val = self.builder.build_load(ety, eptr, "tup.val").map_err(b_err)?;
                Ok(Some(val))
            }
            HirExprKind::Try {
                expr: inner,
                ok_variant,
                err_variant,
                ret_enum_id,
                is_result,
                partial_drops,
            } => self.lower_try(
                &expr.ty,
                inner,
                *ok_variant,
                *err_variant,
                *ret_enum_id,
                *is_result,
                partial_drops,
            ),
            HirExprKind::Cast {
                expr: inner,
                to,
                kind,
            } => self.lower_cast(inner, to, *kind),
            HirExprKind::TryCast {
                expr: inner,
                to,
                option_enum_id,
            } => self.lower_try_cast(inner, to, *option_enum_id),
            HirExprKind::Unary { op, expr: inner } => {
                if inner.ty.is_simd() || inner.ty.is_mask() {
                    return Ok(Some(self.lower_simd_unary(*op, inner)?));
                }
                let v = self.lower_expr(inner)?.unwrap();
                match op {
                    UnaryOp::Neg => {
                        if inner.ty.is_float() {
                            let fv = self
                                .builder
                                .build_float_neg(v.into_float_value(), "fneg")
                                .map_err(b_err)?;
                            self.apply_relaxed_fmf(fv);
                            Ok(Some(fv.into()))
                        } else if inner.ty.is_int() {
                            Ok(Some(
                                self.builder
                                    .build_int_neg(v.into_int_value(), "ineg")
                                    .map_err(b_err)?
                                    .into(),
                            ))
                        } else {
                            unreachable!()
                        }
                    }
                    UnaryOp::Not => Ok(Some(
                        self.builder
                            .build_not(v.into_int_value(), "not")
                            .map_err(b_err)?
                            .into(),
                    )),
                }
            }
            HirExprKind::Binary { op, lhs, rhs } => self.lower_binary(*op, lhs, rhs),
            HirExprKind::Call { callee, args } => self.lower_call(callee, args, &expr.ty),
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self.lower_if(&expr.ty, cond, then_block, else_branch.as_deref()),
            HirExprKind::Match { scrutinee, arms } => self.lower_match(&expr.ty, scrutinee, arms),
            HirExprKind::Block(b) => self.lower_block(b),
            HirExprKind::Relaxed(b) => {
                let prev = self.in_relaxed;
                self.in_relaxed = true;
                let res = self.lower_block(b);
                self.in_relaxed = prev;
                res
            }
            HirExprKind::Return {
                value: val,
                partial_drops,
            } => {
                if let Some(sp) = self.cur_sret_ptr {
                    if let Some(e) = val {
                        self.lower_expr_into(e, sp)?;
                    }
                    if !self.current_block_terminated() {
                        let err_cond = if self.cur_ret_is_result {
                            let tag_p = self
                                .builder
                                .build_struct_gep(
                                    self.lower_ty(&self.cur_ret_ty).into_struct_type(),
                                    sp,
                                    0,
                                    "ret.tagp",
                                )
                                .map_err(b_err)?;
                            let tag = self
                                .builder
                                .build_load(self.ctx.i32_type(), tag_p, "ret.tag")
                                .map_err(b_err)?
                                .into_int_value();
                            Some(
                                self.builder
                                    .build_int_compare(
                                        IntPredicate::EQ,
                                        tag,
                                        self.ctx.i32_type().const_int(1, false),
                                        "ret.is_err",
                                    )
                                    .map_err(b_err)?,
                            )
                        } else {
                            None
                        };
                        self.emit_cleanups_from(0, err_cond, partial_drops)?;
                    }
                    if !self.current_block_terminated() {
                        if let Some(ret_bb) = self.cur_ret_bb {
                            self.builder
                                .build_unconditional_branch(ret_bb)
                                .map_err(b_err)?;
                        } else {
                            self.builder.build_return(None).map_err(b_err)?;
                        }
                    }
                    return Ok(None);
                }
                let ret_val = match val {
                    Some(e) => self.lower_expr(e)?,
                    None => None,
                };
                if !self.current_block_terminated() {
                    let err_cond = self.result_err_cond(ret_val)?;
                    self.emit_cleanups_from(0, err_cond, partial_drops)?;
                }
                if !self.current_block_terminated() {
                    if let Some(bv) = ret_val {
                        self.builder.build_return(Some(&bv)).map_err(b_err)?;
                    } else {
                        self.builder.build_return(None).map_err(b_err)?;
                    }
                }
                Ok(None)
            }
            HirExprKind::Break { partial_drops } => {
                let loop_depth = self.nearest_loop_scope_depth();
                self.emit_cleanups_from(loop_depth, None, partial_drops)?;
                if !self.current_block_terminated() {
                    let (_, exit) = *self.loop_stack.last().expect("break outside loop");
                    self.builder
                        .build_unconditional_branch(exit)
                        .map_err(b_err)?;
                }
                Ok(None)
            }
            HirExprKind::Continue { partial_drops } => {
                let loop_depth = self.nearest_loop_scope_depth();
                self.emit_cleanups_from(loop_depth, None, partial_drops)?;
                if !self.current_block_terminated() {
                    let (cont, _) = *self.loop_stack.last().expect("continue outside loop");
                    self.builder
                        .build_unconditional_branch(cont)
                        .map_err(b_err)?;
                }
                Ok(None)
            }
            HirExprKind::SimdOp { op, args } => {
                Ok(Some(self.lower_simd_op(op, args, &expr.ty)?))
            }
            HirExprKind::SimdLoad {
                src,
                idx,
                unchecked,
                elem,
                len,
            } => Ok(Some(
                self.lower_simd_load(src, idx, *unchecked, elem, *len)?,
            )),
            HirExprKind::SimdStore {
                vec,
                dst_place,
                idx,
                unchecked,
                elem,
                len,
            } => {
                self.lower_simd_store(vec, dst_place, idx, *unchecked, elem, *len)?;
                Ok(None)
            }
        }
    }

    pub(super) fn lower_shift_amount(
        &self,
        lhs: IntValue<'ctx>,
        rhs: IntValue<'ctx>,
        lhs_ty: &Ty,
        rhs_ty: &Ty,
    ) -> Result<IntValue<'ctx>, CodegenError> {
        let lhs_bits = lhs_ty.int_bits().unwrap();
        let rhs_bits = rhs_ty.int_bits().unwrap();
        let l_int_ty = lhs.get_type();
        let resized = if rhs_bits < lhs_bits {
            self.builder
                .build_int_z_extend(rhs, l_int_ty, "shamt.ext")
                .map_err(b_err)?
        } else if rhs_bits > lhs_bits {
            self.builder
                .build_int_truncate(rhs, l_int_ty, "shamt.trunc")
                .map_err(b_err)?
        } else {
            rhs
        };
        let mask = l_int_ty.const_int((lhs_bits - 1) as u64, false);
        self.builder.build_and(resized, mask, "shamt").map_err(b_err)
    }

    fn lower_binary(
        &mut self,
        op: BinOp,
        lhs: &'a HirExpr,
        rhs: &'a HirExpr,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        if lhs.ty.is_simd() || lhs.ty.is_mask() {
            return Ok(Some(self.lower_simd_binary(op, lhs, rhs)?));
        }
        // Short-circuiting `&&` and `||`: only evaluate `rhs` when needed.
        if matches!(op, BinOp::And | BinOp::Or) {
            let l = self.lower_expr(lhs)?.unwrap().into_int_value();
            let lhs_bb = self.builder.get_insert_block().unwrap();
            let fn_val = self.current_fn();
            let rhs_bb = self.ctx.append_basic_block(fn_val, "sc.rhs");
            let merge_bb = self.ctx.append_basic_block(fn_val, "sc.merge");
            let bool_t = self.ctx.bool_type();
            let short_val = if op == BinOp::And {
                self.builder
                    .build_conditional_branch(l, rhs_bb, merge_bb)
                    .map_err(b_err)?;
                bool_t.const_zero()
            } else {
                self.builder
                    .build_conditional_branch(l, merge_bb, rhs_bb)
                    .map_err(b_err)?;
                bool_t.const_all_ones()
            };
            self.builder.position_at_end(rhs_bb);
            let rhs_depth = self.scope_stack.len();
            self.scope_stack.push(super::ScopeFrame {
                cleanups: Vec::new(),
                is_loop_body: false,
            });
            let r_opt = self.lower_expr(rhs)?;
            let rhs_terminated = self.current_block_terminated();
            if !rhs_terminated {
                self.emit_cleanups_from(rhs_depth, None, &[])?;
            }
            self.scope_stack.pop();
            let rhs_end_bb = self.builder.get_insert_block().unwrap();
            if !rhs_terminated {
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(b_err)?;
            }
            self.builder.position_at_end(merge_bb);
            let phi = self.builder.build_phi(bool_t, "sc.res").map_err(b_err)?;
            phi.add_incoming(&[(&short_val, lhs_bb)]);
            if !rhs_terminated {
                let rv = r_opt.unwrap().into_int_value();
                phi.add_incoming(&[(&rv, rhs_end_bb)]);
            }
            return Ok(Some(phi.as_basic_value()));
        }
        let l = self.lower_expr(lhs)?.unwrap();
        let r = self.lower_expr(rhs)?.unwrap();
        let res: BasicValueEnum<'ctx> = if lhs.ty.is_float() {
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
        } else if lhs.ty.is_int() || lhs.ty == Ty::Char {
            let li = l.into_int_value();
            let ri = r.into_int_value();
            let unsigned = lhs.ty.is_unsigned_int() || lhs.ty == Ty::Char;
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
                    let shamt = self.lower_shift_amount(li, ri, &lhs.ty, &rhs.ty)?;
                    self.builder.build_left_shift(li, shamt, "shl").map_err(b_err)?.into()
                }
                BinOp::Shr => {
                    let shamt = self.lower_shift_amount(li, ri, &lhs.ty, &rhs.ty)?;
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
        } else if lhs.ty == Ty::Bool {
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
            unreachable!()
        };
        Ok(Some(res))
    }

    fn lower_call(
        &mut self,
        callee: &HirCallee,
        args: &'a [HirArg],
        ret_ty: &Ty,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        match callee {
            HirCallee::Builtin(b) => self.lower_builtin_call(b, args, ret_ty),
            HirCallee::Fn(fid) => self.lower_fn_call_into(*fid, args, None),
            HirCallee::ExternFn(ef_id) => self.lower_extern_fn_call(*ef_id, args),
        }
    }

    fn lower_extern_fn_call(
        &mut self,
        ef_id: usize,
        args: &'a [HirArg],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let fn_val = self.extern_fn_values[ef_id];
        let ef = &self.hir.extern_fns[ef_id];
        let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> = Vec::with_capacity(args.len());
        for arg in args {
            let HirArg::Value(expr) = arg else {
                unreachable!("extern \"C\" fn parameters are always by-value")
            };
            let v = self
                .lower_expr(expr)?
                .unwrap_or_else(|| self.ctx.i8_type().const_zero().into());
            llvm_args.push(v.into());
        }
        let call = self
            .builder
            .build_call(fn_val, &llvm_args, "")
            .map_err(b_err)?;
        if ef.ret_ty == Ty::Unit {
            Ok(None)
        } else {
            Ok(call.try_as_basic_value().basic())
        }
    }

    fn lower_fn_call_into(
        &mut self,
        fid: usize,
        args: &'a [HirArg],
        sret_dst: Option<PointerValue<'ctx>>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let is_closure = self.hir.functions[fid].name.starts_with("__closure_");
        let fn_val = if self.cur_mv_clone.is_some() && is_closure {
            self.resolve_mv_helper(fid)
        } else {
            self.fn_values[fid]
        };
        let hir_fn = &self.hir.functions[fid];
        let has_sret = super::types::fn_uses_sret(hir_fn, self.hir);
        let sret_slot = if has_sret {
            match sret_dst {
                Some(d) => Some(d),
                None => Some(self.build_entry_alloca_for_ty(&hir_fn.ret_ty, "sret")?),
            }
        } else {
            None
        };
        let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
            Vec::with_capacity(args.len() + usize::from(has_sret));
        if let Some(slot) = sret_slot {
            llvm_args.push(slot.into());
        }

        for (arg, param) in args.iter().zip(hir_fn.params.iter()) {
            match arg {
                HirArg::Inout(place) => {
                    let ptr = self.lower_place_ptr(place)?;
                    llvm_args.push(ptr.into());
                }
                HirArg::Value(expr) => {
                    if !hir_fn.is_c_abi && param.ty.is_aggregate() {
                        let is_soa_whole_elem = matches!(
                            &expr.kind,
                            HirExprKind::Place(HirPlace {
                                kind: HirPlaceKind::Index { base, .. },
                                ..
                            }) if matches!(base.ty, Ty::Struct(sid) if self.hir.structs[sid].soa_elem.is_some())
                        );
                        if let HirExprKind::Place(p) = &expr.kind && !is_soa_whole_elem {
                            let ptr = self.lower_place_ptr(p)?;
                            llvm_args.push(ptr.into());
                        } else {
                            let tmp = self.build_entry_alloca_for_ty(&param.ty, "arg.tmp")?;
                            let needs_tmp_drop = !is_soa_whole_elem
                                && matches!(param.conv, ks_syntax::ParamConv::Let)
                                && self.hir.ty_needs_drop(&param.ty);
                            let flag_ptr = if needs_tmp_drop {
                                let fn_val = self.current_fn();
                                let entry = fn_val.get_first_basic_block().unwrap();
                                let tmp_b = self.ctx.create_builder();
                                if let Some(first_inst) = entry.get_first_instruction() {
                                    tmp_b.position_before(&first_inst);
                                } else {
                                    tmp_b.position_at_end(entry);
                                }
                                let fp = tmp_b
                                    .build_alloca(self.ctx.bool_type(), "arg.tmp.live")
                                    .map_err(b_err)?;
                                tmp_b
                                    .build_store(fp, self.ctx.bool_type().const_zero())
                                    .map_err(b_err)?;
                                Some(fp)
                            } else {
                                None
                            };
                            self.lower_expr_into(expr, tmp)?;
                            if let Some(fp) = flag_ptr
                                && let Some(frame) = self.scope_stack.last_mut()
                            {
                                self.builder
                                    .build_store(fp, self.ctx.bool_type().const_int(1, false))
                                    .map_err(b_err)?;
                                frame
                                    .cleanups
                                    .push(CleanupItem::DropTemp(tmp, fp, param.ty.clone()));
                            }
                            llvm_args.push(tmp.into());
                        }
                    } else {
                        let v = self
                            .lower_expr(expr)?
                            .unwrap_or_else(|| self.ctx.i8_type().const_zero().into());
                        llvm_args.push(v.into());
                    }
                }
            }
        }

        let call = self
            .builder
            .build_call(fn_val, &llvm_args, "")
            .map_err(b_err)?;
        for arg in args {
            if let HirArg::Inout(place) = arg {
                self.bounds_env.invalidate_place_mutation(place);
            }
        }
        if let Some(slot) = sret_slot {
            if sret_dst.is_some() {
                Ok(None)
            } else {
                let ty = self.lower_ty(&hir_fn.ret_ty);
                let val = self.builder.build_load(ty, slot, "sret.v").map_err(b_err)?;
                Ok(Some(val))
            }
        } else if hir_fn.ret_ty == Ty::Unit {
            Ok(None)
        } else {
            Ok(call.try_as_basic_value().basic())
        }
    }

    fn lower_builtin_call(
        &mut self,
        builtin: &Builtin,
        args: &'a [HirArg],
        ret_ty: &Ty,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        match builtin {
            Builtin::Sqrt => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let x = self.lower_expr(e)?.unwrap();
                let call = self
                    .builder
                    .build_call(self.llvm_sqrt_f64, &[x.into()], "sqrt")
                    .map_err(b_err)?;
                let res = call.try_as_basic_value().basic();
                if let Some(BasicValueEnum::FloatValue(fv)) = res {
                    self.apply_relaxed_fmf(fv);
                }
                Ok(res)
            }
            Builtin::IoPrint => {
                let HirArg::Value(val_e) = &args[0] else { unreachable!() };
                let val = self.lower_expr(val_e)?.unwrap().into_struct_value();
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
                Ok(None)
            }
            Builtin::CompileError => {
                self.emit_flush_and_trap_no_unreachable()?;
                Ok(None)
            }
            Builtin::Assert => {
                let HirArg::Value(cond_e) = &args[0] else { unreachable!() };
                let c = self.lower_expr(cond_e)?.unwrap().into_int_value();
                let fn_val = self.current_fn();
                let ok_bb = self.ctx.append_basic_block(fn_val, "assert.ok");
                let fail_bb = self.ctx.append_basic_block(fn_val, "assert.fail");
                self.builder
                    .build_conditional_branch(c, ok_bb, fail_bb)
                    .map_err(b_err)?;
                self.builder.position_at_end(fail_bb);
                self.emit_flush_and_trap()?;
                self.builder.position_at_end(ok_bb);
                self.bounds_env.apply_cond_facts(cond_e, true, self.hir);
                Ok(None)
            }
            Builtin::ColdPath => {
                // Handled by attaching `!prof !{!"branch_weights", ...}` on the dominating
                // `if`/`match` branch; standalone `cold_path()` is a documented no-op.
                Ok(None)
            }
            Builtin::IoPrintln => self.lower_io_println(super::BuiltinArgs::Hir(args)),
            Builtin::IoWriteFile => self.lower_io_write_file(super::BuiltinArgs::Hir(args)),
            Builtin::IoReadFile => self.lower_io_read_file(super::BuiltinArgs::Hir(args), ret_ty),
            Builtin::IoReadLine => self.lower_io_read_line(ret_ty),
            other => self.lower_stage2_builtin(other, super::BuiltinArgs::Hir(args)),
        }
    }
}
