use inkwell::module::Linkage;
use inkwell::values::{FunctionValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_sema::Ty;

use crate::CodegenError;

use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Recursively runs `Drop.drop` (if any) and drops all fields/variants/elements of `ty` at `ptr`.
    pub(super) fn emit_drop_in_place(
        &mut self,
        ptr: PointerValue<'ctx>,
        ty: &Ty,
    ) -> Result<(), CodegenError> {
        let mut active_s = Vec::new();
        let mut active_e = Vec::new();
        self.emit_drop_in_place_inner(ptr, ty, &mut active_s, &mut active_e)
    }

    fn emit_drop_in_place_inner(
        &mut self,
        ptr: PointerValue<'ctx>,
        ty: &Ty,
        active_s: &mut Vec<usize>,
        active_e: &mut Vec<usize>,
    ) -> Result<(), CodegenError> {
        if !self.hir.ty_needs_drop(ty) {
            return Ok(());
        }
        match ty {
            Ty::BoxedFn { .. } => {
                self.emit_drop_boxed_fn(ptr)?;
            }
            Ty::Closure(cid) => {
                let sid = self.hir.closures[*cid].env_struct_id;
                self.emit_drop_in_place_inner(ptr, &Ty::Struct(sid), active_s, active_e)?;
            }
            Ty::Struct(sid) => {
                if active_s.contains(sid) {
                    return Ok(());
                }
                active_s.push(*sid);
                if let Some(drop_fid) = self.hir.struct_drops[*sid] {
                    self.builder
                        .build_call(self.fn_values[drop_fid], &[ptr.into()], "")
                        .map_err(b_err)?;
                }
                let fields: Vec<Ty> = self.hir.structs[*sid]
                    .fields
                    .iter()
                    .map(|(_, t)| t.clone())
                    .collect();
                let sty = self.struct_types[*sid];
                for (i, fty) in fields.iter().enumerate() {
                    if self.hir.ty_needs_drop(fty) {
                        let llvm_fi = self.struct_field_indices[*sid][i];
                        let fptr = self
                            .builder
                            .build_struct_gep(sty, ptr, llvm_fi, "drop.f")
                            .map_err(b_err)?;
                        self.emit_drop_in_place_inner(fptr, fty, active_s, active_e)?;
                    }
                }
                active_s.pop();
            }
            Ty::Enum(eid) => {
                if active_e.contains(eid) {
                    return Ok(());
                }
                active_e.push(*eid);
                if let Some(drop_fid) = self.hir.enum_drops[*eid] {
                    self.builder
                        .build_call(self.fn_values[drop_fid], &[ptr.into()], "")
                        .map_err(b_err)?;
                }
                let variants = &self.hir.enums[*eid].variants;
                let any_variant_drops = variants
                    .iter()
                    .any(|v| v.fields.iter().any(|(_, t)| self.hir.ty_needs_drop(t)));
                if !any_variant_drops {
                    active_e.pop();
                    return Ok(());
                }
                let ety = self.enum_types[*eid];
                let tag_ptr = self
                    .builder
                    .build_struct_gep(ety, ptr, 0, "drop.tagp")
                    .map_err(b_err)?;
                let tag = self
                    .builder
                    .build_load(self.ctx.i32_type(), tag_ptr, "drop.tag")
                    .map_err(b_err)?
                    .into_int_value();
                let payload_ptr = self
                    .builder
                    .build_struct_gep(ety, ptr, 1, "drop.payp")
                    .map_err(b_err)?;

                let fn_val = self.current_fn();
                let done_bb = self.ctx.append_basic_block(fn_val, "drop.enum.done");
                let mut cases = Vec::new();
                let mut arm_bbs = Vec::new();
                for (vidx, v) in variants.iter().enumerate() {
                    if v.fields.iter().any(|(_, t)| self.hir.ty_needs_drop(t)) {
                        let bb = self.ctx.append_basic_block(fn_val, "drop.enum.v");
                        cases.push((self.ctx.i32_type().const_int(vidx as u64, false), bb));
                        arm_bbs.push((vidx, bb));
                    }
                }
                self.builder
                    .build_switch(tag, done_bb, &cases)
                    .map_err(b_err)?;

                for (vidx, bb) in arm_bbs {
                    self.builder.position_at_end(bb);
                    let vty = self.variant_types[*eid][vidx];
                    let fields: Vec<Ty> = self.hir.enums[*eid].variants[vidx]
                        .fields
                        .iter()
                        .map(|(_, t)| t.clone())
                        .collect();
                    for (fi, fty) in fields.iter().enumerate() {
                        if self.hir.ty_needs_drop(fty) {
                            let fptr = self
                                .builder
                                .build_struct_gep(vty, payload_ptr, fi as u32, "drop.vf")
                                .map_err(b_err)?;
                            self.emit_drop_in_place_inner(fptr, fty, active_s, active_e)?;
                        }
                    }
                    if !self.current_block_terminated() {
                        self.builder
                            .build_unconditional_branch(done_bb)
                            .map_err(b_err)?;
                    }
                }
                self.builder.position_at_end(done_bb);
                active_e.pop();
            }
            Ty::Tuple(elems) => {
                let tup_ty = self.lower_ty(ty).into_struct_type();
                for (i, ety) in elems.iter().enumerate() {
                    if self.hir.ty_needs_drop(ety) {
                        let eptr = self
                            .builder
                            .build_struct_gep(tup_ty, ptr, i as u32, "drop.t")
                            .map_err(b_err)?;
                        self.emit_drop_in_place_inner(eptr, ety, active_s, active_e)?;
                    }
                }
            }
            Ty::Array { elem, len } => {
                if !self.hir.ty_needs_drop(elem) || *len == 0 {
                    return Ok(());
                }
                let arr_ty = self.lower_ty(ty);
                let i64_t = self.ctx.i64_type();
                let idx_ptr = self.build_entry_alloca(i64_t.into(), "drop.arr.i")?;
                self.builder
                    .build_store(idx_ptr, i64_t.const_zero())
                    .map_err(b_err)?;
                let fn_val = self.current_fn();
                let hdr = self.ctx.append_basic_block(fn_val, "drop.arr.hdr");
                let body = self.ctx.append_basic_block(fn_val, "drop.arr.body");
                let exit = self.ctx.append_basic_block(fn_val, "drop.arr.exit");
                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;

                self.builder.position_at_end(hdr);
                let cur = self
                    .builder
                    .build_load(i64_t, idx_ptr, "di")
                    .map_err(b_err)?
                    .into_int_value();
                let cond = self
                    .builder
                    .build_int_compare(
                        IntPredicate::ULT,
                        cur,
                        i64_t.const_int(*len as u64, false),
                        "dcond",
                    )
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(cond, body, exit)
                    .map_err(b_err)?;

                self.builder.position_at_end(body);
                let eptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(arr_ty, ptr, &[i64_t.const_zero(), cur], "de")
                        .map_err(b_err)?
                };
                self.emit_drop_in_place_inner(eptr, elem, active_s, active_e)?;
                let next = self
                    .builder
                    .build_int_add(cur, i64_t.const_int(1, false), "di.next")
                    .map_err(b_err)?;
                self.builder.build_store(idx_ptr, next).map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;

                self.builder.position_at_end(exit);
            }
            _ => {}
        }
        Ok(())
    }

    /// Gets or emits a cached `__ks_drop_env_<sid>(ptr)` function that drops the
    /// closure environment in place and frees it via `__ks_dealloc`.
    pub(super) fn get_or_emit_env_drop_fn(
        &mut self,
        env_struct_id: usize,
    ) -> Result<FunctionValue<'ctx>, CodegenError> {
        if let Some(&fv) = self.env_drop_fns.get(&env_struct_id) {
            return Ok(fv);
        }
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let fn_name = format!("__ks_drop_env_{env_struct_id}");
        let drop_fn = self.module.add_function(
            &fn_name,
            self.ctx.void_type().fn_type(&[ptr_t.into()], false),
            Some(Linkage::Private),
        );
        self.env_drop_fns.insert(env_struct_id, drop_fn);

        let saved_bb = self.builder.get_insert_block();
        let saved_dbg = self.builder.get_current_debug_location();
        self.builder.unset_current_debug_location();
        let entry = self.ctx.append_basic_block(drop_fn, "entry");
        self.builder.position_at_end(entry);
        let env_ptr = drop_fn.get_nth_param(0).unwrap().into_pointer_value();
        let env_ty = Ty::Struct(env_struct_id);
        self.emit_drop_in_place(env_ptr, &env_ty)?;
        let env_sz = self.ty_size_i64(&env_ty);
        let align = i64_t.const_int(self.ty_align(&env_ty).max(16), false);
        self.builder
            .build_call(
                self.alloc_fns.dealloc,
                &[env_ptr.into(), env_sz.into(), align.into()],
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
        Ok(drop_fn)
    }

    pub(super) fn emit_drop_boxed_fn(
        &mut self,
        ptr: PointerValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let bf_ty = self.boxed_fn_type();
        let bf = self
            .builder
            .build_load(bf_ty, ptr, "drop.bf")
            .map_err(b_err)?
            .into_struct_value();
        let drop_ptr = self
            .builder
            .build_extract_value(bf, 1, "drop.bf.fn")
            .map_err(b_err)?
            .into_pointer_value();
        let env_ptr = self
            .builder
            .build_extract_value(bf, 2, "drop.bf.env")
            .map_err(b_err)?
            .into_pointer_value();
        let not_null = self
            .builder
            .build_is_not_null(drop_ptr, "drop.bf.nn")
            .map_err(b_err)?;

        let fn_val = self.current_fn();
        let do_bb = self.ctx.append_basic_block(fn_val, "drop.bf.do");
        let done_bb = self.ctx.append_basic_block(fn_val, "drop.bf.done");
        self.builder
            .build_conditional_branch(not_null, do_bb, done_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(do_bb);
        let drop_fn_ty = self.ctx.void_type().fn_type(&[ptr_t.into()], false);
        self.builder
            .build_indirect_call(drop_fn_ty, drop_ptr, &[env_ptr.into()], "")
            .map_err(b_err)?;
        self.builder
            .build_unconditional_branch(done_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(done_bb);
        Ok(())
    }
}
