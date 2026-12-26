mod call;
mod place;
pub(super) mod poll;
pub(super) mod proofs;
mod rvalue;
mod special;

use std::collections::HashMap;

use inkwell::basic_block::BasicBlock;
use inkwell::values::{FunctionValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::passes::in_place;
use ks_mir::{MirBody, Operand, StatementKind, TerminatorKind, LocalId, Rvalue, RETURN_PLACE};
use ks_mir::{MirFn, Ty};
use ks_syntax::ParamConv;

use crate::CodegenError;

use super::stop::as_format;
use super::{b_err, types, BuiltinArgs, EvalArg, Lowerer};

/// How a function ends.
#[derive(Clone, Copy)]
enum Ending {
    /// It returns its result.
    Return { has_sret: bool, has_reg_agg_ret: bool },
    /// The result is in the frame: it returns that it is done.
    Poll,
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Lowers a single verified `MirBody` (Chunk 1+2: scalars, control flow, direct/builtin calls,
    /// non-drop aggregates, `Match`, `Try`, `TryCast`, `Slice`, `BindBorrow`, `sret`/16B returns)
    /// into LLVM IR inside `fn_val`.
    pub(in crate::lower) fn lower_mir_fn(
        &mut self,
        mir_fn: &'a MirFn,
        mir: &'a MirBody,
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        self.lower_mir_fn_with_opts(mir_fn, mir, fn_val, None, false)
    }

    pub(in crate::lower) fn lower_mir_fn_with_opts(
        &mut self,
        mir_fn: &'a MirFn,
        mir: &'a MirBody,
        fn_val: FunctionValue<'ctx>,
        name_override: Option<&str>,
        indirect_vec: bool,
    ) -> Result<(), CodegenError> {
        self.code_fn = Some(mir_fn);
        let layouts = self.layouts;
        self.in_place = in_place::find(self.mir, mir, &|ty| u64::from(types::ty_abi_size_align(ty, layouts).0));
        self.code_at.set(mir_fn.span);
        self.code_block.set(0);
        let entry = self.ctx.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);
        let llvm_name = if let Some(ov) = name_override {
            ov
        } else if let Some(ref exp) = mir_fn.export_name {
            exp.as_str()
        } else if mir_fn.name == "main" {
            "__ks_main"
        } else {
            mir_fn.name.as_str()
        };
        if let Some(ref mut dbg) = self.debug {
            let entry_loc = dbg.begin_function(self.ctx, mir_fn, llvm_name, fn_val);
            self.builder.set_current_debug_location(entry_loc);
        }

        self.in_relaxed = mir_fn.relaxed;
        self.populate_list_param_alias_md(mir, llvm_name);

        let has_sret = super::types::fn_uses_sret(mir_fn, self.layouts)
            || (indirect_vec && super::simd::is_simd_or_mask(&mir_fn.ret_ty));
        let has_reg_agg_ret =
            !has_sret && !mir_fn.is_c_abi && mir_fn.export_name.is_none() && mir_fn.ret_ty.is_aggregate();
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
                if !mir_fn.is_c_abi
                    && (matches!(decl.conv, Some(ParamConv::Inout))
                        || decl.ty.is_aggregate()
                        || (indirect_vec && super::simd::is_simd_or_mask(&decl.ty)))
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
            } else if self.in_place.places.contains_key(&LocalId(id)) {
                borrow_ptr_slots.push(false);
                mir_locals.push(ptr_t.const_null());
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

        for id in 0..mir_locals.len() {
            if let Some(place) = self.in_place.places.get(&LocalId(id as u32)).cloned() {
                mir_locals[id] = self.mir_place_ptr(&place, mir, &mir_locals, &borrow_ptr_slots, fn_val)?;
            }
        }

        if let Some(ref mut dbg) = self.debug {
            for (i, &pid) in mir.params.iter().enumerate() {
                let decl = &mir.locals[pid.0 as usize];
                let name = decl.name.as_deref().unwrap_or("arg");
                dbg.declare_param(
                    self.ctx,
                    self.layouts,
                    fn_val,
                    name,
                    (i + 1) as u32,
                    &decl.ty,
                    mir_fn.span,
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
                        self.layouts,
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

        let frame = proofs::Frame { mir, locals: &mir_locals, borrow_ptr_slots: &borrow_ptr_slots, fn_val };
        self.check_alias_facts(mir_fn, has_sret, frame)?;
        self.builder
            .build_unconditional_branch(mir_bbs[0])
            .map_err(b_err)?;
        let ending = Ending::Return { has_sret, has_reg_agg_ret };
        self.lower_blocks(mir, fn_val, &mir_locals, &borrow_ptr_slots, &mir_bbs, ending)?;

        if let Some(ref mut dbg) = self.debug {
            self.builder.unset_current_debug_location();
            dbg.end_function();
        }
        Ok(())
    }

    /// The code of all blocks, for locals that have their place.
    #[allow(clippy::too_many_arguments)]
    fn lower_blocks(
        &mut self,
        mir: &'a MirBody,
        fn_val: FunctionValue<'ctx>,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        mir_bbs: &[BasicBlock<'ctx>],
        ending: Ending,
    ) -> Result<(), CodegenError> {
        let mut reg_ret_bb: Option<BasicBlock<'ctx>> = None;
        // The claim reads a local that a wait may not have kept.
        let meetings = match ending {
            Ending::Return { .. } => ks_mir::passes::bounds::meeting_loops(mir),
            Ending::Poll => Vec::new(),
        };
        for (bi, bb_data) in mir.blocks.iter().enumerate() {
            self.builder.position_at_end(mir_bbs[bi]);
            self.code_block.set(bi);
            // This always holds. LLVM takes from it how often the loop runs at most, and it is gone
            // once the loop is unrolled.
            for m in meetings.iter().filter(|m| m.body.0 as usize == bi) {
                let low = self.load_mir_index_i64(m.low, mir, mir_locals)?;
                let rounds = self.ctx.i64_type().const_int(m.rounds, false);
                self.claiming(Some("too many rounds".into()), |l| l.emit_index_check(low, rounds, fn_val))?;
            }
            let frame = proofs::Frame { mir, locals: mir_locals, borrow_ptr_slots: borrow_ptr_slots, fn_val };
            self.check_known(bi, frame)?;

            for stmt in &bb_data.statements {
                self.set_debug_loc(stmt.span);
                match &stmt.kind {
                    StatementKind::Assign(dst, Rvalue::Use(Operand::Copy(src) | Operand::Move(src)))
                        if self.in_place.same(dst, src) => {}
                    StatementKind::Assign(dst, rv) => {
                        self.code_wraps.set(mir.wraps.contains(&dst.local));
                        if dst.projection.is_empty()
                            && borrow_ptr_slots[dst.local.0 as usize]
                            && matches!(dst.ty, Ty::Ptr(_))
                        {
                            let val = self.lower_mir_rvalue(
                                rv,
                                &dst.ty,
                                mir,
                                mir_locals,
                                borrow_ptr_slots,
                                fn_val,
                            )?;
                            self.builder
                                .build_store(mir_locals[dst.local.0 as usize], val)
                                .map_err(b_err)?;
                        } else {
                            let dst_ptr = self.mir_place_ptr(
                                dst,
                                mir,
                                mir_locals,
                                borrow_ptr_slots,
                                fn_val,
                            )?;
                            self.lower_mir_assign_into(
                                dst,
                                dst_ptr,
                                &dst.ty,
                                rv,
                                mir,
                                mir_locals,
                                borrow_ptr_slots,
                                fn_val,
                            )?;
                        }
                    }
                    StatementKind::BindBorrow { local, place } => {
                        let src_ptr =
                            self.mir_place_ptr(place, mir, mir_locals, borrow_ptr_slots, fn_val)?;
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
                        align,
                    } => {
                        let v = self
                            .lower_mir_operand(vec, mir, mir_locals, borrow_ptr_slots, fn_val)?
                            .into_vector_value();
                        let (buf_ptr, buf_len) = self.mir_simd_buf_from_place(
                            dst,
                            mir,
                            mir_locals,
                            borrow_ptr_slots,
                            fn_val,
                        )?;
                        let idx_v = self
                            .lower_mir_operand(idx, mir, mir_locals, borrow_ptr_slots, fn_val)?
                            .into_int_value();
                        if unchecked.is_none() || self.checks_proof(*unchecked) {
                            self.claiming(Self::in_bounds(*unchecked), |l| l.emit_simd_bounds_check(idx_v, buf_len, *len))?;
                            self.check_proofs(*unchecked, 1, frame)?;
                        }
                        let elem_ty = self.lower_ty(elem);
                        let ep = unsafe {
                            self.builder
                                .build_in_bounds_gep(elem_ty, buf_ptr, &[idx_v], "simd.step")
                                .map_err(b_err)?
                        };
                        let st = self.builder.build_store(ep, v).map_err(b_err)?;
                        let _ = st.set_alignment(*align);
                        self.attach_mir_elem_alias_md(st, dst, mir);
                    }
                    StatementKind::StorageLive(_)
                    | StatementKind::StorageDead(_)
                    | StatementKind::Nop => {}
                    StatementKind::SetDiscriminant { place, variant_idx } => {
                        let p =
                            self.mir_place_ptr(place, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        if let Ty::Enum(eid) = place.ty {
                            self.store_enum_variant(eid, *variant_idx, p)?;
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
            self.check_call(bi, frame)?;
            if self.lower_suspend_point(bi, mir, mir_locals, borrow_ptr_slots, mir_bbs, fn_val)? {
                continue;
            }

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
                        .lower_mir_operand(discr, mir, mir_locals, borrow_ptr_slots, fn_val)?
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
                            self.attach_branch_weights(br, &[1, 2000]);
                        } else if else_cold && !then_cold {
                            self.attach_branch_weights(br, &[2000, 1]);
                        }
                    } else {
                        let cases: Vec<_> = targets
                            .iter()
                            .map(|&(v, tid)| (make_const(v), mir_bbs[tid.0 as usize]))
                            .collect();
                        let switch = self
                            .builder
                            .build_switch(discr_val, ow_bb, &cases)
                            .map_err(b_err)?;
                        if !cold_targets.is_empty() {
                            let to = std::iter::once(otherwise).chain(targets.iter().map(|(_, t)| t));
                            let weights: Vec<u32> = to.map(|t| if cold_targets.contains(t) { 1 } else { 2000 }).collect();
                            self.attach_branch_weights(switch, &weights);
                        }
                    }
                }
                TerminatorKind::Call {
                    callee,
                    args,
                    destination,
                    target,
                    relaxed,
                } => {
                    let prev = self.in_relaxed;
                    self.in_relaxed = *relaxed;
                    self.lower_mir_call(
                        callee,
                        args,
                        destination.as_ref(),
                        *target,
                        mir,
                        mir_locals,
                        borrow_ptr_slots,
                        mir_bbs,
                        fn_val,
                    )?;
                    self.in_relaxed = prev;
                }
                TerminatorKind::Drop { place, target } => {
                    if self.mir.ty_needs_drop(&place.ty) {
                        let ptr = self.mir_place_ptr(
                            place,
                            mir,
                            mir_locals,
                            borrow_ptr_slots,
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
                    let Ending::Return { has_sret, has_reg_agg_ret } = ending else {
                        self.builder.build_return(Some(&self.ctx.bool_type().const_int(1, false))).map_err(b_err)?;
                        continue;
                    };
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
                TerminatorKind::Abort(reason) => {
                    self.emit_stop(&as_format(reason), &[])?;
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
        Ok(())
    }

    pub(in crate::lower) fn get_or_declare_u64_ovf_intrinsic(&self, name: &str) -> FunctionValue<'ctx> {
        if let Some(f) = self.module.get_function(name) {
            return f;
        }
        let i64_t = self.ctx.i64_type();
        let i1_t = self.ctx.bool_type();
        let ret_ty = self.ctx.struct_type(&[i64_t.into(), i1_t.into()], false);
        self.module
            .add_function(name, ret_ty.fn_type(&[i64_t.into(), i64_t.into()], false), None)
    }
}

fn mir_operand_ty(op: &Operand) -> &Ty {
    op.ty()
}
