use inkwell::basic_block::BasicBlock;
use inkwell::types::{BasicMetadataTypeEnum, BasicType};
use inkwell::values::{BasicMetadataValueEnum, BasicValue, BasicValueEnum, FunctionValue, PointerValue};
use inkwell::AddressSpace;

use ks_mir::{MirArg, MirBody, MirCallee, Operand, Place};
use ks_sema::{Builtin, HirFn, Ty};
use ks_syntax::ParamConv;

use crate::CodegenError;

use super::{b_err, mir_operand_ty, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_mir_call(
        &mut self,
        hir_fn: &'a HirFn,
        callee: &MirCallee,
        args: &[MirArg],
        destination: Option<&Place>,
        target: Option<ks_mir::BasicBlockId>,
        mir: &MirBody,
        mir_locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        mir_bbs: &[BasicBlock<'ctx>],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        match callee {
            MirCallee::Fn(fid) => {
                let callee_fn = &self.hir.functions[*fid];
                let callee_sret = super::types::fn_uses_sret(callee_fn, self.hir);
                let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    Vec::with_capacity(args.len() + usize::from(callee_sret));

                if callee_sret {
                    let sret_ptr = if let Some(dst) = destination {
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?
                            .0
                    } else {
                        self.build_entry_alloca_for_ty(&callee_fn.ret_ty, "mir.sret.discard")?
                    };
                    llvm_args.push(sret_ptr.into());
                }

                for (param, a) in callee_fn.params.iter().zip(args.iter()) {
                    match a {
                        MirArg::Inout(p) => {
                            let (ptr, _) =
                                self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                            llvm_args.push(ptr.into());
                        }
                        MirArg::Operand(op) => {
                            if !callee_fn.is_c_abi && param.ty.is_aggregate() {
                                let ptr = match op {
                                    Operand::Copy(p) | Operand::Move(p)
                                        if matches!(param.conv, ParamConv::Let)
                                            && self.split_soa_whole_elem_place(p, mir).is_none()
                                            && (!callee_sret
                                                || destination.is_none_or(|d| d.local != p.local)) =>
                                    {
                                        self.mir_place_ptr(
                                            p,
                                            mir,
                                            mir_locals,
                                            borrow_ptr_slots,
                                            fn_val,
                                        )?
                                        .0
                                    }
                                    other => {
                                        let slot = self.build_entry_alloca_for_ty(
                                            &param.ty,
                                            "mir.arg.agg",
                                        )?;
                                        let val = self.lower_mir_operand(
                                            other,
                                            mir,
                                            mir_locals,
                                            borrow_ptr_slots,
                                            fn_val,
                                        )?;
                                        self.builder.build_store(slot, val).map_err(b_err)?;
                                        slot
                                    }
                                };
                                llvm_args.push(ptr.into());
                            } else {
                                llvm_args.push(
                                    self.lower_mir_operand(
                                        op,
                                        mir,
                                        mir_locals,
                                        borrow_ptr_slots,
                                        fn_val,
                                    )?
                                    .into(),
                                );
                            }
                        }
                    }
                }

                let is_closure = || self.hir.closures.iter().any(|c| c.call_fn_id == *fid);
                let callee_fv = if self.cur_mv_clone.is_some() && is_closure() {
                    self.resolve_mv_helper(*fid)
                } else {
                    self.fn_values[*fid]
                };
                let call = self
                    .builder
                    .build_call(callee_fv, &llvm_args, "call")
                    .map_err(b_err)?;
                if !callee_sret
                    && let Some(dst) = destination
                    && let Some(val) = call.try_as_basic_value().basic()
                {
                    let (ptr, _) =
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    if dst.ty.is_aggregate() {
                        self.store_scalarized(val, ptr)?;
                    } else {
                        self.builder.build_store(ptr, val).map_err(b_err)?;
                    }
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                } else {
                    self.builder.build_unreachable().map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::ExternFn(ef_id) => {
                let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    Vec::with_capacity(args.len());
                for a in args {
                    match a {
                        MirArg::Operand(op) => {
                            llvm_args.push(
                                self.lower_mir_operand(
                                    op,
                                    mir,
                                    mir_locals,
                                    borrow_ptr_slots,
                                    fn_val,
                                )?
                                .into(),
                            );
                        }
                        MirArg::Inout(p) => {
                            let (ptr, _) =
                                self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                            llvm_args.push(ptr.into());
                        }
                    }
                }
                let call = self
                    .builder
                    .build_call(self.extern_fn_values[*ef_id], &llvm_args, "ecall")
                    .map_err(b_err)?;
                if let Some(dst) = destination
                    && let Some(val) = call.try_as_basic_value().basic()
                {
                    let (ptr, _) =
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder.build_store(ptr, val).map_err(b_err)?;
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                } else {
                    self.builder.build_unreachable().map_err(b_err)?;
                }
                Ok(())
            }
            MirCallee::Builtin(b) => match b {
                Builtin::ColdPath => {
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    } else {
                        self.builder.build_unreachable().map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::Sqrt => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let v =
                        self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    let call = self
                        .builder
                        .build_call(self.llvm_sqrt_f64, &[v.into()], "sqrt")
                        .map_err(b_err)?
                        .try_as_basic_value()
                        .basic()
                        .unwrap();
                    self.apply_relaxed_fmf(call.into_float_value());
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, call).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::Assert => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let cond = self
                        .lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_int_value();
                    let ok_bb = mir_bbs[target.unwrap().0 as usize];
                    let fail_bb = self.ctx.append_basic_block(fn_val, "assert.fail");
                    let br = self
                        .builder
                        .build_conditional_branch(cond, ok_bb, fail_bb)
                        .map_err(b_err)?;
                    self.attach_branch_weights(br, 2000, 1);
                    self.builder.position_at_end(fail_bb);
                    self.emit_flush_and_trap()?;
                    Ok(())
                }
                Builtin::SliceLen(_) | Builtin::SliceMutLen(_) | Builtin::StrLen => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let fat = self
                        .lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_struct_value();
                    let len = self
                        .builder
                        .build_extract_value(fat, 1, "fat.len")
                        .map_err(b_err)?;
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, len).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::AllocCount | Builtin::DeallocCount => {
                    let i64_t = self.ctx.i64_type();
                    let global = if matches!(b, Builtin::AllocCount) {
                        self.alloc_fns.alloc_calls
                    } else {
                        self.alloc_fns.dealloc_calls
                    };
                    let val: BasicValueEnum<'ctx> = if let Some(g) = global {
                        let inst = self
                            .builder
                            .build_load(i64_t, g.as_pointer_value(), "acnt")
                            .map_err(b_err)?;
                        let iv = inst.as_instruction_value().unwrap();
                        let _ = iv.set_alignment(8);
                        iv.set_atomic_ordering(inkwell::AtomicOrdering::Acquire)
                            .map_err(b_err)?;
                        inst
                    } else {
                        i64_t.const_zero().into()
                    };
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, val).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::Abort | Builtin::CompileError => {
                    self.emit_flush_and_trap()?;
                    Ok(())
                }
                Builtin::IoPrint => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let val = self
                        .lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_struct_value();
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
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::IoPrintln => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let val = self
                        .lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                        .into_struct_value();
                    let s_ptr = self
                        .builder
                        .build_extract_value(val, 0, "pln.p")
                        .map_err(b_err)?;
                    let s_len = self
                        .builder
                        .build_extract_value(val, 1, "pln.l")
                        .map_err(b_err)?
                        .into_int_value();
                    let len_i32 = self
                        .builder
                        .build_int_truncate(s_len, self.ctx.i32_type(), "pln.l32")
                        .map_err(b_err)?;
                    let fmt = match self.fmt_str_ln {
                        Some(p) => p,
                        None => {
                            let g = self
                                .builder
                                .build_global_string_ptr("%.*s\n", "fmt_str_ln")
                                .map_err(b_err)?;
                            let p = g.as_pointer_value();
                            self.fmt_str_ln = Some(p);
                            p
                        }
                    };
                    self.builder
                        .build_call(self.printf, &[fmt.into(), len_i32.into(), s_ptr.into()], "")
                        .map_err(b_err)?;
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::ParSetThreads => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let n = self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder
                        .build_call(self.pool_fns.set_threads, &[n.into()], "")
                        .map_err(b_err)?;
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::ParNumThreads => {
                    let c = self
                        .builder
                        .build_call(self.pool_fns.num_threads, &[], "nt")
                        .map_err(b_err)?
                        .try_as_basic_value()
                        .basic()
                        .unwrap();
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, c).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::TaskGroupNew => {
                    let c = self
                        .builder
                        .build_call(self.pool_fns.tg_create, &[], "tg")
                        .map_err(b_err)?
                        .try_as_basic_value()
                        .basic()
                        .unwrap();
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, c).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::TaskGroupWait => {
                    let MirArg::Operand(op) = &args[0] else {
                        unreachable!();
                    };
                    let v = self.lower_mir_operand(op, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    self.builder
                        .build_call(self.pool_fns.tg_wait, &[v.into()], "")
                        .map_err(b_err)?;
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::MemSizeOf(ty) => {
                    let v = self.ty_size_i64(ty);
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, v).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::MemAlignOf(ty) => {
                    let v = self.ctx.i64_type().const_int(self.ty_align(ty), false);
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, v).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::TyIsCopy(ty) => {
                    let v = self
                        .ctx
                        .bool_type()
                        .const_int(u64::from(!self.hir.ty_needs_drop(ty)), false);
                    if let Some(dst) = destination {
                        let (ptr, _) =
                            self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                        self.builder.build_store(ptr, v).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                Builtin::MemForget(_) => {
                    // Ownership was already consumed in MIR lowering (drop flag cleared).
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    }
                    Ok(())
                }
                other => {
                    let mut eval_args: Vec<super::EvalArg<'ctx>> = Vec::with_capacity(args.len());
                    for (i, a) in args.iter().enumerate() {
                        match a {
                            MirArg::Inout(p) => {
                                let (ptr, _) = self.mir_place_ptr(
                                    p,
                                    mir,
                                    mir_locals,
                                    borrow_ptr_slots,
                                    fn_val,
                                )?;
                                eval_args.push(super::EvalArg::Ptr(ptr));
                            }
                            MirArg::Operand(op) => {
                                if matches!(other, Builtin::SyncAddrOf(_)) && i == 0 {
                                    let (Operand::Copy(p) | Operand::Move(p)) = op else {
                                        return Err(CodegenError(
                                            "MIR SyncAddrOf expects place operand".into(),
                                        ));
                                    };
                                    let (ptr, _) = self.mir_place_ptr(
                                        p,
                                        mir,
                                        mir_locals,
                                        borrow_ptr_slots,
                                        fn_val,
                                    )?;
                                    eval_args.push(super::EvalArg::Ptr(ptr));
                                } else {
                                    let v = self.lower_mir_operand(
                                        op,
                                        mir,
                                        mir_locals,
                                        borrow_ptr_slots,
                                        fn_val,
                                    )?;
                                    eval_args.push(super::EvalArg::Val(v));
                                }
                            }
                        }
                    }
                    let bargs: super::BuiltinArgs<'_, 'ctx> = &eval_args;
                    let ret_ty = destination.map(|d| d.ty.clone()).unwrap_or(Ty::Unit);
                    let res = match other {
                        Builtin::IoWriteFile => self.lower_io_write_file(bargs)?,
                        Builtin::IoReadFile => self.lower_io_read_file(bargs, &ret_ty)?,
                        Builtin::IoReadLine => self.lower_io_read_line(&ret_ty)?,
                        _ => self.lower_stage2_builtin(other, bargs)?,
                    };
                    if let (Some(dst), Some(val)) = (destination, res) {
                        let (ptr, _) = self.mir_place_ptr(
                            dst,
                            mir,
                            mir_locals,
                            borrow_ptr_slots,
                            fn_val,
                        )?;
                        self.builder.build_store(ptr, val).map_err(b_err)?;
                    }
                    if let Some(t) = target {
                        self.builder
                            .build_unconditional_branch(mir_bbs[t.0 as usize])
                            .map_err(b_err)?;
                    } else {
                        self.builder.build_unreachable().map_err(b_err)?;
                    }
                    Ok(())
                }
            },
            MirCallee::BoxedFn(callee_op) => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let bf = self
                    .lower_mir_operand(callee_op, mir, mir_locals, borrow_ptr_slots, fn_val)?
                    .into_struct_value();
                let call_ptr = self
                    .builder
                    .build_extract_value(bf, 0, "bf.call")
                    .map_err(b_err)?
                    .into_pointer_value();
                let env_ptr = self
                    .builder
                    .build_extract_value(bf, 2, "bf.env")
                    .map_err(b_err)?
                    .into_pointer_value();

                let ret_ty = destination.map(|d| d.ty.clone()).unwrap_or(Ty::Unit);
                let has_sret = super::types::ty_uses_sret(&ret_ty, self.hir);
                let mut param_tys: Vec<BasicMetadataTypeEnum<'ctx>> =
                    Vec::with_capacity(args.len() + 1 + usize::from(has_sret));
                let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    Vec::with_capacity(args.len() + 1 + usize::from(has_sret));
                if has_sret {
                    let sret_ptr = if let Some(dst) = destination {
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?.0
                    } else {
                        self.build_entry_alloca_for_ty(&ret_ty, "bf.sret.discard")?
                    };
                    param_tys.push(ptr_t.into());
                    llvm_args.push(sret_ptr.into());
                }
                param_tys.push(ptr_t.into());
                llvm_args.push(env_ptr.into());

                for a in args {
                    match a {
                        MirArg::Inout(p) => {
                            param_tys.push(ptr_t.into());
                            let (ptr, _) =
                                self.mir_place_ptr(p, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                            llvm_args.push(ptr.into());
                        }
                        MirArg::Operand(op) => {
                            let aty = mir_operand_ty(op).clone();
                            if aty.is_aggregate() {
                                param_tys.push(ptr_t.into());
                                let ptr = match op {
                                    Operand::Copy(p) | Operand::Move(p)
                                        if !has_sret
                                            || destination.is_none_or(|d| d.local != p.local) =>
                                    {
                                        self.mir_place_ptr(
                                            p,
                                            mir,
                                            mir_locals,
                                            borrow_ptr_slots,
                                            fn_val,
                                        )?
                                        .0
                                    }
                                    other => {
                                        let slot = self.build_entry_alloca_for_ty(&aty, "bf.arg")?;
                                        let v = self.lower_mir_operand(
                                            other,
                                            mir,
                                            mir_locals,
                                            borrow_ptr_slots,
                                            fn_val,
                                        )?;
                                        self.builder.build_store(slot, v).map_err(b_err)?;
                                        slot
                                    }
                                };
                                llvm_args.push(ptr.into());
                            } else {
                                param_tys.push(self.lower_ty(&aty).into());
                                let v = self.lower_mir_operand(
                                    op,
                                    mir,
                                    mir_locals,
                                    borrow_ptr_slots,
                                    fn_val,
                                )?;
                                llvm_args.push(v.into());
                            }
                        }
                    }
                }

                let fn_ty = if has_sret || ret_ty == Ty::Unit {
                    self.ctx.void_type().fn_type(&param_tys, false)
                } else {
                    self.lower_ty(&ret_ty).fn_type(&param_tys, false)
                };
                let call = self
                    .builder
                    .build_indirect_call(fn_ty, call_ptr, &llvm_args, "bf.call")
                    .map_err(b_err)?;
                if !has_sret
                    && let Some(dst) = destination
                    && let Some(val) = call.try_as_basic_value().basic()
                {
                    let (ptr, _) =
                        self.mir_place_ptr(dst, mir, mir_locals, borrow_ptr_slots, fn_val)?;
                    if dst.ty.is_aggregate() {
                        self.store_scalarized(val, ptr)?;
                    } else {
                        self.builder.build_store(ptr, val).map_err(b_err)?;
                    }
                }
                if let Some(t) = target {
                    self.builder
                        .build_unconditional_branch(mir_bbs[t.0 as usize])
                        .map_err(b_err)?;
                }
                Ok(())
            }
            _ => self.lower_mir_special_call(
                hir_fn,
                callee,
                destination,
                target,
                mir,
                mir_locals,
                borrow_ptr_slots,
                mir_bbs,
                fn_val,
            ),
        }
    }
}