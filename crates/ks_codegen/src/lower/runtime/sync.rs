use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::values::{BasicValue, BasicValueEnum, FunctionValue, IntValue, PointerValue};
use inkwell::{AddressSpace, AtomicOrdering, AtomicRMWBinOp, IntPredicate};

use ks_mir::{Builtin, Ty};

use super::super::stop::StopFn;
use super::{b_err, Lowerer};
use crate::CodegenError;

#[derive(Clone, Copy)]
pub(in crate::lower) struct SyncFns<'ctx> {
    pub(in crate::lower) thread_spawn: FunctionValue<'ctx>,
    pub(in crate::lower) thread_join: FunctionValue<'ctx>,
    pub(in crate::lower) mutex_lock_contended: FunctionValue<'ctx>,
    pub(in crate::lower) mutex_wake: FunctionValue<'ctx>,
    pub(in crate::lower) futex_wait: FunctionValue<'ctx>,
    pub(in crate::lower) futex_wake_one: FunctionValue<'ctx>,
    pub(in crate::lower) futex_wake_all: FunctionValue<'ctx>,
    pub(in crate::lower) rwlock_new: FunctionValue<'ctx>,
    pub(in crate::lower) rwlock_read: FunctionValue<'ctx>,
    pub(in crate::lower) rwlock_write: FunctionValue<'ctx>,
    pub(in crate::lower) rwlock_unlock_read: FunctionValue<'ctx>,
    pub(in crate::lower) rwlock_unlock_write: FunctionValue<'ctx>,
    pub(in crate::lower) rwlock_free: FunctionValue<'ctx>,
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

pub(in crate::lower) fn emit_sync_fns<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    malloc: FunctionValue<'ctx>,
    free: FunctionValue<'ctx>,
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
        let wake_by_address_all = module.add_function(
            "WakeByAddressAll",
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

        let futex_wait = module.add_function(
            "__ks_futex_wait",
            void_t.fn_type(&[ptr_t.into(), i32_t.into()], false),
            Some(Linkage::Private),
        );
        {
            let entry = ctx.append_basic_block(futex_wait, "entry");
            builder.position_at_end(entry);
            let p = futex_wait.get_nth_param(0).unwrap().into_pointer_value();
            let exp = futex_wait.get_nth_param(1).unwrap().into_int_value();
            let exp_slot = builder.build_alloca(i32_t, "exp").map_err(b_err)?;
            builder.build_store(exp_slot, exp).map_err(b_err)?;
            builder
                .build_call(
                    wait_on_address,
                    &[
                        p.into(),
                        exp_slot.into(),
                        i64_t.const_int(4, false).into(),
                        i32_t.const_int(0xFFFF_FFFFu64, false).into(),
                    ],
                    "",
                )
                .map_err(b_err)?;
            builder.build_return(None).map_err(b_err)?;
        }
        let futex_wake_one = emit_void_op("__ks_futex_wake_one", wake_by_address_single)?;
        let futex_wake_all = emit_void_op("__ks_futex_wake_all", wake_by_address_all)?;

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
            futex_wait,
            futex_wake_one,
            futex_wake_all,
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

        let futex_wait = module.add_function(
            "__ks_futex_wait",
            void_t.fn_type(&[ptr_t.into(), i32_t.into()], false),
            Some(Linkage::Private),
        );
        {
            let entry = ctx.append_basic_block(futex_wait, "entry");
            builder.position_at_end(entry);
            let p = futex_wait.get_nth_param(0).unwrap().into_pointer_value();
            let exp = futex_wait.get_nth_param(1).unwrap().into_int_value();
            let exp64 = builder.build_int_z_extend(exp, i64_t, "exp64").map_err(b_err)?;
            builder
                .build_call(
                    syscall_fn,
                    &[
                        i64_t.const_int(SYS_FUTEX, false).into(),
                        p.into(),
                        i64_t.const_int(FUTEX_WAIT_PRIVATE, false).into(),
                        exp64.into(),
                        ptr_t.const_null().into(),
                    ],
                    "",
                )
                .map_err(b_err)?;
            builder.build_return(None).map_err(b_err)?;
        }
        let emit_linux_wake = |name: &str, count: u64| -> Result<FunctionValue<'ctx>, CodegenError> {
            let f = module.add_function(
                name,
                void_t.fn_type(&[i64_t.into()], false),
                Some(Linkage::Private),
            );
            let entry = ctx.append_basic_block(f, "entry");
            builder.position_at_end(entry);
            let pi = f.get_nth_param(0).unwrap().into_int_value();
            let p = builder.build_int_to_ptr(pi, ptr_t, "fw.p").map_err(b_err)?;
            builder
                .build_call(
                    syscall_fn,
                    &[
                        i64_t.const_int(SYS_FUTEX, false).into(),
                        p.into(),
                        i64_t.const_int(FUTEX_WAKE_PRIVATE, false).into(),
                        i64_t.const_int(count, false).into(),
                    ],
                    "",
                )
                .map_err(b_err)?;
            builder.build_return(None).map_err(b_err)?;
            Ok(f)
        };
        let futex_wake_one = emit_linux_wake("__ks_futex_wake_one", 1)?;
        let futex_wake_all = emit_linux_wake("__ks_futex_wake_all", i32::MAX as u64)?;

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
            futex_wait,
            futex_wake_one,
            futex_wake_all,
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

        if !self.mir.closures[closure_id].once && self.mir.ty_needs_drop(&env_ty) {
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
            Builtin::MutexLock => {
                let lk = self.eval_builtin_val(args, 0)?.into_int_value();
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
                let lk = self.eval_builtin_val(args, 0)?.into_int_value();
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
                let lk = self.eval_builtin_val(args, 0)?.into_int_value();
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
            Builtin::FutexWait => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let exp = self.eval_builtin_val(args, 1)?.into_int_value();
                let p = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "fw.p")
                    .map_err(b_err)?;
                self.builder
                    .build_call(self.sync_fns.futex_wait, &[p.into(), exp.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::FutexWakeOne => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                self.builder
                    .build_call(self.sync_fns.futex_wake_one, &[addr.into()], "")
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
            Builtin::FutexWakeAll => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                self.builder
                    .build_call(self.sync_fns.futex_wake_all, &[addr.into()], "")
                    .map_err(b_err)?;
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
                let v = self.eval_builtin_val(args, 0)?;
                self.builder
                    .build_call(self.sync_fns.rwlock_read, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::RwLockWrite => {
                let v = self.eval_builtin_val(args, 0)?;
                self.builder
                    .build_call(self.sync_fns.rwlock_write, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::RwLockUnlockRead => {
                let v = self.eval_builtin_val(args, 0)?;
                self.builder
                    .build_call(self.sync_fns.rwlock_unlock_read, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::RwLockUnlockWrite => {
                let v = self.eval_builtin_val(args, 0)?;
                self.builder
                    .build_call(self.sync_fns.rwlock_unlock_write, &[v.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::RwLockFree => {
                let v = self.eval_builtin_val(args, 0)?;
                self.builder
                    .build_call(self.sync_fns.rwlock_free, &[v.into()], "")
                    .map_err(b_err)?;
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
