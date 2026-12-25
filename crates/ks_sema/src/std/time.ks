// Lengths of time, points in time, and the timers of tasks.

/// A length of time.
pub type Duration {
    nanos: u64,
}

impl Duration {
    pub fn from_nanos(n: u64) -> Duration { Duration(nanos: n) }

    pub fn from_micros(n: u64) -> Duration { Duration(nanos: __times(n, 1000u64)) }

    pub fn from_millis(n: u64) -> Duration { Duration(nanos: __times(n, 1000000u64)) }

    pub fn from_secs(n: u64) -> Duration { Duration(nanos: __times(n, 1000000000u64)) }

    pub fn as_nanos(self) -> u64 { self.nanos }

    pub fn as_millis(self) -> u64 { self.nanos / 1000000u64 }

    pub fn as_secs_f64(self) -> f64 { self.nanos.to_f64() / 1000000000.0 }
}

impl Eq for Duration {
    fn eq(self, rhs: Duration) -> bool { self.nanos == rhs.nanos }
}

impl Ord for Duration {
    fn lt(self, rhs: Duration) -> bool { self.nanos < rhs.nanos }
}

// The longest time instead of one that wrapped.
fn __times(n: u64, by: u64) -> u64 {
    if by != 0u64 && n > !0u64 / checked by { !0u64 } else { n.wrapping_mul(by) }
}

/// A point in time, from `io.now()`. Only the time between two of them means something.
pub type Instant {
    nanos: u64,
}

impl Instant {
    /// The time from `earlier` to this one, or 0 if it is not earlier.
    pub fn since(self, earlier: Instant) -> Duration {
        Duration(nanos: if self.nanos > earlier.nanos { self.nanos - earlier.nanos } else { 0u64 })
    }
}

/// What the clock shows after `time`, or the latest time it can.
fn __clock_after(time: Duration) -> usize {
    let now = __clock()
    let nanos = time.nanos.to_usize()
    if nanos > !0usize - now { !0usize } else { now + nanos }
}

// The timers: a heap of the addresses of nodes, which lie in the frames of the tasks that wait. A node:
//  0  when, on the clock of `__clock`     8  the task     16  its place in the heap plus 1, or 0
// Words 448 to 503 of the scheduler; 488 is the time up to which a worker sleeps at most.

fn __timer_node(s: usize, i: usize) -> usize {
    __word(__word(s + 456usize) + i * 8usize)
}

fn __timer_set(s: usize, i: usize, node: usize) {
    __set_word(__word(s + 456usize) + i * 8usize, node)
    __atomic_store[usize](node + 16usize, i + 1usize, 0i32)
}

// Moves the node that belongs at `at` up or down to where the order holds.
fn __timer_settle(s: usize, at: usize, node: usize) {
    var i = at
    let n = __word(s + 464usize)
    let when = __word(node)
    while i > 0usize {
        let up = (i - 1usize) / 2usize
        let other = __timer_node(s, up)
        if __word(other) <= when {
            break
        }
        __timer_set(s, i, other)
        i = up
    }
    loop {
        var down = 2usize * i + 1usize
        if down >= n {
            break
        }
        if down + 1usize < n && __word(__timer_node(s, down + 1usize)) < __word(__timer_node(s, down)) {
            down += 1usize
        }
        let other = __timer_node(s, down)
        if __word(other) >= when {
            break
        }
        __timer_set(s, i, other)
        i = down
    }
    __timer_set(s, i, node)
}

fn __timer_show_first(s: usize) {
    let first = if __word(s + 464usize) == 0usize { !0usize } else { __word(__timer_node(s, 0usize)) }
    __atomic_store[usize](s + 480usize, first, 4i32)
}

/// Wakes the task in `node` when its time has come. The node stays where it is until `__timer_remove`.
@noinline
fn __timer_add(s: usize, node: usize) {
    __spin_lock(s + 448usize)
    let n = __word(s + 464usize)
    if n == __word(s + 472usize) {
        let more = if n == 0usize { 64usize } else { n * 2usize }
        let old = __word(s + 456usize)
        let heap = __words_new(more * 8usize)
        if n > 0usize {
            __ptr_copy_nonoverlapping[usize](Ptr[usize].from_addr(old), Ptr[usize].from_addr(heap), n)
            unsafe { free(Ptr[u8].from_addr(old)) }
        }
        __set_word(s + 456usize, heap)
        __set_word(s + 472usize, more)
    }
    __set_word(s + 464usize, n + 1usize)
    __timer_settle(s, n, node)
    __timer_show_first(s)
    let is_first = __word(node + 16usize) == 1usize
    __spin_unlock(s + 448usize)
    // All workers may sleep for longer than that.
    if is_first && __word(node) < __atomic_load[usize](s + 488usize, 4i32) {
        __sched_notify(s)
    }
}

/// Does nothing if the time has come already.
fn __timer_remove(s: usize, node: usize) {
    if __atomic_load[usize](node + 16usize, 1i32) != 0usize {
        __timer_remove_early(s, node)
    }
}

@noinline
fn __timer_remove_early(s: usize, node: usize) {
    __spin_lock(s + 448usize)
    let at = __word(node + 16usize)
    if at != 0usize {
        __timer_take(s, at - 1usize)
        __timer_show_first(s)
    }
    __spin_unlock(s + 448usize)
}

fn __timer_take(s: usize, at: usize) {
    let n = __word(s + 464usize) - 1usize
    let node = __timer_node(s, at)
    let last = __timer_node(s, n)
    __set_word(s + 464usize, n)
    // From here on the node may be gone: its task does not take the lock any more.
    __atomic_store[usize](node + 16usize, 0usize, 2i32)
    if last != node {
        __timer_settle(s, at, last)
    }
}

/// Wakes the tasks whose time has come. Returns for how many milliseconds a worker may sleep then.
fn __timers_run(s: usize) -> u32 {
    loop {
        let first = __atomic_load[usize](s + 480usize, 4i32)
        if first == !0usize {
            return !0u32
        }
        let now = __clock()
        if first > now {
            // Not longer than a day, and never too short.
            let millis = (first - now + 999999usize) / 1000000usize
            return if millis > 86400000usize { 86400000u32 } else { millis.wrapping_to_u32() }
        }
        __spin_lock(s + 448usize)
        // Some at once, so that the workers do not wait for the lock all the time.
        var due: Array[usize, 32] = Array.filled(0usize)
        var n = 0usize
        while n < 32usize && __word(s + 464usize) != 0usize {
            let node = __timer_node(s, 0usize)
            if __word(node) > now {
                break
            }
            due[checked n] = __word(node + 8usize)
            n += 1usize
            __timer_take(s, 0usize)
        }
        __timer_show_first(s)
        __spin_unlock(s + 448usize)
        for i in 0usize..n {
            __task_wake(due[checked i])
        }
    }
}

/// Lets the task wait until the clock shows `when`.
fn __task_sleep(when: usize) -> Result[(), IoError] {
    if __cancels() && __canceled(__task_current()) {
        return Err(IoError.Canceled)
    }
    var node: Array[usize, 3] = [when, __task_current(), 0usize]
    let at = ptr_of(&node).addr()
    let s = __sched_state()
    if __clock() >= when {
        __task_yield()
        return Ok(())
    }
    __timer_add(s, at)
    while __clock() < when {
        if __cancels() && __canceled(__task_current()) {
            __timer_remove(s, at)
            return Err(IoError.Canceled)
        }
        __task_park()
    }
    __timer_remove(s, at)
    Ok(())
}
