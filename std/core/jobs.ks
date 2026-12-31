// `par for`, and task groups whose tasks run to their end once they have started.
//
// A loop is split in two as long as others may take the second half, after Rayon and "Lazy Binary
// Splitting" (Tzannes et al.): the halves lie on the stack of the thread that splits, and each worker
// has a deque of them (Chase and Lev). A part of a loop without `reduce` that runs is split again as soon
// as a thread has no work, down to a 16th of it. The workers are those of `std/core/tasks.ks`. The thread that starts
// a loop is one of them until the loop ends.
//
// A thread that waits for a loop or a group may only help with jobs inside it: the code around the wait
// may hold a lock that any other job needs, and that job would then block the thread that has to
// release it. So each open loop and group is a scope, which knows the one around it. A thief reads the
// scope of a job before it owns the job, so scopes lie in memory that stays valid. What it read counts
// only if the steal succeeds, and then the scope was alive.

// A scope: 0 the one around it, 8 its depth.

// A job: 0 what it is, 8 its address, 16 its scope.
type __Job {
    // 0 none, 1 a part of a loop, 2 a part of a loop with `reduce`, 3 a task
    kind: usize,
    at: usize,
    scope: usize,
}

/// True if a job of `scope` lies in `within`. Everything does if that is 0.
fn __is_within(scope: usize, within: usize) -> bool {
    if within == 0usize || scope == within {
        return true
    }
    if scope == 0usize {
        return false
    }
    var steps = __atomic_load[usize](scope + 8usize, 0i32).wrapping_to_i64()
    steps = steps.wrapping_sub(__atomic_load[usize](within + 8usize, 0i32).wrapping_to_i64())
    var at = scope
    while steps > 0i64 && at != 0usize {
        at = __atomic_load[usize](at, 0i32)
        steps -= 1i64
    }
    at == within
}

fn __job_slot(w: usize, i: i64) -> usize {
    w + 2752usize + (i.wrapping_to_usize() & 4095usize) * 24usize
}

fn __job_read(slot: usize) -> __Job {
    __Job(
        kind: __atomic_load[usize](slot, 0i32),
        at: __atomic_load[usize](slot + 8usize, 0i32),
        scope: __atomic_load[usize](slot + 16usize, 0i32),
    )
}

/// False if the deque is full.
fn __job_push(s: usize, w: usize, kind: usize, at: usize, scope: usize) -> bool {
    let b = __atomic_load[i64](w + 2624usize, 0i32)
    if b.wrapping_sub(__atomic_load[i64](w + 2560usize, 1i32)) >= 4095i64 {
        return false
    }
    let slot = __job_slot(w, b)
    __atomic_store[usize](slot, kind, 0i32)
    __atomic_store[usize](slot + 8usize, at, 0i32)
    __atomic_store[usize](slot + 16usize, scope, 0i32)
    __atomic_store[i64](w + 2624usize, b.wrapping_add(1i64), 2i32)
    __jobs_notify(s)
    true
}

/// True if there is a job in a deque.
fn __jobs_any(s: usize) -> bool { __atomic_load[usize](s + 576usize, 4i32) != 0usize && __jobs_any_far(s) }

@noinline
fn __jobs_any_far(s: usize) -> bool {
    for i in 0usize..__atomic_load[usize](s + 704usize, 4i32) {
        let w = __slot_worker(s, i)
        if w != 0usize && __atomic_load[i64](w + 2560usize, 4i32) < __atomic_load[i64](w + 2624usize, 4i32) {
            return true
        }
    }
    false
}

/// Worker `w`, which this thread is, opens a loop or a group. Only the first one costs the others anything.
fn __jobs_open(s: usize, w: usize) {
    let n = __word(w + 2712usize)
    __set_word(w + 2712usize, n + 1usize)
    if n == 0usize {
        let _ = __atomic_fetch_add[usize](s + 576usize, 1usize, 4i32)
    }
}

fn __jobs_close(s: usize, w: usize) {
    let n = __word(w + 2712usize) - 1usize
    __set_word(w + 2712usize, n)
    if n == 0usize {
        let _ = __atomic_fetch_sub[usize](s + 576usize, 1usize, 4i32)
    }
}

fn __no_job() -> __Job { __Job(kind: 0usize, at: 0usize, scope: 0usize) }

/// The newest job of worker `w`, which this thread is, if it lies in `within`.
fn __job_pop(s: usize, w: usize, within: usize) -> __Job {
    let b = __atomic_load[i64](w + 2624usize, 0i32).wrapping_sub(1i64)
    if within != 0usize {
        // Only this thread writes the slots, so it can look at the job first.
        if __atomic_load[i64](w + 2560usize, 0i32) > b || !__is_within(__job_read(__job_slot(w, b)).scope, within) {
            return __no_job()
        }
    }
    // A thief that reads this instead of what `__job_push` wrote must see the older jobs too.
    __atomic_store[i64](w + 2624usize, b, 2i32)
    __atomic_fence(4i32)
    let top = __atomic_load[i64](w + 2560usize, 0i32)
    if top > b {
        __atomic_store[i64](w + 2624usize, b.wrapping_add(1i64), 2i32)
        return __no_job()
    }
    let job = __job_read(__job_slot(w, b))
    if top == b {
        // The last one: a thief may want it too.
        let ours = __atomic_cmpxchg[i64](w + 2560usize, top, top.wrapping_add(1i64), 4i32, 0i32).0
        __atomic_store[i64](w + 2624usize, b.wrapping_add(1i64), 2i32)
        if !ours {
            return __no_job()
        }
    }
    job
}

/// Takes the task `t` out of the deque of worker `w`, which this thread is, if it is the newest job there.
fn __job_take_back(s: usize, w: usize, t: usize) -> bool {
    let b = __atomic_load[i64](w + 2624usize, 0i32).wrapping_sub(1i64)
    if __atomic_load[i64](w + 2560usize, 0i32) > b || __atomic_load[usize](__job_slot(w, b) + 8usize, 0i32) != t {
        return false
    }
    __job_pop(s, w, 0usize).kind != 0usize
}

/// The oldest job of another worker, if it lies in `within`.
fn __job_steal(s: usize, from: usize, within: usize) -> __Job {
    let top = __atomic_load[i64](from + 2560usize, 1i32)
    __atomic_fence(4i32)
    if top >= __atomic_load[i64](from + 2624usize, 1i32) {
        return __no_job()
    }
    let job = __job_read(__job_slot(from, top))
    if !__is_within(job.scope, within) || !__atomic_cmpxchg[i64](from + 2560usize, top, top.wrapping_add(1i64), 4i32, 0i32).0 {
        return __no_job()
    }
    job
}

fn __job_find(s: usize, w: usize, within: usize) -> __Job {
    let own = __job_pop(s, w, within)
    if own.kind != 0usize {
        return own
    }
    let n = __atomic_load[usize](s + 704usize, 0i32)
    var i = __random(w) % checked n
    for _ in 0usize..n {
        let from = __slot_worker(s, i)
        if from != w && from != 0usize {
            let job = __job_steal(s, from, within)
            if job.kind != 0usize {
                return job
            }
        }
        i = if i + 1usize < n { i + 1usize } else { 0usize }
    }
    __no_job()
}

fn __job_run(s: usize, w: usize, job: __Job) {
    if __cancels() && job.kind != 3usize && __task_here() != 0usize {
        let t = __task_away()
        __job_run(s, w, job)
        __task_back(t)
        return
    }
    let outer = __word(w + 2688usize)
    __set_word(w + 2688usize, job.scope)
    // The loop or group of the job is open, so what the job opens needs not be counted for the others.
    __set_word(w + 2712usize, __word(w + 2712usize) + 1usize)
    if job.kind == 1usize {
        __part_run(s, w, job.at)
    } else if job.kind == 2usize {
        __fold_run(s, w, job.at)
    } else {
        __group_job_run(s, w, job.at)
    }
    __set_word(w + 2712usize, __word(w + 2712usize) - 1usize)
    __set_word(w + 2688usize, outer)
}

/// Wakes any thread sleeping in `__jobs_help` or `__jobs_run`, after a SeqCst operation has already published the state change.
@cold
@noinline
fn __jobs_wake_now(s: usize) {
    if __atomic_swap[u32](s + 132usize, 0u32, 4i32) != 0u32 {
        let _ = __atomic_fetch_add[u32](s + 136usize, 1u32, 4i32)
        __futex_wake_all(s + 136usize)
    }
}

/// Wakes any thread sleeping in `__jobs_help` or `__jobs_run`.
fn __jobs_wake(s: usize) {
    __atomic_fence(4i32)
    if __atomic_load[u32](s + 132usize, 0i32) != 0u32 {
        __jobs_wake_now(s)
    }
}

/// Slow path of `__jobs_help`: yields for ~1 ms, then sleeps until `done` is non-zero or a job in `within` is found.
@cold
@noinline
fn __jobs_help_slow(s: usize, w: usize, done: usize, within: usize) -> __Job {
    let since = __clock()
    var last = since
    while __atomic_load[u32](done, 1i32) == 0u32 {
        let job = __job_find(s, w, within)
        if job.kind != 0usize {
            return job
        }
        if __clock().wrapping_sub(last) >= 1000000usize {
            let epoch = __atomic_load[u32](s + 136usize, 0i32)
            let _ = __atomic_swap[u32](s + 132usize, 1u32, 4i32)
            if __atomic_load[u32](done, 1i32) == 0u32 {
                let again = __job_find(s, w, within)
                if again.kind != 0usize {
                    return again
                }
                __futex_wait(s + 136usize, epoch)
            }
            last = __clock()
        } else {
            __thread_yield()
        }
    }
    __no_job()
}

/// Helps with the jobs in `within` until the `u32` at `done` is not 0.
fn __jobs_help(s: usize, w: usize, done: usize, within: usize) {
    var step = 0u32
    while __atomic_load[u32](done, 1i32) == 0u32 {
        let job = __job_find(s, w, within)
        if job.kind != 0usize {
            if step > 1u32 {
                let _ = __atomic_fetch_sub[u32](s + 640usize, 1u32, 0i32)
            }
            __job_run(s, w, job)
            step = 0u32
            continue
        }
        if step == 1u32 {
            // Those that work split their parts for this thread too.
            let _ = __atomic_fetch_add[u32](s + 640usize, 1u32, 0i32)
        }
        if step < 64u32 {
            __channel_pause(1u32)
            step += 1u32
        } else {
            let found = __jobs_help_slow(s, w, done, within)
            if found.kind != 0usize {
                let _ = __atomic_fetch_sub[u32](s + 640usize, 1u32, 0i32)
                __job_run(s, w, found)
                step = 0u32
            }
        }
    }
    if step > 1u32 {
        let _ = __atomic_fetch_sub[u32](s + 640usize, 1u32, 0i32)
    }
}

// Scopes

/// The scope of a loop in the current one, or 0 if too many are open.
fn __scope_open(s: usize, w: usize) -> usize {
    let n = __word(w + 2696usize)
    if n == 1024usize {
        return 0usize
    }
    __set_word(w + 2696usize, n + 1usize)
    let scope = w + 101056usize + n * 16usize
    __scope_new(w, scope)
    __jobs_open(s, w)
    scope
}

fn __scope_new(w: usize, scope: usize) {
    let outer = __word(w + 2688usize)
    __atomic_store[usize](scope, outer, 0i32)
    __atomic_store[usize](scope + 8usize, if outer == 0usize { 1usize } else { __word(outer + 8usize) + 1usize }, 0i32)
}

fn __scope_close(s: usize, w: usize) {
    __jobs_close(s, w)
    __set_word(w + 2696usize, __word(w + 2696usize) - 1usize)
}

// `par for`. A part: 0 start, 8 end, 16 the smallest part, 24 how often it may be split yet,
// 32 the code, 40 what the code gets, 48 a `u32`: it is done.

/// Runs the code for `start..end` in parts. The caller makes an empty range one with `start == end`.
@noinline
fn __par_for(start: usize, end: usize, grain: usize, code: usize, env: usize) {
    if start == end {
        return
    }
    if __cancels() && __task_here() != 0usize {
        let t = __task_away()
        __par_for(start, end, grain, code, env)
        __task_back(t)
        return
    }
    let s = __sched_state()
    let nt = __threads(s)
    let least = if grain.wrapping_to_i64() > 0i64 { grain } else { 1usize }
    if nt > 1usize && end.wrapping_sub(start) > least {
        let _ = __sched()
        __sched_threads(s)
        let own = __worker(s)
        // Another thread may be worker 0. Then this one does the work alone.
        let w = if own != 0usize { own } else { __slot_claim(s, 0usize) }
        if w != 0usize {
            let scope = __scope_open(s, w)
            if scope != 0usize {
                let outer = __word(w + 2688usize)
                __set_word(w + 2688usize, scope)
                __par_split(s, w, start, end, least, nt.wrapping_to_i64() * 2i64, code, env)
                __set_word(w + 2688usize, outer)
                __scope_close(s, w)
            } else {
                let _ = __call_c(code, start, end, env, 0usize, 0usize, 0usize, 0usize, 0usize)
            }
            if own == 0usize {
                __slot_leave(s, w)
            }
            return
        }
    }
    let _ = __call_c(code, start, end, env, 0usize, 0usize, 0usize, 0usize, 0usize)
}

fn __par_split(s: usize, w: usize, start: usize, end: usize, smallest: usize, budget: i64, code: usize, env: usize) {
    var lo = start
    var least = smallest
    var splits = budget
    var is_split = true
    while end.wrapping_sub(lo) > least {
        if splits <= 0i64 {
            if is_split {
                // What is left runs in pieces, with a look at the others after each: one iteration can take as long as a thousand others.
                is_split = false
                let piece = end.wrapping_sub(lo) / 16usize
                if piece > least {
                    least = piece
                }
            }
            if __atomic_load[u32](s + 640usize, 0i32) == 0u32 {
                let _ = __call_c(code, lo, lo.wrapping_add(least), env, 0usize, 0usize, 0usize, 0usize, 0usize)
                lo = lo.wrapping_add(least)
                continue
            }
            splits = __word(s + 16usize).wrapping_to_i64()
        }
        let mid = lo.wrapping_add(end.wrapping_sub(lo) / 2usize)
        var part: Array[usize, 7] = [mid, end, least, (splits / 2i64).wrapping_to_usize(), code, env, 0usize]
        let at = ptr_of(&part).addr()
        if !__job_push(s, w, 1usize, at, __word(w + 2688usize)) {
            break
        }
        __par_split(s, w, lo, mid, least, splits / 2i64, code, env)
        let job = __job_pop(s, w, 0usize)
        if job.kind != 0usize {
            if job.at == at {
                // Nobody took the second half.
                lo = mid
                splits = splits / 2i64
                continue
            }
            __job_run(s, w, job)
        }
        __jobs_help(s, w, at + 48usize, __word(w + 2688usize))
        return
    }
    let _ = __call_c(code, lo, end, env, 0usize, 0usize, 0usize, 0usize, 0usize)
}

/// A part that another worker took: more of them may want work now.
fn __part_run(s: usize, w: usize, at: usize) {
    let splits = __word(at + 24usize).wrapping_to_i64()
    let n = __word(s + 16usize).wrapping_to_i64()
    __par_split(
        s, w, __word(at), __word(at + 8usize), __word(at + 16usize), if splits < n { n } else { splits },
        __word(at + 32usize), __word(at + 40usize),
    )
    __atomic_store[u32](at + 48usize, 1u32, 2i32)
    __jobs_wake(s)
}

// `par for` with `reduce`. A part has more: 56 the code that joins two results, 64 where the result
// goes, 72 its size, 80 its alignment. The results are joined from left to right.

@noinline
fn __par_reduce(
    start: usize, end: usize, grain: usize, code: usize, join: usize, env: usize, out: usize, size: usize, align: usize,
) {
    if start == end {
        return
    }
    if __cancels() && __task_here() != 0usize {
        let t = __task_away()
        __par_reduce(start, end, grain, code, join, env, out, size, align)
        __task_back(t)
        return
    }
    let s = __sched_state()
    let nt = __threads(s)
    let least = if grain.wrapping_to_i64() > 0i64 { grain } else { 1usize }
    if nt > 1usize && end.wrapping_sub(start) > least {
        let _ = __sched()
        __sched_threads(s)
        let own = __worker(s)
        let w = if own != 0usize { own } else { __slot_claim(s, 0usize) }
        if w != 0usize {
            let scope = __scope_open(s, w)
            if scope != 0usize {
                let outer = __word(w + 2688usize)
                __set_word(w + 2688usize, scope)
                var all: Array[usize, 11] = [start, end, least, nt * 2usize, code, env, 0usize, join, out, size, align]
                __fold_split(s, w, ptr_of(&all).addr())
                __set_word(w + 2688usize, outer)
                __scope_close(s, w)
            } else {
                let _ = __call_c(code, start, end, env, out, 0usize, 0usize, 0usize, 0usize)
            }
            if own == 0usize {
                __slot_leave(s, w)
            }
            return
        }
    }
    let _ = __call_c(code, start, end, env, out, 0usize, 0usize, 0usize, 0usize)
}

/// Does the part at `p`, which nobody else changes.
fn __fold_split(s: usize, w: usize, p: usize) {
    let lo = __word(p)
    let end = __word(p + 8usize)
    let least = __word(p + 16usize)
    let code = __word(p + 32usize)
    let env = __word(p + 40usize)
    let out = __word(p + 64usize)
    if end.wrapping_sub(lo) > least {
        var splits = __word(p + 24usize).wrapping_to_i64()
        if splits <= 0i64 && __atomic_load[u32](s + 640usize, 0i32) != 0u32 {
            splits = __word(s + 16usize).wrapping_to_i64()
        }
        if splits > 0i64 {
            let mid = lo.wrapping_add(end.wrapping_sub(lo) / 2usize)
            let half = (splits / 2i64).wrapping_to_usize()
            let join = __word(p + 56usize)
            let size = __word(p + 72usize)
            let align = __word(p + 80usize)
            var small = __TaskLine(words: Array.filled(0u64))
            // A size is a multiple of the alignment.
            let class = if size > 64usize || align > 64usize { __block_class(size + align) } else { 0usize }
            let block = if size > 64usize || align > 64usize { __block_take(s, w, class) } else { 0usize }
            let result = if block == 0usize {
                ptr_of(&small).addr()
            } else {
                let last = block + 64usize + align - 1usize
                last - last % checked align
            }
            var right: Array[usize, 11] = [mid, end, least, half, code, env, 0usize, join, result, size, align]
            let at = ptr_of(&right).addr()
            let taken = __job_push(s, w, 2usize, at, __word(w + 2688usize))
            if taken {
                var left: Array[usize, 11] = [lo, mid, least, half, code, env, 0usize, join, out, size, align]
                __fold_split(s, w, ptr_of(&left).addr())
                let job = __job_pop(s, w, 0usize)
                if job.kind != 0usize && job.at == at {
                    __fold_split(s, w, at)
                } else {
                    if job.kind != 0usize {
                        __job_run(s, w, job)
                    }
                    __jobs_help(s, w, at + 48usize, __word(w + 2688usize))
                }
                let _ = __call_c(join, out, result, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize)
            }
            if block != 0usize {
                __block_give(s, w, class, block)
            }
            if taken {
                return
            }
        }
    }
    let _ = __call_c(code, lo, end, env, out, 0usize, 0usize, 0usize, 0usize)
}

fn __fold_run(s: usize, w: usize, at: usize) {
    let n = __word(s + 16usize)
    if __word(at + 24usize).wrapping_to_i64() < n.wrapping_to_i64() {
        __set_word(at + 24usize, n)
    }
    __fold_split(s, w, at)
    __atomic_store[u32](at + 48usize, 1u32, 2i32)
    __jobs_wake(s)
}

// Groups of tasks that do not wait. The body of a group may hold a lock that a task takes, so the start
// of a task never runs one. A group is a block:
//  0  the tasks that no deque took, the last one first
//  8  the tasks that are not done, as far as other threads started or ended them. The rest is at 12, which
//     only the thread of the group touches: what one thread does alone needs no atomic operation.
// 16  0, as a late `__group_leave` may look for a task here
// 24  where tasks go: 0 to the list at 0, 1 to the deques, 2 (a single thread) to the list at 32
// 28  1 if this thread is a worker only for the group
// 32  tasks of the thread of the group, the last one first     40  the worker that this thread is, or 0
// 48  the scope      64  see `std/core/cancel.ks`

@noinline
fn __jobs_new() -> usize {
    let s = __sched()
    var w = __worker(s)
    var ours = 0u32
    let n = __threads(s)
    if n > 1usize {
        __sched_threads(s)
    }
    if w == 0usize {
        w = __slot_claim(s, 0usize)
        ours = if w != 0usize { 1u32 } else { 0u32 }
    }
    let g = __block_take(s, w, 17usize)
    __atomic_store[u32](g + 8usize, 0u32, 0i32)
    __atomic_store[u32](g + 12usize, 0u32, 0i32)
    __atomic_store[usize](g, 0usize, 0i32)
    __atomic_store[usize](g + 16usize, 0usize, 0i32)
    __atomic_store[u32](g + 24usize, if w == 0usize { 0u32 } else if n > 1usize { 1u32 } else { 2u32 }, 0i32)
    __atomic_store[u32](g + 28usize, ours, 0i32)
    __set_word(g + 32usize, 0usize)
    __set_word(g + 40usize, w)
    if w != 0usize && n > 1usize {
        __scope_new(w, g + 48usize)
        __jobs_open(s, w)
    }
    if __cancels() {
        __group_open(g)
    }
    g
}

/// The scope of a group, or 0 if its tasks do not go to the deques.
fn __group_scope(g: usize) -> usize {
    if __atomic_load[u32](g + 24usize, 0i32) == 1u32 { g + 48usize } else { 0usize }
}

/// Decrements the tasks of a group that are not done, waking any sleeping waiter if done from another thread.
fn __jobs_dec(s: usize, g: usize, w: usize) {
    if w != 0usize && w == __word(g + 40usize) {
        __atomic_store[u32](g + 12usize, __atomic_load[u32](g + 12usize, 0i32).wrapping_sub(1u32), 0i32)
    } else {
        let _ = __atomic_fetch_add[u32](g + 8usize, !0u32, 4i32)
        if __atomic_load[u32](s + 132usize, 0i32) != 0u32 {
            __jobs_wake_now(s)
        }
    }
}

/// Adds `n` to the tasks of a group that are not done. `w` is the worker that this thread is, or 0.
fn __jobs_count(g: usize, w: usize, n: u32) {
    if w != 0usize && w == __word(g + 40usize) {
        __atomic_store[u32](g + 12usize, __atomic_load[u32](g + 12usize, 0i32).wrapping_add(n), 0i32)
    } else {
        let _ = __atomic_fetch_add[u32](g + 8usize, n, 4i32)
    }
}

/// `w` is the worker that this thread is, or 0.
fn __group_job_start(s: usize, w: usize, g: usize, t: usize) {
    if w != 0usize {
        let to = __atomic_load[u32](g + 24usize, 0i32)
        if to == 1u32 && __job_push(s, w, 3usize, t, g + 48usize) {
            return
        }
        if to == 2u32 && w == __word(g + 40usize) {
            __set_word(t, __word(g + 32usize))
            __set_word(g + 32usize, t)
            return
        }
    }
    var first = __atomic_load[usize](g, 0i32)
    loop {
        __set_word(t, first)
        let swapped = __atomic_cmpxchg[usize](g, first, t, 2i32, 0i32)
        if swapped.0 {
            __jobs_wake(s)
            return
        }
        first = swapped.1
    }
}

/// Takes back the task `t`, which this thread started, if no other thread can have met it.
fn __group_take_back(s: usize, w: usize, g: usize, t: usize) -> bool {
    if w == 0usize {
        return false
    }
    let to = __atomic_load[u32](g + 24usize, 0i32)
    if to == 1u32 {
        return __job_take_back(s, w, t)
    }
    if to == 2u32 && w == __word(g + 40usize) && __word(g + 32usize) == t {
        __set_word(g + 32usize, __word(t))
        return true
    }
    false
}

fn __group_job_run(s: usize, w: usize, t: usize) {
    let g = __word(t + 24usize)
    let cell = __word(t + 56usize)
    if cell == 0usize || __cell_claim(cell, 2u32) {
        __job_task_run(t)
        __block_give(s, w, __word(t + 40usize), t)
    } else {
        __cell_leave(cell)
    }
    __jobs_dec(s, g, w)
}

/// Runs the tasks that no deque took in the order they started, or gives them to the other workers.
fn __group_run_later(s: usize, w: usize, g: usize) {
    var t = __word(g + 32usize)
    if t != 0usize {
        __set_word(g + 32usize, 0usize)
    } else {
        t = __atomic_swap[usize](g, 0usize, 1i32)
    }
    var first = 0usize
    while t != 0usize {
        let next = __word(t)
        __set_word(t, first)
        first = t
        t = next
    }
    let scope = __group_scope(g)
    while first != 0usize {
        let next = __word(first)
        if scope == 0usize || w == 0usize {
            __group_job_run(s, w, first)
        } else if !__job_push(s, w, 3usize, first, scope) {
            __job_run(s, w, __Job(kind: 3usize, at: first, scope: scope))
        }
        first = next
    }
}

/// `__group_run_later`, if there are such tasks.
fn __group_hand_out(s: usize, w: usize, g: usize) -> bool {
    // Only the thread of the group may look at its own list.
    let any = (w != 0usize && w == __word(g + 40usize) && __word(g + 32usize) != 0usize) || __atomic_load[usize](g, 0i32) != 0usize
    if any {
        __group_run_later(s, w, g)
    }
    any
}

/// Slow path of `__jobs_run`: yields for ~1 ms, then sleeps until `cell` / `g` is done or work arrives.
@cold
@noinline
fn __jobs_run_slow(s: usize, w: usize, g: usize, cell: usize, scope: usize) -> __Job {
    var last = __clock()
    loop {
        let done = if cell != 0usize {
            __cell_is_done(cell)
        } else {
            __atomic_load[u32](g + 8usize, 1i32).wrapping_add(__atomic_load[u32](g + 12usize, 0i32)) == 0u32
        }
        if done || __group_hand_out(s, w, g) {
            return __no_job()
        }
        let job = if scope == 0usize || w == 0usize { __no_job() } else { __job_find(s, w, scope) }
        if job.kind != 0usize {
            return job
        }
        if __clock().wrapping_sub(last) >= 1000000usize {
            let epoch = __atomic_load[u32](s + 136usize, 0i32)
            let _ = __atomic_swap[u32](s + 132usize, 1u32, 4i32)
            let now_done = if cell != 0usize {
                __cell_is_done(cell)
            } else {
                __atomic_load[u32](g + 8usize, 1i32).wrapping_add(__atomic_load[u32](g + 12usize, 0i32)) == 0u32
            }
            if now_done || __group_hand_out(s, w, g) {
                return __no_job()
            }
            let again = if scope == 0usize || w == 0usize { __no_job() } else { __job_find(s, w, scope) }
            if again.kind != 0usize {
                return again
            }
            __futex_wait(s + 136usize, epoch)
            last = __clock()
        } else {
            __thread_yield()
        }
    }
}

/// Helps with the tasks of a group until a result is in `cell`, or if that is 0, until all are done.
fn __jobs_run(s: usize, w: usize, g: usize, cell: usize) {
    let scope = __group_scope(g)
    var step = 0u32
    loop {
        if cell != 0usize {
            if __cell_is_done(cell) {
                return
            }
        } else if __atomic_load[u32](g + 8usize, 1i32).wrapping_add(__atomic_load[u32](g + 12usize, 0i32)) == 0u32 {
            return
        }
        if __group_hand_out(s, w, g) {
            step = 0u32
            continue
        }
        let job = if scope == 0usize || w == 0usize { __no_job() } else { __job_find(s, w, scope) }
        if job.kind != 0usize {
            __job_run(s, w, job)
            step = 0u32
        } else if step < 64u32 {
            __channel_pause(1u32)
            step += 1u32
        } else {
            let found = __jobs_run_slow(s, w, g, cell, scope)
            if found.kind != 0usize {
                __job_run(s, w, found)
            }
            step = 0u32
        }
    }
}

/// Waits for the tasks of a group, in the thread that made it.
@noinline
fn __jobs_wait(g: usize) {
    let s = __sched_state()
    let w = __word(g + 40usize)
    __jobs_run(s, w, g, 0usize)
    if __cancels() {
        __group_close(g)
    }
    if __group_scope(g) != 0usize {
        __jobs_close(s, w)
    }
    let ours = __atomic_load[u32](g + 28usize, 0i32)
    __block_give(s, w, 17usize, g)
    if ours != 0u32 {
        __slot_leave(s, w)
    }
}
