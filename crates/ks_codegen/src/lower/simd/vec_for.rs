use std::collections::HashMap;

use inkwell::types::{BasicTypeEnum, VectorType};
use inkwell::values::{
    AsValueRef, BasicValue, BasicValueEnum, IntValue, PointerValue, VectorValue,
};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate};

use ks_sema::{
    Builtin, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirPlace, HirPlaceKind, HirStmt, Ty,
};
use ks_syntax::{AssignOp, BinOp, UnaryOp};

use crate::CodegenError;

use super::{b_err, Lowerer};

struct VecCtx<'ctx> {
    width: u32,
    iv_local: usize,
    iv_scalar_ptr: PointerValue<'ctx>,
    hir_locals: Vec<PointerValue<'ctx>>,
    hir_local_tys: Vec<Ty>,
    hir_borrows: Vec<bool>,
    vec_locals: HashMap<usize, (PointerValue<'ctx>, VectorType<'ctx>, Ty)>,
    /// Inner locals proven to be uniform scalar `i64` counters (stored in a single GPR instead of `<W x i64>`).
    scalar_locals: HashMap<usize, PointerValue<'ctx>>,
    cur_mask: Option<VectorValue<'ctx>>,
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Lowers the vectorized main loop of `vector for` (`start_v..vec_end`) and returns `vec_end`
    /// with the builder positioned at `vfor.tail` for the MIR scalar tail loop.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::lower) fn lower_vector_for_values(
        &mut self,
        var_local: usize,
        start_v: IntValue<'ctx>,
        end_v: IntValue<'ctx>,
        start_ty: &Ty,
        width: usize,
        body: &'a HirBlock,
        hir_locals: Vec<PointerValue<'ctx>>,
        hir_local_tys: Vec<Ty>,
        hir_borrows: Vec<bool>,
    ) -> Result<IntValue<'ctx>, CodegenError> {
        let w = width as u32;
        let i64_t = self.ctx.i64_type();

        // Compute `vec_end = start + ((end - start) & !(W - 1))` if `start < end` else `start`.
        let lt_pred = if start_ty.is_unsigned_int() {
            IntPredicate::ULT
        } else {
            IntPredicate::SLT
        };
        let has_iters = self
            .builder
            .build_int_compare(lt_pred, start_v, end_v, "vf.has")
            .map_err(b_err)?;
        let raw_len = self
            .builder
            .build_int_sub(end_v, start_v, "vf.len")
            .map_err(b_err)?;
        let len = self
            .builder
            .build_select(has_iters, raw_len, i64_t.const_zero(), "vf.clen")
            .map_err(b_err)?
            .into_int_value();
        let mask_const = i64_t.const_int(!(width as u64 - 1), false);
        let vec_len = self
            .builder
            .build_and(len, mask_const, "vf.vlen")
            .map_err(b_err)?;
        let vec_end = self
            .builder
            .build_int_add(start_v, vec_len, "vf.vend")
            .map_err(b_err)?;

        let iv_scalar_ptr = self.build_entry_alloca(i64_t.into(), "vf.iv")?;
        self.builder
            .build_store(iv_scalar_ptr, start_v)
            .map_err(b_err)?;

        let iv_vty = i64_t.vec_type(w);
        let iv_vec_ptr = self.build_entry_alloca(iv_vty.into(), "vf.iv.vec")?;
        let mut vctx = VecCtx {
            width: w,
            iv_local: var_local,
            iv_scalar_ptr,
            hir_locals,
            hir_local_tys,
            hir_borrows,
            vec_locals: HashMap::new(),
            scalar_locals: HashMap::new(),
            cur_mask: None,
        };
        vctx.vec_locals
            .insert(var_local, (iv_vec_ptr, iv_vty, start_ty.clone()));

        // Pre-allocate vector slots for all inner locals declared inside `body`.
        self.alloc_vec_locals_in_block(body, &mut vctx)?;
        // Promote uniform scalar `i64`/`usize` loop counters that are dead after their `while`
        // loop to scalar GPRs (saving 2 YMM registers on width-8 AVX2 and avoiding `<W x i64>` ops).
        self.promote_scalar_while_counters(body, &mut vctx)?;

        // Constant lane ramp <0, 1, ..., W-1>
        let ramp_vals: Vec<IntValue<'ctx>> = (0..w)
            .map(|k| i64_t.const_int(k as u64, false))
            .collect();
        let lane_ramp = VectorType::const_vector(&ramp_vals);

        let fn_val = self.current_fn();
        let hdr = self.ctx.append_basic_block(fn_val, "vfor.hdr");
        let body_bb = self.ctx.append_basic_block(fn_val, "vfor.body");
        let tail_bb = self.ctx.append_basic_block(fn_val, "vfor.tail");

        self.builder
            .build_unconditional_branch(hdr)
            .map_err(b_err)?;

        self.builder.position_at_end(hdr);
        let cur_iv = self
            .builder
            .build_load(i64_t, iv_scalar_ptr, "iv")
            .map_err(b_err)?
            .into_int_value();
        let cond = self
            .builder
            .build_int_compare(lt_pred, cur_iv, vec_end, "vf.cond")
            .map_err(b_err)?;
        self.builder
            .build_conditional_branch(cond, body_bb, tail_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(body_bb);
        let iv_splat = self.splat_basic(cur_iv.into(), w)?;
        let iv_vec = self
            .builder
            .build_int_add(iv_splat, lane_ramp, "iv.lanes")
            .map_err(b_err)?;
        self.builder.build_store(iv_vec_ptr, iv_vec).map_err(b_err)?;

        self.lower_vec_block(body, &mut vctx)?;

        if !self.current_block_terminated() {
            let next_iv = self
                .builder
                .build_int_add(cur_iv, i64_t.const_int(width as u64, false), "iv.next")
                .map_err(b_err)?;
            self.builder
                .build_store(iv_scalar_ptr, next_iv)
                .map_err(b_err)?;
            self.builder
                .build_unconditional_branch(hdr)
                .map_err(b_err)?;
        }

        // Position at `vfor.tail` and return `vec_end` for the MIR scalar tail loop.
        self.builder.position_at_end(tail_bb);
        Ok(vec_end)
    }

    /// Identifies top-level `var c = const; while ... { ... c += const }` locals that are
    /// dead after the `while` loop and promotes them to scalar `i64` GPRs.
    fn promote_scalar_while_counters(
        &mut self,
        block: &'a HirBlock,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<(), CodegenError> {
        let i64_t = self.ctx.i64_type();
        for (i, stmt) in block.stmts.iter().enumerate() {
            let HirStmt::Let { local_id, value } = stmt else {
                continue;
            };
            let ty = &vctx.hir_local_tys[*local_id];
            if !matches!(ty, Ty::I64 | Ty::Usize) {
                continue;
            }
            if !matches!(value.kind, HirExprKind::IntLit(_) | HirExprKind::UsizeLit(_)) {
                continue;
            }
            // Check if the next statement is a `While` and `local_id` is NOT read after it.
            let Some(HirStmt::While { body, .. }) = block.stmts.get(i + 1) else {
                continue;
            };
            let mut read_after = Vec::new();
            Self::collect_read_locals_stmts(
                &block.stmts[(i + 2)..],
                block.tail.as_deref(),
                &mut read_after,
            );
            if read_after.contains(local_id) {
                continue;
            }
            // Verify `local_id` is only modified at top level of `body` by a uniform `+= const`
            // and not modified inside any nested control flow.
            let mut ok = true;
            for bs in &body.stmts {
                match bs {
                    HirStmt::Assign {
                        target:
                            HirPlace {
                                kind: HirPlaceKind::Local(id),
                                ..
                            },
                        op,
                        value: rhs,
                        ..
                    } if *id == *local_id => {
                        if *op != AssignOp::AddAssign
                            || !matches!(rhs.kind, HirExprKind::IntLit(_) | HirExprKind::UsizeLit(_))
                        {
                            ok = false;
                        }
                    }
                    HirStmt::Assign { value: rhs, .. } | HirStmt::Let { value: rhs, .. } => {
                        let mut nested_mod = Vec::new();
                        Self::collect_modified_vec_locals_expr(rhs, vctx, &mut nested_mod);
                        if nested_mod.contains(local_id) {
                            ok = false;
                        }
                    }
                    HirStmt::For { body: b, .. } => {
                        let mut nested_mod = Vec::new();
                        Self::collect_modified_vec_locals_block(b, vctx, &mut nested_mod);
                        if nested_mod.contains(local_id) {
                            ok = false;
                        }
                    }
                    HirStmt::While { cond, body: b } => {
                        let mut nested_mod = Vec::new();
                        Self::collect_modified_vec_locals_expr(cond, vctx, &mut nested_mod);
                        Self::collect_modified_vec_locals_block(b, vctx, &mut nested_mod);
                        if nested_mod.contains(local_id) {
                            ok = false;
                        }
                    }
                    HirStmt::Expr(e) => {
                        let mut nested_mod = Vec::new();
                        Self::collect_modified_vec_locals_expr(e, vctx, &mut nested_mod);
                        if nested_mod.contains(local_id) {
                            ok = false;
                        }
                    }
                    _ => {}
                }
            }
            if ok {
                let ptr = self.build_entry_alloca(i64_t.into(), "vsc.iter")?;
                vctx.vec_locals.remove(local_id);
                vctx.scalar_locals.insert(*local_id, ptr);
            }
        }
        Ok(())
    }

    fn alloc_vec_locals_in_block(
        &mut self,
        block: &'a HirBlock,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<(), CodegenError> {
        for stmt in &block.stmts {
            match stmt {
                HirStmt::Let { local_id, value } => {
                    let ty = vctx.hir_local_tys[*local_id].clone();
                    let vty = self.vec_type_for(&ty, vctx.width);
                    let ptr = self.build_entry_alloca(vty.into(), "vloc")?;
                    vctx.vec_locals.insert(*local_id, (ptr, vty, ty));
                    self.alloc_vec_locals_in_expr(value, vctx)?;
                }
                HirStmt::Assign { value, .. } => {
                    self.alloc_vec_locals_in_expr(value, vctx)?;
                }
                HirStmt::For {
                    var_local,
                    start,
                    end,
                    body,
                } => {
                    let ty = vctx.hir_local_tys[*var_local].clone();
                    let vty = self.vec_type_for(&ty, vctx.width);
                    let ptr = self.build_entry_alloca(vty.into(), "vfor.inner")?;
                    vctx.vec_locals.insert(*var_local, (ptr, vty, ty));
                    self.alloc_vec_locals_in_expr(start, vctx)?;
                    self.alloc_vec_locals_in_expr(end, vctx)?;
                    self.alloc_vec_locals_in_block(body, vctx)?;
                }
                HirStmt::While { cond, body } => {
                    self.alloc_vec_locals_in_expr(cond, vctx)?;
                    self.alloc_vec_locals_in_block(body, vctx)?;
                }
                HirStmt::Expr(e) => self.alloc_vec_locals_in_expr(e, vctx)?,
                _ => {}
            }
        }
        if let Some(t) = &block.tail {
            self.alloc_vec_locals_in_expr(t, vctx)?;
        }
        Ok(())
    }

    fn alloc_vec_locals_in_expr(
        &mut self,
        expr: &'a HirExpr,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<(), CodegenError> {
        match &expr.kind {
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
                self.alloc_vec_locals_in_block(b, vctx)
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.alloc_vec_locals_in_expr(cond, vctx)?;
                self.alloc_vec_locals_in_block(then_block, vctx)?;
                if let Some(eb) = else_branch {
                    self.alloc_vec_locals_in_expr(eb, vctx)?;
                }
                Ok(())
            }
            HirExprKind::Unary { expr: e, .. } | HirExprKind::Cast { expr: e, .. } => {
                self.alloc_vec_locals_in_expr(e, vctx)
            }
            HirExprKind::Binary { lhs, rhs, .. } => {
                self.alloc_vec_locals_in_expr(lhs, vctx)?;
                self.alloc_vec_locals_in_expr(rhs, vctx)
            }
            HirExprKind::Call { args, .. } => {
                for a in args {
                    if let HirArg::Value(e) = a {
                        self.alloc_vec_locals_in_expr(e, vctx)?;
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub(in crate::lower) fn elem_align(ty: &Ty) -> u32 {
        match ty {
            Ty::F64 | Ty::I64 | Ty::U64 | Ty::Usize | Ty::Isize => 8,
            Ty::F32 | Ty::I32 | Ty::U32 => 4,
            Ty::I16 | Ty::U16 => 2,
            _ => 1,
        }
    }

    pub(in crate::lower) fn vec_type_for(&self, ty: &Ty, w: u32) -> VectorType<'ctx> {
        match self.lower_ty(ty) {
            BasicTypeEnum::FloatType(ft) => ft.vec_type(w),
            BasicTypeEnum::IntType(it) => it.vec_type(w),
            _ => unreachable!("non-primitive type in vector for"),
        }
    }

    pub(in crate::lower) fn splat_basic(
        &self,
        val: BasicValueEnum<'ctx>,
        w: u32,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let i32_t = self.ctx.i32_type();
        let zero = i32_t.const_zero();
        let vty = match val.get_type() {
            BasicTypeEnum::FloatType(ft) => ft.vec_type(w),
            BasicTypeEnum::IntType(it) => it.vec_type(w),
            _ => unreachable!(),
        };
        let ins = self
            .builder
            .build_insert_element(vty.get_poison(), val, zero, "splat.ins")
            .map_err(b_err)?;
        let mask_elems: Vec<IntValue<'ctx>> = (0..w).map(|_| zero).collect();
        let mask = VectorType::const_vector(&mask_elems);
        self.builder
            .build_shuffle_vector(ins, vty.get_poison(), mask, "splat")
            .map_err(b_err)
    }

    pub(in crate::lower) fn apply_relaxed_fmf_vec(&self, val: VectorValue<'ctx>) {
        if !self.in_relaxed {
            return;
        }
        if let Some(iv) = val.as_instruction_value() {
            unsafe {
                let vref = iv.as_value_ref();
                if llvm_sys::core::LLVMCanValueUseFastMathFlags(vref) != 0 {
                    llvm_sys::core::LLVMSetFastMathFlags(
                        vref,
                        llvm_sys::LLVMFastMathAllowReassoc | llvm_sys::LLVMFastMathAllowContract,
                    );
                }
            }
        }
    }

    /// Returns true iff `block` cannot trap or perform memory loads/stores on inactive lanes,
    /// making latch-hoisted unmasked `while` execution sound.
    fn block_is_trap_free_for_hoist(block: &HirBlock) -> bool {
        for stmt in &block.stmts {
            if !Self::stmt_is_trap_free_for_hoist(stmt) {
                return false;
            }
        }
        block
            .tail
            .as_deref()
            .is_none_or(Self::expr_is_trap_free_for_hoist)
    }

    fn stmt_is_trap_free_for_hoist(stmt: &HirStmt) -> bool {
        match stmt {
            HirStmt::Let { value, .. } | HirStmt::Expr(value) => {
                Self::expr_is_trap_free_for_hoist(value)
            }
            HirStmt::Assign { target, op, value, .. } => {
                if !matches!(target.kind, HirPlaceKind::Local(_)) {
                    return false;
                }
                if matches!(op, AssignOp::DivAssign | AssignOp::RemAssign) && !target.ty.is_float() {
                    return false;
                }
                Self::expr_is_trap_free_for_hoist(value)
            }
            HirStmt::For {
                start, end, body, ..
            } => {
                Self::expr_is_trap_free_for_hoist(start)
                    && Self::expr_is_trap_free_for_hoist(end)
                    && Self::block_is_trap_free_for_hoist(body)
            }
            HirStmt::Hold { .. } => true,
            HirStmt::While { cond, body } => {
                Self::expr_is_trap_free_for_hoist(cond) && Self::block_is_trap_free_for_hoist(body)
            }
            _ => false,
        }
    }

    fn expr_is_trap_free_for_hoist(expr: &HirExpr) -> bool {
        match &expr.kind {
            HirExprKind::IntLit(_)
            | HirExprKind::U8Lit(_)
            | HirExprKind::UsizeLit(_)
            | HirExprKind::IntVal(_)
            | HirExprKind::FloatLit(_)
            | HirExprKind::BoolLit(_)
            | HirExprKind::UnitLit => true,
            HirExprKind::Place(place) => matches!(place.kind, HirPlaceKind::Local(_)),
            HirExprKind::Unary { expr: inner, .. } => Self::expr_is_trap_free_for_hoist(inner),
            HirExprKind::Cast { expr: inner, .. } => Self::expr_is_trap_free_for_hoist(inner),
            HirExprKind::Binary { op, lhs, rhs } => {
                if matches!(op, BinOp::Div | BinOp::Rem) && !lhs.ty.is_float() {
                    return false;
                }
                Self::expr_is_trap_free_for_hoist(lhs) && Self::expr_is_trap_free_for_hoist(rhs)
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                Self::expr_is_trap_free_for_hoist(cond)
                    && Self::block_is_trap_free_for_hoist(then_block)
                    && else_branch
                        .as_deref()
                        .is_none_or(Self::expr_is_trap_free_for_hoist)
            }
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
                Self::block_is_trap_free_for_hoist(b)
            }
            // Calls (even intrinsics), indexed loads, etc. are conservatively not trap-free.
            _ => false,
        }
    }

    fn collect_modified_vec_locals_block(
        block: &HirBlock,
        vctx: &VecCtx<'ctx>,
        out: &mut Vec<usize>,
    ) {
        for stmt in &block.stmts {
            match stmt {
                HirStmt::Let { value, .. } => {
                    Self::collect_modified_vec_locals_expr(value, vctx, out);
                }
                HirStmt::Assign { target, value, .. } => {
                    if let HirPlaceKind::Local(id) = &target.kind
                        && vctx.vec_locals.contains_key(id)
                        && !out.contains(id)
                    {
                        out.push(*id);
                    }
                    Self::collect_modified_vec_locals_expr(value, vctx, out);
                }
                HirStmt::For { start, end, body, .. } => {
                    Self::collect_modified_vec_locals_expr(start, vctx, out);
                    Self::collect_modified_vec_locals_expr(end, vctx, out);
                    Self::collect_modified_vec_locals_block(body, vctx, out);
                }
                HirStmt::While { cond, body } => {
                    Self::collect_modified_vec_locals_expr(cond, vctx, out);
                    Self::collect_modified_vec_locals_block(body, vctx, out);
                }
                HirStmt::Expr(e) => Self::collect_modified_vec_locals_expr(e, vctx, out),
                _ => {}
            }
        }
        if let Some(t) = &block.tail {
            Self::collect_modified_vec_locals_expr(t, vctx, out);
        }
    }

    fn collect_modified_vec_locals_expr(
        expr: &HirExpr,
        vctx: &VecCtx<'ctx>,
        out: &mut Vec<usize>,
    ) {
        match &expr.kind {
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
                Self::collect_modified_vec_locals_block(b, vctx, out);
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                Self::collect_modified_vec_locals_expr(cond, vctx, out);
                Self::collect_modified_vec_locals_block(then_block, vctx, out);
                if let Some(eb) = else_branch {
                    Self::collect_modified_vec_locals_expr(eb, vctx, out);
                }
            }
            HirExprKind::Unary { expr: e, .. } | HirExprKind::Cast { expr: e, .. } => {
                Self::collect_modified_vec_locals_expr(e, vctx, out);
            }
            HirExprKind::Binary { lhs, rhs, .. } => {
                Self::collect_modified_vec_locals_expr(lhs, vctx, out);
                Self::collect_modified_vec_locals_expr(rhs, vctx, out);
            }
            HirExprKind::Call { args, .. } => {
                for a in args {
                    if let HirArg::Value(e) = a {
                        Self::collect_modified_vec_locals_expr(e, vctx, out);
                    }
                }
            }
            _ => {}
        }
    }

    fn collect_read_locals_stmts(stmts: &[HirStmt], tail: Option<&HirExpr>, out: &mut Vec<usize>) {
        for stmt in stmts {
            match stmt {
                HirStmt::Let { value, .. } | HirStmt::Expr(value) => {
                    Self::collect_read_locals_expr(value, out);
                }
                HirStmt::Assign { target, op, value, .. } => {
                    if *op != AssignOp::Assign {
                        Self::collect_read_locals_place(target, out);
                    } else if let HirPlaceKind::Index { index, .. } = &target.kind {
                        Self::collect_read_locals_expr(index, out);
                    }
                    Self::collect_read_locals_expr(value, out);
                }
                HirStmt::For {
                    start, end, body, ..
                } => {
                    Self::collect_read_locals_expr(start, out);
                    Self::collect_read_locals_expr(end, out);
                    Self::collect_read_locals_stmts(&body.stmts, body.tail.as_deref(), out);
                }
                HirStmt::While { cond, body } => {
                    Self::collect_read_locals_expr(cond, out);
                    Self::collect_read_locals_stmts(&body.stmts, body.tail.as_deref(), out);
                }
                _ => {}
            }
        }
        if let Some(t) = tail {
            Self::collect_read_locals_expr(t, out);
        }
    }

    fn collect_read_locals_place(place: &HirPlace, out: &mut Vec<usize>) {
        match &place.kind {
            HirPlaceKind::Local(id) => {
                if !out.contains(id) {
                    out.push(*id);
                }
            }
            HirPlaceKind::Call { call, .. } => Self::collect_read_locals_expr(call, out),
            HirPlaceKind::Index { base, index } => {
                Self::collect_read_locals_place(base, out);
                Self::collect_read_locals_expr(index, out);
            }
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::DerefCapture(base) => Self::collect_read_locals_place(base, out),
        }
    }

    fn collect_read_locals_expr(expr: &HirExpr, out: &mut Vec<usize>) {
        match &expr.kind {
            HirExprKind::Place(p) => Self::collect_read_locals_place(p, out),
            HirExprKind::Unary { expr: e, .. } | HirExprKind::Cast { expr: e, .. } => {
                Self::collect_read_locals_expr(e, out);
            }
            HirExprKind::Binary { lhs, rhs, .. } => {
                Self::collect_read_locals_expr(lhs, out);
                Self::collect_read_locals_expr(rhs, out);
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                Self::collect_read_locals_expr(cond, out);
                Self::collect_read_locals_stmts(
                    &then_block.stmts,
                    then_block.tail.as_deref(),
                    out,
                );
                if let Some(eb) = else_branch {
                    Self::collect_read_locals_expr(eb, out);
                }
            }
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) => {
                Self::collect_read_locals_stmts(&b.stmts, b.tail.as_deref(), out);
            }
            HirExprKind::Call { args, .. } => {
                for a in args {
                    if let HirArg::Value(e) = a {
                        Self::collect_read_locals_expr(e, out);
                    }
                }
            }
            _ => {}
        }
    }

    fn lower_vec_block(
        &mut self,
        block: &'a HirBlock,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<Option<VectorValue<'ctx>>, CodegenError> {
        for (idx, stmt) in block.stmts.iter().enumerate() {
            self.lower_vec_stmt(stmt, &block.stmts[(idx + 1)..], block.tail.as_deref(), vctx)?;
        }
        if let Some(t) = &block.tail {
            self.lower_vec_expr(t, vctx)
        } else {
            Ok(None)
        }
    }

    fn lower_vec_stmt(
        &mut self,
        stmt: &'a HirStmt,
        remaining_stmts: &'a [HirStmt],
        remaining_tail: Option<&'a HirExpr>,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<(), CodegenError> {
        match stmt {
            HirStmt::Let { local_id, value } => {
                if let Some(&sptr) = vctx.scalar_locals.get(local_id) {
                    let v = self.lower_vec_uniform_expr(value, vctx)?;
                    self.builder.build_store(sptr, v).map_err(b_err)?;
                    return Ok(());
                }
                let val = self.lower_vec_expr(value, vctx)?.unwrap();
                let (ptr, _, _) = vctx.vec_locals[local_id];
                self.builder.build_store(ptr, val).map_err(b_err)?;
            }
            HirStmt::Assign { target, op, value, .. } => {
                if let HirPlaceKind::Local(id) = &target.kind
                    && let Some(&sptr) = vctx.scalar_locals.get(id)
                {
                    let i64_t = self.ctx.i64_type();
                    let rhs_s = self.lower_vec_uniform_expr(value, vctx)?.into_int_value();
                    let next_s = if *op == AssignOp::Assign {
                        rhs_s
                    } else {
                        let cur_s = self
                            .builder
                            .build_load(i64_t, sptr, "sc.cur")
                            .map_err(b_err)?
                            .into_int_value();
                        self.builder
                            .build_int_add(cur_s, rhs_s, "sc.next")
                            .map_err(b_err)?
                    };
                    self.builder.build_store(sptr, next_s).map_err(b_err)?;
                    return Ok(());
                }
                let rhs = self.lower_vec_expr(value, vctx)?.unwrap();
                match &target.kind {
                    HirPlaceKind::Local(id) => {
                        let (ptr, vty, _) = vctx.vec_locals[id];
                        let old = self
                            .builder
                            .build_load(vty, ptr, "vcur")
                            .map_err(b_err)?
                            .into_vector_value();
                        let new_val = if *op == AssignOp::Assign {
                            rhs
                        } else {
                            self.lower_vec_compound_op(*op, &target.ty, &value.ty, old, rhs, vctx)?
                        };
                        let final_val = if let Some(mask) = vctx.cur_mask {
                            self.builder
                                .build_select(mask, new_val, old, "vsel")
                                .map_err(b_err)?
                                .into_vector_value()
                        } else {
                            new_val
                        };
                        self.builder.build_store(ptr, final_val).map_err(b_err)?;
                    }
                    HirPlaceKind::Index { base, index } => {
                        let (elem_ptr, vty) =
                            self.lower_vec_unit_stride_ptr(base, index, &target.ty, vctx)?;
                        let align = Self::elem_align(&target.ty);
                        let new_val = if *op == AssignOp::Assign {
                            rhs
                        } else {
                            let old_v = self
                                .builder
                                .build_load(vty, elem_ptr, "vld.cur")
                                .map_err(b_err)?;
                            if let Some(iv) = old_v.as_instruction_value() {
                                let _ = iv.set_alignment(align);
                            }
                            self.lower_vec_compound_op(
                                *op,
                                &target.ty,
                                &value.ty,
                                old_v.into_vector_value(),
                                rhs,
                                vctx,
                            )?
                        };
                        let st = self.builder.build_store(elem_ptr, new_val).map_err(b_err)?;
                        let _ = st.set_alignment(align);
                        self.attach_place_alias_md(st, target);
                    }
                    _ => unreachable!(),
                }
            }
            HirStmt::For {
                var_local,
                start,
                end,
                body,
            } => {
                let s_val = self.lower_vec_uniform_expr(start, vctx)?.into_int_value();
                let e_val = self.lower_vec_uniform_expr(end, vctx)?.into_int_value();
                let int_t = self.lower_ty(&start.ty).into_int_type();
                let k_ptr = self.build_entry_alloca(int_t.into(), "vinner.k")?;
                self.builder.build_store(k_ptr, s_val).map_err(b_err)?;

                let fn_val = self.current_fn();
                let hdr = self.ctx.append_basic_block(fn_val, "vinner.hdr");
                let body_bb = self.ctx.append_basic_block(fn_val, "vinner.body");
                let exit = self.ctx.append_basic_block(fn_val, "vinner.exit");

                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;
                self.builder.position_at_end(hdr);
                let cur = self
                    .builder
                    .build_load(int_t, k_ptr, "vk")
                    .map_err(b_err)?
                    .into_int_value();
                let inner_lt = if start.ty.is_unsigned_int() {
                    IntPredicate::ULT
                } else {
                    IntPredicate::SLT
                };
                let cmp = self
                    .builder
                    .build_int_compare(inner_lt, cur, e_val, "vk.c")
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(cmp, body_bb, exit)
                    .map_err(b_err)?;

                self.builder.position_at_end(body_bb);
                let (vptr, _, _) = vctx.vec_locals[var_local];
                let splat_k = self.splat_basic(cur.into(), vctx.width)?;
                self.builder.build_store(vptr, splat_k).map_err(b_err)?;
                self.lower_vec_block(body, vctx)?;
                let next = self
                    .builder
                    .build_int_add(cur, int_t.const_int(1, false), "vk.next")
                    .map_err(b_err)?;
                self.builder.build_store(k_ptr, next).map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;
                self.builder.position_at_end(exit);
            }
            HirStmt::Hold { .. } => {}
            HirStmt::While { cond, body } => {
                let w = vctx.width;
                let bool_vty = self.ctx.bool_type().vec_type(w);
                let active_ptr = self.build_entry_alloca(bool_vty.into(), "vw.active")?;
                let init_active = match vctx.cur_mask {
                    Some(m) => m,
                    None => {
                        let t = self.ctx.bool_type().const_all_ones();
                        self.splat_basic(t.into(), w)?
                    }
                };
                self.builder
                    .build_store(active_ptr, init_active)
                    .map_err(b_err)?;

                let fn_val = self.current_fn();
                let hdr = self.ctx.append_basic_block(fn_val, "vw.hdr");
                let body_bb = self.ctx.append_basic_block(fn_val, "vw.body");
                let exit = self.ctx.append_basic_block(fn_val, "vw.exit");

                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;

                self.builder.position_at_end(hdr);
                let active = self
                    .builder
                    .build_load(bool_vty, active_ptr, "vw.a")
                    .map_err(b_err)?
                    .into_vector_value();
                // If `cond` is `scalar_bound && varying_cond` (e.g. `iter < 49 && (tr + ti <= 4.0)`),
                // emit a scalar loop-bound branch first so LLVM sees the scalar trip count and avoids
                // vectorizing the loop counter check.
                let vec_cond_expr = if let HirExprKind::Binary {
                    op: BinOp::And,
                    lhs,
                    rhs,
                } = &cond.kind
                    && let HirExprKind::Binary {
                        op: cmp_op,
                        lhs: cl,
                        rhs: cr,
                    } = &lhs.kind
                    && matches!(
                        cmp_op,
                        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne
                    )
                    && self.expr_uses_only_scalar_locals(cl, vctx)
                    && self.expr_uses_only_scalar_locals(cr, vctx)
                    && cl.ty.is_int()
                {
                    let ls = self.lower_vec_scalar_int(cl, vctx)?;
                    let rs = self.lower_vec_scalar_int(cr, vctx)?;
                    let unsigned = cl.ty.is_unsigned_int();
                    let pred = match cmp_op {
                        BinOp::Eq => IntPredicate::EQ,
                        BinOp::Ne => IntPredicate::NE,
                        BinOp::Lt => if unsigned { IntPredicate::ULT } else { IntPredicate::SLT },
                        BinOp::Le => if unsigned { IntPredicate::ULE } else { IntPredicate::SLE },
                        BinOp::Gt => if unsigned { IntPredicate::UGT } else { IntPredicate::SGT },
                        BinOp::Ge => if unsigned { IntPredicate::UGE } else { IntPredicate::SGE },
                        _ => unreachable!(),
                    };
                    let sc_ok = self
                        .builder
                        .build_int_compare(pred, ls, rs, "vw.sc")
                        .map_err(b_err)?;
                    let check_vec_bb = self.ctx.append_basic_block(fn_val, "vw.vchk");
                    self.builder
                        .build_conditional_branch(sc_ok, check_vec_bb, exit)
                        .map_err(b_err)?;
                    self.builder.position_at_end(check_vec_bb);
                    rhs.as_ref()
                } else {
                    cond
                };
                let saved_cond_mask = vctx.cur_mask;
                if !Self::expr_is_trap_free_for_hoist(vec_cond_expr) {
                    vctx.cur_mask = Some(active);
                }
                let c_vec = self.lower_vec_expr(vec_cond_expr, vctx)?.unwrap();
                vctx.cur_mask = saved_cond_mask;
                let next_active = self
                    .builder
                    .build_and(active, c_vec, "vw.next")
                    .map_err(b_err)?;
                self.builder
                    .build_store(active_ptr, next_active)
                    .map_err(b_err)?;
                let mask_int_t = self
                    .ctx
                    .custom_width_int_type(std::num::NonZeroU32::new(w).unwrap())
                    .unwrap();
                let mask_bits = self
                    .builder
                    .build_bit_cast(next_active, mask_int_t, "vw.bits")
                    .map_err(b_err)?
                    .into_int_value();
                let any_active = self
                    .builder
                    .build_int_compare(
                        IntPredicate::NE,
                        mask_bits,
                        mask_int_t.const_zero(),
                        "vw.any",
                    )
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(any_active, body_bb, exit)
                    .map_err(b_err)?;

                self.builder.position_at_end(body_bb);
                let saved_mask = vctx.cur_mask;
                if Self::block_is_trap_free_for_hoist(body) {
                    // Fast path: body is proven trap-free (no memory loads/stores, no integer
                    // div/rem, no calls). Hoist lane-mask `select` to the end of the `while` body,
                    // and only snapshot/merge locals live after this `while` loop.
                    let mut modified_locals = Vec::new();
                    Self::collect_modified_vec_locals_block(body, vctx, &mut modified_locals);
                    let mut live_after = Vec::new();
                    Self::collect_read_locals_stmts(remaining_stmts, remaining_tail, &mut live_after);
                    // If nested inside an outer mask/loop, conservatively keep all modified locals.
                    let filter_live = saved_mask.is_none();
                    let mut saved_vals: Vec<(
                        usize,
                        PointerValue<'ctx>,
                        VectorType<'ctx>,
                        VectorValue<'ctx>,
                    )> = Vec::with_capacity(modified_locals.len());
                    for lid in modified_locals {
                        if filter_live && !live_after.contains(&lid) {
                            continue;
                        }
                        let (ptr, vty, _) = vctx.vec_locals[&lid];
                        let old_v = self
                            .builder
                            .build_load(vty, ptr, "vw.old")
                            .map_err(b_err)?
                            .into_vector_value();
                        saved_vals.push((lid, ptr, vty, old_v));
                    }
                    vctx.cur_mask = None;
                    self.lower_vec_block(body, vctx)?;
                    vctx.cur_mask = saved_mask;
                    for (_, ptr, vty, old_v) in saved_vals {
                        let new_v = self
                            .builder
                            .build_load(vty, ptr, "vw.new")
                            .map_err(b_err)?
                            .into_vector_value();
                        let merged = self
                            .builder
                            .build_select(next_active, new_v, old_v, "vw.merge")
                            .map_err(b_err)?
                            .into_vector_value();
                        self.builder.build_store(ptr, merged).map_err(b_err)?;
                    }
                } else {
                    // Safe fallback: body may trap or read memory on inactive lanes.
                    // Keep `cur_mask = Some(next_active)` so loads, integer div/rem, and writes
                    // are masked per lane.
                    vctx.cur_mask = Some(next_active);
                    self.lower_vec_block(body, vctx)?;
                    vctx.cur_mask = saved_mask;
                }
                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;

                self.builder.position_at_end(exit);
            }
            HirStmt::Expr(e) => {
                let _ = self.lower_vec_expr(e, vctx)?;
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn mask_int_divisor(
        &self,
        ty: &Ty,
        rv: VectorValue<'ctx>,
        vctx: &VecCtx<'ctx>,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let Some(mask) = vctx.cur_mask else {
            return Ok(rv);
        };
        let int_t = self.lower_ty(ty).into_int_type();
        let one = self.splat_basic(int_t.const_int(1, false).into(), vctx.width)?;
        Ok(self
            .builder
            .build_select(mask, rv, one, "vdiv.safe")
            .map_err(b_err)?
            .into_vector_value())
    }

    fn lower_vec_shift_amount(
        &self,
        lhs_ty: &Ty,
        rhs_ty: &Ty,
        rv: VectorValue<'ctx>,
        w: u32,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let lhs_bits = lhs_ty.int_bits().unwrap();
        let rhs_bits = rhs_ty.int_bits().unwrap();
        let l_elem_ty = self.lower_ty(lhs_ty).into_int_type();
        let l_vty = l_elem_ty.vec_type(w);
        let resized = if rhs_bits < lhs_bits {
            self.builder
                .build_int_z_extend(rv, l_vty, "vshamt.ext")
                .map_err(b_err)?
        } else if rhs_bits > lhs_bits {
            self.builder
                .build_int_truncate(rv, l_vty, "vshamt.trunc")
                .map_err(b_err)?
        } else {
            rv
        };
        let mask_elem = l_elem_ty.const_int((lhs_bits - 1) as u64, false);
        let mask_vec = self.splat_basic(mask_elem.into(), w)?;
        self.builder
            .build_and(resized, mask_vec, "vshamt")
            .map_err(b_err)
    }

    fn lower_vec_compound_op(
        &self,
        op: AssignOp,
        ty: &Ty,
        rhs_ty: &Ty,
        l: VectorValue<'ctx>,
        r: VectorValue<'ctx>,
        vctx: &VecCtx<'ctx>,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        if ty.is_float() {
            let v = match op {
                AssignOp::AddAssign => self.builder.build_float_add(l, r, "vfadd"),
                AssignOp::SubAssign => self.builder.build_float_sub(l, r, "vfsub"),
                AssignOp::MulAssign => self.builder.build_float_mul(l, r, "vfmul"),
                AssignOp::DivAssign => self.builder.build_float_div(l, r, "vfdiv"),
                AssignOp::RemAssign => self.builder.build_float_rem(l, r, "vfrem"),
                _ => unreachable!(),
            }
            .map_err(b_err)?;
            self.apply_relaxed_fmf_vec(v);
            Ok(v)
        } else {
            let v = match op {
                AssignOp::AddAssign => self.builder.build_int_add(l, r, "vadd"),
                AssignOp::SubAssign => self.builder.build_int_sub(l, r, "vsub"),
                AssignOp::MulAssign => self.builder.build_int_mul(l, r, "vmul"),
                AssignOp::DivAssign => {
                    let safe_r = self.mask_int_divisor(ty, r, vctx)?;
                    if ty.is_unsigned_int() {
                        self.builder.build_int_unsigned_div(l, safe_r, "vudiv")
                    } else {
                        self.builder.build_int_signed_div(l, safe_r, "vsdiv")
                    }
                }
                AssignOp::RemAssign => {
                    let safe_r = self.mask_int_divisor(ty, r, vctx)?;
                    if ty.is_unsigned_int() {
                        self.builder.build_int_unsigned_rem(l, safe_r, "vurem")
                    } else {
                        self.builder.build_int_signed_rem(l, safe_r, "vsrem")
                    }
                }
                AssignOp::BitAndAssign => self.builder.build_and(l, r, "vband"),
                AssignOp::BitOrAssign => self.builder.build_or(l, r, "vbor"),
                AssignOp::BitXorAssign => self.builder.build_xor(l, r, "vbxor"),
                AssignOp::ShlAssign => {
                    let shamt = self.lower_vec_shift_amount(ty, rhs_ty, r, vctx.width)?;
                    self.builder.build_left_shift(l, shamt, "vshl")
                }
                AssignOp::ShrAssign => {
                    let shamt = self.lower_vec_shift_amount(ty, rhs_ty, r, vctx.width)?;
                    self.builder
                        .build_right_shift(l, shamt, !ty.is_unsigned_int(), "vshr")
                }
                AssignOp::Assign => unreachable!(),
            }
            .map_err(b_err)?;
            Ok(v)
        }
    }

    fn lower_vec_expr(
        &mut self,
        expr: &'a HirExpr,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<Option<VectorValue<'ctx>>, CodegenError> {
        let w = vctx.width;
        match &expr.kind {
            HirExprKind::IntLit(v) => {
                let c = self.ctx.i64_type().const_int(*v as u64, true);
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::U8Lit(v) => {
                let c = self.ctx.i8_type().const_int(*v as u64, false);
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::UsizeLit(v) => {
                let c = self.ctx.i64_type().const_int(*v, false);
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::IntVal(v) => {
                let it = self.lower_ty(&expr.ty).into_int_type();
                let c = it.const_int(*v as u64, expr.ty.is_signed_int());
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::FloatLit(v) => {
                let ft = self.lower_ty(&expr.ty).into_float_type();
                let c = ft.const_float(*v);
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::BoolLit(v) => {
                let c = self.ctx.bool_type().const_int(*v as u64, false);
                Ok(Some(self.splat_basic(c.into(), w)?))
            }
            HirExprKind::UnitLit => Ok(None),
            HirExprKind::Place(place) => match &place.kind {
                HirPlaceKind::Local(id) => {
                    if let Some(&sptr) = vctx.scalar_locals.get(id) {
                        let sc = self
                            .builder
                            .build_load(self.ctx.i64_type(), sptr, "scld")
                            .map_err(b_err)?;
                        Ok(Some(self.splat_basic(sc, w)?))
                    } else if let Some(&(ptr, vty, _)) = vctx.vec_locals.get(id) {
                        Ok(Some(
                            self.builder
                                .build_load(vty, ptr, "vld")
                                .map_err(b_err)?
                                .into_vector_value(),
                        ))
                    } else {
                        let ptr = self.lower_vec_uniform_place_ptr(place, vctx)?;
                        let lty = self.lower_ty(&place.ty);
                        let sc = self.builder.build_load(lty, ptr, "uld").map_err(b_err)?;
                        Ok(Some(self.splat_basic(sc, w)?))
                    }
                }
                HirPlaceKind::Index { base, index } => {
                    if self.expr_is_uniform_for_vec(index, vctx) {
                        if let Some(mask) = vctx.cur_mask {
                            Ok(Some(self.lower_vec_masked_uniform_load(place, mask, vctx)?))
                        } else {
                            let ptr = self.lower_vec_uniform_place_ptr(place, vctx)?;
                            let lty = self.lower_ty(&place.ty);
                            let sc = self.builder.build_load(lty, ptr, "uld.i").map_err(b_err)?;
                            Ok(Some(self.splat_basic(sc, w)?))
                        }
                    } else if let Some(mask) = vctx.cur_mask {
                        Ok(Some(self.lower_vec_masked_unit_stride_load(
                            place, base, index, mask, vctx,
                        )?))
                    } else {
                        let (elem_ptr, vty) =
                            self.lower_vec_unit_stride_ptr(base, index, &place.ty, vctx)?;
                        let v = self
                            .builder
                            .build_load(vty, elem_ptr, "vld.i")
                            .map_err(b_err)?;
                        if let Some(iv) = v.as_instruction_value() {
                            let _ = iv.set_alignment(Self::elem_align(&place.ty));
                            self.attach_place_alias_md(iv, place);
                        }
                        Ok(Some(v.into_vector_value()))
                    }
                }
                _ => unreachable!(),
            },
            HirExprKind::Unary { op, expr: inner } => {
                let v = self.lower_vec_expr(inner, vctx)?.unwrap();
                match op {
                    UnaryOp::Neg => {
                        if inner.ty.is_float() {
                            let fv = self.builder.build_float_neg(v, "vfneg").map_err(b_err)?;
                            self.apply_relaxed_fmf_vec(fv);
                            Ok(Some(fv))
                        } else {
                            Ok(Some(self.builder.build_int_neg(v, "vineg").map_err(b_err)?))
                        }
                    }
                    UnaryOp::Not => Ok(Some(self.builder.build_not(v, "vnot").map_err(b_err)?)),
                }
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                // Fast path: scalar comparison on a promoted scalar counter (`iter < 49`) ->
                // single scalar `icmp` + splat instead of `<W x i64>` vector compare.
                if matches!(
                    op,
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne
                ) && self.expr_uses_only_scalar_locals(lhs, vctx)
                    && self.expr_uses_only_scalar_locals(rhs, vctx)
                    && lhs.ty.is_int()
                {
                    let ls = self.lower_vec_scalar_int(lhs, vctx)?;
                    let rs = self.lower_vec_scalar_int(rhs, vctx)?;
                    let unsigned = lhs.ty.is_unsigned_int();
                    let pred = match op {
                        BinOp::Eq => IntPredicate::EQ,
                        BinOp::Ne => IntPredicate::NE,
                        BinOp::Lt => if unsigned { IntPredicate::ULT } else { IntPredicate::SLT },
                        BinOp::Le => if unsigned { IntPredicate::ULE } else { IntPredicate::SLE },
                        BinOp::Gt => if unsigned { IntPredicate::UGT } else { IntPredicate::SGT },
                        BinOp::Ge => if unsigned { IntPredicate::UGE } else { IntPredicate::SGE },
                        _ => unreachable!(),
                    };
                    let cmp = self
                        .builder
                        .build_int_compare(pred, ls, rs, "sc.cmp")
                        .map_err(b_err)?;
                    return Ok(Some(self.splat_basic(cmp.into(), w)?));
                }
                let lv = self.lower_vec_expr(lhs, vctx)?.unwrap();
                let rv = if lhs.ty == Ty::Bool
                    && matches!(op, BinOp::And | BinOp::Or)
                    && !Self::expr_is_trap_free_for_hoist(rhs)
                {
                    let saved_m = vctx.cur_mask;
                    let cond_m = if *op == BinOp::And {
                        lv
                    } else {
                        self.builder.build_not(lv, "vor.nc").map_err(b_err)?
                    };
                    let narrowed = match saved_m {
                        Some(m) => self.builder.build_and(m, cond_m, "vsc.m").map_err(b_err)?,
                        None => cond_m,
                    };
                    vctx.cur_mask = Some(narrowed);
                    let r = self.lower_vec_expr(rhs, vctx)?.unwrap();
                    vctx.cur_mask = saved_m;
                    r
                } else {
                    self.lower_vec_expr(rhs, vctx)?.unwrap()
                };
                if lhs.ty.is_float() {
                    let out = match op {
                        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                            let fv = match op {
                                BinOp::Add => self.builder.build_float_add(lv, rv, "vfadd"),
                                BinOp::Sub => self.builder.build_float_sub(lv, rv, "vfsub"),
                                BinOp::Mul => self.builder.build_float_mul(lv, rv, "vfmul"),
                                BinOp::Div => self.builder.build_float_div(lv, rv, "vfdiv"),
                                BinOp::Rem => self.builder.build_float_rem(lv, rv, "vfrem"),
                                _ => unreachable!(),
                            }
                            .map_err(b_err)?;
                            self.apply_relaxed_fmf_vec(fv);
                            fv
                        }
                        BinOp::Eq => self
                            .builder
                            .build_float_compare(FloatPredicate::OEQ, lv, rv, "vfeq")
                            .map_err(b_err)?,
                        BinOp::Ne => self
                            .builder
                            .build_float_compare(FloatPredicate::UNE, lv, rv, "vfne")
                            .map_err(b_err)?,
                        BinOp::Lt => self
                            .builder
                            .build_float_compare(FloatPredicate::OLT, lv, rv, "vflt")
                            .map_err(b_err)?,
                        BinOp::Le => self
                            .builder
                            .build_float_compare(FloatPredicate::OLE, lv, rv, "vfle")
                            .map_err(b_err)?,
                        BinOp::Gt => self
                            .builder
                            .build_float_compare(FloatPredicate::OGT, lv, rv, "vfgt")
                            .map_err(b_err)?,
                        BinOp::Ge => self
                            .builder
                            .build_float_compare(FloatPredicate::OGE, lv, rv, "vfge")
                            .map_err(b_err)?,
                        _ => unreachable!(),
                    };
                    Ok(Some(out))
                } else if lhs.ty == Ty::Bool {
                    let out = match op {
                        BinOp::And | BinOp::BitAnd => {
                            self.builder.build_and(lv, rv, "vand").map_err(b_err)?
                        }
                        BinOp::Or | BinOp::BitOr => {
                            self.builder.build_or(lv, rv, "vor").map_err(b_err)?
                        }
                        BinOp::BitXor => {
                            self.builder.build_xor(lv, rv, "vbxor").map_err(b_err)?
                        }
                        BinOp::Eq => self
                            .builder
                            .build_int_compare(IntPredicate::EQ, lv, rv, "vbeq")
                            .map_err(b_err)?,
                        BinOp::Ne => self
                            .builder
                            .build_int_compare(IntPredicate::NE, lv, rv, "vbne")
                            .map_err(b_err)?,
                        _ => unreachable!(),
                    };
                    Ok(Some(out))
                } else {
                    let unsigned = lhs.ty.is_unsigned_int();
                    let out = match op {
                        BinOp::Add => self.builder.build_int_add(lv, rv, "vadd").map_err(b_err)?,
                        BinOp::Sub => self.builder.build_int_sub(lv, rv, "vsub").map_err(b_err)?,
                        BinOp::Mul => self.builder.build_int_mul(lv, rv, "vmul").map_err(b_err)?,
                        BinOp::Div => {
                            let safe_rv = self.mask_int_divisor(&lhs.ty, rv, vctx)?;
                            if unsigned {
                                self.builder
                                    .build_int_unsigned_div(lv, safe_rv, "vudiv")
                                    .map_err(b_err)?
                            } else {
                                self.builder
                                    .build_int_signed_div(lv, safe_rv, "vsdiv")
                                    .map_err(b_err)?
                            }
                        }
                        BinOp::Rem => {
                            let safe_rv = self.mask_int_divisor(&lhs.ty, rv, vctx)?;
                            if unsigned {
                                self.builder
                                    .build_int_unsigned_rem(lv, safe_rv, "vurem")
                                    .map_err(b_err)?
                            } else {
                                self.builder
                                    .build_int_signed_rem(lv, safe_rv, "vsrem")
                                    .map_err(b_err)?
                            }
                        }
                        BinOp::BitAnd => {
                            self.builder.build_and(lv, rv, "vband").map_err(b_err)?
                        }
                        BinOp::BitOr => {
                            self.builder.build_or(lv, rv, "vbor").map_err(b_err)?
                        }
                        BinOp::BitXor => {
                            self.builder.build_xor(lv, rv, "vbxor").map_err(b_err)?
                        }
                        BinOp::Shl => {
                            let shamt = self.lower_vec_shift_amount(&lhs.ty, &rhs.ty, rv, w)?;
                            self.builder
                                .build_left_shift(lv, shamt, "vshl")
                                .map_err(b_err)?
                        }
                        BinOp::Shr => {
                            let shamt = self.lower_vec_shift_amount(&lhs.ty, &rhs.ty, rv, w)?;
                            self.builder
                                .build_right_shift(lv, shamt, !unsigned, "vshr")
                                .map_err(b_err)?
                        }
                        BinOp::Eq => self
                            .builder
                            .build_int_compare(IntPredicate::EQ, lv, rv, "vieq")
                            .map_err(b_err)?,
                        BinOp::Ne => self
                            .builder
                            .build_int_compare(IntPredicate::NE, lv, rv, "vine")
                            .map_err(b_err)?,
                        BinOp::Lt => self
                            .builder
                            .build_int_compare(
                                if unsigned {
                                    IntPredicate::ULT
                                } else {
                                    IntPredicate::SLT
                                },
                                lv,
                                rv,
                                "vilt",
                            )
                            .map_err(b_err)?,
                        BinOp::Le => self
                            .builder
                            .build_int_compare(
                                if unsigned {
                                    IntPredicate::ULE
                                } else {
                                    IntPredicate::SLE
                                },
                                lv,
                                rv,
                                "vile",
                            )
                            .map_err(b_err)?,
                        BinOp::Gt => self
                            .builder
                            .build_int_compare(
                                if unsigned {
                                    IntPredicate::UGT
                                } else {
                                    IntPredicate::SGT
                                },
                                lv,
                                rv,
                                "vigt",
                            )
                            .map_err(b_err)?,
                        BinOp::Ge => self
                            .builder
                            .build_int_compare(
                                if unsigned {
                                    IntPredicate::UGE
                                } else {
                                    IntPredicate::SGE
                                },
                                lv,
                                rv,
                                "vige",
                            )
                            .map_err(b_err)?,
                        _ => unreachable!(),
                    };
                    Ok(Some(out))
                }
            }
            HirExprKind::Cast {
                expr: inner,
                to,
                kind,
            } => {
                let v = self.lower_vec_expr(inner, vctx)?.unwrap();
                let dst_vty = self.vec_type_for(to, w);
                let out = match (&inner.ty, to, kind) {
                    (a, b, _) if a == b => v,
                    (a, b, _) if a.is_int() && b.is_float() => {
                        if a.is_unsigned_int() {
                            self.builder
                                .build_unsigned_int_to_float(v, dst_vty, "vuitofp")
                                .map_err(b_err)?
                        } else {
                            self.builder
                                .build_signed_int_to_float(v, dst_vty, "vsitofp")
                                .map_err(b_err)?
                        }
                    }
                    (a, b, _) if a.is_float() && b.is_int() => {
                        if b.is_unsigned_int() {
                            self.builder
                                .build_float_to_unsigned_int(v, dst_vty, "vfptoui")
                                .map_err(b_err)?
                        } else {
                            self.builder
                                .build_float_to_signed_int(v, dst_vty, "vfptosi")
                                .map_err(b_err)?
                        }
                    }
                    (Ty::F32, Ty::F64, _) => {
                        self.builder.build_float_ext(v, dst_vty, "vfpext").map_err(b_err)?
                    }
                    (Ty::F64, Ty::F32, _) => self
                        .builder
                        .build_float_trunc(v, dst_vty, "vfptrunc")
                        .map_err(b_err)?,
                    (Ty::Bool, b, _) if b.is_int() => {
                        self.builder.build_int_z_extend(v, dst_vty, "vbzext").map_err(b_err)?
                    }
                    (a, b, _) if a.is_int() && b.is_int() => {
                        let ab = a.int_bits().unwrap_or(64);
                        let bb = b.int_bits().unwrap_or(64);
                        if bb > ab {
                            if a.is_unsigned_int() {
                                self.builder
                                    .build_int_z_extend(v, dst_vty, "vzext")
                                    .map_err(b_err)?
                            } else {
                                self.builder
                                    .build_int_s_extend(v, dst_vty, "vsext")
                                    .map_err(b_err)?
                            }
                        } else if bb < ab {
                            self.builder
                                .build_int_truncate(v, dst_vty, "vtrunc")
                                .map_err(b_err)?
                        } else {
                            v
                        }
                    }
                    _ => v,
                };
                Ok(Some(out))
            }
            HirExprKind::Call {
                callee: HirCallee::Builtin(Builtin::Sqrt),
                args,
            } => {
                let HirArg::Value(arg_e) = &args[0] else {
                    unreachable!()
                };
                let v = self.lower_vec_expr(arg_e, vctx)?.unwrap();
                let vty = self.vec_type_for(&arg_e.ty, w);
                let intr_name = if arg_e.ty == Ty::F32 {
                    format!("llvm.sqrt.v{w}f32")
                } else {
                    format!("llvm.sqrt.v{w}f64")
                };
                let fn_val = self.module.get_function(&intr_name).unwrap_or_else(|| {
                    self.module.add_function(
                        &intr_name,
                        vty.fn_type(&[vty.into()], false),
                        None,
                    )
                });
                let call = self
                    .builder
                    .build_call(fn_val, &[v.into()], "vsqrt")
                    .map_err(b_err)?;
                Ok(Some(
                    call.try_as_basic_value().basic().unwrap().into_vector_value(),
                ))
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let c_vec = self.lower_vec_expr(cond, vctx)?.unwrap();
                let saved_mask = vctx.cur_mask;
                let then_mask = match saved_mask {
                    Some(m) => self.builder.build_and(m, c_vec, "vif.tm").map_err(b_err)?,
                    None => c_vec,
                };
                vctx.cur_mask = Some(then_mask);
                let tv = self.lower_vec_block(then_block, vctx)?;
                let ev = if let Some(eb) = else_branch {
                    let not_c = self.builder.build_not(c_vec, "vif.nc").map_err(b_err)?;
                    let else_mask = match saved_mask {
                        Some(m) => self.builder.build_and(m, not_c, "vif.em").map_err(b_err)?,
                        None => not_c,
                    };
                    vctx.cur_mask = Some(else_mask);
                    self.lower_vec_expr(eb, vctx)?
                } else {
                    None
                };
                vctx.cur_mask = saved_mask;
                if let (Some(t), Some(e)) = (tv, ev) {
                    Ok(Some(
                        self.builder
                            .build_select(c_vec, t, e, "vif.sel")
                            .map_err(b_err)?
                            .into_vector_value(),
                    ))
                } else {
                    Ok(None)
                }
            }
            HirExprKind::Block(b) => self.lower_vec_block(b, vctx),
            HirExprKind::Relaxed(b) => {
                let prev = self.in_relaxed;
                self.in_relaxed = true;
                let res = self.lower_vec_block(b, vctx);
                self.in_relaxed = prev;
                res
            }
            _ => unreachable!("unverified expression in vector for"),
        }
    }

    fn expr_uses_only_scalar_locals(&self, expr: &HirExpr, vctx: &VecCtx<'ctx>) -> bool {
        match &expr.kind {
            HirExprKind::IntLit(_) | HirExprKind::UsizeLit(_) => true,
            HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(id),
                ..
            }) => vctx.scalar_locals.contains_key(id),
            _ => false,
        }
    }

    fn lower_vec_scalar_int(
        &self,
        expr: &HirExpr,
        vctx: &VecCtx<'ctx>,
    ) -> Result<IntValue<'ctx>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        match &expr.kind {
            HirExprKind::IntLit(v) => Ok(i64_t.const_int(*v as u64, true)),
            HirExprKind::UsizeLit(v) => Ok(i64_t.const_int(*v, false)),
            HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(id),
                ..
            }) => Ok(self
                .builder
                .build_load(i64_t, vctx.scalar_locals[id], "sc.v")
                .map_err(b_err)?
                .into_int_value()),
            _ => unreachable!(),
        }
    }

    fn expr_is_uniform_for_vec(&self, expr: &HirExpr, vctx: &VecCtx<'ctx>) -> bool {
        match &expr.kind {
            HirExprKind::Place(p) => match &p.kind {
                HirPlaceKind::Local(id) => !vctx.vec_locals.contains_key(id),
                HirPlaceKind::Index { index, .. } => self.expr_is_uniform_for_vec(index, vctx),
                _ => true,
            },
            HirExprKind::Binary { lhs, rhs, .. } => {
                self.expr_is_uniform_for_vec(lhs, vctx) && self.expr_is_uniform_for_vec(rhs, vctx)
            }
            HirExprKind::Unary { expr: e, .. } | HirExprKind::Cast { expr: e, .. } => {
                self.expr_is_uniform_for_vec(e, vctx)
            }
            _ => true,
        }
    }

    /// Extracts `(idx0, data_ptr, len_val)` for a unit-stride index without emitting a bounds check.
    fn lower_vec_unit_stride_base(
        &mut self,
        base: &'a HirPlace,
        index: &'a HirExpr,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<(IntValue<'ctx>, PointerValue<'ctx>, IntValue<'ctx>), CodegenError> {
        let i64_t = self.ctx.i64_type();
        let iv0 = self
            .builder
            .build_load(i64_t, vctx.iv_scalar_ptr, "iv0")
            .map_err(b_err)?
            .into_int_value();
        let idx0 = match &index.kind {
            HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(id),
                ..
            }) if *id == vctx.iv_local => iv0,
            HirExprKind::Binary {
                op: BinOp::Add,
                lhs,
                rhs,
            } => {
                let l_is_iv = matches!(
                    &lhs.kind,
                    HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::Local(id),
                        ..
                    }) if *id == vctx.iv_local
                );
                let off_expr = if l_is_iv { rhs.as_ref() } else { lhs.as_ref() };
                let off = if self.expr_uses_only_scalar_locals(off_expr, vctx) {
                    self.lower_vec_scalar_int(off_expr, vctx)?
                } else {
                    let off_v = self.lower_vec_expr(off_expr, vctx)?.unwrap();
                    self.builder
                        .build_extract_element(off_v, self.ctx.i32_type().const_zero(), "voff0")
                        .map_err(b_err)?
                        .into_int_value()
                };
                self.builder.build_int_add(off, iv0, "vidx0").map_err(b_err)?
            }
            _ => unreachable!(),
        };

        let base_ptr = self.lower_vec_uniform_place_ptr(base, vctx)?;
        let (data_ptr, len_val) = match &base.ty {
            Ty::Array { len, .. } => (base_ptr, i64_t.const_int(*len as u64, false)),
            Ty::Slice(_) | Ty::SliceMut(_) => {
                let fat_ty = self.fat_ptr_type();
                let fat = self
                    .builder
                    .build_load(fat_ty, base_ptr, "vsl.fat")
                    .map_err(b_err)?
                    .into_struct_value();
                let dp = self
                    .builder
                    .build_extract_value(fat, 0, "vsl.p")
                    .map_err(b_err)?
                    .into_pointer_value();
                let sl = self
                    .builder
                    .build_extract_value(fat, 1, "vsl.l")
                    .map_err(b_err)?
                    .into_int_value();
                (dp, sl)
            }
            Ty::Struct(sid) if self.hir.is_list(*sid) => {
                let list_ty = self.struct_types[*sid];
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let pf = self
                    .builder
                    .build_struct_gep(list_ty, base_ptr, 0, "vl.p.ptr")
                    .map_err(b_err)?;
                let lf = self
                    .builder
                    .build_struct_gep(list_ty, base_ptr, 1, "vl.l.ptr")
                    .map_err(b_err)?;
                let dp = self
                    .builder
                    .build_load(ptr_t, pf, "vl.p")
                    .map_err(b_err)?
                    .into_pointer_value();
                let ll = self
                    .builder
                    .build_load(i64_t, lf, "vl.l")
                    .map_err(b_err)?
                    .into_int_value();
                (dp, ll)
            }
            _ => unreachable!(),
        };
        Ok((idx0, data_ptr, len_val))
    }

    /// Masked uniform indexed load: only bounds-checks and loads if at least one lane is active.
    fn lower_vec_masked_uniform_load(
        &mut self,
        place: &'a HirPlace,
        mask: VectorValue<'ctx>,
        vctx: &VecCtx<'ctx>,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let w = vctx.width;
        let vty = self.vec_type_for(&place.ty, w);
        let mask_int_t = self
            .ctx
            .custom_width_int_type(std::num::NonZeroU32::new(w).unwrap())
            .unwrap();
        let mask_bits = self
            .builder
            .build_bit_cast(mask, mask_int_t, "vmu.bits")
            .map_err(b_err)?
            .into_int_value();
        let any = self
            .builder
            .build_int_compare(
                IntPredicate::NE,
                mask_bits,
                mask_int_t.const_zero(),
                "vmu.any",
            )
            .map_err(b_err)?;
        let fn_val = self.current_fn();
        let pre_bb = self.builder.get_insert_block().unwrap();
        let load_bb = self.ctx.append_basic_block(fn_val, "vmu.ld");
        let done_bb = self.ctx.append_basic_block(fn_val, "vmu.done");
        self.builder
            .build_conditional_branch(any, load_bb, done_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(load_bb);
        let ptr = self.lower_vec_uniform_place_ptr(place, vctx)?;
        let lty = self.lower_ty(&place.ty);
        let sc = self.builder.build_load(lty, ptr, "uld.mi").map_err(b_err)?;
        let splatted = self.splat_basic(sc, w)?;
        let load_end_bb = self.builder.get_insert_block().unwrap();
        self.builder
            .build_unconditional_branch(done_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(done_bb);
        let phi = self.builder.build_phi(vty, "vmu.res").map_err(b_err)?;
        let zero = vty.const_zero();
        phi.add_incoming(&[(&zero, pre_bb), (&splatted, load_end_bb)]);
        Ok(phi.as_basic_value().into_vector_value())
    }

    /// Masked unit-stride load: per-lane mask check, per-lane bounds check, and scalar load
    /// so inactive lanes never read out-of-bounds memory or trigger a bounds trap.
    fn lower_vec_masked_unit_stride_load(
        &mut self,
        place: &'a HirPlace,
        base: &'a HirPlace,
        index: &'a HirExpr,
        mask: VectorValue<'ctx>,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<VectorValue<'ctx>, CodegenError> {
        let w = vctx.width;
        let i32_t = self.ctx.i32_type();
        let i64_t = self.ctx.i64_type();
        let (idx0, data_ptr, len_val) = self.lower_vec_unit_stride_base(base, index, vctx)?;
        let elem_llvm_ty = self.lower_ty(&place.ty);
        let vty = self.vec_type_for(&place.ty, w);
        let fn_val = self.current_fn();

        let mut acc = vty.const_zero();
        for lane in 0..w {
            let lane_i32 = i32_t.const_int(lane as u64, false);
            let active = self
                .builder
                .build_extract_element(mask, lane_i32, "vml.a")
                .map_err(b_err)?
                .into_int_value();
            let pre_bb = self.builder.get_insert_block().unwrap();
            let load_bb = self.ctx.append_basic_block(fn_val, "vml.ld");
            let oob_bb = self.ctx.append_basic_block(fn_val, "vml.oob");
            let ok_bb = self.ctx.append_basic_block(fn_val, "vml.ok");
            let done_bb = self.ctx.append_basic_block(fn_val, "vml.done");

            self.builder
                .build_conditional_branch(active, load_bb, done_bb)
                .map_err(b_err)?;

            self.builder.position_at_end(load_bb);
            let (lane_idx, ib) = if lane == 0 {
                let ib = self
                    .builder
                    .build_int_compare(IntPredicate::ULT, idx0, len_val, "vml.ib")
                    .map_err(b_err)?;
                (idx0, ib)
            } else {
                let lane_idx = self
                    .builder
                    .build_int_add(idx0, i64_t.const_int(lane as u64, false), "vml.idx")
                    .map_err(b_err)?;
                let no_wrap = self
                    .builder
                    .build_int_compare(IntPredicate::UGE, lane_idx, idx0, "vml.nw")
                    .map_err(b_err)?;
                let lt_len = self
                    .builder
                    .build_int_compare(IntPredicate::ULT, lane_idx, len_val, "vml.lt")
                    .map_err(b_err)?;
                let ib = self
                    .builder
                    .build_and(no_wrap, lt_len, "vml.ib")
                    .map_err(b_err)?;
                (lane_idx, ib)
            };
            self.builder
                .build_conditional_branch(ib, ok_bb, oob_bb)
                .map_err(b_err)?;

            self.builder.position_at_end(oob_bb);
            self.emit_flush_and_trap()?;

            self.builder.position_at_end(ok_bb);
            let ep = unsafe {
                self.builder
                    .build_in_bounds_gep(elem_llvm_ty, data_ptr, &[lane_idx], "vml.ep")
                    .map_err(b_err)?
            };
            let val = self
                .builder
                .build_load(elem_llvm_ty, ep, "vml.v")
                .map_err(b_err)?;
            if let Some(iv) = val.as_instruction_value() {
                self.attach_place_alias_md(iv, place);
            }
            let updated = self
                .builder
                .build_insert_element(acc, val, lane_i32, "vml.ins")
                .map_err(b_err)?;
            self.builder
                .build_unconditional_branch(done_bb)
                .map_err(b_err)?;

            self.builder.position_at_end(done_bb);
            let phi = self.builder.build_phi(vty, "vml.phi").map_err(b_err)?;
            phi.add_incoming(&[(&acc, pre_bb), (&updated, ok_bb)]);
            acc = phi.as_basic_value().into_vector_value();
        }
        Ok(acc)
    }

    /// Evaluates a unit-stride index (`iv`, `base + iv`, or `iv + base`) at lane 0,
    /// performs a single vector bounds check `idx0 + W <= len`, and returns the element pointer + vector type.
    fn lower_vec_unit_stride_ptr(
        &mut self,
        base: &'a HirPlace,
        index: &'a HirExpr,
        elem_ty: &Ty,
        vctx: &mut VecCtx<'ctx>,
    ) -> Result<(PointerValue<'ctx>, VectorType<'ctx>), CodegenError> {
        let i64_t = self.ctx.i64_type();
        let (idx0, data_ptr, len_val) = self.lower_vec_unit_stride_base(base, index, vctx)?;

        let idx_le = self
            .builder
            .build_int_compare(IntPredicate::ULE, idx0, len_val, "v.le")
            .map_err(b_err)?;
        let rem = self
            .builder
            .build_int_sub(len_val, idx0, "v.rem")
            .map_err(b_err)?;
        let has_w = self
            .builder
            .build_int_compare(
                IntPredicate::UGE,
                rem,
                i64_t.const_int(vctx.width as u64, false),
                "v.w",
            )
            .map_err(b_err)?;
        let in_bounds = self
            .builder
            .build_and(idx_le, has_w, "v.ib")
            .map_err(b_err)?;
        let fn_val = self.current_fn();
        let ok_bb = self.ctx.append_basic_block(fn_val, "v.ok");
        let oob_bb = self.ctx.append_basic_block(fn_val, "v.oob");
        self.builder
            .build_conditional_branch(in_bounds, ok_bb, oob_bb)
            .map_err(b_err)?;
        self.builder.position_at_end(oob_bb);
        self.emit_flush_and_trap()?;
        self.builder.position_at_end(ok_bb);

        let elem_llvm_ty = self.lower_ty(elem_ty);
        let elem_ptr = unsafe {
            self.builder
                .build_in_bounds_gep(elem_llvm_ty, data_ptr, &[idx0], "velem")
                .map_err(b_err)?
        };
        let vty = self.vec_type_for(elem_ty, vctx.width);
        Ok((elem_ptr, vty))
    }

    /// Self-contained uniform place-pointer lowering for `vector for`.
    fn lower_vec_uniform_place_ptr(
        &mut self,
        place: &'a HirPlace,
        vctx: &VecCtx<'ctx>,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        match &place.kind {
            HirPlaceKind::Local(id) => {
                if let Some(&sptr) = vctx.scalar_locals.get(id) {
                    return Ok(sptr);
                }
                let slot = vctx.hir_locals[*id];
                if vctx.hir_borrows[*id] {
                    Ok(self
                        .builder
                        .build_load(ptr_t, slot, "vf.bptr")
                        .map_err(b_err)?
                        .into_pointer_value())
                } else {
                    Ok(slot)
                }
            }
            HirPlaceKind::Field { base, field_idx } => {
                let bp = self.lower_vec_uniform_place_ptr(base, vctx)?;
                match &base.ty {
                    Ty::Struct(sid) => {
                        let sty = self.struct_types[*sid];
                        let llvm_fi = self.struct_field_indices[*sid][*field_idx];
                        self.builder
                            .build_struct_gep(sty, bp, llvm_fi, "vf.fld")
                            .map_err(b_err)
                    }
                    Ty::Tuple(_) => {
                        let tty = self.lower_ty(&base.ty).into_struct_type();
                        self.builder
                            .build_struct_gep(tty, bp, *field_idx as u32, "vf.tup")
                            .map_err(b_err)
                    }
                    _ => Err(CodegenError(format!(
                        "unsupported uniform field base type in vector for: {:?}",
                        base.ty
                    ))),
                }
            }
            HirPlaceKind::TupleIndex { base, index } => {
                let bp = self.lower_vec_uniform_place_ptr(base, vctx)?;
                let tty = self.lower_ty(&base.ty).into_struct_type();
                self.builder
                    .build_struct_gep(tty, bp, *index as u32, "vf.tup")
                    .map_err(b_err)
            }
            HirPlaceKind::Call { .. } => {
                Err(CodegenError("place result in a vector loop".into()))
            }
            HirPlaceKind::DerefCapture(base) => {
                let bp = self.lower_vec_uniform_place_ptr(base, vctx)?;
                Ok(self
                    .builder
                    .build_load(ptr_t, bp, "vf.deref")
                    .map_err(b_err)?
                    .into_pointer_value())
            }
            HirPlaceKind::Index { base, index } => {
                let base_ptr = self.lower_vec_uniform_place_ptr(base, vctx)?;
                let raw_idx = self.lower_vec_uniform_expr(index, vctx)?.into_int_value();
                let idx_i64 = if raw_idx.get_type().get_bit_width() == 64 {
                    raw_idx
                } else if index.ty.is_unsigned_int() {
                    self.builder
                        .build_int_z_extend(raw_idx, i64_t, "vf.u.zext")
                        .map_err(b_err)?
                } else {
                    self.builder
                        .build_int_s_extend(raw_idx, i64_t, "vf.u.sext")
                        .map_err(b_err)?
                };
                let (data_ptr, len_val) = match &base.ty {
                    Ty::Array { len, .. } => (base_ptr, i64_t.const_int(*len as u64, false)),
                    Ty::Slice(_) | Ty::SliceMut(_) => {
                        let fat = self
                            .builder
                            .build_load(self.fat_ptr_type(), base_ptr, "vf.usl.fat")
                            .map_err(b_err)?
                            .into_struct_value();
                        let dp = self
                            .builder
                            .build_extract_value(fat, 0, "vf.usl.p")
                            .map_err(b_err)?
                            .into_pointer_value();
                        let sl = self
                            .builder
                            .build_extract_value(fat, 1, "vf.usl.l")
                            .map_err(b_err)?
                            .into_int_value();
                        (dp, sl)
                    }
                    Ty::Struct(sid) if self.hir.is_list(*sid) => {
                        let list_ty = self.struct_types[*sid];
                        let pf = self
                            .builder
                            .build_struct_gep(list_ty, base_ptr, 0, "vf.ul.p.ptr")
                            .map_err(b_err)?;
                        let lf = self
                            .builder
                            .build_struct_gep(list_ty, base_ptr, 1, "vf.ul.l.ptr")
                            .map_err(b_err)?;
                        let dp = self
                            .builder
                            .build_load(ptr_t, pf, "vf.ul.p")
                            .map_err(b_err)?
                            .into_pointer_value();
                        let ll = self
                            .builder
                            .build_load(i64_t, lf, "vf.ul.l")
                            .map_err(b_err)?
                            .into_int_value();
                        (dp, ll)
                    }
                    _ => {
                        return Err(CodegenError(format!(
                            "unsupported uniform index base type in vector for: {:?}",
                            base.ty
                        )));
                    }
                };
                let in_bounds = self
                    .builder
                    .build_int_compare(IntPredicate::ULT, idx_i64, len_val, "vf.u.ib")
                    .map_err(b_err)?;
                let fn_val = self.current_fn();
                let ok_bb = self.ctx.append_basic_block(fn_val, "vf.u.ok");
                let oob_bb = self.ctx.append_basic_block(fn_val, "vf.u.oob");
                let br = self
                    .builder
                    .build_conditional_branch(in_bounds, ok_bb, oob_bb)
                    .map_err(b_err)?;
                self.attach_branch_weights(br, 2000, 1);
                self.builder.position_at_end(oob_bb);
                self.emit_flush_and_trap()?;
                self.builder.position_at_end(ok_bb);

                let elem_llvm_ty = self.lower_ty(&place.ty);
                unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_llvm_ty, data_ptr, &[idx_i64], "vf.u.elem")
                        .map_err(b_err)
                }
            }
        }
    }

    /// Self-contained uniform scalar expression lowering for `vector for` (inner loop bounds,
    /// promoted scalar counters, and uniform index expressions).
    fn lower_vec_uniform_expr(
        &mut self,
        expr: &'a HirExpr,
        vctx: &VecCtx<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        match &expr.kind {
            HirExprKind::IntLit(v) => {
                let ty = self.lower_ty(&expr.ty).into_int_type();
                Ok(ty.const_int(*v as u64, !expr.ty.is_unsigned_int()).into())
            }
            HirExprKind::UsizeLit(v) => Ok(self.ctx.i64_type().const_int(*v, false).into()),
            HirExprKind::FloatLit(v) => {
                let ty = self.lower_ty(&expr.ty).into_float_type();
                Ok(ty.const_float(*v).into())
            }
            HirExprKind::BoolLit(v) => Ok(self.ctx.bool_type().const_int(*v as u64, false).into()),
            HirExprKind::Place(place) => {
                let ptr = self.lower_vec_uniform_place_ptr(place, vctx)?;
                let lty = self.lower_ty(&place.ty);
                self.builder.build_load(lty, ptr, "vf.u.ld").map_err(b_err)
            }
            HirExprKind::Unary { op, expr: inner } => {
                let v = self.lower_vec_uniform_expr(inner, vctx)?;
                match op {
                    UnaryOp::Neg => {
                        if inner.ty.is_float() {
                            Ok(self
                                .builder
                                .build_float_neg(v.into_float_value(), "vf.u.fneg")
                                .map_err(b_err)?
                                .into())
                        } else {
                            Ok(self
                                .builder
                                .build_int_neg(v.into_int_value(), "vf.u.ineg")
                                .map_err(b_err)?
                                .into())
                        }
                    }
                    UnaryOp::Not => Ok(self
                        .builder
                        .build_not(v.into_int_value(), "vf.u.not")
                        .map_err(b_err)?
                        .into()),
                }
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                let lv = self.lower_vec_uniform_expr(lhs, vctx)?;
                let rv = self.lower_vec_uniform_expr(rhs, vctx)?;
                if lhs.ty.is_float() {
                    let (lf, rf) = (lv.into_float_value(), rv.into_float_value());
                    let res: BasicValueEnum<'ctx> = match op {
                        BinOp::Add => self.builder.build_float_add(lf, rf, "vf.u.fa").map_err(b_err)?.into(),
                        BinOp::Sub => self.builder.build_float_sub(lf, rf, "vf.u.fs").map_err(b_err)?.into(),
                        BinOp::Mul => self.builder.build_float_mul(lf, rf, "vf.u.fm").map_err(b_err)?.into(),
                        BinOp::Div => self.builder.build_float_div(lf, rf, "vf.u.fd").map_err(b_err)?.into(),
                        BinOp::Rem => self.builder.build_float_rem(lf, rf, "vf.u.fr").map_err(b_err)?.into(),
                        BinOp::Eq => self.builder.build_float_compare(FloatPredicate::OEQ, lf, rf, "vf.u.feq").map_err(b_err)?.into(),
                        BinOp::Ne => self.builder.build_float_compare(FloatPredicate::UNE, lf, rf, "vf.u.fne").map_err(b_err)?.into(),
                        BinOp::Lt => self.builder.build_float_compare(FloatPredicate::OLT, lf, rf, "vf.u.flt").map_err(b_err)?.into(),
                        BinOp::Le => self.builder.build_float_compare(FloatPredicate::OLE, lf, rf, "vf.u.fle").map_err(b_err)?.into(),
                        BinOp::Gt => self.builder.build_float_compare(FloatPredicate::OGT, lf, rf, "vf.u.fgt").map_err(b_err)?.into(),
                        BinOp::Ge => self.builder.build_float_compare(FloatPredicate::OGE, lf, rf, "vf.u.fge").map_err(b_err)?.into(),
                        _ => return Err(CodegenError(format!("unsupported float op {op:?} in vector for"))),
                    };
                    Ok(res)
                } else {
                    let (li, ri) = (lv.into_int_value(), rv.into_int_value());
                    let uns = lhs.ty.is_unsigned_int();
                    let res: BasicValueEnum<'ctx> = match op {
                        BinOp::Add => self.builder.build_int_add(li, ri, "vf.u.ia").map_err(b_err)?.into(),
                        BinOp::Sub => self.builder.build_int_sub(li, ri, "vf.u.is").map_err(b_err)?.into(),
                        BinOp::Mul => self.builder.build_int_mul(li, ri, "vf.u.im").map_err(b_err)?.into(),
                        BinOp::Div => if uns {
                            self.builder.build_int_unsigned_div(li, ri, "vf.u.ud").map_err(b_err)?.into()
                        } else {
                            self.builder.build_int_signed_div(li, ri, "vf.u.sd").map_err(b_err)?.into()
                        },
                        BinOp::Rem => if uns {
                            self.builder.build_int_unsigned_rem(li, ri, "vf.u.ur").map_err(b_err)?.into()
                        } else {
                            self.builder.build_int_signed_rem(li, ri, "vf.u.sr").map_err(b_err)?.into()
                        },
                        BinOp::BitAnd | BinOp::And => self.builder.build_and(li, ri, "vf.u.and").map_err(b_err)?.into(),
                        BinOp::BitOr | BinOp::Or => self.builder.build_or(li, ri, "vf.u.or").map_err(b_err)?.into(),
                        BinOp::BitXor => self.builder.build_xor(li, ri, "vf.u.xor").map_err(b_err)?.into(),
                        BinOp::Shl => {
                            let sh = self.lower_shift_amount(li, ri, &lhs.ty, &rhs.ty)?;
                            self.builder.build_left_shift(li, sh, "vf.u.shl").map_err(b_err)?.into()
                        }
                        BinOp::Shr => {
                            let sh = self.lower_shift_amount(li, ri, &lhs.ty, &rhs.ty)?;
                            self.builder.build_right_shift(li, sh, !uns, "vf.u.shr").map_err(b_err)?.into()
                        }
                        BinOp::Eq => self.builder.build_int_compare(IntPredicate::EQ, li, ri, "vf.u.eq").map_err(b_err)?.into(),
                        BinOp::Ne => self.builder.build_int_compare(IntPredicate::NE, li, ri, "vf.u.ne").map_err(b_err)?.into(),
                        BinOp::Lt => self.builder.build_int_compare(if uns { IntPredicate::ULT } else { IntPredicate::SLT }, li, ri, "vf.u.lt").map_err(b_err)?.into(),
                        BinOp::Le => self.builder.build_int_compare(if uns { IntPredicate::ULE } else { IntPredicate::SLE }, li, ri, "vf.u.le").map_err(b_err)?.into(),
                        BinOp::Gt => self.builder.build_int_compare(if uns { IntPredicate::UGT } else { IntPredicate::SGT }, li, ri, "vf.u.gt").map_err(b_err)?.into(),
                        BinOp::Ge => self.builder.build_int_compare(if uns { IntPredicate::UGE } else { IntPredicate::SGE }, li, ri, "vf.u.ge").map_err(b_err)?.into(),
                    };
                    Ok(res)
                }
            }
            HirExprKind::Cast { expr: inner, to: target, .. } => {
                let v = self.lower_vec_uniform_expr(inner, vctx)?;
                let dst_ty = self.lower_ty(target);
                if inner.ty.is_int() && target.is_int() {
                    let iv = v.into_int_value();
                    let dst_it = dst_ty.into_int_type();
                    let sb = iv.get_type().get_bit_width();
                    let db = dst_it.get_bit_width();
                    if db < sb {
                        Ok(self.builder.build_int_truncate(iv, dst_it, "vf.u.tr").map_err(b_err)?.into())
                    } else if db > sb {
                        if inner.ty.is_unsigned_int() {
                            Ok(self.builder.build_int_z_extend(iv, dst_it, "vf.u.zx").map_err(b_err)?.into())
                        } else {
                            Ok(self.builder.build_int_s_extend(iv, dst_it, "vf.u.sx").map_err(b_err)?.into())
                        }
                    } else {
                        Ok(iv.into())
                    }
                } else if inner.ty.is_int() && target.is_float() {
                    let iv = v.into_int_value();
                    let dst_ft = dst_ty.into_float_type();
                    if inner.ty.is_unsigned_int() {
                        Ok(self.builder.build_unsigned_int_to_float(iv, dst_ft, "vf.u.uitof").map_err(b_err)?.into())
                    } else {
                        Ok(self.builder.build_signed_int_to_float(iv, dst_ft, "vf.u.sitof").map_err(b_err)?.into())
                    }
                } else if inner.ty.is_float() && target.is_int() {
                    let fv = v.into_float_value();
                    let dst_it = dst_ty.into_int_type();
                    if target.is_unsigned_int() {
                        Ok(self.builder.build_float_to_unsigned_int(fv, dst_it, "vf.u.ftoui").map_err(b_err)?.into())
                    } else {
                        Ok(self.builder.build_float_to_signed_int(fv, dst_it, "vf.u.ftosi").map_err(b_err)?.into())
                    }
                } else if inner.ty.is_float() && target.is_float() {
                    Ok(self
                        .builder
                        .build_float_cast(v.into_float_value(), dst_ty.into_float_type(), "vf.u.fcast")
                        .map_err(b_err)?
                        .into())
                } else {
                    Ok(v)
                }
            }
            HirExprKind::Call {
                callee:
                    HirCallee::Builtin(Builtin::SliceLen(_) | Builtin::SliceMutLen(_) | Builtin::StrLen),
                args,
            } => {
                let HirArg::Value(arg_expr) = &args[0] else {
                    unreachable!();
                };
                let fat = self.lower_vec_uniform_expr(arg_expr, vctx)?.into_struct_value();
                self.builder.build_extract_value(fat, 1, "vf.u.len").map_err(b_err)
            }
            HirExprKind::Call {
                callee: HirCallee::Fn(fid),
                args,
            } => {
                let callee_fn = self.resolve_mv_helper(*fid);
                let mut llvm_args: Vec<inkwell::values::BasicMetadataValueEnum<'ctx>> =
                    Vec::with_capacity(args.len());
                for (i, a) in args.iter().enumerate() {
                    let p = &self.hir.functions[*fid].params[i];
                    match a {
                        HirArg::Inout(pl) => {
                            llvm_args.push(self.lower_vec_uniform_place_ptr(pl, vctx)?.into());
                        }
                        HirArg::Value(ae) => {
                            if !self.hir.functions[*fid].is_c_abi && p.ty.is_aggregate() {
                                if let HirExprKind::Place(pl) = &ae.kind {
                                    llvm_args.push(self.lower_vec_uniform_place_ptr(pl, vctx)?.into());
                                } else {
                                    let v = self.lower_vec_uniform_expr(ae, vctx)?;
                                    let tmp = self.build_entry_alloca(v.get_type(), "vf.u.arg")?;
                                    self.builder.build_store(tmp, v).map_err(b_err)?;
                                    llvm_args.push(tmp.into());
                                }
                            } else {
                                llvm_args.push(self.lower_vec_uniform_expr(ae, vctx)?.into());
                            }
                        }
                    }
                }
                let call = self
                    .builder
                    .build_call(callee_fn, &llvm_args, "vf.u.call")
                    .map_err(b_err)?;
                Ok(call.try_as_basic_value().basic().unwrap())
            }
            HirExprKind::Block(b) | HirExprKind::Relaxed(b) if b.stmts.is_empty() => {
                self.lower_vec_uniform_expr(b.tail.as_deref().unwrap(), vctx)
            }
            _ => Err(CodegenError(format!(
                "unsupported uniform expression in vector for: {:?}",
                expr.kind
            ))),
        }
    }
}
