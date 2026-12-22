mod call;
mod place;
mod rvalue;
mod special;

use std::collections::HashMap;

use inkwell::basic_block::BasicBlock;
use inkwell::values::{FunctionValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::{MirBody, MirConst, Operand, StatementKind, TerminatorKind, RETURN_PLACE};
use ks_sema::{HirFn, Ty};
use ks_syntax::ParamConv;

use crate::CodegenError;

use super::{b_err, types, AliasRoot, BuiltinArgs, EvalArg, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Lowers a single verified `MirBody` (Chunk 1+2: scalars, control flow, direct/builtin calls,
    /// non-drop aggregates, `Match`, `Try`, `TryCast`, `Slice`, `BindBorrow`, `sret`/16B returns)
    /// into LLVM IR inside `fn_val`.
    pub(in crate::lower) fn lower_mir_fn(
        &mut self,
        hir_fn: &'a HirFn,
        mir: &MirBody,
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        self.lower_mir_fn_with_opts(hir_fn, mir, fn_val, None, false)
    }

    pub(in crate::lower) fn lower_mir_fn_with_opts(
        &mut self,
        hir_fn: &'a HirFn,
        mir: &MirBody,
        fn_val: FunctionValue<'ctx>,
        name_override: Option<&str>,
        indirect_vec: bool,
    ) -> Result<(), CodegenError> {
        self.code_fn = Some(hir_fn);
        self.code_at.set(hir_fn.span);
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
            || (indirect_vec && super::simd::is_simd_or_mask(&hir_fn.ret_ty));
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
                    relaxed,
                } => {
                    let prev = self.in_relaxed;
                    self.in_relaxed = *relaxed;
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
                    self.in_relaxed = prev;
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
                ks_sema::HirStmt::Loop { body, .. }
                | ks_sema::HirStmt::Defer(body)
                | ks_sema::HirStmt::ErrDefer(body) => {
                    if let Some(found) = walk_block(body, cur, target) {
                        return Some(found);
                    }
                }
                ks_sema::HirStmt::BindBorrow { .. } | ks_sema::HirStmt::Hold { .. } => {}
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
            MirConst::Aggregate { ty, .. } => ty,
            MirConst::Unit => &Ty::Unit,
            MirConst::FnItem(_) | MirConst::CFnPtr(_) => &Ty::Unit,
        },
    }
}