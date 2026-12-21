use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::values::{BasicValue, BasicValueEnum, FunctionValue, IntValue, PointerValue};
use inkwell::{AddressSpace, AtomicOrdering, AtomicRMWBinOp, IntPredicate};

use ks_sema::{Builtin, HirArg, HirExpr, HirExprKind, Ty};

use super::{b_err, Lowerer};
use crate::CodegenError;

#[derive(Clone, Copy)]
pub(super) struct SyncFns<'ctx> {
    pub(super) thread_spawn: FunctionValue<'ctx>,
    pub(super) thread_join: FunctionValue<'ctx>,
    pub(super) mutex_lock_contended: FunctionValue<'ctx>,
    pub(super) mutex_wake: FunctionValue<'ctx>,
    pub(super) rwlock_new: FunctionValue<'ctx>,
    pub(super) rwlock_read: FunctionValue<'ctx>,
    pub(super) rwlock_write: FunctionValue<'ctx>,
    pub(super) rwlock_unlock_read: FunctionValue<'ctx>,
    pub(super) rwlock_unlock_write: FunctionValue<'ctx>,
    pub(super) rwlock_free: FunctionValue<'ctx>,
}

/// Emits out-of-line `cold noinline nounwind` futex mutex slow-path helpers:
/// - `__ks_mutex_lock_contended(ptr %p)`: short spin while `state == 1`, then CAS `0->1` or
///   swap to `2` (locked with waiters) and sleep via platform futex wait until acquired.
/// - `__ks_mutex_wake(ptr %p)`: wakes one waiting thread.
fn emit_futex_mutex_helpers<'ctx, FWait, FWake>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    mut emit_wait: FWait,
    mut emit_wake: FWake,
) -> Result<(FunctionValue<'ctx>, FunctionValue<'ctx>), CodegenError>
where
    FWait: FnMut(&Builder<'ctx>, PointerValue<'ctx>, PointerValue<'ctx>) -> Result<(), CodegenError>,
    FWake: FnMut(&Builder<'ctx>, PointerValue<'ctx>) -> Result<(), CodegenError>,
{
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    let i32_t = ctx.i32_type();
    let void_t = ctx.void_type();

    let cold_id = Attribute::get_named_enum_kind_id("cold");
    let noinline_id = Attribute::get_named_enum_kind_id("noinline");
    let nounwind_id = Attribute::get_named_enum_kind_id("nounwind");
    let mark_cold = |f: FunctionValue<'ctx>| {
        f.add_attribute(AttributeLoc::Function, ctx.create_enum_attribute(cold_id, 0));
        f.add_attribute(
            AttributeLoc::Function,
            ctx.create_enum_attribute(noinline_id, 0),
        );
        f.add_attribute(
            AttributeLoc::Function,
            ctx.create_enum_attribute(nounwind_id, 0),
        );
    };

    #[cfg(target_arch = "x86_64")]
    let pause_fn = module
        .get_function("llvm.x86.sse2.pause")
        .unwrap_or_else(|| {
            module.add_function("llvm.x86.sse2.pause", void_t.fn_type(&[], false), None)
        });

    let lock_contended = module.add_function(
        "__ks_mutex_lock_contended",
        void_t.fn_type(&[ptr_t.into()], false),
        Some(Linkage::Private),
    );
    mark_cold(lock_contended);
    {
        let entry = ctx.append_basic_block(lock_contended, "entry");
        let spin1_hdr = ctx.append_basic_block(lock_contended, "spin1.hdr");
        let spin1_body = ctx.append_basic_block(lock_contended, "spin1.body");
        let spin1_done = ctx.append_basic_block(lock_contended, "spin1.done");
        let try_acq = ctx.append_basic_block(lock_contended, "try.acq");
        let wait_loop = ctx.append_basic_block(lock_contended, "wait.loop");
        let do_swap = ctx.append_basic_block(lock_contended, "do.swap");
        let do_wait = ctx.append_basic_block(lock_contended, "do.wait");
        let spin2_hdr = ctx.append_basic_block(lock_contended, "spin2.hdr");
        let spin2_body = ctx.append_basic_block(lock_contended, "spin2.body");
        let ret_bb = ctx.append_basic_block(lock_contended, "ret");

        let p = lock_contended.get_nth_param(0).unwrap().into_pointer_value();
        let c0 = i32_t.const_zero();
        let c1 = i32_t.const_int(1, false);
        let c2 = i32_t.const_int(2, false);
        let c100 = i32_t.const_int(100, false);

        builder.position_at_end(entry);
        let state_slot = builder.build_alloca(i32_t, "state").map_err(b_err)?;
        let spin_slot = builder.build_alloca(i32_t, "spin").map_err(b_err)?;
        let expected_slot = builder.build_alloca(i32_t, "exp2").map_err(b_err)?;
        builder.build_store(expected_slot, c2).map_err(b_err)?;
        builder.build_store(spin_slot, c100).map_err(b_err)?;
        builder.build_unconditional_branch(spin1_hdr).map_err(b_err)?;

        // Initial spin: up to 100 iterations while state == 1 (locked, no waiters).
        builder.position_at_end(spin1_hdr);
        let st1 = builder.build_load(i32_t, p, "st1").map_err(b_err)?;
        let st1_iv = st1.as_instruction_value().unwrap();
        let _ = st1_iv.set_alignment(4);
        st1_iv
            .set_atomic_ordering(AtomicOrdering::Monotonic)
            .map_err(b_err)?;
        let st1_val = st1.into_int_value();
        builder.build_store(state_slot, st1_val).map_err(b_err)?;
        let is_one1 = builder
            .build_int_compare(IntPredicate::EQ, st1_val, c1, "is1")
            .map_err(b_err)?;
        let rem1 = builder
            .build_load(i32_t, spin_slot, "rem1")
            .map_err(b_err)?
            .into_int_value();
        let has_spin1 = builder
            .build_int_compare(IntPredicate::NE, rem1, c0, "hs1")
            .map_err(b_err)?;
        let keep1 = builder.build_and(is_one1, has_spin1, "keep1").map_err(b_err)?;
        builder
            .build_conditional_branch(keep1, spin1_body, spin1_done)
            .map_err(b_err)?;

        builder.position_at_end(spin1_body);
        #[cfg(target_arch = "x86_64")]
        builder.build_call(pause_fn, &[], "").map_err(b_err)?;
        let rem1b = builder
            .build_load(i32_t, spin_slot, "rem1b")
            .map_err(b_err)?
            .into_int_value();
        let next1 = builder.build_int_sub(rem1b, c1, "next1").map_err(b_err)?;
        builder.build_store(spin_slot, next1).map_err(b_err)?;
        builder.build_unconditional_branch(spin1_hdr).map_err(b_err)?;

        // If unlocked after spinning, try acquiring as 1 (no waiters yet).
        builder.position_at_end(spin1_done);
        let st0 = builder
            .build_load(i32_t, state_slot, "st0")
            .map_err(b_err)?
            .into_int_value();
        let is_zero = builder
            .build_int_compare(IntPredicate::EQ, st0, c0, "is0")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_zero, try_acq, wait_loop)
            .map_err(b_err)?;

        builder.position_at_end(try_acq);
        let cx = builder
            .build_cmpxchg(p, c0, c1, AtomicOrdering::Acquire, AtomicOrdering::Monotonic)
            .map_err(b_err)?;
        let cx_prev = builder.build_extract_value(cx, 0, "cx.p").map_err(b_err)?;
        let cx_ok = builder
            .build_extract_value(cx, 1, "cx.ok")
            .map_err(b_err)?
            .into_int_value();
        builder.build_store(state_slot, cx_prev).map_err(b_err)?;
        builder
            .build_conditional_branch(cx_ok, ret_bb, wait_loop)
            .map_err(b_err)?;

        // Contended loop: mark state = 2 (waiters present); if we swapped 0 -> 2, we own it.
        builder.position_at_end(wait_loop);
        let st_w = builder
            .build_load(i32_t, state_slot, "stw")
            .map_err(b_err)?
            .into_int_value();
        let not_two = builder
            .build_int_compare(IntPredicate::NE, st_w, c2, "ne2")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(not_two, do_swap, do_wait)
            .map_err(b_err)?;

        builder.position_at_end(do_swap);
        let old = builder
            .build_atomicrmw(AtomicRMWBinOp::Xchg, p, c2, AtomicOrdering::Acquire)
            .map_err(b_err)?;
        let got = builder
            .build_int_compare(IntPredicate::EQ, old, c0, "got")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(got, ret_bb, do_wait)
            .map_err(b_err)?;

        builder.position_at_end(do_wait);
        emit_wait(builder, p, expected_slot)?;
        builder.build_store(spin_slot, c100).map_err(b_err)?;
        builder.build_unconditional_branch(spin2_hdr).map_err(b_err)?;

        // Spin briefly after waking up, then return to wait_loop (always acquiring via xchg 2).
        builder.position_at_end(spin2_hdr);
        let st2 = builder.build_load(i32_t, p, "st2").map_err(b_err)?;
        let st2_iv = st2.as_instruction_value().unwrap();
        let _ = st2_iv.set_alignment(4);
        st2_iv
            .set_atomic_ordering(AtomicOrdering::Monotonic)
            .map_err(b_err)?;
        let st2_val = st2.into_int_value();
        builder.build_store(state_slot, st2_val).map_err(b_err)?;
        let is_one2 = builder
            .build_int_compare(IntPredicate::EQ, st2_val, c1, "is1.2")
            .map_err(b_err)?;
        let rem2 = builder
            .build_load(i32_t, spin_slot, "rem2")
            .map_err(b_err)?
            .into_int_value();
        let has_spin2 = builder
            .build_int_compare(IntPredicate::NE, rem2, c0, "hs2")
            .map_err(b_err)?;
        let keep2 = builder.build_and(is_one2, has_spin2, "keep2").map_err(b_err)?;
        builder
            .build_conditional_branch(keep2, spin2_body, wait_loop)
            .map_err(b_err)?;

        builder.position_at_end(spin2_body);
        #[cfg(target_arch = "x86_64")]
        builder.build_call(pause_fn, &[], "").map_err(b_err)?;
        let rem2b = builder
            .build_load(i32_t, spin_slot, "rem2b")
            .map_err(b_err)?
            .into_int_value();
        let next2 = builder.build_int_sub(rem2b, c1, "next2").map_err(b_err)?;
        builder.build_store(spin_slot, next2).map_err(b_err)?;
        builder.build_unconditional_branch(spin2_hdr).map_err(b_err)?;

        builder.position_at_end(ret_bb);
        builder.build_return(None).map_err(b_err)?;
    }

    let wake_fn = module.add_function(
        "__ks_mutex_wake",
        void_t.fn_type(&[ptr_t.into()], false),
        Some(Linkage::Private),
    );
    mark_cold(wake_fn);
    {
        let entry = ctx.append_basic_block(wake_fn, "entry");
        builder.position_at_end(entry);
        let p = wake_fn.get_nth_param(0).unwrap().into_pointer_value();
        emit_wake(builder, p)?;
        builder.build_return(None).map_err(b_err)?;
    }

    Ok((lock_contended, wake_fn))
}

pub(super) fn emit_sync_fns<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    malloc: FunctionValue<'ctx>,
    free: FunctionValue<'ctx>,
    flush_before_trap: FunctionValue<'ctx>,
    llvm_trap: FunctionValue<'ctx>,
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
        let wait_on_address = module.add_function(
            "WaitOnAddress",
            i32_t.fn_type(
                &[ptr_t.into(), ptr_t.into(), i64_t.into(), i32_t.into()],
                false,
            ),
            None,
        );
        let wake_by_address_single = module.add_function(
            "WakeByAddressSingle",
            void_t.fn_type(&[ptr_t.into()], false),
            None,
        );
        let acq_excl = module.add_function(
            "AcquireSRWLockExclusive",
            void_t.fn_type(&[ptr_t.into()], false),
            None,
        );
        let rel_excl = module.add_function(
            "ReleaseSRWLockExclusive",
            void_t.fn_type(&[ptr_t.into()], false),
            None,
        );
        let acq_shared = module.add_function(
            "AcquireSRWLockShared",
            void_t.fn_type(&[ptr_t.into()], false),
            None,
        );
        let rel_shared = module.add_function(
            "ReleaseSRWLockShared",
            void_t.fn_type(&[ptr_t.into()], false),
            None,
        );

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
            super::emit_flush_and_trap_with(builder, flush_before_trap, llvm_trap)?;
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

        // Helper for SRWLOCK allocation (8 bytes zeroed)
        let emit_srw_new = |name: &str| -> Result<FunctionValue<'ctx>, CodegenError> {
            let f = module.add_function(name, i64_t.fn_type(&[], false), Some(Linkage::Private));
            let entry = ctx.append_basic_block(f, "entry");
            builder.position_at_end(entry);
            let p = builder
                .build_call(malloc, &[i64_t.const_int(8, false).into()], "lk")
                .map_err(b_err)?
                .try_as_basic_value()
                .basic()
                .unwrap()
                .into_pointer_value();
            builder.build_store(p, i64_t.const_zero()).map_err(b_err)?;
            let pi = builder.build_ptr_to_int(p, i64_t, "lk.i").map_err(b_err)?;
            builder.build_return(Some(&pi)).map_err(b_err)?;
            Ok(f)
        };

        let emit_void_op =
            |name: &str, target: FunctionValue<'ctx>| -> Result<FunctionValue<'ctx>, CodegenError> {
                let f = module.add_function(
                    name,
                    void_t.fn_type(&[i64_t.into()], false),
                    Some(Linkage::Private),
                );
                let entry = ctx.append_basic_block(f, "entry");
                builder.position_at_end(entry);
                let pi = f.get_nth_param(0).unwrap().into_int_value();
                let p = builder.build_int_to_ptr(pi, ptr_t, "lk.p").map_err(b_err)?;
                builder.build_call(target, &[p.into()], "").map_err(b_err)?;
                builder.build_return(None).map_err(b_err)?;
                Ok(f)
            };

        let (mutex_lock_contended, mutex_wake) = emit_futex_mutex_helpers(
            ctx,
            module,
            builder,
            |b, p, expected_slot| {
                b.build_call(
                    wait_on_address,
                    &[
                        p.into(),
                        expected_slot.into(),
                        i64_t.const_int(4, false).into(),
                        i32_t.const_int(0xFFFF_FFFFu64, false).into(),
                    ],
                    "",
                )
                .map_err(b_err)?;
                Ok(())
            },
            |b, p| {
                b.build_call(wake_by_address_single, &[p.into()], "")
                    .map_err(b_err)?;
                Ok(())
            },
        )?;

        let rwlock_new = emit_srw_new("__ks_rwlock_new")?;
        let rwlock_read = emit_void_op("__ks_rwlock_read", acq_shared)?;
        let rwlock_write = emit_void_op("__ks_rwlock_write", acq_excl)?;
        let rwlock_unlock_read = emit_void_op("__ks_rwlock_unlock_read", rel_shared)?;
        let rwlock_unlock_write = emit_void_op("__ks_rwlock_unlock_write", rel_excl)?;
        let rwlock_free = emit_void_op("__ks_rwlock_free", free)?;

        Ok(SyncFns {
            thread_spawn,
            thread_join,
            mutex_lock_contended,
            mutex_wake,
            rwlock_new,
            rwlock_read,
            rwlock_write,
            rwlock_unlock_read,
            rwlock_unlock_write,
            rwlock_free,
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
        let syscall_fn = module.add_function(
            "syscall",
            i64_t.fn_type(&[i64_t.into()], true),
            None,
        );
        let rw_init = module.add_function(
            "pthread_rwlock_init",
            i32_t.fn_type(&[ptr_t.into(), ptr_t.into()], false),
            None,
        );
        let rw_rdlock = module.add_function(
            "pthread_rwlock_rdlock",
            i32_t.fn_type(&[ptr_t.into()], false),
            None,
        );
        let rw_wrlock = module.add_function(
            "pthread_rwlock_wrlock",
            i32_t.fn_type(&[ptr_t.into()], false),
            None,
        );
        let rw_unlock = module.add_function(
            "pthread_rwlock_unlock",
            i32_t.fn_type(&[ptr_t.into()], false),
            None,
        );
        let rw_destroy = module.add_function(
            "pthread_rwlock_destroy",
            i32_t.fn_type(&[ptr_t.into()], false),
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
                .build_int_compare(IntPredicate::NE, rc, i32_t.const_zero(), "bad")
                .map_err(b_err)?;
            builder
                .build_conditional_branch(bad, fail, ok)
                .map_err(b_err)?;
            builder.position_at_end(fail);
            super::emit_flush_and_trap_with(builder, flush_before_trap, llvm_trap)?;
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

        let emit_pthread_new =
            |name: &str, init_fn: FunctionValue<'ctx>| -> Result<FunctionValue<'ctx>, CodegenError> {
                let f =
                    module.add_function(name, i64_t.fn_type(&[], false), Some(Linkage::Private));
                let entry = ctx.append_basic_block(f, "entry");
                builder.position_at_end(entry);
                let p = builder
                    .build_call(malloc, &[i64_t.const_int(64, false).into()], "lk")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                builder
                    .build_call(init_fn, &[p.into(), ptr_t.const_null().into()], "")
                    .map_err(b_err)?;
                let pi = builder.build_ptr_to_int(p, i64_t, "lk.i").map_err(b_err)?;
                builder.build_return(Some(&pi)).map_err(b_err)?;
                Ok(f)
            };

        let emit_pthread_void =
            |name: &str, target: FunctionValue<'ctx>| -> Result<FunctionValue<'ctx>, CodegenError> {
                let f = module.add_function(
                    name,
                    void_t.fn_type(&[i64_t.into()], false),
                    Some(Linkage::Private),
                );
                let entry = ctx.append_basic_block(f, "entry");
                builder.position_at_end(entry);
                let pi = f.get_nth_param(0).unwrap().into_int_value();
                let p = builder.build_int_to_ptr(pi, ptr_t, "lk.p").map_err(b_err)?;
                builder.build_call(target, &[p.into()], "").map_err(b_err)?;
                builder.build_return(None).map_err(b_err)?;
                Ok(f)
            };

        let emit_pthread_free = |name: &str,
                                 destroy_fn: FunctionValue<'ctx>|
         -> Result<FunctionValue<'ctx>, CodegenError> {
            let f = module.add_function(
                name,
                void_t.fn_type(&[i64_t.into()], false),
                Some(Linkage::Private),
            );
            let entry = ctx.append_basic_block(f, "entry");
            builder.position_at_end(entry);
            let pi = f.get_nth_param(0).unwrap().into_int_value();
            let p = builder.build_int_to_ptr(pi, ptr_t, "lk.p").map_err(b_err)?;
            builder
                .build_call(destroy_fn, &[p.into()], "")
                .map_err(b_err)?;
            builder.build_call(free, &[p.into()], "").map_err(b_err)?;
            builder.build_return(None).map_err(b_err)?;
            Ok(f)
        };

        #[cfg(target_arch = "x86_64")]
        const SYS_FUTEX: u64 = 202;
        #[cfg(target_arch = "aarch64")]
        const SYS_FUTEX: u64 = 98;
        const FUTEX_WAIT_PRIVATE: u64 = 128;
        const FUTEX_WAKE_PRIVATE: u64 = 129;

        let (mutex_lock_contended, mutex_wake) = emit_futex_mutex_helpers(
            ctx,
            module,
            builder,
            |b, p, _expected_slot| {
                b.build_call(
                    syscall_fn,
                    &[
                        i64_t.const_int(SYS_FUTEX, false).into(),
                        p.into(),
                        i64_t.const_int(FUTEX_WAIT_PRIVATE, false).into(),
                        i64_t.const_int(2, false).into(),
                        ptr_t.const_null().into(),
                    ],
                    "",
                )
                .map_err(b_err)?;
                Ok(())
            },
            |b, p| {
                b.build_call(
                    syscall_fn,
                    &[
                        i64_t.const_int(SYS_FUTEX, false).into(),
                        p.into(),
                        i64_t.const_int(FUTEX_WAKE_PRIVATE, false).into(),
                        i64_t.const_int(1, false).into(),
                    ],
                    "",
                )
                .map_err(b_err)?;
                Ok(())
            },
        )?;

        let rwlock_new = emit_pthread_new("__ks_rwlock_new", rw_init)?;
        let rwlock_read = emit_pthread_void("__ks_rwlock_read", rw_rdlock)?;
        let rwlock_write = emit_pthread_void("__ks_rwlock_write", rw_wrlock)?;
        let rwlock_unlock_read = emit_pthread_void("__ks_rwlock_unlock_read", rw_unlock)?;
        let rwlock_unlock_write = emit_pthread_void("__ks_rwlock_unlock_write", rw_unlock)?;
        let rwlock_free = emit_pthread_free("__ks_rwlock_free", rw_destroy)?;

        Ok(SyncFns {
            thread_spawn,
            thread_join,
            mutex_lock_contended,
            mutex_wake,
            rwlock_new,
            rwlock_read,
            rwlock_write,
            rwlock_unlock_read,
            rwlock_unlock_write,
            rwlock_free,
        })
    }
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn emit_thread_trampoline(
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
            let cls = &self.hir.closures[closure_id];
            (cls.call_fn_id, cls.env_struct_id)
        };
        let call_fn = self.resolve_mv_helper(call_fn_id);
        let env_ty = Ty::Struct(env_struct_id);

        let env_ptr = if let Some(rt) = ret_ty {
            let pkt_ty = self.ctx.struct_type(&[ptr_t.into(), ptr_t.into()], false);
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

            if super::types::ty_uses_sret(rt, self.hir) {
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
            env_ptr
        } else {
            self.builder
                .build_call(call_fn, &[arg.into()], "")
                .map_err(b_err)?;
            arg
        };

        if self.hir.ty_needs_drop(&env_ty) {
            self.emit_drop_in_place(env_ptr, &env_ty)?;
        }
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

    pub(super) fn lower_thread_spawn(
        &mut self,
        closure_id: usize,
        closure_expr: &'a HirExpr,
        handle_struct_id: usize,
        ret_ty: &Ty,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let cls = &self.hir.closures[closure_id];
        let env_ty = Ty::Struct(cls.env_struct_id);
        let env_size = self.ty_size_i64(&env_ty);
        let env_align = i64_t.const_int(self.ty_align(&env_ty).max(16), false);
        let env_ptr = self
            .builder
            .build_call(
                self.alloc_fns.alloc,
                &[env_size.into(), env_align.into()],
                "env.p",
            )
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        self.lower_expr_into(closure_expr, env_ptr)?;

        let res_size = self.ty_size_i64(ret_ty);
        let res_align = i64_t.const_int(self.ty_align(ret_ty).max(16), false);
        let res_ptr = self
            .builder
            .build_call(
                self.alloc_fns.alloc,
                &[res_size.into(), res_align.into()],
                "res.p",
            )
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();

        let pkt_ty = self.ctx.struct_type(&[ptr_t.into(), ptr_t.into()], false);
        let pkt_size = pkt_ty.size_of().unwrap_or_else(|| i64_t.const_int(16, false));
        let pkt_ptr = self
            .builder
            .build_call(
                self.alloc_fns.alloc,
                &[pkt_size.into(), i64_t.const_int(8, false).into()],
                "pkt.p",
            )
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        let ep_gep = self
            .builder
            .build_struct_gep(pkt_ty, pkt_ptr, 0, "pkt.e")
            .map_err(b_err)?;
        let rp_gep = self
            .builder
            .build_struct_gep(pkt_ty, pkt_ptr, 1, "pkt.r")
            .map_err(b_err)?;
        self.builder.build_store(ep_gep, env_ptr).map_err(b_err)?;
        self.builder.build_store(rp_gep, res_ptr).map_err(b_err)?;

        let tramp = self.emit_thread_trampoline(closure_id, Some(ret_ty))?;
        let tramp_ptr = tramp.as_global_value().as_pointer_value();
        let os_handle = self
            .builder
            .build_call(
                self.sync_fns.thread_spawn,
                &[tramp_ptr.into(), pkt_ptr.into()],
                "th.h",
            )
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_int_value();

        let res_addr = self
            .builder
            .build_ptr_to_int(res_ptr, i64_t, "res.a")
            .map_err(b_err)?;
        let h_ty = self.struct_types[handle_struct_id];
        let mut val = h_ty.get_undef();
        val = self
            .builder
            .build_insert_value(val, os_handle, 0, "jh.h")
            .map_err(b_err)?
            .into_struct_value();
        val = self
            .builder
            .build_insert_value(val, res_addr, 1, "jh.r")
            .map_err(b_err)?
            .into_struct_value();
        Ok(Some(val.into()))
    }

    pub(super) fn lower_scope_spawn(
        &mut self,
        scope_expr: &'a HirExpr,
        push_fn_id: usize,
        closure_id: usize,
        closure_expr: &'a HirExpr,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let cls = &self.hir.closures[closure_id];
        let env_ty = Ty::Struct(cls.env_struct_id);
        let env_size = self.ty_size_i64(&env_ty);
        let env_align = i64_t.const_int(self.ty_align(&env_ty).max(16), false);
        let env_ptr = self
            .builder
            .build_call(
                self.alloc_fns.alloc,
                &[env_size.into(), env_align.into()],
                "senv.p",
            )
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        self.lower_expr_into(closure_expr, env_ptr)?;

        let tramp = self.emit_thread_trampoline(closure_id, None)?;
        let tramp_ptr = tramp.as_global_value().as_pointer_value();
        let os_handle = self
            .builder
            .build_call(
                self.sync_fns.thread_spawn,
                &[tramp_ptr.into(), env_ptr.into()],
                "sth.h",
            )
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_int_value();

        let scope_ptr = if let HirExprKind::Place(p) = &scope_expr.kind {
            self.lower_place_ptr(p)?
        } else {
            let st = self.lower_ty(&scope_expr.ty);
            let tmp = self.build_entry_alloca(st, "sc.tmp")?;
            self.lower_expr_into(scope_expr, tmp)?;
            tmp
        };
        let push_fn = self.fn_values[push_fn_id];
        self.builder
            .build_call(push_fn, &[scope_ptr.into(), os_handle.into()], "")
            .map_err(b_err)?;
        Ok(None)
    }

    pub(super) fn lower_sync_builtin(
        &mut self,
        builtin: &Builtin,
        args: &'a [HirArg],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let i32_t = self.ctx.i32_type();

        match builtin {
            Builtin::ThreadJoin => {
                let HirArg::Value(h_e) = &args[0] else { unreachable!() };
                let h = self.lower_expr(h_e)?.unwrap();
                self.builder
                    .build_call(self.sync_fns.thread_join, &[h.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::MutexLock => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let lk = self.lower_expr(e)?.unwrap().into_int_value();
                let p = self
                    .builder
                    .build_int_to_ptr(lk, ptr_t, "ml.p")
                    .map_err(b_err)?;
                let pair = self
                    .builder
                    .build_cmpxchg(
                        p,
                        i32_t.const_zero(),
                        i32_t.const_int(1, false),
                        AtomicOrdering::Acquire,
                        AtomicOrdering::Monotonic,
                    )
                    .map_err(b_err)?;
                let ok = self
                    .builder
                    .build_extract_value(pair, 1, "ml.ok")
                    .map_err(b_err)?
                    .into_int_value();
                let fn_val = self.current_fn();
                let slow_bb = self.ctx.append_basic_block(fn_val, "ml.slow");
                let done_bb = self.ctx.append_basic_block(fn_val, "ml.done");
                self.builder
                    .build_conditional_branch(ok, done_bb, slow_bb)
                    .map_err(b_err)?;
                self.builder.position_at_end(slow_bb);
                self.builder
                    .build_call(self.sync_fns.mutex_lock_contended, &[p.into()], "")
                    .map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(done_bb)
                    .map_err(b_err)?;
                self.builder.position_at_end(done_bb);
                Ok(None)
            }
            Builtin::MutexTryLock => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let lk = self.lower_expr(e)?.unwrap().into_int_value();
                let p = self
                    .builder
                    .build_int_to_ptr(lk, ptr_t, "mtl.p")
                    .map_err(b_err)?;
                let pair = self
                    .builder
                    .build_cmpxchg(
                        p,
                        i32_t.const_zero(),
                        i32_t.const_int(1, false),
                        AtomicOrdering::Acquire,
                        AtomicOrdering::Monotonic,
                    )
                    .map_err(b_err)?;
                let ok = self
                    .builder
                    .build_extract_value(pair, 1, "mtl.ok")
                    .map_err(b_err)?;
                Ok(Some(ok))
            }
            Builtin::MutexUnlock => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let lk = self.lower_expr(e)?.unwrap().into_int_value();
                let p = self
                    .builder
                    .build_int_to_ptr(lk, ptr_t, "mu.p")
                    .map_err(b_err)?;
                let old = self
                    .builder
                    .build_atomicrmw(
                        AtomicRMWBinOp::Xchg,
                        p,
                        i32_t.const_zero(),
                        AtomicOrdering::Release,
                    )
                    .map_err(b_err)?;
                let has_waiters = self
                    .builder
                    .build_int_compare(
                        IntPredicate::EQ,
                        old,
                        i32_t.const_int(2, false),
                        "mu.w",
                    )
                    .map_err(b_err)?;
                let fn_val = self.current_fn();
                let wake_bb = self.ctx.append_basic_block(fn_val, "mu.wake");
                let done_bb = self.ctx.append_basic_block(fn_val, "mu.done");
                self.builder
                    .build_conditional_branch(has_waiters, wake_bb, done_bb)
                    .map_err(b_err)?;
                self.builder.position_at_end(wake_bb);
                self.builder
                    .build_call(self.sync_fns.mutex_wake, &[p.into()], "")
                    .map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(done_bb)
                    .map_err(b_err)?;
                self.builder.position_at_end(done_bb);
                Ok(None)
            }
            Builtin::RwLockNew => {
                let c = self
                    .builder
                    .build_call(self.sync_fns.rwlock_new, &[], "rwn")
                    .map_err(b_err)?;
                Ok(c.try_as_basic_value().basic())
            }
            Builtin::RwLockRead => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let v = self.lower_expr(e)?.unwrap();
                self.builder
                    .build_call(self.sync_fns.rwlock_read, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::RwLockWrite => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let v = self.lower_expr(e)?.unwrap();
                self.builder
                    .build_call(self.sync_fns.rwlock_write, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::RwLockUnlockRead => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let v = self.lower_expr(e)?.unwrap();
                self.builder
                    .build_call(self.sync_fns.rwlock_unlock_read, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::RwLockUnlockWrite => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let v = self.lower_expr(e)?.unwrap();
                self.builder
                    .build_call(self.sync_fns.rwlock_unlock_write, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::RwLockFree => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let v = self.lower_expr(e)?.unwrap();
                self.builder
                    .build_call(self.sync_fns.rwlock_free, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::SyncAddrOf(_) => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let HirExprKind::Place(p) = &e.kind else {
                    unreachable!("__sync_addr_of expects a place")
                };
                let ptr = self.lower_place_ptr(p)?;
                let addr = self
                    .builder
                    .build_ptr_to_int(ptr, i64_t, "saddr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::AtomicFence => {
                let HirArg::Value(o_e) = &args[0] else { unreachable!() };
                let ord = self.lower_expr(o_e)?.unwrap().into_int_value();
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
                let (HirArg::Value(a_e), HirArg::Value(o_e)) = (&args[0], &args[1]) else {
                    unreachable!()
                };
                let addr = self.lower_expr(a_e)?.unwrap().into_int_value();
                let ord = self.lower_expr(o_e)?.unwrap().into_int_value();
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
                let (HirArg::Value(a_e), HirArg::Value(v_e), HirArg::Value(o_e)) =
                    (&args[0], &args[1], &args[2])
                else {
                    unreachable!()
                };
                let addr = self.lower_expr(a_e)?.unwrap().into_int_value();
                let val = self.lower_expr(v_e)?.unwrap();
                let ord = self.lower_expr(o_e)?.unwrap().into_int_value();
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
                let (HirArg::Value(a_e), HirArg::Value(v_e), HirArg::Value(o_e)) =
                    (&args[0], &args[1], &args[2])
                else {
                    unreachable!()
                };
                let op = match builtin {
                    Builtin::AtomicSwap(_) => AtomicRMWBinOp::Xchg,
                    Builtin::AtomicFetchAdd(_) => AtomicRMWBinOp::Add,
                    Builtin::AtomicFetchSub(_) => AtomicRMWBinOp::Sub,
                    _ => unreachable!(),
                };
                let addr = self.lower_expr(a_e)?.unwrap().into_int_value();
                let val = self.lower_expr(v_e)?.unwrap().into_int_value();
                let ord = self.lower_expr(o_e)?.unwrap().into_int_value();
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
                let (
                    HirArg::Value(a_e),
                    HirArg::Value(c_e),
                    HirArg::Value(n_e),
                    HirArg::Value(s_e),
                    HirArg::Value(f_e),
                ) = (&args[0], &args[1], &args[2], &args[3], &args[4])
                else {
                    unreachable!()
                };
                let addr = self.lower_expr(a_e)?.unwrap().into_int_value();
                let cur = self.lower_expr(c_e)?.unwrap().into_int_value();
                let new_v = self.lower_expr(n_e)?.unwrap().into_int_value();
                let s_ord = self.lower_expr(s_e)?.unwrap().into_int_value();
                let _f_ord = self.lower_expr(f_e)?.unwrap().into_int_value();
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

    pub(super) fn lower_guard_with_mut(
        &mut self,
        guard_expr: &'a HirExpr,
        closure_id: usize,
        closure_expr: &'a HirExpr,
        ret_ty: &Ty,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let g_val = self.lower_expr(guard_expr)?.unwrap().into_struct_value();
        let is_mut_elem = matches!(
            guard_expr.ty,
            Ty::Struct(sid) if self.hir.structs[sid].name.starts_with("MutElem__")
        );
        let data_ptr = if is_mut_elem {
            // Field 0 of MutElem[T] is `ptr: *T` (already an LLVM `ptr`).
            self.builder
                .build_extract_value(g_val, 0, "me.p")
                .map_err(b_err)?
                .into_pointer_value()
        } else {
            // Field 1 of MutexGuard[T] / RwLockWriteGuard[T] is `data: usize`.
            let data_addr = self
                .builder
                .build_extract_value(g_val, 1, "gm.addr")
                .map_err(b_err)?
                .into_int_value();
            self.builder
                .build_int_to_ptr(data_addr, ptr_t, "gm.p")
                .map_err(b_err)?
        };

        let cls = &self.hir.closures[closure_id];
        let env_alloca = self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "gm.env")?;
        self.lower_expr_into(closure_expr, env_alloca)?;

        let call_hir_fn = &self.hir.functions[cls.call_fn_id];
        let elem_param = &call_hir_fn.params[1];
        let elem_arg: inkwell::values::BasicMetadataValueEnum<'ctx> =
            if matches!(elem_param.conv, ks_syntax::ParamConv::Inout)
                || elem_param.ty.is_aggregate()
            {
                data_ptr.into()
            } else {
                let elem_llvm_ty = self.lower_ty(&elem_param.ty);
                self.builder
                    .build_load(elem_llvm_ty, data_ptr, "me.v")
                    .map_err(b_err)?
                    .into()
            };

        let call_fn = self.resolve_mv_helper(cls.call_fn_id);
        if super::types::ty_uses_sret(ret_ty, self.hir) {
            let sret_ty = self.lower_ty(ret_ty);
            let sret_slot = self.build_entry_alloca_for_ty(ret_ty, "gm.sret")?;
            self.builder
                .build_call(
                    call_fn,
                    &[sret_slot.into(), env_alloca.into(), elem_arg],
                    "",
                )
                .map_err(b_err)?;
            let loaded = self
                .builder
                .build_load(sret_ty, sret_slot, "gm.res")
                .map_err(b_err)?;
            Ok(Some(loaded))
        } else {
            let call = self
                .builder
                .build_call(call_fn, &[env_alloca.into(), elem_arg], "")
                .map_err(b_err)?;
            Ok(call.try_as_basic_value().basic())
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_rc_access(
        &mut self,
        rc_expr: &'a HirExpr,
        kind: &ks_sema::RcAccessKind,
        closure_id: usize,
        closure_expr: &'a HirExpr,
        inner_ty: &Ty,
        out_ty: &Ty,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let cls = &self.hir.closures[closure_id];
        let call_fn = self.resolve_mv_helper(cls.call_fn_id);
        let c_ret_ty = &cls.ret_ty;

        let val_offset = self.ty_align(inner_ty).max(16);

        match kind {
            ks_sema::RcAccessKind::WithRef => {
                let rc_val = self.lower_expr(rc_expr)?.unwrap().into_struct_value();
                let base_addr = self
                    .builder
                    .build_extract_value(rc_val, 0, "rc.addr")
                    .map_err(b_err)?
                    .into_int_value();
                let data_addr = self
                    .builder
                    .build_int_add(base_addr, i64_t.const_int(val_offset, false), "rc.daddr")
                    .map_err(b_err)?;
                let data_ptr = self
                    .builder
                    .build_int_to_ptr(data_addr, ptr_t, "rc.dp")
                    .map_err(b_err)?;

                let env_alloca = self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "rc.env")?;
                self.lower_expr_into(closure_expr, env_alloca)?;

                let arg1: inkwell::values::BasicMetadataValueEnum<'ctx> = if inner_ty.is_aggregate() {
                    data_ptr.into()
                } else {
                    let loaded = self
                        .builder
                        .build_load(self.lower_ty(inner_ty), data_ptr, "rc.v")
                        .map_err(b_err)?;
                    loaded.into()
                };

                if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                    let sret_ty = self.lower_ty(c_ret_ty);
                    let sret_slot = self.build_entry_alloca_for_ty(c_ret_ty, "rc.sret")?;
                    self.builder
                        .build_call(call_fn, &[sret_slot.into(), env_alloca.into(), arg1], "")
                        .map_err(b_err)?;
                    let loaded = self
                        .builder
                        .build_load(sret_ty, sret_slot, "rc.res")
                        .map_err(b_err)?;
                    Ok(Some(loaded))
                } else {
                    let call = self
                        .builder
                        .build_call(call_fn, &[env_alloca.into(), arg1], "")
                        .map_err(b_err)?;
                    Ok(call.try_as_basic_value().basic())
                }
            }
            ks_sema::RcAccessKind::GetMut {
                is_unique_fn,
                option_enum_id,
            } => {
                let ks_sema::HirExprKind::Place(rc_place) = &rc_expr.kind else {
                    unreachable!("get_mut receiver must be a place");
                };
                let rc_ptr = self.lower_place_ptr(rc_place)?;
                let uniq_fn = self.fn_values[*is_unique_fn];
                let is_uniq = self
                    .builder
                    .build_call(uniq_fn, &[rc_ptr.into()], "rc.uniq")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();

                let ety = self.enum_types[*option_enum_id];
                let opt_slot = self.build_entry_alloca(ety.into(), "rc.opt")?;
                let fn_val = self.current_fn();
                let uniq_bb = self.ctx.append_basic_block(fn_val, "rc.uniq.then");
                let shared_bb = self.ctx.append_basic_block(fn_val, "rc.uniq.else");
                let merge_bb = self.ctx.append_basic_block(fn_val, "rc.uniq.merge");

                self.builder
                    .build_conditional_branch(is_uniq, uniq_bb, shared_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(uniq_bb);
                let rc_struct_ty = self.lower_ty(&rc_expr.ty).into_struct_type();
                let ptr_field = self
                    .builder
                    .build_struct_gep(rc_struct_ty, rc_ptr, 0, "rc.pf")
                    .map_err(b_err)?;
                let base_addr = self
                    .builder
                    .build_load(i64_t, ptr_field, "rc.addr")
                    .map_err(b_err)?
                    .into_int_value();
                let data_addr = self
                    .builder
                    .build_int_add(base_addr, i64_t.const_int(val_offset, false), "rc.daddr")
                    .map_err(b_err)?;
                let data_ptr = self
                    .builder
                    .build_int_to_ptr(data_addr, ptr_t, "rc.dp")
                    .map_err(b_err)?;

                let env_alloca = self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "rc.env")?;
                self.lower_expr_into(closure_expr, env_alloca)?;

                let tag_ptr = self
                    .builder
                    .build_struct_gep(ety, opt_slot, 0, "opt.tag")
                    .map_err(b_err)?;
                self.builder
                    .build_store(tag_ptr, self.ctx.i32_type().const_int(0, false))
                    .map_err(b_err)?;
                let payload_ptr = self
                    .builder
                    .build_struct_gep(ety, opt_slot, 1, "opt.pay")
                    .map_err(b_err)?;
                let vty = self.variant_types[*option_enum_id][0];
                let fptr = self
                    .builder
                    .build_struct_gep(vty, payload_ptr, 0, "opt.f0")
                    .map_err(b_err)?;

                if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                    self.builder
                        .build_call(call_fn, &[fptr.into(), env_alloca.into(), data_ptr.into()], "")
                        .map_err(b_err)?;
                } else {
                    let call = self
                        .builder
                        .build_call(call_fn, &[env_alloca.into(), data_ptr.into()], "")
                        .map_err(b_err)?;
                    if let Some(rv) = call.try_as_basic_value().basic() {
                        self.builder.build_store(fptr, rv).map_err(b_err)?;
                    } else {
                        self.builder
                            .build_store(fptr, self.ctx.i8_type().const_zero())
                            .map_err(b_err)?;
                    }
                }
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(shared_bb);
                let tag_ptr2 = self
                    .builder
                    .build_struct_gep(ety, opt_slot, 0, "opt.ntag")
                    .map_err(b_err)?;
                self.builder
                    .build_store(tag_ptr2, self.ctx.i32_type().const_int(1, false))
                    .map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(merge_bb);
                let loaded = self
                    .builder
                    .build_load(self.lower_ty(out_ty), opt_slot, "opt.v")
                    .map_err(b_err)?;
                Ok(Some(loaded))
            }
            ks_sema::RcAccessKind::MakeMut { make_unique_fn } => {
                let ks_sema::HirExprKind::Place(rc_place) = &rc_expr.kind else {
                    unreachable!("make_mut receiver must be a place");
                };
                let rc_ptr = self.lower_place_ptr(rc_place)?;
                let mu_fn = self.fn_values[*make_unique_fn];
                self.builder
                    .build_call(mu_fn, &[rc_ptr.into()], "")
                    .map_err(b_err)?;

                let rc_struct_ty = self.lower_ty(&rc_expr.ty).into_struct_type();
                let ptr_field = self
                    .builder
                    .build_struct_gep(rc_struct_ty, rc_ptr, 0, "rc.pf")
                    .map_err(b_err)?;
                let base_addr = self
                    .builder
                    .build_load(i64_t, ptr_field, "rc.addr")
                    .map_err(b_err)?
                    .into_int_value();
                let data_addr = self
                    .builder
                    .build_int_add(base_addr, i64_t.const_int(val_offset, false), "rc.daddr")
                    .map_err(b_err)?;
                let data_ptr = self
                    .builder
                    .build_int_to_ptr(data_addr, ptr_t, "rc.dp")
                    .map_err(b_err)?;

                let env_alloca = self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "rc.env")?;
                self.lower_expr_into(closure_expr, env_alloca)?;

                if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                    let sret_ty = self.lower_ty(c_ret_ty);
                    let sret_slot = self.build_entry_alloca_for_ty(c_ret_ty, "rc.sret")?;
                    self.builder
                        .build_call(
                            call_fn,
                            &[sret_slot.into(), env_alloca.into(), data_ptr.into()],
                            "",
                        )
                        .map_err(b_err)?;
                    let loaded = self
                        .builder
                        .build_load(sret_ty, sret_slot, "rc.res")
                        .map_err(b_err)?;
                    Ok(Some(loaded))
                } else {
                    let call = self
                        .builder
                        .build_call(call_fn, &[env_alloca.into(), data_ptr.into()], "")
                        .map_err(b_err)?;
                    Ok(call.try_as_basic_value().basic())
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_addr_access(
        &mut self,
        addr_expr: &'a HirExpr,
        closure_id: usize,
        closure_expr: &'a HirExpr,
        inner_ty: &Ty,
        option_enum_id: Option<usize>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let cls = &self.hir.closures[closure_id];
        let call_fn = self.resolve_mv_helper(cls.call_fn_id);
        let c_ret_ty = &cls.ret_ty;
        let is_inout = self.hir.functions[cls.call_fn_id].params[1].conv == ks_syntax::ParamConv::Inout;

        let addr_val = self.lower_expr(addr_expr)?.unwrap().into_int_value();

        if let Some(opt_eid) = option_enum_id {
            let ety = self.enum_types[opt_eid];
            let opt_slot = self.build_entry_alloca(ety.into(), "addr.opt")?;
            let is_nonnull = self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::NE,
                    addr_val,
                    i64_t.const_zero(),
                    "addr.nn",
                )
                .map_err(b_err)?;

            let fn_val = self.current_fn();
            let some_bb = self.ctx.append_basic_block(fn_val, "addr.some");
            let none_bb = self.ctx.append_basic_block(fn_val, "addr.none");
            let merge_bb = self.ctx.append_basic_block(fn_val, "addr.merge");

            self.builder
                .build_conditional_branch(is_nonnull, some_bb, none_bb)
                .map_err(b_err)?;

            self.builder.position_at_end(some_bb);
            let data_ptr = self
                .builder
                .build_int_to_ptr(addr_val, ptr_t, "addr.dp")
                .map_err(b_err)?;
            let env_alloca = self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "addr.env")?;
            self.lower_expr_into(closure_expr, env_alloca)?;

            let arg1: inkwell::values::BasicMetadataValueEnum<'ctx> =
                if is_inout || inner_ty.is_aggregate() {
                    data_ptr.into()
                } else {
                    self.builder
                        .build_load(self.lower_ty(inner_ty), data_ptr, "addr.v")
                        .map_err(b_err)?
                        .into()
                };

            let tag_ptr = self
                .builder
                .build_struct_gep(ety, opt_slot, 0, "opt.tag")
                .map_err(b_err)?;
            self.builder
                .build_store(tag_ptr, self.ctx.i32_type().const_int(0, false))
                .map_err(b_err)?;
            let payload_ptr = self
                .builder
                .build_struct_gep(ety, opt_slot, 1, "opt.pay")
                .map_err(b_err)?;
            let vty = self.variant_types[opt_eid][0];
            let fptr = self
                .builder
                .build_struct_gep(vty, payload_ptr, 0, "opt.f0")
                .map_err(b_err)?;

            if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                self.builder
                    .build_call(call_fn, &[fptr.into(), env_alloca.into(), arg1], "")
                    .map_err(b_err)?;
            } else {
                let call = self
                    .builder
                    .build_call(call_fn, &[env_alloca.into(), arg1], "")
                    .map_err(b_err)?;
                if let Some(rv) = call.try_as_basic_value().basic() {
                    self.builder.build_store(fptr, rv).map_err(b_err)?;
                }
            }
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(b_err)?;

            self.builder.position_at_end(none_bb);
            let none_tag_ptr = self
                .builder
                .build_struct_gep(ety, opt_slot, 0, "opt.ntag")
                .map_err(b_err)?;
            self.builder
                .build_store(none_tag_ptr, self.ctx.i32_type().const_int(1, false))
                .map_err(b_err)?;
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(b_err)?;

            self.builder.position_at_end(merge_bb);
            let res = self
                .builder
                .build_load(ety, opt_slot, "addr.opt.res")
                .map_err(b_err)?;
            Ok(Some(res))
        } else {
            let data_ptr = self
                .builder
                .build_int_to_ptr(addr_val, ptr_t, "addr.dp")
                .map_err(b_err)?;
            let env_alloca = self.build_entry_alloca_for_ty(&Ty::Struct(cls.env_struct_id), "addr.env")?;
            self.lower_expr_into(closure_expr, env_alloca)?;

            let arg1: inkwell::values::BasicMetadataValueEnum<'ctx> =
                if is_inout || inner_ty.is_aggregate() {
                    data_ptr.into()
                } else {
                    self.builder
                        .build_load(self.lower_ty(inner_ty), data_ptr, "addr.v")
                        .map_err(b_err)?
                        .into()
                };

            if super::types::ty_uses_sret(c_ret_ty, self.hir) {
                let sret_ty = self.lower_ty(c_ret_ty);
                let sret_slot = self.build_entry_alloca_for_ty(c_ret_ty, "addr.sret")?;
                self.builder
                    .build_call(call_fn, &[sret_slot.into(), env_alloca.into(), arg1], "")
                    .map_err(b_err)?;
                let loaded = self
                    .builder
                    .build_load(sret_ty, sret_slot, "addr.res")
                    .map_err(b_err)?;
                Ok(Some(loaded))
            } else {
                let call = self
                    .builder
                    .build_call(call_fn, &[env_alloca.into(), arg1], "")
                    .map_err(b_err)?;
                Ok(call.try_as_basic_value().basic())
            }
        }
    }
}
