use std::collections::HashMap;

use inkwell::context::Context;
use inkwell::values::BasicValueEnum;
use inkwell::IntPredicate;

use ks_sema::{HirBlock, HirExpr, HirExprKind, HirPlace, HirPlaceKind, HirStmt, Ty};
use ks_syntax::AssignOp;

use crate::CodegenError;

use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn lower_stmt(&mut self, stmt: &HirStmt) -> Result<(), CodegenError> {
        match stmt {
            HirStmt::Let { local_id, value } => {
                let ptr = self.locals[*local_id];
                self.lower_expr_into(value, ptr)?;
            }
            HirStmt::Assign { target, op, value } => self.lower_assign(target, *op, value)?,
            HirStmt::For {
                var_local,
                start,
                end,
                body,
            } => self.lower_for(*var_local, start, end, body)?,
            HirStmt::While { cond, body } => self.lower_while(cond, body)?,
            HirStmt::Loop { body } => self.lower_loop(body)?,
            HirStmt::Expr(e) => {
                let _ = self.lower_expr(e)?;
            }
        }
        Ok(())
    }

    fn lower_assign(
        &mut self,
        target: &HirPlace,
        op: AssignOp,
        value: &HirExpr,
    ) -> Result<(), CodegenError> {
        let ptr = self.lower_place_ptr(target)?;
        let rhs = self.lower_expr(value)?.unwrap();
        if op == AssignOp::Assign {
            self.builder.build_store(ptr, rhs).map_err(b_err)?;
            return Ok(());
        }
        let lty = self.lower_ty(&target.ty);
        let cur = self.builder.build_load(lty, ptr, "cur").map_err(b_err)?;
        let next: BasicValueEnum<'ctx> = match target.ty {
            Ty::F64 => {
                let l = cur.into_float_value();
                let r = rhs.into_float_value();
                match op {
                    AssignOp::AddAssign => self.builder.build_float_add(l, r, "fadd"),
                    AssignOp::SubAssign => self.builder.build_float_sub(l, r, "fsub"),
                    AssignOp::MulAssign => self.builder.build_float_mul(l, r, "fmul"),
                    AssignOp::DivAssign => self.builder.build_float_div(l, r, "fdiv"),
                    AssignOp::Assign => unreachable!(),
                }
                .map_err(b_err)?
                .into()
            }
            Ty::I64 | Ty::Usize | Ty::U8 => {
                let l = cur.into_int_value();
                let r = rhs.into_int_value();
                match op {
                    AssignOp::AddAssign => self.builder.build_int_add(l, r, "add"),
                    AssignOp::SubAssign => self.builder.build_int_sub(l, r, "sub"),
                    AssignOp::MulAssign => self.builder.build_int_mul(l, r, "mul"),
                    AssignOp::DivAssign => {
                        if matches!(target.ty, Ty::Usize | Ty::U8) {
                            self.builder.build_int_unsigned_div(l, r, "udiv")
                        } else {
                            self.builder.build_int_signed_div(l, r, "sdiv")
                        }
                    }
                    AssignOp::Assign => unreachable!(),
                }
                .map_err(b_err)?
                .into()
            }
            _ => unreachable!(),
        };
        self.builder.build_store(ptr, next).map_err(b_err)?;
        Ok(())
    }

    fn lower_for(
        &mut self,
        var_local: usize,
        start: &HirExpr,
        end: &HirExpr,
        body: &HirBlock,
    ) -> Result<(), CodegenError> {
        let s_val = self.lower_expr(start)?.unwrap().into_int_value();
        let e_val = self.lower_expr(end)?.unwrap().into_int_value();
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
        let i64_t = self.ctx.i64_type();
        let cur = self
            .builder
            .build_load(i64_t, var_ptr, "i")
            .map_err(b_err)?
            .into_int_value();
        let pred = if start.ty == Ty::Usize {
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
        let const_end = match &end.kind {
            HirExprKind::UsizeLit(n) => Some(*n),
            HirExprKind::IntLit(n) if *n >= 0 => Some(*n as u64),
            _ => None,
        };
        let prev_bound = if let Some(b) = const_end {
            self.loop_upper_bounds.insert(var_local, b)
        } else {
            None
        };
        self.loop_stack.push((latch, exit));
        self.lower_block(body)?;
        self.loop_stack.pop();
        if const_end.is_some() {
            if let Some(prev) = prev_bound {
                self.loop_upper_bounds.insert(var_local, prev);
            } else {
                self.loop_upper_bounds.remove(&var_local);
            }
        }
        if !self.current_block_terminated() {
            self.builder
                .build_unconditional_branch(latch)
                .map_err(b_err)?;
        }

        self.builder.position_at_end(latch);
        let cur2 = self
            .builder
            .build_load(i64_t, var_ptr, "i.cur")
            .map_err(b_err)?
            .into_int_value();
        let next = self
            .builder
            .build_int_add(cur2, i64_t.const_int(1, false), "i.next")
            .map_err(b_err)?;
        self.builder.build_store(var_ptr, next).map_err(b_err)?;
        let back_br = self
            .builder
            .build_unconditional_branch(header)
            .map_err(b_err)?;
        // General full-unroll hint for small comptime-bounded leaf loops (trip count <= 16).
        const FULL_UNROLL_LIMIT: u64 = 16;
        let start_nonneg =
            start.ty == Ty::Usize || matches!(start.kind, HirExprKind::IntLit(n) if n >= 0);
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

    fn lower_while(&mut self, cond: &HirExpr, body: &HirBlock) -> Result<(), CodegenError> {
        let fn_val = self.current_fn();
        let header = self.ctx.append_basic_block(fn_val, "while.hdr");
        let body_bb = self.ctx.append_basic_block(fn_val, "while.body");
        let exit = self.ctx.append_basic_block(fn_val, "while.exit");

        self.builder
            .build_unconditional_branch(header)
            .map_err(b_err)?;
        self.builder.position_at_end(header);
        let c = self.lower_expr(cond)?.unwrap().into_int_value();
        self.builder
            .build_conditional_branch(c, body_bb, exit)
            .map_err(b_err)?;

        self.builder.position_at_end(body_bb);
        self.loop_stack.push((header, exit));
        self.lower_block(body)?;
        self.loop_stack.pop();
        if !self.current_block_terminated() {
            self.builder
                .build_unconditional_branch(header)
                .map_err(b_err)?;
        }

        self.builder.position_at_end(exit);
        Ok(())
    }

    fn lower_loop(&mut self, body: &HirBlock) -> Result<(), CodegenError> {
        let fn_val = self.current_fn();
        let body_bb = self.ctx.append_basic_block(fn_val, "loop.body");
        let exit = self.ctx.append_basic_block(fn_val, "loop.exit");

        self.builder
            .build_unconditional_branch(body_bb)
            .map_err(b_err)?;
        self.builder.position_at_end(body_bb);
        self.loop_stack.push((body_bb, exit));
        self.lower_block(body)?;
        self.loop_stack.pop();
        if !self.current_block_terminated() {
            self.builder
                .build_unconditional_branch(body_bb)
                .map_err(b_err)?;
        }

        self.builder.position_at_end(exit);
        Ok(())
    }

    pub(super) fn lower_if(
        &mut self,
        expr_ty: &Ty,
        cond: &HirExpr,
        then_block: &HirBlock,
        else_branch: Option<&HirExpr>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let c = self.lower_expr(cond)?.unwrap().into_int_value();
        let fn_val = self.current_fn();
        let then_bb = self.ctx.append_basic_block(fn_val, "if.then");
        let else_bb = self.ctx.append_basic_block(fn_val, "if.else");
        let merge_bb = self.ctx.append_basic_block(fn_val, "if.merge");

        let result_slot = if *expr_ty != Ty::Unit {
            Some(self.build_entry_alloca(self.lower_ty(expr_ty), "if.res")?)
        } else {
            None
        };

        self.builder
            .build_conditional_branch(c, then_bb, else_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(then_bb);
        let tv = self.lower_block(then_block)?;
        if !self.current_block_terminated() {
            if let (Some(slot), Some(v)) = (result_slot, tv) {
                self.builder.build_store(slot, v).map_err(b_err)?;
            }
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(b_err)?;
        }

        self.builder.position_at_end(else_bb);
        if let Some(eb) = else_branch {
            let ev = self.lower_expr(eb)?;
            if !self.current_block_terminated() {
                if let (Some(slot), Some(v)) = (result_slot, ev) {
                    self.builder.build_store(slot, v).map_err(b_err)?;
                }
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(b_err)?;
            }
        } else {
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(b_err)?;
        }

        self.builder.position_at_end(merge_bb);
        if let Some(slot) = result_slot {
            let ty = self.lower_ty(expr_ty);
            Ok(Some(
                self.builder.build_load(ty, slot, "if.val").map_err(b_err)?,
            ))
        } else {
            Ok(None)
        }
    }
}

pub(super) fn is_index_proven_in_bounds(
    index: &HirExpr,
    len: usize,
    loop_upper_bounds: &HashMap<usize, u64>,
) -> bool {
    match &index.kind {
        HirExprKind::UsizeLit(k) => *k < len as u64,
        HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(id),
            ..
        }) => loop_upper_bounds
            .get(id)
            .is_some_and(|&bound| bound <= len as u64),
        _ => false,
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
        HirExprKind::Block(b) => block_contains_loop(b),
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
