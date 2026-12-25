// Waiting for a word in memory to change, and the results of tasks and threads.
//
// A thread waits for a word with a futex. A task waits in the lot (after "Locking in WebKit"): lists of
// nodes in the frames of the tasks, found by the address of the word. Whoever changes a word calls
// `__wake_one` or `__wake_all`, which look for both. A task adds itself to the count of the lot before it
// looks at the word for the last time, and the other side changes the word before it reads the count.
// All of that is `SeqCst`, so one of the two sees the other.

// The lot: how many nodes it has at 768 in the memory of the scheduler, and 64 lists from 3072 on, each
// with a lock, 8 its first node and 16 its last.
// A node: 0 the next one, 8 the address of the word, 16 the task, 24 a `u32`: something woke it.

fn __lot_list(s: usize, at: usize) -> usize {
    s + 3072usize + ((at >> 2u32).wrapping_mul(0x9E37_79B9_7F4A_7C15usize) >> 58u32) * 64usize
}

/// Lets the task wait until something wakes it at `at`, unless the word there is not `seen` any more.
fn __lot_wait(at: usize, seen: u32) {
    var node: Array[usize, 4] = [0usize, at, __task_current(), 0usize]
    let n = ptr_of(&node).addr()
    if __lot_enter(at, seen, n) {
        while __atomic_load[u32](n + 24usize, 1i32) == 0u32 {
            __task_park()
        }
    }
}

@noinline
fn __lot_enter(at: usize, seen: u32, node: usize) -> bool {
    let s = __sched_state()
    let list = __lot_list(s, at)
    let _ = __atomic_fetch_add[usize](s + 768usize, 1usize, 4i32)
    __spin_lock(list)
    let waits = __atomic_load[u32](at, 4i32) == seen
    if waits {
        let last = __word(list + 16usize)
        __set_word(if last == 0usize { list + 8usize } else { last }, node)
        __set_word(list + 16usize, node)
    }
    __spin_unlock(list)
    if !waits {
        let _ = __atomic_fetch_sub[usize](s + 768usize, 1usize, 4i32)
    }
    waits
}

/// Wakes the first task that waits at `at`, or all. False if there is none.
fn __lot_wake(at: usize, all: bool) -> bool {
    let s = __sched_state()
    __atomic_load[usize](s + 768usize, 4i32) != 0usize && __lot_wake_far(s, at, all)
}

@noinline
fn __lot_wake_far(s: usize, at: usize, all: bool) -> bool {
    let list = __lot_list(s, at)
    var first = 0usize
    var last = 0usize
    __spin_lock(list)
    var before = 0usize
    var node = __word(list + 8usize)
    while node != 0usize {
        let next = __word(node)
        if __word(node + 8usize) == at {
            __set_word(if before == 0usize { list + 8usize } else { before }, next)
            if next == 0usize {
                __set_word(list + 16usize, before)
            }
            __set_word(node, 0usize)
            if last == 0usize { first = node } else { __set_word(last, node) }
            last = node
            if !all {
                break
            }
        } else {
            before = node
        }
        node = next
    }
    __spin_unlock(list)
    node = first
    while node != 0usize {
        let next = __word(node)
        let t = __word(node + 16usize)
        let _ = __atomic_fetch_sub[usize](s + 768usize, 1usize, 4i32)
        // The node may be gone after this.
        __atomic_store[u32](node + 24usize, 1u32, 2i32)
        __task_wake(t)
        node = next
    }
    first != 0usize
}

/// Wakes one task or thread that waits at `at`, after the word there has changed.
fn __wake_one(at: usize) {
    if !__lot_wake(at, false) {
        __futex_wake_one(at)
    }
}

fn __wake_all(at: usize) {
    let _ = __lot_wake(at, true)
    __futex_wake_all(at)
}

// A cell is a block of `std/core/tasks.ks` for the result of a task, which starts at 64, or only for the end of
// a thread. 24 the group of the task, 40 the class of the block, and 8 its state: 0 it runs, 1 it runs and
// something waits for it, 2 it is done, 3 it runs and nobody wants the result, 5 the thread
// that waits for it runs it, so no other one looks at this.
//
// 32 the task, if it is one of `std/core/jobs.ks`. The thread that waits for it may run it, wherever it lies in
// a deque. If it is the newest there, the thread takes it out. Otherwise 48 is 1 if that thread has begun,
// and 2 if a worker that took the task has. After a 1 the worker finds a task that needs nothing but its
// end. 52 is 1 as soon as the first of the two is through, and the second gives the memory back.

@noinline
fn __cell_new(size: usize, group: usize) -> usize {
    let class = __block_class(size)
    // A thread has a cell too, and the scheduler may not run then.
    let s = __sched_state()
    let cell = __block_take(s, __cell_worker(s), class)
    __atomic_store[u32](cell + 8usize, 0u32, 0i32)
    __set_word(cell + 24usize, group)
    __set_word(cell + 32usize, 0usize)
    __set_word(cell + 40usize, class)
    __set_word(cell + 48usize, 0usize)
    cell
}

fn __cell_worker(s: usize) -> usize {
    if __atomic_load[u32](s, 1i32) == 2u32 { __worker(s) } else { 0usize }
}

fn __cell_give(cell: usize) {
    if __atomic_load[u32](cell + 48usize, 0i32) == 1u32 {
        __cell_leave(cell)
        return
    }
    let s = __sched_state()
    __block_give(s, __cell_worker(s), __word(cell + 40usize), cell)
}

/// For the two that share a task which the waiting thread ran.
fn __cell_leave(cell: usize) {
    if __atomic_swap[u32](cell + 52usize, 1u32, 4i32) == 0u32 {
        return
    }
    let s = __sched_state()
    let w = __worker(s)
    let t = __word(cell + 32usize)
    __block_give(s, w, __word(t + 40usize), t)
    __block_give(s, w, __word(cell + 40usize), cell)
}

/// True if this thread is the first that wants to run the task of the cell.
fn __cell_claim(cell: usize, who: u32) -> bool { __atomic_cmpxchg[u32](cell + 48usize, 0u32, who, 4i32, 0i32).0 }

/// The result is there. True if nobody wants it.
fn __cell_done(cell: usize) -> bool {
    if __atomic_load[u32](cell + 8usize, 0i32) == 5u32 {
        __atomic_store[u32](cell + 8usize, 2u32, 0i32)
        return false
    }
    let before = __atomic_swap[u32](cell + 8usize, 2u32, 4i32)
    if before == 1u32 {
        // If the cell is gone already, that wakes others too early, and they look again.
        __wake_all(cell + 8usize)
    }
    before == 3u32
}

fn __cell_is_done(cell: usize) -> bool { __atomic_load[u32](cell + 8usize, 1i32) == 2u32 }

/// True if the cell is not done. It then wakes who waits.
fn __cell_calls(cell: usize) -> bool {
    let before = __atomic_cmpxchg[u32](cell + 8usize, 0u32, 1u32, 4i32, 4i32)
    before.0 || before.1 == 1u32
}

fn __cell_wait(io: Io, cell: usize) {
    while __cell_calls(cell) {
        io.__wait_on(cell + 8usize, 1u32)
    }
}

/// Waits for a task without leaving the thread, which helps with the tasks of the group.
@noinline
fn __cell_help(cell: usize) {
    if __cell_is_done(cell) {
        return
    }
    let group = __word(cell + 24usize)
    if group & 1usize == 0usize {
        let s = __sched_state()
        let w = __worker(s)
        let t = __word(cell + 32usize)
        let scope = __group_scope(group)
        // Mostly it is the task that this thread started last. Then nobody else meets it any more.
        var ours = __group_take_back(s, w, group, t)
        if ours || __cell_claim(cell, 1u32) {
            if !ours {
                // Once claimed, the task does not come into the list again, so it is first there only if
                // it always was.
                ours = __atomic_load[usize](group, 0i32) == t && __atomic_cmpxchg[usize](group, t, __word(t), 4i32, 0i32).0
            }
            __atomic_store[u32](cell + 8usize, 5u32, 0i32)
            if scope == 0usize || w == 0usize {
                let _ = __task_run(__word(t + 16usize), t + 64usize, t)
            } else {
                let outer = __word(w + 2688usize)
                __set_word(w + 2688usize, scope)
                let _ = __task_run(__word(t + 16usize), t + 64usize, t)
                __set_word(w + 2688usize, outer)
            }
            if ours {
                __atomic_store[u32](cell + 48usize, 0u32, 0i32)
                __block_give(s, w, __word(t + 40usize), t)
                __jobs_count(group, w, !0u32)
            }
            return
        }
        __jobs_run(s, w, group, cell)
        return
    }
    // A task that may wait, and this thread is one of the workers: it does what the others would.
    let s = __sched_state()
    let w = __worker(s)
    var step = 0u32
    while !__cell_is_done(cell) {
        var t = if w == 0usize { 0usize } else { __worker_next(s, w) }
        if t == 0usize && w != 0usize {
            t = __worker_steal(s, w, true)
        }
        if t != 0usize {
            __worker_run(s, w, t)
            step = 0u32
            continue
        }
        __sched_look(s)
        step += 1u32
        if step < 20u32 { __channel_pause(step) } else { __thread_sleep(100000u64) }
    }
}

/// A task that `g.start` of a `task_group` started, and its result. Without `wait`, the result is dropped.
/// It stays in the function that started the task.
@lang(Task, owns_memory) pub type Task[T] {
    at: *T,
}

impl[T] Task[T] {
    /// Waits until the task is done, and takes its result.
    pub fn wait(move self, io: Io) -> T {
        let at = self.at
        __mem_forget[Task[T]](move self)
        let cell = at.addr() - 64usize
        if !__cell_is_done(cell) {
            io.__wait_task(cell)
        }
        let val = __ptr_read[T](at, 0usize)
        __cell_give(cell)
        val
    }

    /// True if `wait` would not wait.
    pub fn is_done(self) -> bool { __cell_is_done(self.at.addr() - 64usize) }
}

impl[T] Drop for Task[T] {
    fn drop(inout self) {
        let cell = self.at.addr() - 64usize
        if __atomic_swap[u32](cell + 8usize, 3u32, 4i32) == 2u32 {
            __ptr_drop_in_place[T](self.at, 0usize)
            __cell_give(cell)
        }
    }
}
