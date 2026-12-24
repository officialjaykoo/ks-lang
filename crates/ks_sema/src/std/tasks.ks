// The scheduler for tasks that wait without a thread.
//
// A task that waits is a frame of fixed size (`ks_mir::passes::suspend`). `__task_run` runs it until it
// is done or has to wait, on any of the workers. After Tokio and Go: each worker has a queue of its
// own that others steal from, one queue takes what other threads start, and only a few workers look
// for work at a time. Workers without work sleep in the completion port of the system, so that a
// finished read or write wakes one of them without a detour.
//
// Blocks of memory for tasks and groups are used again, but never given back to the system. So a
// late `__task_wake` of a task that is gone touches no foreign memory: at worst it wakes another task
// that waits, and everything that waits looks again whether it has to go on waiting.

// A block, at these offsets. What the task captured, and its frame, start at 64.
//  0  the next block in a queue or free list
//  8  state: see below
// 16  the code for `__task_run`
// 24  the group, or 0 for a frame that a thread blocks on
// 32  the address that `__task_run` gets
// 40  the class of the block
// 48  1 as soon as the frame of a blocked thread is done
//
// The state is a sum of 1 (in a queue, or to be put there after this run) and 2 (runs), or it is 4 at
// the end. A task that waits has 0.
//
// A group is a block of a class of its own: 8 its tasks that are not done, plus 1 before the end
// of the group; 16 the task that waits at the end.

// The state of the scheduler, which starts as zeros:
//   0  1 while it starts, 2 from then on
//   8  the workers         16  how many        24  the port         32  the seed for random schedules
//  40  the slot of the worker in the storage of a thread
//  64  how many workers look for work
// 128  how many workers sleep, or are about to
// 192  the queue for all: lock, 200 first, 208 last, 216 length
// 256  the free blocks: lock, 264 one list for each class
// 448  the timers: lock, 456 the heap, 464 length, 472 capacity, 480 the first deadline, 488 the
//      deadline up to which a worker sleeps at most (std/time.ks)
// 496  1 as soon as a stream has a limit for how long it waits (std/iocp.ks); 504 and 512 are its calls

// A worker:
//   0  how many tasks were taken out of its queue        64  how many were put in
// 128  the task that runs next, if something woke it       136  how often in a row that happened
// 144  random numbers    152  a counter of runs
// 192  free blocks of each class: the first, and how many
// 512  its queue

@align(64)
type __TaskLine {
    words: Array[u64, 8],
}

fn __word(at: usize) -> usize {
    __ptr_read[usize](Ptr[usize].from_addr(at), 0usize)
}

fn __set_word(at: usize, v: usize) {
    __ptr_write[usize](Ptr[usize].from_addr(at), 0usize, v)
}

fn __lines_new(bytes: usize) -> usize {
    let at = __ptr_alloc[__TaskLine]((bytes + 63usize) / 64usize).addr()
    __mem_zero[u8](at, bytes)
    at
}

/// The scheduler, which starts with its first task.
fn __sched() -> usize {
    let s = __sched_state()
    if __atomic_load[u32](s, 1i32) != 2u32 {
        __sched_start(s)
    }
    s
}

@noinline
fn __sched_start(s: usize) {
    if !__atomic_cmpxchg[u32](s, 0u32, 1u32, 4i32, 4i32).0 {
        while __atomic_load[u32](s, 1i32) != 2u32 {
            __thread_yield()
        }
        return
    }
    let n = par_num_threads()
    let workers = __lines_new(n * 2560usize)
    __set_word(s + 8usize, workers)
    __set_word(s + 16usize, n)
    __set_word(s + 24usize, __port_new())
    __set_word(s + 32usize, __sched_seed())
    __set_word(s + 40usize, __slot_new())
    __atomic_store[usize](s + 480usize, !0usize, 0i32)
    __atomic_store[usize](s + 488usize, !0usize, 0i32)
    for i in 0usize..n {
        __set_word(workers + i * 2560usize + 144usize, i.wrapping_mul(0x9E37_79B9_7F4A_7C15usize) + 1usize)
    }
    __atomic_store[u32](s, 2u32, 2i32)
    for i in 0usize..n {
        __worker_start(workers + i * 2560usize)
    }
}

/// The worker that this thread is, or 0.
fn __worker(s: usize) -> usize {
    __slot_get(__word(s + 40usize))
}

fn __random(w: usize) -> usize {
    var x = __word(w + 144usize)
    x = x ^ (x << 13u32)
    x = x ^ (x >> 7u32)
    x = x ^ (x << 17u32)
    __set_word(w + 144usize, x)
    x
}

/// True once in `n` times, in a program that tests its schedules.
fn __by_chance(s: usize, w: usize, n: usize) -> bool {
    __word(s + 32usize) != 0usize && w != 0usize && (__random(w) >> 20u32) % checked n == 0usize
}

fn __spin_lock(at: usize) {
    var step = 1u32
    while __atomic_swap[u32](at, 1u32, 1i32) != 0u32 {
        while __atomic_load[u32](at, 0i32) != 0u32 {
            __channel_pause(step)
            step = if step < 8u32 { step + 1u32 } else { 7u32 }
        }
    }
}

fn __spin_unlock(at: usize) {
    __atomic_store[u32](at, 0u32, 2i32)
}

// Blocks: class `c` has `128 << c` bytes. The last class is for groups.

fn __block_class(size: usize) -> usize {
    var c = 0usize
    while (128usize << c.wrapping_to_u32()) < size + 64usize {
        c += 1usize
    }
    if c > 16usize {
        __abort("a task needs more than 8 MB")
    }
    c
}

fn __block_take(s: usize, w: usize, class: usize) -> usize {
    if w != 0usize {
        let list = w + 192usize + class * 16usize
        let first = __word(list)
        if first != 0usize {
            __set_word(list, __word(first))
            __set_word(list + 8usize, __word(list + 8usize) - 1usize)
            return first
        }
    }
    __block_take_far(s, w, class)
}

// From the blocks for all, of which a worker takes a few at once, or a new one.
@noinline
fn __block_take_far(s: usize, w: usize, class: usize) -> usize {
    let list = s + 264usize + class * 8usize
    if __atomic_load[usize](list, 0i32) != 0usize {
        __spin_lock(s + 256usize)
        let first = __word(list)
        if first != 0usize {
            var last = first
            var n = 0usize
            if w != 0usize {
                while n < 31usize && __word(last) != 0usize {
                    last = __word(last)
                    n += 1usize
                }
            }
            __atomic_store[usize](list, __word(last), 0i32)
            __spin_unlock(s + 256usize)
            if n > 0usize {
                let own = w + 192usize + class * 16usize
                __set_word(own, __word(first))
                __set_word(own + 8usize, n)
                __set_word(last, 0usize)
            }
            return first
        }
        __spin_unlock(s + 256usize)
    }
    let bytes = if class == 17usize { 64usize } else { 128usize << class.wrapping_to_u32() }
    let at = __ptr_alloc[__TaskLine](bytes / 64usize).addr()
    __mem_zero[u8](at, 64usize)
    at
}

fn __block_give(s: usize, w: usize, class: usize, at: usize) {
    if w == 0usize {
        __blocks_give_far(s, class, at, at)
        return
    }
    let list = w + 192usize + class * 16usize
    let n = __word(list + 8usize)
    __set_word(at, __word(list))
    __set_word(list, at)
    __set_word(list + 8usize, n + 1usize)
    if n >= 256usize {
        // Half of them go to the others.
        var last = at
        for _ in 0usize..127usize {
            last = __word(last)
        }
        __set_word(list, __word(last))
        __set_word(list + 8usize, n - 127usize)
        __blocks_give_far(s, class, at, last)
    }
}

@noinline
fn __blocks_give_far(s: usize, class: usize, first: usize, last: usize) {
    let list = s + 264usize + class * 8usize
    __spin_lock(s + 256usize)
    __set_word(last, __word(list))
    __atomic_store[usize](list, first, 0i32)
    __spin_unlock(s + 256usize)
}

// Queues

/// Puts a task into the queue for all.
@noinline
fn __inject(s: usize, t: usize) {
    __set_word(t, 0usize)
    __spin_lock(s + 192usize)
    let last = __word(s + 208usize)
    if last == 0usize {
        __set_word(s + 200usize, t)
    } else {
        __set_word(last, t)
    }
    __set_word(s + 208usize, t)
    __atomic_store[usize](s + 216usize, __word(s + 216usize) + 1usize, 0i32)
    __spin_unlock(s + 192usize)
}

fn __inject_take(s: usize) -> usize {
    if __atomic_load[usize](s + 216usize, 0i32) == 0usize { 0usize } else { __inject_take_far(s) }
}

@noinline
fn __inject_take_far(s: usize) -> usize {
    __spin_lock(s + 192usize)
    let t = __word(s + 200usize)
    if t != 0usize {
        let next = __word(t)
        __set_word(s + 200usize, next)
        if next == 0usize {
            __set_word(s + 208usize, 0usize)
        }
        __atomic_store[usize](s + 216usize, __word(s + 216usize) - 1usize, 0i32)
    }
    __spin_unlock(s + 192usize)
    t
}

fn __queue_slot(w: usize, i: usize) -> usize {
    w + 512usize + (i & 255usize) * 8usize
}

/// Puts a task at the end of the queue of worker `w`, which this thread is.
fn __queue_put(s: usize, w: usize, t: usize) {
    let tail = __atomic_load[usize](w + 64usize, 0i32)
    if tail.wrapping_sub(__atomic_load[usize](w, 1i32)) >= 256usize {
        __inject(s, t)
        return
    }
    __atomic_store[usize](__queue_slot(w, tail), t, 0i32)
    __atomic_store[usize](w + 64usize, tail.wrapping_add(1usize), 2i32)
}

/// The oldest task of worker `w`, or 0. A slot is written again only after `head` has passed it, and
/// then this fails and looks again.
fn __queue_take(w: usize) -> usize {
    loop {
        let head = __atomic_load[usize](w, 1i32)
        if head == __atomic_load[usize](w + 64usize, 1i32) {
            return 0usize
        }
        let t = __atomic_load[usize](__queue_slot(w, head), 0i32)
        if __atomic_cmpxchg[usize](w, head, head.wrapping_add(1usize), 4i32, 0i32).0 {
            return t
        }
    }
}

/// Moves half of the tasks of worker `from` to `w`, whose queue is empty, and returns one of them.
fn __queue_steal(from: usize, w: usize) -> usize {
    let head = __atomic_load[usize](from, 1i32)
    let n = __atomic_load[usize](from + 64usize, 1i32).wrapping_sub(head)
    // `head` may have gone on in between.
    if n == 0usize || n > 256usize {
        return 0usize
    }
    let take = (n + 1usize) / 2usize
    let tail = __atomic_load[usize](w + 64usize, 0i32)
    let first = __atomic_load[usize](__queue_slot(from, head), 0i32)
    for i in 1usize..take {
        let t = __atomic_load[usize](__queue_slot(from, head.wrapping_add(i)), 0i32)
        __atomic_store[usize](__queue_slot(w, tail.wrapping_add(i).wrapping_sub(1usize)), t, 0i32)
    }
    if !__atomic_cmpxchg[usize](from, head, head.wrapping_add(take), 4i32, 0i32).0 {
        return 0usize
    }
    __atomic_store[usize](w + 64usize, tail.wrapping_add(take).wrapping_sub(1usize), 2i32)
    first
}

/// There is a new task in a queue: wakes a worker, unless one looks for work already.
fn __sched_notify(s: usize) {
    __atomic_fence(4i32)
    if __atomic_load[u32](s + 64usize, 0i32) == 0u32 && __atomic_load[u32](s + 128usize, 0i32) != 0u32 {
        // It counts as looking for work from now on.
        if __atomic_cmpxchg[u32](s + 64usize, 0u32, 1u32, 4i32, 0i32).0 {
            __port_poke(__word(s + 24usize))
        }
    }
}

fn __sched_put(s: usize, t: usize) {
    let w = __worker(s)
    if w == 0usize || __by_chance(s, w, 4usize) {
        __inject(s, t)
    } else {
        __queue_put(s, w, t)
    }
    __sched_notify(s)
}

/// Lets a task go on that waits, or that is about to: it then looks again.
fn __task_wake(t: usize) {
    if t == 0usize {
        return
    }
    let state = t + 8usize
    var old = __atomic_load[u32](state, 0i32)
    loop {
        if old == 4u32 {
            return
        }
        // Also if 1 is there already: what this thread wrote before must be there for the next run.
        let swapped = __atomic_cmpxchg[u32](state, old, old | 1u32, 4i32, 0i32)
        if swapped.0 {
            break
        }
        old = swapped.1
    }
    if old != 0u32 {
        return
    }
    let s = __sched_state()
    let w = __worker(s)
    if w == 0usize || __word(w + 136usize) >= 3usize || __word(s + 32usize) != 0usize {
        __sched_put(s, t)
        return
    }
    // The other side of a conversation goes on at once, on the same core.
    let before = __atomic_swap[usize](w + 128usize, t, 4i32)
    if before != 0usize {
        __queue_put(s, w, before)
        __sched_notify(s)
    }
}

// Workers

fn __worker_loop(s: usize, w: usize) {
    loop {
        let runs = __word(w + 152usize).wrapping_add(1usize)
        __set_word(w + 152usize, runs)
        var t = 0usize
        if runs % 61usize == 0usize {
            // Now and then the others get their turn, however much this worker has to do.
            if __sched_events(s, 0u32) {
                // That was for one that sleeps: this one has work.
                let _ = __atomic_fetch_sub[u32](s + 64usize, 1u32, 4i32)
                __sched_notify(s)
            }
            let _ = __timers_run(s)
            t = __inject_take(s)
        }
        if t == 0usize {
            t = __worker_find(s, w)
        }
        __worker_run(s, w, t)
    }
}

fn __worker_run(s: usize, w: usize, t: usize) {
    let state = t + 8usize
    let _ = __atomic_swap[u32](state, 2u32, 4i32)
    if __task_run(__word(t + 16usize), __word(t + 32usize), t) {
        __task_end(s, w, t)
        return
    }
    if !__by_chance(s, w, 4usize) && __atomic_cmpxchg[u32](state, 2u32, 0u32, 4i32, 0i32).0 {
        // From here on another worker may run it.
        return
    }
    let _ = __atomic_swap[u32](state, 1u32, 4i32)
    if __by_chance(s, w, 2usize) { __inject(s, t) } else { __queue_put(s, w, t) }
    __sched_notify(s)
}

fn __task_end(s: usize, w: usize, t: usize) {
    let _ = __atomic_swap[u32](t + 8usize, 4u32, 4i32)
    let group = __word(t + 24usize)
    if group == 0usize {
        __atomic_store[u32](t + 48usize, 1u32, 4i32)
        __futex_wake_all(t + 48usize)
        return
    }
    __block_give(s, w, __word(t + 40usize), t)
    __group_leave(group)
}

/// Work of this worker or for all.
fn __worker_next(s: usize, w: usize) -> usize {
    if __atomic_load[usize](w + 128usize, 0i32) != 0usize {
        let t = __atomic_swap[usize](w + 128usize, 0usize, 4i32)
        if t != 0usize {
            __set_word(w + 136usize, __word(w + 136usize) + 1usize)
            return t
        }
    }
    __set_word(w + 136usize, 0usize)
    let t = __queue_take(w)
    if t != 0usize { t } else { __inject_take(s) }
}

fn __worker_steal(s: usize, w: usize, all: bool) -> usize {
    let workers = __word(s + 8usize)
    let n = __word(s + 16usize)
    var i = __random(w) % checked n
    for _ in 0usize..n {
        let from = workers + i * 2560usize
        if from != w {
            let t = __queue_steal(from, w)
            if t != 0usize {
                return t
            }
            if all && __atomic_load[usize](from + 128usize, 0i32) != 0usize {
                // Its worker is busy with something longer.
                let t = __atomic_swap[usize](from + 128usize, 0usize, 4i32)
                if t != 0usize {
                    return t
                }
            }
        }
        i = if i + 1usize < n { i + 1usize } else { 0usize }
    }
    __inject_take(s)
}

/// True if there is a task in some queue.
fn __sched_has_work(s: usize) -> bool {
    if __atomic_load[usize](s + 216usize, 4i32) != 0usize {
        return true
    }
    let workers = __word(s + 8usize)
    for i in 0usize..__word(s + 16usize) {
        let w = workers + i * 2560usize
        if __atomic_load[usize](w, 4i32) != __atomic_load[usize](w + 64usize, 4i32) {
            return true
        }
    }
    false
}

/// The next task. Sleeps until there is one.
fn __worker_find(s: usize, w: usize) -> usize {
    var looks = false
    var kept_time = false
    loop {
        var t = __worker_next(s, w)
        if t == 0usize && !looks && 2u32 * __atomic_load[u32](s + 64usize, 0i32) < __word(s + 16usize).wrapping_to_u32() {
            let _ = __atomic_fetch_add[u32](s + 64usize, 1u32, 4i32)
            looks = true
        }
        if t == 0usize && looks {
            for round in 0u32..8u32 {
                t = __worker_steal(s, w, round == 7u32)
                if t != 0usize {
                    break
                }
                __channel_pause(round)
            }
        }
        if looks {
            looks = false
            // The last one that looked for work and found some sends another: there may be more.
            if __atomic_fetch_sub[u32](s + 64usize, 1u32, 4i32) == 1u32 && t != 0usize {
                __sched_notify(s)
            }
        }
        if t != 0usize {
            if kept_time && __atomic_load[usize](s + 480usize, 4i32) != !0usize {
                // Another one has to wait for the next deadline now.
                __sched_notify(s)
            }
            return t
        }
        // Whoever puts a task into a queue after this check sees that a worker sleeps.
        let _ = __atomic_fetch_add[u32](s + 128usize, 1u32, 4i32)
        __atomic_fence(4i32)
        let millis = __timers_run(s)
        if __atomic_load[usize](w + 128usize, 0i32) == 0usize && !__sched_has_work(s) {
            let deadline = __atomic_load[usize](s + 480usize, 4i32)
            if millis != !0u32 && __keep_deadline(s, deadline) {
                kept_time = true
                looks = __sched_events(s, millis)
                let _ = __atomic_cmpxchg[usize](s + 488usize, deadline, !0usize, 4i32, 0i32)
            } else {
                looks = __sched_events(s, !0u32)
            }
            let _ = __timers_run(s)
        }
        let _ = __atomic_fetch_sub[u32](s + 128usize, 1u32, 4i32)
    }
}

/// True if this worker has to wake up at `deadline`, since no other one does by then. So one of them
/// waits for the clock, and not all.
fn __keep_deadline(s: usize, deadline: usize) -> bool {
    loop {
        let kept = __atomic_load[usize](s + 488usize, 4i32)
        if kept <= deadline {
            return false
        }
        if __atomic_cmpxchg[usize](s + 488usize, kept, deadline, 4i32, 0i32).0 {
            return true
        }
    }
}

/// Takes what the port of the system has, and wakes the tasks that waited for it. Waits up to `millis` for something. True if the worker was sent to look for work.
fn __sched_events(s: usize, millis: u32) -> bool {
    var events: Array[usize, 128] = Array.filled(0usize)
    let at = ptr_of(&events).addr()
    let n = __port_wait(__word(s + 24usize), at, 32usize, millis)
    var looks = false
    for i in 0usize..n {
        let e = at + i * 32usize
        if __word(e) == 1usize {
            looks = true
        } else {
            __task_wake(__port_finish(e))
        }
    }
    looks
}

// Groups and tasks. Code generation calls these five.

/// The number of a group is its address plus 1, which tells it from the groups of the pool.
fn __group_new() -> usize {
    let s = __sched()
    let g = __block_take(s, __worker(s), 17usize)
    __atomic_store[usize](g + 16usize, 0usize, 0i32)
    __atomic_store[u32](g + 8usize, 1u32, 0i32)
    g + 1usize
}

fn __group_leave(g: usize) {
    if __atomic_fetch_sub[u32](g + 8usize, 1u32, 4i32) == 1u32 {
        // The group may be gone already, and its block belong to another group.
        __task_wake(__atomic_load[usize](g + 16usize, 1i32))
    }
}

fn __group_wait(group: usize) {
    let g = group - 1usize
    __atomic_store[usize](g + 16usize, __task_current(), 4i32)
    if __atomic_fetch_sub[u32](g + 8usize, 1u32, 4i32) != 1u32 {
        while __atomic_load[u32](g + 8usize, 1i32) != 0u32 {
            __task_park()
        }
    }
    let s = __sched_state()
    __block_give(s, __worker(s), 17usize, g)
}

/// Memory for a task of `size` bytes, which `code` runs.
fn __task_new(group: usize, size: usize, code: usize) -> usize {
    let s = __sched_state()
    let class = __block_class(size)
    let t = __block_take(s, __worker(s), class)
    let g = group - 1usize
    __set_word(t + 16usize, code)
    __set_word(t + 24usize, g)
    __set_word(t + 32usize, t + 64usize)
    __set_word(t + 40usize, class)
    let _ = __atomic_fetch_add[u32](g + 8usize, 1u32, 0i32)
    t + 64usize
}

fn __task_start(memory: usize) {
    let t = memory - 64usize
    __atomic_store[u32](t + 8usize, 1u32, 2i32)
    __sched_put(__sched_state(), t)
}

/// Runs a frame, and blocks this thread until it is done.
@noinline
fn __block_on(code: usize, frame: usize) {
    let s = __sched()
    let t = __block_take(s, 0usize, 0usize)
    __set_word(t + 16usize, code)
    __set_word(t + 24usize, 0usize)
    __set_word(t + 32usize, frame)
    __set_word(t + 40usize, 0usize)
    __atomic_store[u32](t + 48usize, 0u32, 0i32)
    let _ = __atomic_swap[u32](t + 8usize, 2u32, 4i32)
    if __task_run(code, frame, t) {
        let _ = __atomic_swap[u32](t + 8usize, 4u32, 4i32)
    } else {
        if !__atomic_cmpxchg[u32](t + 8usize, 2u32, 0u32, 4i32, 0i32).0 {
            let _ = __atomic_swap[u32](t + 8usize, 1u32, 4i32)
            __sched_put(s, t)
        }
        while __atomic_load[u32](t + 48usize, 1i32) == 0u32 {
            __futex_wait(t + 48usize, 0u32)
        }
    }
    __block_give(s, 0usize, 0usize, t)
}

/// Lets the other tasks run first.
fn __task_yield() {
    __task_wake(__task_current())
    __task_park()
}
