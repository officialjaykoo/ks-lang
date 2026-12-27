use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::module::Linkage;
use inkwell::values::{FunctionValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::Ty;

use crate::CodegenError;

use super::{b_err, Lowerer};

/// The most steps of `drop_steps` that are written out where a local is dropped.
const MAX_FOR_LOCAL: u32 = 32;

/// The same within the code that drops what a list, a box or another value owns. There is little of
/// it, and it runs for each node of a tree, where a call takes time.
const MAX_FOR_PART: u32 = 256;

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Drops a local. A type with many parts has a function for it: written out at each place, the
    /// code of nested types would grow with the number of ways to a part, which can double with each
    /// level.
    pub(super) fn emit_drop_local(&mut self, ptr: PointerValue<'ctx>, ty: &Ty) -> Result<(), CodegenError> {
        self.emit_drop_within(ptr, ty, MAX_FOR_LOCAL)
    }

    fn emit_drop_within(&mut self, ptr: PointerValue<'ctx>, ty: &Ty, most: u32) -> Result<(), CodegenError> {
        if self.drop_steps(ty) <= most {
            return self.emit_drop_in_place(ptr, ty);
        }
        let drop_fn = self.drop_fn(ty)?;
        self.builder.build_call(drop_fn, &[ptr.into()], "").map_err(b_err)?;
        Ok(())
    }

    /// About how many calls and branches it takes to drop `ty`, if all of them are written out.
    fn drop_steps(&mut self, ty: &Ty) -> u32 {
        if !self.mir.ty_needs_drop(ty) {
            return 0;
        }
        if let Some(&n) = self.drop_steps.get(ty) {
            return n;
        }
        let mir = self.mir;
        let n = match ty {
            Ty::Struct(s) => {
                let own = u32::from(mir.struct_drops[*s].is_some());
                mir.structs[*s].fields.iter().fold(own, |n, (_, t)| n.saturating_add(self.drop_steps(t)))
            }
            Ty::Enum(e) => {
                let own = 1 + u32::from(mir.enum_drops[*e].is_some());
                let fields = mir.enums[*e].variants.iter().flat_map(|v| &v.fields);
                fields.fold(own, |n, (_, t)| n.saturating_add(self.drop_steps(t)))
            }
            Ty::Closure(c) => self.drop_steps(&Ty::Struct(mir.closures[*c].env_struct_id)),
            Ty::Tuple(ts) => ts.iter().fold(0, |n: u32, t| n.saturating_add(self.drop_steps(t))),
            Ty::Array { elem, .. } => self.drop_steps(elem).saturating_add(1),
            _ => 1,
        };
        self.drop_steps.insert(ty.clone(), n);
        n
    }

    /// The function that drops a `ty` in place.
    fn drop_fn(&mut self, ty: &Ty) -> Result<FunctionValue<'ctx>, CodegenError> {
        if let Some(&f) = self.drop_fns.get(ty) {
            return Ok(f);
        }
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let f = self.module.add_function(
            &format!("__ks_drop_{}", self.drop_fns.len()),
            self.ctx.void_type().fn_type(&[ptr_t.into()], false),
            Some(Linkage::Private),
        );
        let nounwind = Attribute::get_named_enum_kind_id("nounwind");
        f.add_attribute(AttributeLoc::Function, self.ctx.create_enum_attribute(nounwind, 0));
        self.drop_fns.insert(ty.clone(), f);

        let saved = (self.builder.get_insert_block(), self.builder.get_current_debug_location());
        self.builder.unset_current_debug_location();
        let entry = self.ctx.append_basic_block(f, "entry");
        self.builder.position_at_end(entry);
        self.emit_drop_in_place(f.get_nth_param(0).expect("the value").into_pointer_value(), ty)?;
        self.builder.build_return(None).map_err(b_err)?;
        if let Some(bb) = saved.0 {
            self.builder.position_at_end(bb);
        }
        if let Some(loc) = saved.1 {
            self.builder.set_current_debug_location(loc);
        }
        Ok(f)
    }

    /// The most steps that are written out for one of `parts`. If only one needs a drop, nothing grows.
    fn most_for_part(&self, parts: &[Ty]) -> u32 {
        let one = parts.iter().filter(|t| self.mir.ty_needs_drop(t)).count() == 1;
        if one { u32::MAX } else { MAX_FOR_PART }
    }

    /// Runs `Drop.drop` (if any) and drops all fields/variants/elements of `ty` at `ptr`.
    pub(super) fn emit_drop_in_place(&mut self, ptr: PointerValue<'ctx>, ty: &Ty) -> Result<(), CodegenError> {
        if !self.mir.ty_needs_drop(ty) {
            return Ok(());
        }
        match ty {
            Ty::BoxedFn { .. } => {
                self.emit_drop_boxed_fn(ptr)?;
            }
            Ty::Closure(cid) => {
                let sid = self.mir.closures[*cid].env_struct_id;
                self.emit_drop_in_place(ptr, &Ty::Struct(sid))?;
            }
            Ty::Struct(sid) => {
                if let Some(drop_fid) = self.mir.struct_drops[*sid] {
                    self.builder
                        .build_call(self.fns.get(drop_fid), &[ptr.into()], "")
                        .map_err(b_err)?;
                }
                let fields: Vec<Ty> = self.mir.structs[*sid]
                    .fields
                    .iter()
                    .map(|(_, t)| t.clone())
                    .collect();
                let sty = self.struct_types[*sid];
                let most = self.most_for_part(&fields);
                for (i, fty) in fields.iter().enumerate() {
                    if self.mir.ty_needs_drop(fty) {
                        let llvm_fi = self.struct_field_indices[*sid][i];
                        let fptr = self
                            .builder
                            .build_struct_gep(sty, ptr, llvm_fi, "drop.f")
                            .map_err(b_err)?;
                        self.emit_drop_within(fptr, fty, most)?;
                    }
                }
            }
            Ty::Enum(eid) => {
                if let Some(drop_fid) = self.mir.enum_drops[*eid] {
                    self.builder
                        .build_call(self.fns.get(drop_fid), &[ptr.into()], "")
                        .map_err(b_err)?;
                }
                let variants = &self.mir.enums[*eid].variants;
                let any_variant_drops = variants
                    .iter()
                    .any(|v| v.fields.iter().any(|(_, t)| self.mir.ty_needs_drop(t)));
                if !any_variant_drops {
                    return Ok(());
                }
                let variant = self.load_enum_variant(*eid, ptr)?;
                let fn_val = self.current_fn();
                let done_bb = self.ctx.append_basic_block(fn_val, "drop.enum.done");
                let mut cases = Vec::new();
                let mut arm_bbs = Vec::new();
                for (vidx, v) in variants.iter().enumerate() {
                    if v.fields.iter().any(|(_, t)| self.mir.ty_needs_drop(t)) {
                        let bb = self.ctx.append_basic_block(fn_val, "drop.enum.v");
                        cases.push((self.ctx.i32_type().const_int(vidx as u64, false), bb));
                        arm_bbs.push((vidx, bb));
                    }
                }
                self.builder
                    .build_switch(variant, done_bb, &cases)
                    .map_err(b_err)?;

                for (vidx, bb) in arm_bbs {
                    self.builder.position_at_end(bb);
                    let fields: Vec<Ty> = self.mir.enums[*eid].variants[vidx]
                        .fields
                        .iter()
                        .map(|(_, t)| t.clone())
                        .collect();
                    for (fi, fty) in fields.iter().enumerate() {
                        if self.mir.ty_needs_drop(fty) {
                            let fptr = self.enum_field_ptr(*eid, vidx, fi, ptr)?;
                            self.emit_drop_within(fptr, fty, MAX_FOR_PART)?;
                        }
                    }
                    if !self.current_block_terminated() {
                        self.builder
                            .build_unconditional_branch(done_bb)
                            .map_err(b_err)?;
                    }
                }
                self.builder.position_at_end(done_bb);
            }
            Ty::Tuple(elems) => {
                let tup_ty = self.lower_ty(ty).into_struct_type();
                let most = self.most_for_part(elems);
                for (i, ety) in elems.iter().enumerate() {
                    if self.mir.ty_needs_drop(ety) {
                        let eptr = self
                            .builder
                            .build_struct_gep(tup_ty, ptr, i as u32, "drop.t")
                            .map_err(b_err)?;
                        self.emit_drop_within(eptr, ety, most)?;
                    }
                }
            }
            Ty::Array { elem, len } => {
                if !self.mir.ty_needs_drop(elem) || *len == 0 {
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
                self.emit_drop_within(eptr, elem, MAX_FOR_PART)?;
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
