// Canceling tasks.
//
// A task has a flag that says that it shall stop, and whoever sets it wakes the task. Every wait looks at
// the flag before it starts, and again whenever something has woken it. What the task waited for may be
// there by then: a wait returns either that, or `Canceled` and has done nothing.
//
// To reach the tasks below, a group has a list of its tasks that are not done, and a task has one of the
// groups that it has open. The lock of a group is for its list, and for what its tasks have open. Who has it
// may take those of the groups inside, never one around it.
//
// None of this is there in a program that cancels nothing: `__cancels()` is known when the program is built.

// The flags of a task, a `u32` at 12 of its block: the highest bit says that it is canceled, and the others
// count the shields that it has open.
//
// More of a task, in the last 32 bytes of its block: 0 and 8 the task before and after it in the list,
// 16 the first of its open groups, 24 the address of the `u32` that its thread sleeps on, or 0.
//
// More of a group, from 64 on: 64 the lock, 68 1 if it is canceled, 72 its first task, 80 the task that has
// it open, or 0 if nobody can cancel that one, 88 and 96 the group before and after it in the list of that task.

fn __task_more(t: usize) -> usize { t + (128usize << __word(t + 40usize).wrapping_to_u32()) - 32usize }

/// The task that this thread runs, or 0.
fn __task_here() -> usize {
    let slot = __atomic_load[usize](__sched_state() + 560usize, 1i32)
    if slot == 0usize { 0usize } else { __slot_get(slot - 1usize) }
}

/// `__task_run`, and `__task_here` is `t` for that long.
fn __task_run_as(code: usize, frame: usize, t: usize) -> bool {
    if !__cancels() {
        return __task_run(code, frame, t)
    }
    let slot = __atomic_load[usize](__sched_state() + 560usize, 1i32) - 1usize
    let outer = __slot_get(slot)
    __slot_set(slot, t)
    let is_done = __task_run(code, frame, t)
    __slot_set(slot, outer)
    is_done
}

// The body of a `par for` runs on several threads, most of which are not in the task around the loop. So
// that it does not depend on the thread, none of them is.

/// This thread is in no task until `__task_back` gets what this returns.
fn __task_away() -> usize {
    let t = __task_here()
    __task_back(0usize)
    t
}

fn __task_back(t: usize) { __slot_set(__atomic_load[usize](__sched_state() + 560usize, 1i32) - 1usize, t) }

/// Runs a task of `std/core/jobs.ks`.
fn __job_task_run(t: usize) {
    let _ = __task_run_as(__word(t + 16usize), t + 64usize, t)
    if __cancels() {
        __task_unlink(t)
    }
}

/// True if the task `t` shall stop, and no shield keeps it from that.
fn __canceled(t: usize) -> bool {
    __cancels() && t != 0usize && __atomic_load[u32](t + 12usize, 4i32) == 0x8000_0000u32
}

/// The same for the task that this thread runs.
fn __canceled_here() -> bool { __cancels() && __canceled(__task_here()) }

fn __group_of(t: usize) -> usize { __word(t + 24usize) & !1usize }

/// Before the task can run.
fn __task_link(t: usize) {
    let g = __group_of(t)
    let more = __task_more(t)
    __set_word(more, 0usize)
    __set_word(more + 16usize, 0usize)
    __atomic_store[usize](more + 24usize, 0usize, 0i32)
    __spin_lock(g + 64usize)
    let first = __word(g + 72usize)
    __set_word(more + 8usize, first)
    if first != 0usize {
        __set_word(__task_more(first), t)
    }
    __set_word(g + 72usize, t)
    // What starts in a group that is canceled is canceled too.
    let is_canceled = __atomic_load[u32](g + 68usize, 0i32) != 0u32
    __atomic_store[u32](t + 12usize, if is_canceled { 0x8000_0000u32 } else { 0u32 }, 0i32)
    __spin_unlock(g + 64usize)
}

/// After the task has run. Its group cannot end before this.
fn __task_unlink(t: usize) {
    let g = __group_of(t)
    let more = __task_more(t)
    __spin_lock(g + 64usize)
    let before = __word(more)
    let after = __word(more + 8usize)
    __set_word(if before == 0usize { g + 72usize } else { __task_more(before) + 8usize }, after)
    if after != 0usize {
        __set_word(__task_more(after), before)
    }
    __spin_unlock(g + 64usize)
}

/// The task that runs opens the group `g`.
fn __group_open(g: usize) {
    __atomic_store[u32](g + 64usize, 0u32, 0i32)
    __atomic_store[u32](g + 68usize, 0u32, 0i32)
    __set_word(g + 72usize, 0usize)
    __set_word(g + 80usize, 0usize)
    let t = __task_here()
    // What a shield keeps from the task it keeps from the tasks that start behind it.
    if t == 0usize || __group_of(t) == 0usize || __atomic_load[u32](t + 12usize, 0i32) & 0x7FFF_FFFFu32 != 0u32 {
        return
    }
    let around = __group_of(t)
    let list = __task_more(t) + 16usize
    __spin_lock(around + 64usize)
    let first = __word(list)
    __set_word(g + 80usize, t)
    __set_word(g + 88usize, 0usize)
    __set_word(g + 96usize, first)
    if first != 0usize {
        __set_word(first + 88usize, g)
    }
    __set_word(list, g)
    if __atomic_load[u32](t + 12usize, 0i32) != 0u32 {
        __atomic_store[u32](g + 68usize, 1u32, 0i32)
    }
    __spin_unlock(around + 64usize)
}

/// All tasks of the group `g` are done.
fn __group_close(g: usize) {
    let t = __word(g + 80usize)
    if t == 0usize {
        return
    }
    let around = __group_of(t)
    __spin_lock(around + 64usize)
    let before = __word(g + 88usize)
    let after = __word(g + 96usize)
    __set_word(if before == 0usize { __task_more(t) + 16usize } else { before + 96usize }, after)
    if after != 0usize {
        __set_word(after + 88usize, before)
    }
    __spin_unlock(around + 64usize)
}

/// Cancels the tasks of `g`, and those that start there from now on. The group cannot end during this: it is
/// that of the caller, or the caller has the lock around it.
fn __group_cancel(g: usize) {
    __spin_lock(g + 64usize)
    if __atomic_swap[u32](g + 68usize, 1u32, 0i32) == 0u32 {
        var t = __word(g + 72usize)
        while t != 0usize {
            __task_cancel(t)
            t = __word(__task_more(t) + 8usize)
        }
    }
    __spin_unlock(g + 64usize)
}

/// The caller has the lock of the group of `t`, so `t` is still there.
fn __task_cancel(t: usize) {
    if __atomic_load[u32](t + 12usize, 0i32) >= 0x8000_0000u32 {
        return
    }
    let more = __task_more(t)
    let _ = __atomic_fetch_add[u32](t + 12usize, 0x8000_0000u32, 4i32)
    if __word(t + 24usize) & 1usize == 1usize {
        __task_wake(t)
    } else {
        let at = __atomic_load[usize](more + 24usize, 4i32)
        if at != 0usize {
            let _ = __atomic_fetch_add[u32](at, 256u32, 4i32)
            __futex_wake_all(at)
        }
    }
    var g = __word(more + 16usize)
    while g != 0usize {
        __group_cancel(g)
        g = __word(g + 96usize)
    }
}

/// Cancels the task whose result goes to `cell`.
fn __cell_cancel(cell: usize) {
    // The group may have ended, but then the task is done.
    if __cell_is_done(cell) {
        return
    }
    let g = __word(cell + 24usize) & !1usize
    __spin_lock(g + 64usize)
    // A task leaves the list after it is done.
    if !__cell_is_done(cell) {
        __task_cancel(__word(cell + 32usize))
    }
    __spin_unlock(g + 64usize)
}

// Threads that sleep for a task. Whoever cancels it changes the word that the thread sleeps on, and wakes it.
// The thread says where that is before it looks at the flag for the last time, and the other side sets the
// flag before it looks there. All of that is `SeqCst`, so one of the two sees the other.

/// The task that this thread runs, if it can be canceled, or 0.
fn __sleeper() -> usize {
    let t = if __cancels() { __task_here() } else { 0usize }
    if t == 0usize || __group_of(t) == 0usize { 0usize } else { t }
}

fn __sleeps_on(t: usize, at: usize) {
    __atomic_store[usize](__task_more(t) + 24usize, at, 4i32)
}

/// Nobody touches the word after this.
fn __sleeps_no_more(t: usize) {
    let g = __group_of(t)
    __spin_lock(g + 64usize)
    __atomic_store[usize](__task_more(t) + 24usize, 0usize, 0i32)
    __spin_unlock(g + 64usize)
}

/// `Io.__wait_on` for a thread.
fn __thread_wait_on(at: usize, seen: u32, may_stop: bool) -> bool {
    let t = if may_stop { __sleeper() } else { 0usize }
    if t == 0usize {
        __futex_wait(at, seen)
        return true
    }
    __sleeps_on(t, at)
    if !__canceled(t) {
        __futex_wait(at, seen)
    }
    __sleeps_no_more(t)
    if __canceled(t) {
        // Something may have woken this thread instead of another one.
        __wake_one(at)
        return false
    }
    true
}

fn __thread_sleep_for(time: Duration) -> Result[(), IoError] {
    let t = __sleeper()
    if t == 0usize {
        __thread_sleep(time.nanos)
        return Ok(())
    }
    if __canceled(t) {
        return Err(IoError.Canceled)
    }
    let when = __clock_after(time)
    var word = 0u32
    let at = ptr_of(&word).addr()
    __sleeps_on(t, at)
    var is_over = false
    loop {
        let seen = __atomic_load[u32](at, 4i32)
        let now = __clock()
        is_over = now >= when
        if is_over || __canceled(t) {
            break
        }
        __futex_wait_for(at, seen, when - now)
    }
    __sleeps_no_more(t)
    if is_over { Ok(()) } else { Err(IoError.Canceled) }
}

/// Keeps the task that opens it from being canceled until it is dropped: `cancel_shield` and `defer`.
type __CancelShield {
    task: usize,
}

fn __shield_open() -> __CancelShield {
    let t = if __cancels() { __task_here() } else { 0usize }
    if t != 0usize {
        let _ = __atomic_fetch_add[u32](t + 12usize, 1u32, 4i32)
    }
    __CancelShield(task: t)
}

impl Drop for __CancelShield {
    fn drop(inout self) {
        if self.task != 0usize {
            let _ = __atomic_fetch_sub[u32](self.task + 12usize, 1u32, 4i32)
        }
    }
}
