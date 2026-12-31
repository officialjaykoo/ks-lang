// The scheduler: for tasks that wait without a thread, and for the jobs of `std/core/jobs.ks`.
//
// A task that waits is a frame of fixed size (`compiler/finish/frames.ks`). `__task_run` runs it until it
// is done or has to wait, on any of the workers. After Tokio and Go: each worker has a queue of its
// own that others steal from, one queue takes what other threads start, and only a few workers look
// for work at a time. Workers without work sleep in the completion port of the system, so that a
// finished read or write wakes one of them without a detour.
//
// A thread that has to wait for a task, a loop or a group becomes a worker until then. So a program
// never waits for a worker that another thread keeps, and `KS_THREADS` counts the thread of `main`.
//
// Blocks of memory for tasks and groups are used again, but never given back to the system. So a
// late `__task_wake` of a task that is gone touches no foreign memory: at worst it wakes another task
// that waits, and everything that waits looks again whether it has to go on waiting.

// A block, at these offsets. What the task captured, and its frame, start at 64.
//  0  the next block in a queue or free list
//  8  state: see below      12  its flags (`std/core/cancel.ks`, which also has more at the end of the block)
// 16  the code for `__task_run`
// 24  the group, or 0 for a frame that a thread blocks on
// 32  the address that `__task_run` gets
// 40  the class of the block
// 48  1 as soon as the frame of a blocked thread is done           56  the cell for the result, or 0
//
// The state is a sum of 1 (in a queue, or to be put there after this run) and 2 (runs), or it is 4 at
// the end. A task that waits has 0.
//
// A group is a block of a class of its own: 8 its tasks that are not done, plus 1 before the end
// of the group; 16 the task that waits at the end.

// The state of the scheduler, which starts as zeros:
//   0  1 while it starts, 2 from then on       4  the same for its threads
//   8  1 as soon as there is a task that may wait
//  16  how many workers there are for jobs     24  the port         32  the seed for random schedules
//  40  the slot of the worker in the storage of a thread            48  the first place for other threads
//  64  how many workers look for tasks
// 128  how many workers sleep, minus how many were woken and do not know it yet; 132/136 `__jobs_help`/`__jobs_run` sleep flag & wake counter
// 192  the queue for all: lock, 200 first, 208 last, 216 length
// 256  the free blocks: lock, 264 one list for each class
// 448  the timers: lock, 456 the heap, 464 length, 472 capacity, 480 the first deadline, 488 the
//      deadline up to which a worker sleeps at most (std/time.ks)
// 496  1 as soon as a stream has a limit for how long it waits that only the system knows (std/net/net_*.ks);
//      504 and 512 are calls of std/io/iocp_windows.ks,
//      and 504 is the table of the sockets of std/io/ready_posix.ks
// 520  what `par_set_threads` set             528  what the system or `KS_THREADS` says
// 536  what alarms need of the system, or 1 if it has none (__port_alarm); 544 and 552 belong to it
// 560  the slot for the task in the storage of a thread, plus 1, if the program cancels tasks
// 568  1 as soon as something was printed to a file or pipe (std/core/io.ks)
// 576  how many workers have an open loop or group of jobs            640  how many workers have no work
// 704  how many places for workers are in use
// 1024 the address of the worker at each of 128 places               2048  1 for each that a thread is
// 3072 the lot, up to 7168, and at 768 how many nodes it has (std/core/cells.ks)

// A worker:
//   0  how many tasks were taken out of its queue        64  how many were put in
// 128  the task that runs next, if something woke it       136  how often in a row that happened
// 144  random numbers    152  a counter of runs     160  its place     168 and 176  its alarm (__port_alarm)
// 192  free blocks of each class: the first, and how many
// 512  its queue
// 2560 its jobs: how many were taken by others                       2624  how many were put in
// 2688 the scope of the job that it runs     2696  how many scopes of loops it has open
// 2704 1 if there was a job since it slept   2712 how many loops and groups it has open
// 2720 how often in a row it looked for a task and found none
// 2752  its jobs, 24 bytes each      101056  its scopes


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

/// Memory of the scheduler, which `alloc_count` does not count: much of it stays for the next tasks.
fn __words_new(bytes: usize) -> usize {
    let at = unsafe { malloc(bytes) }.addr()
    if at == 0usize {
        __abort("out of memory")
    }
    at
}

/// The same for good, aligned to 64 bytes.
fn __lines_alloc(bytes: usize) -> usize {
    (__words_new(bytes + 63usize) + 63usize) & !63usize
}

fn __lines_new(bytes: usize) -> usize {
    let at = __lines_alloc(bytes)
    __mem_zero[u8](at, bytes)
    at
}

/// The scheduler, without its threads.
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
    __set_word(s + 24usize, __port_new())
    __set_word(s + 32usize, __sched_seed())
    __set_word(s + 40usize, __slot_new())
    if __cancels() {
        __atomic_store[usize](s + 560usize, __slot_new() + 1usize, 2i32)
    }
    __atomic_store[usize](s + 480usize, !0usize, 0i32)
    __atomic_store[usize](s + 488usize, !0usize, 0i32)
    __atomic_store[usize](s + 704usize, 1usize, 0i32)
    __atomic_store[u32](s, 2u32, 2i32)
}

/// Starts the threads. The first worker is the thread that waits, so it needs none.
fn __sched_threads(s: usize) {
    if __atomic_load[u32](s + 4usize, 1i32) != 2u32 {
        __sched_threads_start(s)
    }
}

@noinline
fn __sched_threads_start(s: usize) {
    if !__atomic_cmpxchg[u32](s + 4usize, 0u32, 1u32, 4i32, 4i32).0 {
        while __atomic_load[u32](s + 4usize, 1i32) != 2u32 {
            __thread_yield()
        }
        return
    }
    let n = __threads(s)
    // With `KS_THREADS=1` there is still one that waits for the system while the first is busy.
    let places = if n < 2usize { 2usize } else { n }
    __set_word(s + 16usize, n)
    __set_word(s + 48usize, places)
    __atomic_store[usize](s + 704usize, places, 4i32)
    for i in 1usize..places {
        __atomic_store[u32](s + 2048usize + i * 8usize, 1u32, 0i32)
        let _ = __place_worker(s, i)
    }
    __atomic_store[u32](s + 4usize, 2u32, 2i32)
    for i in 1usize..places {
        __worker_start(__slot_worker(s, i))
    }
}

/// For the first task that may wait.
@noinline
fn __sched_tasks(s: usize) {
    __sched_threads(s)
    __atomic_store[u32](s + 8usize, 1u32, 4i32)
}

fn __threads(s: usize) -> usize {
    let set = __atomic_load[usize](s + 520usize, 1i32)
    if set != 0usize {
        return set
    }
    let known = __atomic_load[usize](s + 528usize, 0i32)
    if known != 0usize { known } else { __threads_find(s) }
}

@noinline
fn __threads_find(s: usize) -> usize {
    let wish = __env_number("KS_THREADS\0")
    let n = if wish != 0usize { wish } else { __cpus() }
    let n = if n < 1usize { 1usize } else if n > 128usize { 128usize } else { n }
    __atomic_store[usize](s + 528usize, n, 0i32)
    n
}

fn __pool_num_threads() -> usize { __threads(__sched_state()) }

fn __pool_set_threads(n: usize) {
    __atomic_store[usize](__sched_state() + 520usize, if n > 128usize { 128usize } else { n }, 2i32)
}

// Places for workers: first the one for a thread that waits, then those of our own threads, and more
// for other threads that wait.

fn __slot_worker(s: usize, i: usize) -> usize {
    __atomic_load[usize](s + 1024usize + i * 8usize, 1i32)
}

/// The worker at a place, which this thread has for itself.
fn __place_worker(s: usize, i: usize) -> usize {
    let known = __slot_worker(s, i)
    if known != 0usize {
        return known
    }
    let w = __lines_alloc(117504usize)
    __mem_zero[u8](w, 2752usize)
    __set_word(w + 144usize, i.wrapping_mul(0xBF58_476D_1CE4_E5B9usize) ^ 0x9E37_79B9_7F4A_7C15usize)
    __set_word(w + 160usize, i)
    __atomic_store[usize](s + 1024usize + i * 8usize, w, 2i32)
    w
}

/// Makes this thread the worker at place `i`. 0 if another one is.
fn __slot_claim(s: usize, i: usize) -> usize {
    let taken = s + 2048usize + i * 8usize
    if __atomic_load[u32](taken, 0i32) != 0u32 || __atomic_swap[u32](taken, 1u32, 4i32) != 0u32 {
        return 0usize
    }
    let w = __place_worker(s, i)
    var used = __atomic_load[usize](s + 704usize, 0i32)
    while used <= i {
        used = __atomic_cmpxchg[usize](s + 704usize, used, i + 1usize, 4i32, 0i32).1
    }
    __slot_set(__word(s + 40usize), w)
    w
}

/// This thread is no worker any more. Its deque is empty: all of its loops and groups have ended.
fn __slot_leave(s: usize, w: usize) {
    __slot_set(__word(s + 40usize), 0usize)
    __atomic_store[u32](s + 2048usize + __word(w + 160usize) * 8usize, 0u32, 2i32)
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
    let bytes = if class == 17usize { if __cancels() { 128usize } else { 64usize } } else { 128usize << class.wrapping_to_u32() }
    let at = __lines_alloc(bytes)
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

/// Wakes a worker that sleeps, if there is one.
fn __sched_poke(s: usize, key: usize) -> bool {
    var asleep = __atomic_load[u32](s + 128usize, 0i32)
    while asleep.wrapping_to_i32() > 0i32 {
        let swapped = __atomic_cmpxchg[u32](s + 128usize, asleep, asleep - 1u32, 4i32, 0i32)
        if swapped.0 {
            __port_poke(__word(s + 24usize), key, 0usize)
            return true
        }
        asleep = swapped.1
    }
    false
}

/// There is a new task in a queue: wakes a worker, unless one looks for tasks already.
fn __sched_notify(s: usize) {
    __atomic_fence(4i32)
    while __atomic_load[u32](s + 64usize, 0i32) == 0u32 && __atomic_load[u32](s + 128usize, 0i32).wrapping_to_i32() > 0i32 {
        // The worker counts as looking for tasks from now on.
        if !__atomic_cmpxchg[u32](s + 64usize, 0u32, 1u32, 4i32, 0i32).0 || __sched_poke(s, 1usize) {
            return
        }
        // Nobody sleeps any more. But another thread may have relied on the one that looks.
        let _ = __atomic_fetch_sub[u32](s + 64usize, 1u32, 4i32)
        if !__sched_has_work(s) {
            return
        }
    }
}

/// There is a new job in a deque.
fn __jobs_notify(s: usize) {
    __atomic_fence(4i32)
    if __atomic_load[u32](s + 128usize, 0i32).wrapping_to_i32() > 0i32 {
        let _ = __sched_poke(s, 2usize)
    }
    if __atomic_load[u32](s + 132usize, 0i32) != 0u32 {
        __jobs_wake_now(s)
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

/// Runs tasks and jobs until the `u32` at `done` is not 0, or for good if `done` is 0.
fn __worker_loop(s: usize, w: usize, done: usize) {
    while done == 0usize || __atomic_load[u32](done, 1i32) == 0u32 {
        if __jobs_any(s) {
            let job = __job_find(s, w, 0usize)
            if job.kind != 0usize {
                __set_word(w + 2704usize, 1usize)
                __job_run(s, w, job)
                continue
            }
        }
        let runs = __word(w + 152usize).wrapping_add(1usize)
        __set_word(w + 152usize, runs)
        var t = 0usize
        if runs % 61usize == 0usize {
            // Now and then the others get their turn, however much this worker has to do.
            __sched_look(s)
            t = __inject_take(s)
        }
        if t == 0usize {
            t = __worker_find(s, w, done)
        }
        if t != 0usize {
            __worker_run(s, w, t)
        }
    }
}

/// A worker that is busy sees to the port and the clock.
@noinline
fn __sched_look(s: usize) {
    let woken = __sched_events(s, 0u32, 0usize)
    let _ = __timers_run(s)
    if woken == 0usize {
        return
    }
    // That was for others, which still sleep.
    let _ = __atomic_fetch_add[u32](s + 128usize, ((woken & 255usize) + (woken >> 8u32)).wrapping_to_u32(), 4i32)
    let _ = __atomic_fetch_sub[u32](s + 64usize, (woken & 255usize).wrapping_to_u32(), 4i32)
    __sched_notify(s)
    if __jobs_any(s) {
        __jobs_notify(s)
    }
}

fn __worker_run(s: usize, w: usize, t: usize) {
    let state = t + 8usize
    let _ = __atomic_swap[u32](state, 2u32, 4i32)
    if __task_run_as(__word(t + 16usize), __word(t + 32usize), t) {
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
        if __atomic_load[u32](t + 52usize, 4i32) != 0u32 {
            __port_poke(__word(s + 24usize), 3usize, t)
        }
        return
    }
    if __cancels() {
        __task_unlink(t)
    }
    __block_give(s, w, __word(t + 40usize), t)
    __group_leave(group - 1usize)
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
    let n = __atomic_load[usize](s + 704usize, 0i32)
    var i = __random(w) % checked n
    for _ in 0usize..n {
        let from = __slot_worker(s, i)
        if from != w && from != 0usize {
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
    for i in 0usize..__atomic_load[usize](s + 704usize, 4i32) {
        let w = __slot_worker(s, i)
        if w != 0usize && __atomic_load[usize](w, 4i32) != __atomic_load[usize](w + 64usize, 4i32) {
            return true
        }
    }
    false
}

/// The next task. Sleeps until there is one, or returns 0 if there is a job or `done` is set.
fn __worker_find(s: usize, w: usize, done: usize) -> usize {
    var t = __worker_next(s, w)
    if t != 0usize {
        return t
    }
    let _ = __atomic_fetch_add[u32](s + 640usize, 1u32, 0i32)
    var looks = false
    loop {
        if t == 0usize && __atomic_load[u32](s + 8usize, 0i32) != 0u32 {
            if !looks && 2u32 * __atomic_load[u32](s + 64usize, 0i32) < __word(s + 48usize).wrapping_to_u32() {
                let _ = __atomic_fetch_add[u32](s + 64usize, 1u32, 4i32)
                looks = true
            }
            if looks {
                // Where one side of a conversation waits for the other, nothing comes in that short time, and the
                // search only makes the worker sleep later. Then it is short, but for one in 64.
                let misses = __word(w + 2720usize)
                let first = if misses < 64usize || misses % 64usize == 0usize { 0u32 } else { 7u32 }
                for round in first..8u32 {
                    t = __worker_steal(s, w, round == 7u32)
                    if t != 0usize || __worker_called(s, done) {
                        break
                    }
                    if round & 1u32 == 1u32 {
                        // An answer from the network often comes by now.
                        __sched_look(s)
                        t = __worker_next(s, w)
                        if t != 0usize {
                            break
                        }
                    }
                    __channel_pause(round)
                }
                __set_word(w + 2720usize, if t != 0usize { 0usize } else { misses + 1usize })
            }
        }
        if looks {
            looks = false
            // The last one that looked for tasks and found some sends another: there may be more.
            if __atomic_fetch_sub[u32](s + 64usize, 1u32, 4i32) == 1u32 && __sched_has_work(s) {
                __sched_notify(s)
            }
        }
        if t != 0usize || __worker_called(s, done) {
            break
        }
        // One loop often follows another.
        if __word(w + 2704usize) != 0usize && __worker_spin(s, done) {
            break
        }
        __set_word(w + 2704usize, 0usize)
        // Whoever puts something into a queue after these checks sees that a worker sleeps.
        let _ = __atomic_fetch_add[u32](s + 128usize, 1u32, 4i32)
        if done != 0usize {
            __atomic_store[u32](done + 4usize, 1u32, 4i32)
        }
        __atomic_fence(4i32)
        let millis = __timers_run(s)
        var woken = 0usize
        if __atomic_load[usize](w + 128usize, 0i32) == 0usize && !__sched_has_work(s) && !__worker_called(s, done) {
            let deadline = __atomic_load[usize](s + 480usize, 4i32)
            if millis != !0u32 && __keep_deadline(s, deadline) {
                // The system is some milliseconds late with `millis`, but not with an alarm. Any of the
                // workers may get that.
                let is_over = __port_alarm(s, w, deadline)
                woken = __sched_events(s, if is_over { 0u32 } else { millis }, done)
                let _ = __atomic_cmpxchg[usize](s + 488usize, deadline, !0usize, 4i32, 0i32)
            } else {
                woken = __sched_events(s, !0u32, done)
            }
            let _ = __timers_run(s)
        }
        let tasks = woken & 255usize
        let all = tasks + (woken >> 8u32)
        let _ = __atomic_fetch_add[u32](s + 128usize, all.wrapping_to_u32().wrapping_sub(1u32), 4i32)
        looks = tasks != 0usize
        for i in 1usize..all {
            // One thread got the calls for several.
            if i < tasks {
                let _ = __atomic_fetch_sub[u32](s + 64usize, 1u32, 4i32)
            } else if __jobs_any(s) {
                __jobs_notify(s)
            }
        }
        t = __worker_next(s, w)
    }
    let _ = __atomic_fetch_sub[u32](s + 640usize, 1u32, 0i32)
    let deadline = __atomic_load[usize](s + 480usize, 4i32)
    if deadline < __atomic_load[usize](s + 488usize, 4i32) {
        // Another one has to wait for the next deadline now.
        __sched_notify(s)
    }
    t
}

/// True if there is a job, or `done` is set.
fn __worker_called(s: usize, done: usize) -> bool {
    __jobs_any(s) || (done != 0usize && __atomic_load[u32](done, 4i32) != 0u32)
}

fn __worker_spin(s: usize, done: usize) -> bool {
    for i in 0u32..160u32 {
        if i < 128u32 { __spin_hint() } else { __thread_yield() }
        if __worker_called(s, done) {
            return true
        }
    }
    false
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

/// Takes what the port of the system has, and wakes the tasks that waited for it. Waits up to `millis`
/// for something. Returns how often a worker was sent to look for tasks, plus 256 times how often one
/// was sent to look for jobs.
fn __sched_events(s: usize, millis: u32, done: usize) -> usize {
    var events: Array[usize, 128] = Array.filled(0usize)
    let at = ptr_of(&events).addr()
    let n = __port_wait(__word(s + 24usize), at, 32usize, millis)
    var woken = 0usize
    for i in 0usize..n {
        let e = at + i * 32usize
        let key = __word(e)
        if key == 0usize {
            __task_wake(__port_finish(e))
        } else if key == 1usize {
            woken += 1usize
        } else if key == 2usize {
            woken += 256usize
        } else if key == 4usize {
            // The alarm of a worker that may still sleep. Whoever sleeps next waits for the next deadline.
            __atomic_store[usize](s + 488usize, !0usize, 4i32)
        } else {
            __pass_on(s, __word(e + 8usize), done)
        }
    }
    woken
}

/// The frame of a thread that waits is done, and the thread sleeps at the port: `t` is its task. If this
/// is another thread, it sends the message again and stays away until the right one has it.
@noinline
fn __pass_on(s: usize, t: usize, done: usize) {
    if t + 48usize != done && __atomic_load[u32](t + 52usize, 4i32) != 0u32 {
        __port_poke(__word(s + 24usize), 3usize, t)
        __thread_sleep(1000000u64)
    }
}

// Groups and tasks. Code generation calls these five.

/// The number of a group whose tasks may wait is its address plus 1. The others are in `std/core/jobs.ks`.
fn __group_new() -> usize {
    let s = __sched()
    if __atomic_load[u32](s + 8usize, 0i32) == 0u32 {
        __sched_tasks(s)
    }
    let g = __block_take(s, __worker(s), 17usize)
    __atomic_store[usize](g + 16usize, 0usize, 0i32)
    __atomic_store[u32](g + 8usize, 1u32, 0i32)
    if __cancels() {
        __group_open(g)
    }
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
    if __cancels() {
        __group_close(g)
    }
    let s = __sched_state()
    __block_give(s, __worker(s), 17usize, g)
}

/// Memory for a task of `size` bytes, which `code` runs.
fn __task_new(group: usize, size: usize, code: usize) -> usize {
    let s = __sched_state()
    let class = __block_class(if __cancels() { size + 32usize } else { size })
    let w = __worker(s)
    let t = __block_take(s, w, class)
    __set_word(t + 16usize, code)
    __set_word(t + 24usize, group)
    __set_word(t + 32usize, t + 64usize)
    __set_word(t + 40usize, class)
    __set_word(t + 56usize, 0usize)
    if group & 1usize == 0usize {
        // For `__task_start`. Not at 48, where a late message for a blocked thread may look.
        __set_word(t, w)
        __jobs_count(group, w, 1u32)
    } else {
        let _ = __atomic_fetch_add[u32](group - 1usize + 8usize, 1u32, 0i32)
    }
    t + 64usize
}

fn __task_start(memory: usize) {
    let t = memory - 64usize
    let group = __word(t + 24usize)
    if __cancels() {
        let cell = __word(t + 56usize)
        if cell != 0usize {
            __set_word(cell + 32usize, t)
        }
        __task_link(t)
    }
    if group & 1usize == 0usize {
        let cell = __word(t + 56usize)
        if cell != 0usize {
            __set_word(cell + 32usize, t)
        }
        __group_job_start(__sched_state(), __word(t), group, t)
        return
    }
    __atomic_store[u32](t + 8usize, 1u32, 2i32)
    __sched_put(__sched_state(), t)
}

/// Runs a frame, and blocks this thread until it is done.
@noinline
fn __block_on(code: usize, frame: usize) {
    let s = __sched()
    __sched_tasks(s)
    let own = __worker(s)
    var w = own
    var place = 0usize
    while w == 0usize && place < 128usize {
        w = __slot_claim(s, place)
        place = if place == 0usize { __word(s + 48usize) } else { place + 1usize }
    }
    let t = __block_take(s, 0usize, 0usize)
    __set_word(t + 16usize, code)
    __set_word(t + 24usize, 0usize)
    __set_word(t + 32usize, frame)
    __set_word(t + 40usize, 0usize)
    __atomic_store[u32](t + 48usize, 0u32, 0i32)
    __atomic_store[u32](t + 52usize, 0u32, 0i32)
    if __cancels() {
        __atomic_store[u32](t + 12usize, 0u32, 0i32)
    }
    let _ = __atomic_swap[u32](t + 8usize, 2u32, 4i32)
    if __task_run_as(code, frame, t) {
        let _ = __atomic_swap[u32](t + 8usize, 4u32, 4i32)
    } else {
        if !__atomic_cmpxchg[u32](t + 8usize, 2u32, 0u32, 4i32, 0i32).0 {
            let _ = __atomic_swap[u32](t + 8usize, 1u32, 4i32)
            __sched_put(s, t)
        }
        if w != 0usize {
            __worker_loop(s, w, t + 48usize)
        }
        while __atomic_load[u32](t + 48usize, 1i32) == 0u32 {
            __futex_wait(t + 48usize, 0u32)
        }
        __atomic_store[u32](t + 52usize, 0u32, 4i32)
    }
    if own == 0usize && w != 0usize {
        __worker_clear(s, w)
        __slot_leave(s, w)
    }
    __block_give(s, 0usize, 0usize, t)
}

/// Gives the tasks of a worker that ends to the others.
fn __worker_clear(s: usize, w: usize) {
    var t = __worker_next(s, w)
    while t != 0usize {
        __inject(s, t)
        __sched_notify(s)
        // Not those that are in the queue for all already.
        t = __atomic_swap[usize](w + 128usize, 0usize, 4i32)
        if t == 0usize {
            t = __queue_take(w)
        }
    }
}

/// Lets the other tasks run first.
fn __task_yield() {
    __task_wake(__task_current())
    __task_park()
}
