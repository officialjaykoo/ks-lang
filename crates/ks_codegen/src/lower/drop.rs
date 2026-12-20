use inkwell::values::{IntValue, PointerValue};
use inkwell::IntPredicate;

use ks_sema::{HirBlock, Ty};

use crate::CodegenError;

use super::{b_err, Lowerer};

#[derive(Clone)]
pub(super) enum CleanupItem<'hir, 'ctx> {
    DropLocal(usize),
    DropTemp(PointerValue<'ctx>, PointerValue<'ctx>, Ty),
    Defer(&'hir HirBlock),
    ErrDefer(&'hir HirBlock),
}

pub(super) struct ScopeFrame<'hir, 'ctx> {
    pub(super) is_loop_body: bool,
    pub(super) cleanups: Vec<CleanupItem<'hir, 'ctx>>,
}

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

    pub(super) fn set_drop_flag(
        &mut self,
        local_id: usize,
        live: bool,
    ) -> Result<(), CodegenError> {
        if let Some(flag_ptr) = self.drop_flags.get(local_id).copied().flatten() {
            let v = self.ctx.bool_type().const_int(u64::from(live), false);
            self.builder.build_store(flag_ptr, v).map_err(b_err)?;
        }
        Ok(())
    }

    /// Drops `local_id` if its drop flag is `true`, and clears its drop flag to `false`.
    pub(super) fn emit_drop_local_if_live(&mut self, local_id: usize) -> Result<(), CodegenError> {
        let Some(flag_ptr) = self.drop_flags.get(local_id).copied().flatten() else {
            return Ok(());
        };
        let ty = self.local_tys[local_id].clone();
        let ptr = self.locals[local_id];
        let is_live = self
            .builder
            .build_load(self.ctx.bool_type(), flag_ptr, "drop.live")
            .map_err(b_err)?
            .into_int_value();

        let fn_val = self.current_fn();
        let do_drop = self.ctx.append_basic_block(fn_val, "drop.do");
        let done = self.ctx.append_basic_block(fn_val, "drop.done");
        self.builder
            .build_conditional_branch(is_live, do_drop, done)
            .map_err(b_err)?;

        self.builder.position_at_end(do_drop);
        let false_v = self.ctx.bool_type().const_zero();
        self.builder
            .build_store(flag_ptr, false_v)
            .map_err(b_err)?;
        self.emit_drop_in_place(ptr, &ty)?;
        if !self.current_block_terminated() {
            self.builder
                .build_unconditional_branch(done)
                .map_err(b_err)?;
        }
        self.builder.position_at_end(done);
        Ok(())
    }

    /// Drops `ty` at `ptr`, skipping any field paths listed in `moved_paths`.
    /// When `moved_paths` is empty, delegates directly to `emit_drop_in_place`.
    pub(super) fn emit_drop_in_place_excluding(
        &mut self,
        ptr: PointerValue<'ctx>,
        ty: &Ty,
        moved_paths: &[&[usize]],
    ) -> Result<(), CodegenError> {
        if moved_paths.is_empty() {
            return self.emit_drop_in_place(ptr, ty);
        }
        if moved_paths.iter().any(|p| p.is_empty()) {
            return Ok(());
        }
        if !self.hir.ty_needs_drop(ty) {
            return Ok(());
        }
        match ty {
            Ty::Struct(sid) => {
                debug_assert!(
                    self.hir.struct_drops[*sid].is_none(),
                    "partial move out of struct with Drop impl should have been rejected by sema"
                );
                let fields: Vec<Ty> = self.hir.structs[*sid]
                    .fields
                    .iter()
                    .map(|(_, t)| t.clone())
                    .collect();
                let sty = self.struct_types[*sid];
                for (i, fty) in fields.iter().enumerate() {
                    let sub_moved: Vec<&[usize]> = moved_paths
                        .iter()
                        .filter(|p| p[0] == i)
                        .map(|p| &p[1..])
                        .collect();
                    if sub_moved.iter().any(|p| p.is_empty()) {
                        continue;
                    }
                    if !self.hir.ty_needs_drop(fty) {
                        continue;
                    }
                    let llvm_fi = self.struct_field_indices[*sid][i];
                    let fptr = self
                        .builder
                        .build_struct_gep(sty, ptr, llvm_fi, "drop.pf")
                        .map_err(b_err)?;
                    if sub_moved.is_empty() {
                        self.emit_drop_in_place(fptr, fty)?;
                    } else {
                        self.emit_drop_in_place_excluding(fptr, fty, &sub_moved)?;
                    }
                }
            }
            _ => {
                self.emit_drop_in_place(ptr, ty)?;
            }
        }
        Ok(())
    }

    /// Drops `local_id` if its drop flag is `true`, skipping `moved_paths`, and clears its drop flag.
    pub(super) fn emit_drop_local_excluding_if_live(
        &mut self,
        local_id: usize,
        moved_paths: &[Vec<usize>],
    ) -> Result<(), CodegenError> {
        if moved_paths.is_empty() {
            return self.emit_drop_local_if_live(local_id);
        }
        let Some(flag_ptr) = self.drop_flags.get(local_id).copied().flatten() else {
            return Ok(());
        };
        let ty = self.local_tys[local_id].clone();
        let ptr = self.locals[local_id];
        let is_live = self
            .builder
            .build_load(self.ctx.bool_type(), flag_ptr, "drop.live")
            .map_err(b_err)?
            .into_int_value();

        let fn_val = self.current_fn();
        let do_drop = self.ctx.append_basic_block(fn_val, "drop.do");
        let done = self.ctx.append_basic_block(fn_val, "drop.done");
        self.builder
            .build_conditional_branch(is_live, do_drop, done)
            .map_err(b_err)?;

        self.builder.position_at_end(do_drop);
        let false_v = self.ctx.bool_type().const_zero();
        self.builder
            .build_store(flag_ptr, false_v)
            .map_err(b_err)?;
        let refs: Vec<&[usize]> = moved_paths.iter().map(|p| p.as_slice()).collect();
        self.emit_drop_in_place_excluding(ptr, &ty, &refs)?;
        if !self.current_block_terminated() {
            self.builder
                .build_unconditional_branch(done)
                .map_err(b_err)?;
        }
        self.builder.position_at_end(done);
        Ok(())
    }

    /// Runs cleanups in reverse order from the top of `scope_stack` down to `from_depth` (inclusive).
    /// `err_cond`: `None` => skip `errdefer`; `Some(i1)` => run `errdefer` when `i1` is true.
    /// `partial_drops`: locals with partially-moved fields at this exit point (empty for normal code).
    pub(super) fn emit_cleanups_from(
        &mut self,
        from_depth: usize,
        err_cond: Option<IntValue<'ctx>>,
        partial_drops: &[(usize, Vec<Vec<usize>>)],
    ) -> Result<(), CodegenError> {
        let top = self.scope_stack.len();
        let mut items: Vec<CleanupItem<'a, 'ctx>> = Vec::new();
        for depth in (from_depth..top).rev() {
            for item in self.scope_stack[depth].cleanups.iter().rev() {
                items.push(item.clone());
            }
        }
        for item in items {
            if self.current_block_terminated() {
                break;
            }
            match item {
                CleanupItem::DropLocal(id) => {
                    if let Some((_, moved_paths)) =
                        partial_drops.iter().find(|(lid, _)| *lid == id)
                    {
                        self.emit_drop_local_excluding_if_live(id, moved_paths)?;
                    } else {
                        self.emit_drop_local_if_live(id)?;
                    }
                }
                CleanupItem::DropTemp(ptr, flag_ptr, ty) => {
                    let is_live = self
                        .builder
                        .build_load(self.ctx.bool_type(), flag_ptr, "tmp.live")
                        .map_err(b_err)?
                        .into_int_value();
                    let fn_val = self.current_fn();
                    let do_drop = self.ctx.append_basic_block(fn_val, "drop.tmp.do");
                    let done = self.ctx.append_basic_block(fn_val, "drop.tmp.done");
                    self.builder
                        .build_conditional_branch(is_live, do_drop, done)
                        .map_err(b_err)?;
                    self.builder.position_at_end(do_drop);
                    let false_v = self.ctx.bool_type().const_zero();
                    self.builder
                        .build_store(flag_ptr, false_v)
                        .map_err(b_err)?;
                    self.emit_drop_in_place(ptr, &ty)?;
                    if !self.current_block_terminated() {
                        self.builder
                            .build_unconditional_branch(done)
                            .map_err(b_err)?;
                    }
                    self.builder.position_at_end(done);
                }
                CleanupItem::Defer(block) => {
                    self.lower_block(block)?;
                }
                CleanupItem::ErrDefer(block) => {
                    if let Some(cond) = err_cond {
                        let fn_val = self.current_fn();
                        let run_bb = self.ctx.append_basic_block(fn_val, "errdefer.run");
                        let skip_bb = self.ctx.append_basic_block(fn_val, "errdefer.skip");
                        self.builder
                            .build_conditional_branch(cond, run_bb, skip_bb)
                            .map_err(b_err)?;
                        self.builder.position_at_end(run_bb);
                        self.lower_block(block)?;
                        if !self.current_block_terminated() {
                            self.builder
                                .build_unconditional_branch(skip_bb)
                                .map_err(b_err)?;
                        }
                        self.builder.position_at_end(skip_bb);
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn nearest_loop_scope_depth(&self) -> usize {
        for (i, frame) in self.scope_stack.iter().enumerate().rev() {
            if frame.is_loop_body {
                return i;
            }
        }
        0
    }
}
