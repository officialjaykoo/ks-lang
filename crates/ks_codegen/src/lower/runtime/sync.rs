use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::values::{BasicValue, BasicValueEnum, FunctionValue, IntValue};
use inkwell::{AddressSpace, AtomicOrdering, AtomicRMWBinOp};

use ks_mir::{Builtin, Ty};

use super::super::stop::StopFn;
use super::{b_err, Lowerer};
use crate::CodegenError;

#[derive(Clone, Copy)]
pub(in crate::lower) struct SyncFns<'ctx> {
    pub(in crate::lower) thread_spawn: FunctionValue<'ctx>,
    pub(in crate::lower) thread_join: FunctionValue<'ctx>,
}

pub(in crate::lower) fn emit_sync_fns<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    stop: StopFn<'ctx>,
) -> Result<SyncFns<'ctx>, CodegenError> {
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    let i32_t = ctx.i32_type();
    let i64_t = ctx.i64_type();
    let void_t = ctx.void_type();

    #[cfg(windows)]
    {
        let create_thread = module.add_function(
            "CreateThread",
            ptr_t.fn_type(
                &[
                    ptr_t.into(),
                    i64_t.into(),
                    ptr_t.into(),
                    ptr_t.into(),
                    i32_t.into(),
                    ptr_t.into(),
                ],
                false,
            ),
            None,
        );
        let wait_single = module.add_function(
            "WaitForSingleObject",
            i32_t.fn_type(&[ptr_t.into(), i32_t.into()], false),
            None,
        );
        let close_handle =
            module.add_function("CloseHandle", i32_t.fn_type(&[ptr_t.into()], false), None);

        // __ks_thread_spawn(start_fn: ptr, arg: ptr) -> i64
        let thread_spawn = module.add_function(
            "__ks_thread_spawn",
            i64_t.fn_type(&[ptr_t.into(), ptr_t.into()], false),
            Some(Linkage::Private),
        );
        {
            let entry = ctx.append_basic_block(thread_spawn, "entry");
            let fail = ctx.append_basic_block(thread_spawn, "fail");
            let ok = ctx.append_basic_block(thread_spawn, "ok");
            builder.position_at_end(entry);
            let start_fn = thread_spawn.get_nth_param(0).unwrap();
            let arg = thread_spawn.get_nth_param(1).unwrap();
            let h = builder
                .build_call(
                    create_thread,
                    &[
                        ptr_t.const_null().into(),
                        i64_t.const_zero().into(),
                        start_fn.into(),
                        arg.into(),
                        i32_t.const_zero().into(),
                        ptr_t.const_null().into(),
                    ],
                    "th",
                )
                .map_err(b_err)?
                .try_as_basic_value()
                .basic()
                .unwrap()
                .into_pointer_value();
            let is_null = builder.build_is_null(h, "th.null").map_err(b_err)?;
            builder
                .build_conditional_branch(is_null, fail, ok)
                .map_err(b_err)?;
            builder.position_at_end(fail);
            let at = builder.build_global_string_ptr("the runtime", "stop.text").map_err(b_err)?.as_pointer_value();
            stop.emit(builder, "cannot start a thread", at, i64_t.const_zero())?;
            builder.position_at_end(ok);
            let h_int = builder.build_ptr_to_int(h, i64_t, "th.i").map_err(b_err)?;
            builder.build_return(Some(&h_int)).map_err(b_err)?;
        }

        // __ks_thread_join(h: i64)
        let thread_join = module.add_function(
            "__ks_thread_join",
            void_t.fn_type(&[i64_t.into()], false),
            Some(Linkage::Private),
        );
        {
            let entry = ctx.append_basic_block(thread_join, "entry");
            builder.position_at_end(entry);
            let h_int = thread_join.get_nth_param(0).unwrap().into_int_value();
            let h = builder.build_int_to_ptr(h_int, ptr_t, "th.p").map_err(b_err)?;
            builder
                .build_call(
                    wait_single,
                    &[h.into(), i32_t.const_int(0xFFFF_FFFFu64, false).into()],
                    "",
                )
                .map_err(b_err)?;
            builder.build_call(close_handle, &[h.into()], "").map_err(b_err)?;
            builder.build_return(None).map_err(b_err)?;
        }

        Ok(SyncFns {
            thread_spawn,
            thread_join,
        })
    }

    #[cfg(not(windows))]
    {
        let pthread_create = module.add_function(
            "pthread_create",
            i32_t.fn_type(&[ptr_t.into(), ptr_t.into(), ptr_t.into(), ptr_t.into()], false),
            None,
        );
        let pthread_join = module.add_function(
            "pthread_join",
            i32_t.fn_type(&[i64_t.into(), ptr_t.into()], false),
            None,
        );

        let thread_spawn = module.add_function(
            "__ks_thread_spawn",
            i64_t.fn_type(&[ptr_t.into(), ptr_t.into()], false),
            Some(Linkage::Private),
        );
        {
            let entry = ctx.append_basic_block(thread_spawn, "entry");
            let fail = ctx.append_basic_block(thread_spawn, "fail");
            let ok = ctx.append_basic_block(thread_spawn, "ok");
            builder.position_at_end(entry);
            let tid_slot = builder.build_alloca(i64_t, "tid").map_err(b_err)?;
            let start_fn = thread_spawn.get_nth_param(0).unwrap();
            let arg = thread_spawn.get_nth_param(1).unwrap();
            let rc = builder
                .build_call(
                    pthread_create,
                    &[
                        tid_slot.into(),
                        ptr_t.const_null().into(),
                        start_fn.into(),
                        arg.into(),
                    ],
                    "rc",
                )
                .map_err(b_err)?
                .try_as_basic_value()
                .basic()
                .unwrap()
                .into_int_value();
            let bad = builder
                .build_int_compare(inkwell::IntPredicate::NE, rc, i32_t.const_zero(), "bad")
                .map_err(b_err)?;
            builder
                .build_conditional_branch(bad, fail, ok)
                .map_err(b_err)?;
            builder.position_at_end(fail);
            let at = builder.build_global_string_ptr("the runtime", "stop.text").map_err(b_err)?.as_pointer_value();
            stop.emit(builder, "cannot start a thread", at, i64_t.const_zero())?;
            builder.position_at_end(ok);
            let tid = builder.build_load(i64_t, tid_slot, "tid.v").map_err(b_err)?;
            builder.build_return(Some(&tid)).map_err(b_err)?;
        }

        let thread_join = module.add_function(
            "__ks_thread_join",
            void_t.fn_type(&[i64_t.into()], false),
            Some(Linkage::Private),
        );
        {
            let entry = ctx.append_basic_block(thread_join, "entry");
            builder.position_at_end(entry);
            let tid = thread_join.get_nth_param(0).unwrap();
            builder
                .build_call(pthread_join, &[tid.into(), ptr_t.const_null().into()], "")
                .map_err(b_err)?;
            builder.build_return(None).map_err(b_err)?;
        }

        Ok(SyncFns {
            thread_spawn,
            thread_join,
        })
    }
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(in crate::lower) fn emit_thread_trampoline(
        &mut self,
        closure_id: usize,
        ret_ty: Option<&Ty>,
    ) -> Result<FunctionValue<'ctx>, CodegenError> {
        let base_name = if ret_ty.is_some() {
            format!("__ks_thread_tramp_{closure_id}")
        } else {
            format!("__ks_scope_tramp_{closure_id}")
        };
        let name = self.mv_trampoline_name(base_name);
        if let Some(existing) = self.module.get_function(&name) {
            return Ok(existing);
        }

        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        #[cfg(windows)]
        let tramp_ty = self.ctx.i32_type().fn_type(&[ptr_t.into()], false);
        #[cfg(not(windows))]
        let tramp_ty = ptr_t.fn_type(&[ptr_t.into()], false);

        let tramp = self
            .module
            .add_function(&name, tramp_ty, Some(Linkage::Private));
        self.stamp_mv_attrs_if_active(tramp);
        let saved_bb = self.builder.get_insert_block();
        let saved_dbg = self.builder.get_current_debug_location();
        self.builder.unset_current_debug_location();

        let entry = self.ctx.append_basic_block(tramp, "entry");
        self.builder.position_at_end(entry);

        let arg = tramp.get_nth_param(0).unwrap().into_pointer_value();
        let (call_fn_id, env_struct_id) = {
            let cls = &self.mir.closures[closure_id];
            (cls.call_fn_id, cls.env_struct_id)
        };
        let call_fn = self.resolve_mv_helper(call_fn_id);
        let env_ty = Ty::Struct(env_struct_id);

        let (env_ptr, cell) = if let Some(rt) = ret_ty {
            let i64_t = self.ctx.i64_type();
            let pkt_ty = self.ctx.struct_type(&[ptr_t.into(), ptr_t.into(), i64_t.into()], false);
            let cell = self.builder.build_struct_gep(pkt_ty, arg, 2, "pkt.cell").map_err(b_err)?;
            let cell = self.builder.build_load(i64_t, cell, "cell").map_err(b_err)?;
            let ep_gep = self
                .builder
                .build_struct_gep(pkt_ty, arg, 0, "pkt.env")
                .map_err(b_err)?;
            let rp_gep = self
                .builder
                .build_struct_gep(pkt_ty, arg, 1, "pkt.res")
                .map_err(b_err)?;
            let env_ptr = self
                .builder
                .build_load(ptr_t, ep_gep, "env.p")
                .map_err(b_err)?
                .into_pointer_value();
            let res_ptr = self
                .builder
                .build_load(ptr_t, rp_gep, "res.p")
                .map_err(b_err)?
                .into_pointer_value();
            self.builder
                .build_call(self.free, &[arg.into()], "")
                .map_err(b_err)?;

            if super::types::ty_uses_sret(rt, self.layouts) {
                self.builder
                    .build_call(call_fn, &[res_ptr.into(), env_ptr.into()], "")
                    .map_err(b_err)?;
            } else {
                let call = self
                    .builder
                    .build_call(call_fn, &[env_ptr.into()], "")
                    .map_err(b_err)?;
                if *rt != Ty::Unit {
                    if let Some(val) = call.try_as_basic_value().basic() {
                        self.builder.build_store(res_ptr, val).map_err(b_err)?;
                    }
                }
            }
            (env_ptr, Some(cell))
        } else {
            self.builder
                .build_call(call_fn, &[arg.into()], "")
                .map_err(b_err)?;
            (arg, None)
        };

        let env_size = self.ty_size_i64(&env_ty);
        let env_align = self
            .ctx
            .i64_type()
            .const_int(self.ty_align(&env_ty).max(16), false);
        self.builder
            .build_call(
                self.alloc_fns.dealloc,
                &[env_ptr.into(), env_size.into(), env_align.into()],
                "",
            )
            .map_err(b_err)?;

        if let Some(cell) = cell {
            // The handle waits for the end of the thread, so it takes care of the cell and the result.
            self.call_std_fn(self.mir.cell_fns.expect("a thread").done, &[cell.into()])?;
        }

        #[cfg(windows)]
        {
            let zero = self.ctx.i32_type().const_zero();
            self.builder.build_return(Some(&zero)).map_err(b_err)?;
        }
        #[cfg(not(windows))]
        {
            let null_p = ptr_t.const_null();
            self.builder.build_return(Some(&null_p)).map_err(b_err)?;
        }

        if let Some(bb) = saved_bb {
            self.builder.position_at_end(bb);
        }
        if let Some(loc) = saved_dbg {
            self.builder.set_current_debug_location(loc);
        }
        Ok(tramp)
    }

    pub(in crate::lower) fn lower_sync_builtin(
        &mut self,
        builtin: &Builtin,
        args: super::BuiltinArgs<'_, 'ctx>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let i32_t = self.ctx.i32_type();

        match builtin {
            Builtin::ThreadJoin => {
                let h = self.eval_builtin_val(args, 0)?;
                self.builder
                    .build_call(self.sync_fns.thread_join, &[h.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::SpinHint => {
                if cfg!(target_arch = "x86_64") {
                    let name = "llvm.x86.sse2.pause";
                    let pause = self.module.get_function(name).unwrap_or_else(|| {
                        let ty = self.ctx.void_type().fn_type(&[], false);
                        self.module.add_function(name, ty, None)
                    });
                    self.builder.build_call(pause, &[], "").map_err(b_err)?;
                }
                Ok(None)
            }
            Builtin::TaskPark => unreachable!("a wait ends its block"),
            Builtin::Cancels => unreachable!("a constant in the MIR"),
            Builtin::ThreadBlocks => Ok(None),
            Builtin::TaskCurrent => Ok(Some(match &self.poll {
                Some(p) => self.builder.build_ptr_to_int(p.task, self.ctx.i64_type(), "task").map_err(b_err)?.into(),
                None => return Err(CodegenError("internal error: only a function that waits knows its task".into())),
            })),
            Builtin::TaskRun => {
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());
                let mut at = |i: usize| {
                    let v = self.eval_builtin_val(args, i)?.into_int_value();
                    self.builder.build_int_to_ptr(v, ptr_t, "run.p").map_err(b_err)
                };
                let (code, frame, task) = (at(0)?, at(1)?, at(2)?);
                let ty = self.poll_fn_type();
                let call = self.builder.build_indirect_call(ty, code, &[frame.into(), task.into()], "run").map_err(b_err)?;
                Ok(call.try_as_basic_value().basic())
            }
            Builtin::CallC => {
                let word = self.ctx.i64_type();
                let mut vals = Vec::new();
                for i in 0..9 {
                    vals.push(self.eval_builtin_val(args, i)?.into_int_value());
                }
                let code = self
                    .builder
                    .build_int_to_ptr(vals[0], self.ctx.ptr_type(AddressSpace::default()), "c.fn")
                    .map_err(b_err)?;
                let ty = self.ctx.i32_type().fn_type(&[word.into(); 8], false);
                let words: Vec<_> = vals[1..].iter().map(|&v| v.into()).collect();
                let call = self.builder.build_indirect_call(ty, code, &words, "c.call").map_err(b_err)?;
                Ok(call.try_as_basic_value().basic())
            }
            Builtin::SchedState => {
                let name = "__ks_sched_state";
                let state = self.module.get_global(name).unwrap_or_else(|| {
                    let ty = self.ctx.i64_type().array_type(1024);
                    let g = self.module.add_global(ty, None, name);
                    g.set_linkage(Linkage::Private);
                    g.set_initializer(&ty.const_zero());
                    g.set_alignment(64);
                    g
                });
                let p = self.builder.build_ptr_to_int(state.as_pointer_value(), self.ctx.i64_type(), "sched").map_err(b_err)?;
                Ok(Some(p.into()))
            }
            Builtin::ThreadYield => {
                let name = if cfg!(windows) { "SwitchToThread" } else { "sched_yield" };
                let f = self.module.get_function(name).unwrap_or_else(|| {
                    let ty = self.ctx.i32_type().fn_type(&[], false);
                    self.module.add_function(name, ty, None)
                });
                self.builder.build_call(f, &[], "").map_err(b_err)?;
                Ok(None)
            }
            Builtin::SyncAddrOf(_) => {
                let ptr = self.eval_builtin_ptr(args, 0)?;
                let addr = self
                    .builder
                    .build_ptr_to_int(ptr, i64_t, "saddr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::AtomicFence => {
                let ord = self.eval_builtin_val(args, 0)?.into_int_value();
                self.emit_atomic_switch_void(ord, |this, ao| {
                    let fence_ord = match ao {
                        AtomicOrdering::Monotonic => AtomicOrdering::Acquire,
                        other => other,
                    };
                    this.builder.build_fence(fence_ord, false, "").map_err(b_err)?;
                    Ok(())
                })?;
                Ok(None)
            }
            Builtin::AtomicLoad(elem_ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let ord = self.eval_builtin_val(args, 1)?.into_int_value();
                let ptr = self.builder.build_int_to_ptr(addr, ptr_t, "ap").map_err(b_err)?;
                let llvm_t = self.lower_ty(elem_ty);
                let res = self.emit_atomic_switch_val(ord, llvm_t, |this, ao| {
                    let load_ord = match ao {
                        AtomicOrdering::Monotonic => AtomicOrdering::Monotonic,
                        AtomicOrdering::Acquire | AtomicOrdering::Release | AtomicOrdering::AcquireRelease => {
                            AtomicOrdering::Acquire
                        }
                        _ => AtomicOrdering::SequentiallyConsistent,
                    };
                    let inst = this.builder.build_load(llvm_t, ptr, "aload").map_err(b_err)?;
                    let iv = inst.as_instruction_value().unwrap();
                    let align = if matches!(elem_ty, Ty::U8 | Ty::Bool) { 1 } else { 8 };
                    let _ = iv.set_alignment(align);
                    iv.set_atomic_ordering(load_ord).map_err(b_err)?;
                    Ok(inst)
                })?;
                Ok(Some(res))
            }
            Builtin::AtomicStore(elem_ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let val = self.eval_builtin_val(args, 1)?;
                let ord = self.eval_builtin_val(args, 2)?.into_int_value();
                let ptr = self.builder.build_int_to_ptr(addr, ptr_t, "ap").map_err(b_err)?;
                let align = if matches!(elem_ty, Ty::U8 | Ty::Bool) { 1 } else { 8 };
                self.emit_atomic_switch_void(ord, |this, ao| {
                    let store_ord = match ao {
                        AtomicOrdering::Monotonic => AtomicOrdering::Monotonic,
                        AtomicOrdering::Release | AtomicOrdering::Acquire | AtomicOrdering::AcquireRelease => {
                            AtomicOrdering::Release
                        }
                        _ => AtomicOrdering::SequentiallyConsistent,
                    };
                    let inst = this.builder.build_store(ptr, val).map_err(b_err)?;
                    let _ = inst.set_alignment(align);
                    inst.set_atomic_ordering(store_ord).map_err(b_err)?;
                    Ok(())
                })?;
                Ok(None)
            }
            Builtin::AtomicSwap(elem_ty)
            | Builtin::AtomicFetchAdd(elem_ty)
            | Builtin::AtomicFetchSub(elem_ty) => {
                let op = match builtin {
                    Builtin::AtomicSwap(_) => AtomicRMWBinOp::Xchg,
                    Builtin::AtomicFetchAdd(_) => AtomicRMWBinOp::Add,
                    Builtin::AtomicFetchSub(_) => AtomicRMWBinOp::Sub,
                    _ => unreachable!(),
                };
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let val = self.eval_builtin_val(args, 1)?.into_int_value();
                let ord = self.eval_builtin_val(args, 2)?.into_int_value();
                let ptr = self.builder.build_int_to_ptr(addr, ptr_t, "ap").map_err(b_err)?;
                let llvm_t = self.lower_ty(elem_ty);
                let res = self.emit_atomic_switch_val(ord, llvm_t, |this, ao| {
                    let prev = this
                        .builder
                        .build_atomicrmw(op, ptr, val, ao)
                        .map_err(b_err)?;
                    Ok(prev.into())
                })?;
                Ok(Some(res))
            }
            Builtin::AtomicCmpXchg(elem_ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let cur = self.eval_builtin_val(args, 1)?.into_int_value();
                let new_v = self.eval_builtin_val(args, 2)?.into_int_value();
                let s_ord = self.eval_builtin_val(args, 3)?.into_int_value();
                let _f_ord = self.eval_builtin_val(args, 4)?.into_int_value();
                let ptr = self.builder.build_int_to_ptr(addr, ptr_t, "ap").map_err(b_err)?;
                let llvm_t = self.lower_ty(elem_ty);
                let tup_ty = self
                    .ctx
                    .struct_type(&[self.ctx.bool_type().into(), llvm_t], false);
                let res = self.emit_atomic_switch_val(s_ord, tup_ty.into(), |this, ao| {
                    let fail_ao = match ao {
                        AtomicOrdering::Monotonic | AtomicOrdering::Release => {
                            AtomicOrdering::Monotonic
                        }
                        AtomicOrdering::Acquire | AtomicOrdering::AcquireRelease => {
                            AtomicOrdering::Acquire
                        }
                        _ => AtomicOrdering::SequentiallyConsistent,
                    };
                    let pair = this
                        .builder
                        .build_cmpxchg(ptr, cur, new_v, ao, fail_ao)
                        .map_err(b_err)?;
                    let prev = this
                        .builder
                        .build_extract_value(pair, 0, "cx.prev")
                        .map_err(b_err)?;
                    let ok = this
                        .builder
                        .build_extract_value(pair, 1, "cx.ok")
                        .map_err(b_err)?;
                    let mut out = tup_ty.get_undef();
                    out = this
                        .builder
                        .build_insert_value(out, ok, 0, "cx.0")
                        .map_err(b_err)?
                        .into_struct_value();
                    out = this
                        .builder
                        .build_insert_value(out, prev, 1, "cx.1")
                        .map_err(b_err)?
                        .into_struct_value();
                    Ok(out.into())
                })?;
                let _ = i32_t;
                Ok(Some(res))
            }
            _ => unreachable!("unexpected builtin in lower_sync_builtin: {builtin:?}"),
        }
    }

    fn emit_atomic_switch_val<F>(
        &mut self,
        ord: IntValue<'ctx>,
        res_ty: inkwell::types::BasicTypeEnum<'ctx>,
        mut emit_op: F,
    ) -> Result<BasicValueEnum<'ctx>, CodegenError>
    where
        F: FnMut(&mut Self, AtomicOrdering) -> Result<BasicValueEnum<'ctx>, CodegenError>,
    {
        let i32_t = self.ctx.i32_type();
        let fn_val = self.current_fn();
        let b_rel = self.ctx.append_basic_block(fn_val, "ao.rel");
        let b_acq = self.ctx.append_basic_block(fn_val, "ao.acq");
        let b_rls = self.ctx.append_basic_block(fn_val, "ao.rls");
        let b_ar = self.ctx.append_basic_block(fn_val, "ao.ar");
        let b_sc = self.ctx.append_basic_block(fn_val, "ao.sc");
        let merge = self.ctx.append_basic_block(fn_val, "ao.merge");

        self.builder
            .build_switch(
                ord,
                b_sc,
                &[
                    (i32_t.const_int(0, false), b_rel),
                    (i32_t.const_int(1, false), b_acq),
                    (i32_t.const_int(2, false), b_rls),
                    (i32_t.const_int(3, false), b_ar),
                ],
            )
            .map_err(b_err)?;

        let cases = [
            (b_rel, AtomicOrdering::Monotonic),
            (b_acq, AtomicOrdering::Acquire),
            (b_rls, AtomicOrdering::Release),
            (b_ar, AtomicOrdering::AcquireRelease),
            (b_sc, AtomicOrdering::SequentiallyConsistent),
        ];
        let mut incoming: Vec<(BasicValueEnum<'ctx>, inkwell::basic_block::BasicBlock<'ctx>)> =
            Vec::with_capacity(5);
        for (bb, ao) in cases {
            self.builder.position_at_end(bb);
            let v = emit_op(self, ao)?;
            self.builder.build_unconditional_branch(merge).map_err(b_err)?;
            incoming.push((v, bb));
        }

        self.builder.position_at_end(merge);
        let phi = self.builder.build_phi(res_ty, "ao.v").map_err(b_err)?;
        for (v, bb) in incoming {
            phi.add_incoming(&[(&v, bb)]);
        }
        Ok(phi.as_basic_value())
    }

    fn emit_atomic_switch_void<F>(
        &mut self,
        ord: IntValue<'ctx>,
        mut emit_op: F,
    ) -> Result<(), CodegenError>
    where
        F: FnMut(&mut Self, AtomicOrdering) -> Result<(), CodegenError>,
    {
        let i32_t = self.ctx.i32_type();
        let fn_val = self.current_fn();
        let b_rel = self.ctx.append_basic_block(fn_val, "ao.rel");
        let b_acq = self.ctx.append_basic_block(fn_val, "ao.acq");
        let b_rls = self.ctx.append_basic_block(fn_val, "ao.rls");
        let b_ar = self.ctx.append_basic_block(fn_val, "ao.ar");
        let b_sc = self.ctx.append_basic_block(fn_val, "ao.sc");
        let merge = self.ctx.append_basic_block(fn_val, "ao.merge");

        self.builder
            .build_switch(
                ord,
                b_sc,
                &[
                    (i32_t.const_int(0, false), b_rel),
                    (i32_t.const_int(1, false), b_acq),
                    (i32_t.const_int(2, false), b_rls),
                    (i32_t.const_int(3, false), b_ar),
                ],
            )
            .map_err(b_err)?;

        for (bb, ao) in [
            (b_rel, AtomicOrdering::Monotonic),
            (b_acq, AtomicOrdering::Acquire),
            (b_rls, AtomicOrdering::Release),
            (b_ar, AtomicOrdering::AcquireRelease),
            (b_sc, AtomicOrdering::SequentiallyConsistent),
        ] {
            self.builder.position_at_end(bb);
            emit_op(self, ao)?;
            self.builder.build_unconditional_branch(merge).map_err(b_err)?;
        }
        self.builder.position_at_end(merge);
        Ok(())
    }
}
