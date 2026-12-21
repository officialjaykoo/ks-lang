use std::collections::HashMap;

use inkwell::context::Context;
use inkwell::values::{BasicValue, BasicValueEnum, FunctionValue, IntValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_sema::{AssignDrop, HirBlock, HirExpr, HirExprKind, HirPlace, HirPlaceKind, HirStmt, Ty};
use ks_syntax::AssignOp;

use crate::CodegenError;

use super::bounds::{
    collect_block_invalidations, collect_expr_invalidations, collect_nest_version_plan,
    count_block_nodes, IndexExpr, Invalidations, NestVersionPlan, MAX_VERSION_BODY_NODES,
};
use super::drop::CleanupItem;
use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn lower_stmt(&mut self, stmt: &'a HirStmt) -> Result<(), CodegenError> {
        match stmt {
            HirStmt::Let { local_id, value } => {
                self.set_debug_loc(value.span);
                let ptr = self.locals[*local_id];
                self.lower_expr_into(value, ptr)?;
                self.declare_debug_local(*local_id, value.span);
                self.bounds_env.record_let_binding(*local_id, value, self.hir);
                if self.drop_flags[*local_id].is_some() {
                    self.set_drop_flag(*local_id, true)?;
                    if let Some(frame) = self.scope_stack.last_mut() {
                        frame.cleanups.push(CleanupItem::DropLocal(*local_id));
                    }
                }
            }
            HirStmt::BindBorrow { local_id, place } => {
                self.set_debug_loc(place.span);
                let ptr = self.lower_place_ptr(place)?;
                self.builder
                    .build_store(self.locals[*local_id], ptr)
                    .map_err(b_err)?;
                self.declare_debug_local(*local_id, place.span);
                self.bounds_env.invalidate_local(*local_id);
            }
            HirStmt::Assign { target, op, value, drop_old } => {
                self.set_debug_loc(value.span);
                self.lower_assign(target, *op, value, drop_old)?;
            }
            HirStmt::For {
                var_local,
                start,
                end,
                body,
            } => {
                self.set_debug_loc(start.span);
                self.declare_debug_local(*var_local, start.span);
                self.lower_for(*var_local, start, end, body)?;
            }
            HirStmt::While { cond, body } => {
                self.set_debug_loc(cond.span);
                self.lower_while(cond, body)?;
            }
            HirStmt::Loop { body } => self.lower_loop(body)?,
            HirStmt::Defer(b) => {
                if let Some(frame) = self.scope_stack.last_mut() {
                    frame.cleanups.push(CleanupItem::Defer(b));
                }
            }
            HirStmt::ErrDefer(b) => {
                if let Some(frame) = self.scope_stack.last_mut() {
                    frame.cleanups.push(CleanupItem::ErrDefer(b));
                }
            }
            HirStmt::Expr(e) => {
                self.set_debug_loc(e.span);
                let val = self.lower_expr(e)?;
                if !self.current_block_terminated()
                    && !matches!(e.kind, HirExprKind::Place(_))
                    && self.hir.ty_needs_drop(&e.ty)
                    && let Some(v) = val
                {
                    let tmp = self.build_entry_alloca_for_ty(&e.ty, "discard.tmp")?;
                    self.builder.build_store(tmp, v).map_err(b_err)?;
                    self.emit_drop_in_place(tmp, &e.ty)?;
                }
            }
        }
        Ok(())
    }

    fn lower_assign(
        &mut self,
        target: &'a HirPlace,
        op: AssignOp,
        value: &'a HirExpr,
        drop_old: &'a AssignDrop,
    ) -> Result<(), CodegenError> {
        if op == AssignOp::Assign {
            let rhs = self.lower_expr(value)?.unwrap();
            if let HirPlaceKind::Local(id) = target.kind {
                if self.drop_flags[id].is_some() {
                    match drop_old {
                        AssignDrop::Full => self.emit_drop_local_if_live(id)?,
                        AssignDrop::Skip => {}
                        AssignDrop::Partial(moved_paths) => {
                            self.emit_drop_local_excluding_if_live(id, moved_paths)?;
                        }
                    }
                }
                let ptr = self.locals[id];
                self.builder.build_store(ptr, rhs).map_err(b_err)?;
                self.set_drop_flag(id, true)?;
                self.bounds_env.invalidate_local(id);
                return Ok(());
            }
            // Whole-element scatter for `@soa` `List[T]` assignment (`ps[i] = val`).
            if let HirPlaceKind::Index {
                base: list_place,
                index,
            } = &target.kind
                && let Ty::Struct(list_sid) = list_place.ty
                && let Some(elem_sid) = self.hir.structs[list_sid].soa_elem
            {
                let (list_ptr, idx_val) =
                    self.lower_soa_list_checked_idx(list_place, index, list_sid, elem_sid)?;
                let sv = rhs.into_struct_value();
                let elem_fields = &self.hir.structs[elem_sid].fields;
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    let fptr =
                        self.lower_soa_field_ptr(list_ptr, idx_val, list_sid, elem_sid, fi)?;
                    if self.hir.ty_needs_drop(fty) {
                        self.emit_drop_in_place(fptr, fty)?;
                    }
                    let llvm_fi = self.struct_field_indices[elem_sid][fi];
                    let fv = self
                        .builder
                        .build_extract_value(sv, llvm_fi, "soa.ext")
                        .map_err(b_err)?;
                    let st = self.builder.build_store(fptr, fv).map_err(b_err)?;
                    if let HirPlaceKind::Local(lid) = list_place.kind
                        && let Some(&(scope_md, noalias_md)) =
                            self.list_param_alias_md.get(&super::AliasRoot::ParamSoaField(lid, fi))
                    {
                        let _ = st.set_metadata(scope_md, self.alias_scope_md_kind);
                        let _ = st.set_metadata(noalias_md, self.noalias_md_kind);
                    }
                }
                return Ok(());
            }
            let ptr = self.lower_place_ptr(target)?;
            if self.hir.ty_needs_drop(&target.ty) {
                match drop_old {
                    AssignDrop::Full => self.emit_drop_in_place(ptr, &target.ty)?,
                    AssignDrop::Skip => {}
                    AssignDrop::Partial(moved_paths) => {
                        let refs: Vec<&[usize]> =
                            moved_paths.iter().map(|p| p.as_slice()).collect();
                        self.emit_drop_in_place_excluding(ptr, &target.ty, &refs)?;
                    }
                }
            }
            let st = self.builder.build_store(ptr, rhs).map_err(b_err)?;
            self.attach_place_alias_md(st, target);
            self.bounds_env.invalidate_place_mutation(target);
            return Ok(());
        }
        let ptr = self.lower_place_ptr(target)?;
        let rhs = self.lower_expr(value)?.unwrap();
        let lty = self.lower_ty(&target.ty);
        let cur = self.builder.build_load(lty, ptr, "cur").map_err(b_err)?;
        if let Some(iv) = cur.as_instruction_value() {
            self.attach_place_alias_md(iv, target);
        }
        let next: BasicValueEnum<'ctx> = if target.ty.is_float() {
            let l = cur.into_float_value();
            let r = rhs.into_float_value();
            let fv = match op {
                AssignOp::AddAssign => self.builder.build_float_add(l, r, "fadd"),
                AssignOp::SubAssign => self.builder.build_float_sub(l, r, "fsub"),
                AssignOp::MulAssign => self.builder.build_float_mul(l, r, "fmul"),
                AssignOp::DivAssign => self.builder.build_float_div(l, r, "fdiv"),
                AssignOp::RemAssign => self.builder.build_float_rem(l, r, "frem"),
                _ => unreachable!(),
            }
            .map_err(b_err)?;
            self.apply_relaxed_fmf(fv);
            fv.into()
        } else if target.ty.is_int() {
            let l = cur.into_int_value();
            let r = rhs.into_int_value();
            match op {
                AssignOp::AddAssign => self.builder.build_int_add(l, r, "add"),
                AssignOp::SubAssign => self.builder.build_int_sub(l, r, "sub"),
                AssignOp::MulAssign => self.builder.build_int_mul(l, r, "mul"),
                AssignOp::DivAssign => {
                    if target.ty.is_unsigned_int() {
                        self.builder.build_int_unsigned_div(l, r, "udiv")
                    } else {
                        self.builder.build_int_signed_div(l, r, "sdiv")
                    }
                }
                AssignOp::RemAssign => {
                    if target.ty.is_unsigned_int() {
                        self.builder.build_int_unsigned_rem(l, r, "urem")
                    } else {
                        self.builder.build_int_signed_rem(l, r, "srem")
                    }
                }
                AssignOp::BitAndAssign => self.builder.build_and(l, r, "band"),
                AssignOp::BitOrAssign => self.builder.build_or(l, r, "bor"),
                AssignOp::BitXorAssign => self.builder.build_xor(l, r, "bxor"),
                AssignOp::ShlAssign => {
                    let shamt = self.lower_shift_amount(l, r, &target.ty, &value.ty)?;
                    self.builder.build_left_shift(l, shamt, "shl")
                }
                AssignOp::ShrAssign => {
                    let shamt = self.lower_shift_amount(l, r, &target.ty, &value.ty)?;
                    self.builder
                        .build_right_shift(l, shamt, !target.ty.is_unsigned_int(), "shr")
                }
                AssignOp::Assign => unreachable!(),
            }
            .map_err(b_err)?
            .into()
        } else if target.ty == Ty::Bool {
            let l = cur.into_int_value();
            let r = rhs.into_int_value();
            match op {
                AssignOp::BitAndAssign => self.builder.build_and(l, r, "band"),
                AssignOp::BitOrAssign => self.builder.build_or(l, r, "bor"),
                AssignOp::BitXorAssign => self.builder.build_xor(l, r, "bxor"),
                _ => unreachable!(),
            }
            .map_err(b_err)?
            .into()
        } else {
            unreachable!()
        };
        let st = self.builder.build_store(ptr, next).map_err(b_err)?;
        self.attach_place_alias_md(st, target);
        self.bounds_env.invalidate_place_mutation(target);
        Ok(())
    }

    fn load_container_len(
        &mut self,
        base_place: &'a HirPlace,
    ) -> Result<IntValue<'ctx>, CodegenError> {
        let base_ptr = self.lower_place_ptr(base_place)?;
        match &base_place.ty {
            Ty::Slice(_) | Ty::SliceMut(_) => {
                let fat_ty = self.fat_ptr_type();
                let fat = self
                    .builder
                    .build_load(fat_ty, base_ptr, "lv.fat")
                    .map_err(b_err)?
                    .into_struct_value();
                Ok(self
                    .builder
                    .build_extract_value(fat, 1, "lv.len")
                    .map_err(b_err)?
                    .into_int_value())
            }
            Ty::Struct(sid) if self.hir.structs[*sid].name.starts_with("List__") => {
                let list_ty = self.struct_types[*sid];
                let i64_t = self.ctx.i64_type();
                let len_field = self
                    .builder
                    .build_struct_gep(list_ty, base_ptr, 1, "lv.l.ptr")
                    .map_err(b_err)?;
                let len_val = self
                    .builder
                    .build_load(i64_t, len_field, "lv.len")
                    .map_err(b_err)?;
                if let Some(all_md) = self.all_list_elem_scopes_md
                    && let Some(iv) = len_val.as_instruction_value()
                {
                    let _ = iv.set_metadata(all_md, self.noalias_md_kind);
                }
                Ok(len_val.into_int_value())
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
                let len_val = self
                    .builder
                    .build_load(i64_t, len_field, "lv.soa.len")
                    .map_err(b_err)?;
                if let Some(all_md) = self.all_list_elem_scopes_md
                    && let Some(iv) = len_val.as_instruction_value()
                {
                    let _ = iv.set_metadata(all_md, self.noalias_md_kind);
                }
                Ok(len_val.into_int_value())
            }
            _ => unreachable!("non-container type in versioned loop guard"),
        }
    }

    pub(super) fn get_or_declare_u64_ovf_intrinsic(&self, name: &str) -> FunctionValue<'ctx> {
        if let Some(f) = self.module.get_function(name) {
            return f;
        }
        let i64_t = self.ctx.i64_type();
        let i1_t = self.ctx.bool_type();
        let ret_ty = self.ctx.struct_type(&[i64_t.into(), i1_t.into()], false);
        self.module
            .add_function(name, ret_ty.fn_type(&[i64_t.into(), i64_t.into()], false), None)
    }

    fn build_u64_ovf_op(
        &mut self,
        intrinsic: &str,
        lhs: IntValue<'ctx>,
        rhs: IntValue<'ctx>,
        tag: &str,
    ) -> Result<(IntValue<'ctx>, IntValue<'ctx>), CodegenError> {
        let f = self.get_or_declare_u64_ovf_intrinsic(intrinsic);
        let call = self
            .builder
            .build_call(f, &[lhs.into(), rhs.into()], tag)
            .map_err(b_err)?;
        let sv = call
            .try_as_basic_value()
            .basic()
            .expect("overflow intrinsic returns { i64, i1 }")
            .into_struct_value();
        let val = self
            .builder
            .build_extract_value(sv, 0, "lv.val")
            .map_err(b_err)?
            .into_int_value();
        let ovf = self
            .builder
            .build_extract_value(sv, 1, "lv.ovf")
            .map_err(b_err)?
            .into_int_value();
        Ok((val, ovf))
    }

    fn combine_opt_or(
        &mut self,
        a: Option<IntValue<'ctx>>,
        b: Option<IntValue<'ctx>>,
        name: &str,
    ) -> Result<Option<IntValue<'ctx>>, CodegenError> {
        match (a, b) {
            (None, x) | (x, None) => Ok(x),
            (Some(x), Some(y)) => Ok(Some(
                self.builder.build_or(x, y, name).map_err(b_err)?,
            )),
        }
    }

    fn load_usize_local(&mut self, local_id: usize) -> Result<IntValue<'ctx>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let ptr = if self.borrow_ptr_locals[local_id] {
            let ptr_t = self.ctx.ptr_type(AddressSpace::default());
            self.builder
                .build_load(ptr_t, self.locals[local_id], "lv.loc.bp")
                .map_err(b_err)?
                .into_pointer_value()
        } else {
            self.locals[local_id]
        };
        Ok(self
            .builder
            .build_load(i64_t, ptr, "lv.loc")
            .map_err(b_err)?
            .into_int_value())
    }

    /// Evaluates a monotone `IndexExpr` at the maximum values of all enclosing loop variables
    /// using overflow-checked unsigned arithmetic (`llvm.uadd`/`umul.with.overflow.i64`).
    /// Returns `(max_val, Some(ovf_i1))` where `ovf_i1 == true` if any operation overflowed.
    fn eval_index_expr_max(
        &mut self,
        expr: &IndexExpr,
        loop_max_vals: &HashMap<usize, IntValue<'ctx>>,
    ) -> Result<(IntValue<'ctx>, Option<IntValue<'ctx>>), CodegenError> {
        let i64_t = self.ctx.i64_type();
        match expr {
            IndexExpr::Const(c) => Ok((i64_t.const_int(*c, false), None)),
            IndexExpr::InvariantLocal(id) => Ok((self.load_usize_local(*id)?, None)),
            IndexExpr::LoopVar(v) => Ok((loop_max_vals[v], None)),
            IndexExpr::Add(l, r) => {
                let (lv, lovf) = self.eval_index_expr_max(l, loop_max_vals)?;
                let (rv, rovf) = self.eval_index_expr_max(r, loop_max_vals)?;
                let (val, op_ovf) =
                    self.build_u64_ovf_op("llvm.uadd.with.overflow.i64", lv, rv, "lv.uadd")?;
                let ovf = self.combine_opt_or(lovf, rovf, "lv.ovf")?;
                let ovf = self.combine_opt_or(ovf, Some(op_ovf), "lv.ovf")?;
                Ok((val, ovf))
            }
            IndexExpr::Mul(l, r) => {
                let (lv, lovf) = self.eval_index_expr_max(l, loop_max_vals)?;
                let (rv, rovf) = self.eval_index_expr_max(r, loop_max_vals)?;
                let (val, op_ovf) =
                    self.build_u64_ovf_op("llvm.umul.with.overflow.i64", lv, rv, "lv.umul")?;
                let ovf = self.combine_opt_or(lovf, rovf, "lv.ovf")?;
                let ovf = self.combine_opt_or(ovf, Some(op_ovf), "lv.ovf")?;
                Ok((val, ovf))
            }
        }
    }

    /// Emits a single overflow-safe pre-nest guard proving that every guarded index expression
    /// in `plan` stays strictly below its container's length across all iterations of the nest.
    fn build_nest_versioned_guard(
        &mut self,
        plan: &NestVersionPlan<'a>,
        root_end: IntValue<'ctx>,
    ) -> Result<IntValue<'ctx>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let one = i64_t.const_int(1, false);

        // Compute `v_max = end_v - 1` for the root loop and every referenced inner loop.
        // If any `end_v == 0` or any upper-bound expression overflows, `any_ovf` becomes true
        // and the guard falls back to the checked `for.slow` nest.
        let (root_max, root_sub_ovf) =
            self.build_u64_ovf_op("llvm.usub.with.overflow.i64", root_end, one, "lv.rmax")?;
        let mut any_ovf = Some(root_sub_ovf);
        let mut loop_max_vals = HashMap::new();
        loop_max_vals.insert(plan.root_var, root_max);

        for lb in &plan.inner_loops {
            let (end_val, end_ovf) = self.eval_index_expr_max(&lb.end_expr, &loop_max_vals)?;
            let (max_val, sub_ovf) =
                self.build_u64_ovf_op("llvm.usub.with.overflow.i64", end_val, one, "lv.imax")?;
            any_ovf = self.combine_opt_or(any_ovf, end_ovf, "lv.ovf")?;
            any_ovf = self.combine_opt_or(any_ovf, Some(sub_ovf), "lv.ovf")?;
            loop_max_vals.insert(lb.var_local, max_val);
        }

        let mut guard = self
            .builder
            .build_not(any_ovf.unwrap(), "lv.no_ovf")
            .map_err(b_err)?;

        for vg in &plan.guards {
            let (max_idx, idx_ovf) = self.eval_index_expr_max(&vg.max_index, &loop_max_vals)?;
            let base_len = self.load_container_len(vg.base_place)?;
            let in_bounds = self
                .builder
                .build_int_compare(IntPredicate::ULT, max_idx, base_len, "lv.ult")
                .map_err(b_err)?;
            let access_ok = if let Some(ovf) = idx_ovf {
                let no_idx_ovf = self.builder.build_not(ovf, "lv.novf").map_err(b_err)?;
                self.builder
                    .build_and(in_bounds, no_idx_ovf, "lv.aok")
                    .map_err(b_err)?
            } else {
                in_bounds
            };
            guard = self
                .builder
                .build_and(guard, access_ok, "lv.guard")
                .map_err(b_err)?;
        }
        Ok(guard)
    }

    fn lower_for(
        &mut self,
        var_local: usize,
        start: &'a HirExpr,
        end: &'a HirExpr,
        body: &'a HirBlock,
    ) -> Result<(), CodegenError> {
        let s_val = self.lower_expr(start)?.unwrap().into_int_value();
        let e_val = self.lower_expr(end)?.unwrap().into_int_value();
        let const_end = match &end.kind {
            HirExprKind::UsizeLit(n) => Some(*n),
            HirExprKind::IntLit(n) if *n >= 0 => Some(*n as u64),
            _ => None,
        };
        let start_nonneg =
            start.ty == Ty::Usize || matches!(start.kind, HirExprKind::IntLit(n) if n >= 0);
        let body_inv = collect_block_invalidations(body);
        let pre_env = self.bounds_env.clone();
        self.bounds_env.apply_invalidations(&body_inv);
        self.bounds_env
            .record_for_bound(var_local, start, end, &body_inv, self.hir);

        // RyuJIT-style outermost-nest loop cloning: root versioning at outermost counted `usize`
        // `for` loops (`usize_for_depth == 0`), hoisting all inner-nest bounds guards once above
        // the nest instead of duplicating inner loops inside outer `for` loops.
        let nest_plan = if start.ty == Ty::Usize
            && self.usize_for_depth == 0
            && count_block_nodes(body) <= MAX_VERSION_BODY_NODES
        {
            collect_nest_version_plan(body, var_local, &self.bounds_env, &body_inv, self.hir)
        } else {
            None
        };

        if start.ty == Ty::Usize {
            self.usize_for_depth += 1;
        }
        let res = match nest_plan {
            None => self.lower_for_values(
                var_local,
                s_val,
                e_val,
                &start.ty,
                const_end,
                start_nonneg,
                body,
            ),
            Some(plan) => (|| -> Result<(), CodegenError> {
                let guard_ok = self.build_nest_versioned_guard(&plan, e_val)?;
                let fn_val = self.current_fn();
                let fast_bb = self.ctx.append_basic_block(fn_val, "for.fast");
                let slow_bb = self.ctx.append_basic_block(fn_val, "for.slow");
                let merge_bb = self.ctx.append_basic_block(fn_val, "for.ver.exit");
                self.builder
                    .build_conditional_branch(guard_ok, fast_bb, slow_bb)
                    .map_err(b_err)?;

                let loop_base_env = self.bounds_env.clone();

                // Fast path: all guarded accesses across the entire nest drop bounds checks.
                self.builder.position_at_end(fast_bb);
                self.bounds_env = loop_base_env.clone();
                for vg in &plan.guards {
                    for (ckey, expr_ptr) in &vg.covered_exprs {
                        self.bounds_env.add_versioned_expr(ckey.clone(), *expr_ptr);
                    }
                }
                self.lower_for_values(
                    var_local,
                    s_val,
                    e_val,
                    &start.ty,
                    const_end,
                    start_nonneg,
                    body,
                )?;
                if !self.current_block_terminated() {
                    self.builder
                        .build_unconditional_branch(merge_bb)
                        .map_err(b_err)?;
                }

                // Slow path: original checked nest preserves exact trap point on guard failure.
                self.builder.position_at_end(slow_bb);
                self.bounds_env = loop_base_env;
                self.lower_for_values(
                    var_local,
                    s_val,
                    e_val,
                    &start.ty,
                    const_end,
                    start_nonneg,
                    body,
                )?;
                if !self.current_block_terminated() {
                    self.builder
                        .build_unconditional_branch(merge_bb)
                        .map_err(b_err)?;
                }

                self.builder.position_at_end(merge_bb);
                Ok(())
            })(),
        };
        if start.ty == Ty::Usize {
            self.usize_for_depth -= 1;
        }

        self.bounds_env = pre_env;
        self.bounds_env.apply_invalidations(&body_inv);
        self.bounds_env.invalidate_local(var_local);
        res
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_for_values(
        &mut self,
        var_local: usize,
        s_val: inkwell::values::IntValue<'ctx>,
        e_val: inkwell::values::IntValue<'ctx>,
        loop_ty: &Ty,
        const_end: Option<u64>,
        start_nonneg: bool,
        body: &'a HirBlock,
    ) -> Result<(), CodegenError> {
        let var_ptr = self.locals[var_local];
        self.builder.build_store(var_ptr, s_val).map_err(b_err)?;

        let fn_val = self.current_fn();
        let header = self.ctx.append_basic_block(fn_val, "for.hdr");
        let body_bb = self.ctx.append_basic_block(fn_val, "for.body");
        let latch = self.ctx.append_basic_block(fn_val, "for.latch");
        let exit = self.ctx.append_basic_block(fn_val, "for.exit");

        self.builder
            .build_unconditional_branch(header)
            .map_err(b_err)?;

        self.builder.position_at_end(header);
        let loop_int_t = self.lower_ty(loop_ty).into_int_type();
        let cur = self
            .builder
            .build_load(loop_int_t, var_ptr, "i")
            .map_err(b_err)?
            .into_int_value();
        let pred = if loop_ty.is_unsigned_int() {
            IntPredicate::ULT
        } else {
            IntPredicate::SLT
        };
        let cond = self
            .builder
            .build_int_compare(pred, cur, e_val, "for.cond")
            .map_err(b_err)?;
        self.builder
            .build_conditional_branch(cond, body_bb, exit)
            .map_err(b_err)?;

        self.builder.position_at_end(body_bb);
        self.loop_stack.push((latch, exit));
        self.lower_loop_block(body)?;
        self.loop_stack.pop();
        if !self.current_block_terminated() {
            self.builder
                .build_unconditional_branch(latch)
                .map_err(b_err)?;
        }

        self.builder.position_at_end(latch);
        let cur2 = self
            .builder
            .build_load(loop_int_t, var_ptr, "i.cur")
            .map_err(b_err)?
            .into_int_value();
        let one = loop_int_t.const_int(1, false);
        let next = if loop_ty.is_unsigned_int() {
            self.builder.build_int_nuw_add(cur2, one, "i.next")
        } else {
            self.builder.build_int_nsw_add(cur2, one, "i.next")
        }
        .map_err(b_err)?;
        self.builder.build_store(var_ptr, next).map_err(b_err)?;
        let back_br = self
            .builder
            .build_unconditional_branch(header)
            .map_err(b_err)?;
        // General full-unroll hint for small comptime-bounded leaf loops (trip count <= 16).
        const FULL_UNROLL_LIMIT: u64 = 16;
        if start_nonneg
            && !block_contains_loop(body)
            && let Some(bound) = const_end
            && bound <= FULL_UNROLL_LIMIT
        {
            unsafe { attach_unroll_full(self.ctx, back_br) };
        }

        self.builder.position_at_end(exit);
        Ok(())
    }

    fn lower_while(&mut self, cond: &'a HirExpr, body: &'a HirBlock) -> Result<(), CodegenError> {
        let mut loop_inv = collect_block_invalidations(body);
        collect_expr_invalidations(cond, &mut loop_inv);
        let pre_env = self.bounds_env.clone();
        self.bounds_env.apply_invalidations(&loop_inv);

        let fn_val = self.current_fn();
        let header = self.ctx.append_basic_block(fn_val, "while.hdr");
        let body_bb = self.ctx.append_basic_block(fn_val, "while.body");
        let exit = self.ctx.append_basic_block(fn_val, "while.exit");

        self.builder
            .build_unconditional_branch(header)
            .map_err(b_err)?;
        self.builder.position_at_end(header);
        let cond_depth = self.scope_stack.len();
        self.scope_stack.push(super::drop::ScopeFrame {
            is_loop_body: false,
            cleanups: Vec::new(),
        });
        let c = self.lower_expr(cond)?.unwrap().into_int_value();
        if !self.current_block_terminated() {
            self.emit_cleanups_from(cond_depth, None, &[])?;
        }
        self.scope_stack.pop();
        if !self.current_block_terminated() {
            self.builder
                .build_conditional_branch(c, body_bb, exit)
                .map_err(b_err)?;
        }

        self.builder.position_at_end(body_bb);
        // Condition holds at loop-body entry; sequential statements invalidate mutated locals/containers.
        self.bounds_env.apply_cond_facts(cond, true, self.hir);
        self.loop_stack.push((header, exit));
        self.lower_loop_block(body)?;
        self.loop_stack.pop();
        if !self.current_block_terminated() {
            self.builder
                .build_unconditional_branch(header)
                .map_err(b_err)?;
        }

        self.bounds_env = pre_env;
        self.bounds_env.apply_invalidations(&loop_inv);
        self.builder.position_at_end(exit);
        Ok(())
    }

    fn lower_loop(&mut self, body: &'a HirBlock) -> Result<(), CodegenError> {
        let body_inv = collect_block_invalidations(body);
        let pre_env = self.bounds_env.clone();
        self.bounds_env.apply_invalidations(&body_inv);

        let fn_val = self.current_fn();
        let body_bb = self.ctx.append_basic_block(fn_val, "loop.body");
        let exit = self.ctx.append_basic_block(fn_val, "loop.exit");

        self.builder
            .build_unconditional_branch(body_bb)
            .map_err(b_err)?;
        self.builder.position_at_end(body_bb);
        self.loop_stack.push((body_bb, exit));
        self.lower_loop_block(body)?;
        self.loop_stack.pop();
        if !self.current_block_terminated() {
            self.builder
                .build_unconditional_branch(body_bb)
                .map_err(b_err)?;
        }

        self.bounds_env = pre_env;
        self.bounds_env.apply_invalidations(&body_inv);
        self.builder.position_at_end(exit);
        Ok(())
    }

    pub(super) fn lower_if(
        &mut self,
        expr_ty: &Ty,
        cond: &'a HirExpr,
        then_block: &'a HirBlock,
        else_branch: Option<&'a HirExpr>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let c = self.lower_expr(cond)?.unwrap().into_int_value();
        let pre_env = self.bounds_env.clone();
        let mut cond_inv = Invalidations::default();
        collect_expr_invalidations(cond, &mut cond_inv);
        let then_inv = collect_block_invalidations(then_block);
        let mut else_inv = Invalidations::default();
        if let Some(eb) = else_branch {
            collect_expr_invalidations(eb, &mut else_inv);
        }

        let fn_val = self.current_fn();
        let then_bb = self.ctx.append_basic_block(fn_val, "if.then");
        let else_bb = self.ctx.append_basic_block(fn_val, "if.else");
        let merge_bb = self.ctx.append_basic_block(fn_val, "if.merge");

        let result_slot = if *expr_ty != Ty::Unit {
            Some(self.build_entry_alloca_for_ty(expr_ty, "if.res")?)
        } else {
            None
        };

        let then_cold = super::block_has_cold_path(then_block);
        let else_cold = else_branch.is_some_and(super::expr_has_cold_path);
        let br = self
            .builder
            .build_conditional_branch(c, then_bb, else_bb)
            .map_err(b_err)?;
        if then_cold && !else_cold {
            self.attach_branch_weights(br, 1, 2000);
        } else if else_cold && !then_cold {
            self.attach_branch_weights(br, 2000, 1);
        }

        self.builder.position_at_end(then_bb);
        self.bounds_env = pre_env.clone();
        self.bounds_env.apply_cond_facts(cond, true, self.hir);
        let tv = self.lower_block(then_block)?;
        let scalarize_if_res =
            expr_ty.is_aggregate() && !super::types::ty_uses_sret(expr_ty, self.hir);
        let then_terminated = self.current_block_terminated();
        if !then_terminated {
            if let (Some(slot), Some(v)) = (result_slot, tv) {
                if scalarize_if_res {
                    self.store_scalarized(v, slot)?;
                } else {
                    self.builder.build_store(slot, v).map_err(b_err)?;
                }
            }
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(b_err)?;
        }

        self.builder.position_at_end(else_bb);
        self.bounds_env = pre_env.clone();
        self.bounds_env.apply_cond_facts(cond, false, self.hir);
        let else_terminated = if let Some(eb) = else_branch {
            let ev = self.lower_expr(eb)?;
            let term = self.current_block_terminated();
            if !term {
                if let (Some(slot), Some(v)) = (result_slot, ev) {
                    if scalarize_if_res {
                        self.store_scalarized(v, slot)?;
                    } else {
                        self.builder.build_store(slot, v).map_err(b_err)?;
                    }
                }
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(b_err)?;
            }
            term
        } else {
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(b_err)?;
            false
        };

        // At merge point: keep pre-if facts untouched by non-terminated branches;
        // if one branch always terminates (e.g. early `return`/`break`), propagate the
        // surviving branch's condition facts.
        self.bounds_env = pre_env;
        if !then_terminated {
            self.bounds_env.apply_invalidations(&then_inv);
        }
        if !else_terminated {
            self.bounds_env.apply_invalidations(&else_inv);
        }
        if then_terminated && !else_terminated {
            let mut post_cond_env = self.bounds_env.clone();
            post_cond_env.apply_cond_facts(cond, false, self.hir);
            post_cond_env.apply_invalidations(&else_inv);
            self.bounds_env = post_cond_env;
        } else if else_terminated && !then_terminated {
            let mut post_cond_env = self.bounds_env.clone();
            post_cond_env.apply_cond_facts(cond, true, self.hir);
            post_cond_env.apply_invalidations(&then_inv);
            self.bounds_env = post_cond_env;
        }
        let _ = cond_inv;

        self.builder.position_at_end(merge_bb);
        if let Some(slot) = result_slot {
            let ty = self.lower_ty(expr_ty);
            let val = if scalarize_if_res {
                self.load_scalarized(ty, slot)?
            } else {
                self.builder.build_load(ty, slot, "if.val").map_err(b_err)?
            };
            Ok(Some(val))
        } else {
            Ok(None)
        }
    }
}

fn block_contains_loop(block: &HirBlock) -> bool {
    block.stmts.iter().any(|s| match s {
        HirStmt::For { .. } | HirStmt::While { .. } | HirStmt::Loop { .. } => true,
        HirStmt::Expr(e) => expr_contains_loop(e),
        _ => false,
    }) || block.tail.as_ref().is_some_and(|e| expr_contains_loop(e))
}

fn expr_contains_loop(expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_contains_loop(b),
        HirExprKind::If {
            then_block,
            else_branch,
            ..
        } => {
            block_contains_loop(then_block)
                || else_branch.as_ref().is_some_and(|e| expr_contains_loop(e))
        }
        _ => false,
    }
}

unsafe fn attach_unroll_full<'ctx>(
    ctx: &'ctx Context,
    br: inkwell::values::InstructionValue<'ctx>,
) {
    use inkwell::context::AsContextRef;
    use inkwell::values::AsValueRef;
    use llvm_sys::core::*;
    use llvm_sys::debuginfo::{LLVMMetadataReplaceAllUsesWith, LLVMTemporaryMDNode};

    unsafe {
        let ctx_ref = ctx.as_ctx_ref();
        let tag_str = b"llvm.loop.unroll.full";
        let tag_md = LLVMMDStringInContext2(ctx_ref, tag_str.as_ptr() as *const _, tag_str.len());
        let mut tag_ops = [tag_md];
        let unroll_node = LLVMMDNodeInContext2(ctx_ref, tag_ops.as_mut_ptr(), 1);

        let tmp = LLVMTemporaryMDNode(ctx_ref, std::ptr::null_mut(), 0);
        let mut loop_ops = [tmp, unroll_node];
        let loop_md = LLVMMDNodeInContext2(ctx_ref, loop_ops.as_mut_ptr(), 2);
        LLVMMetadataReplaceAllUsesWith(tmp, loop_md);

        let kind_name = b"llvm.loop";
        let kind_id = LLVMGetMDKindIDInContext(
            ctx_ref,
            kind_name.as_ptr() as *const _,
            kind_name.len() as u32,
        );
        let md_val = LLVMMetadataAsValue(ctx_ref, loop_md);
        LLVMSetMetadata(br.as_value_ref(), kind_id, md_val);
    }
}
