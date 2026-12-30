// What `std/core/tasks.ks` needs of macOS 14.4 or newer: a clock, something to sleep on, and a port, which is a
// `kqueue`.
//
// It works like the port of `tasks_linux.ks`: any worker may sleep in it, each event (`EV_CLEAR`) is told once, a
// message lies in a ring, and an event of our own says that there is one. The alarm is a timer of the `kqueue`.
// The other events belong to sockets: see `std/io/ready_posix.ks`.

extern "C" fn clock_gettime_nsec_np(clock: i32) -> u64
extern "C" fn sysconf(name: i32) -> i64
extern "C" fn os_sync_wait_on_address(at: *u8, value: u64, size: usize, flags: u32) -> i32
extern "C" fn os_sync_wait_on_address_with_timeout(at: *u8, value: u64, size: usize, flags: u32, clock: u32, nanos: u64) -> i32
extern "C" fn os_sync_wake_by_address_any(at: *u8, size: usize, flags: u32) -> i32
extern "C" fn os_sync_wake_by_address_all(at: *u8, size: usize, flags: u32) -> i32
extern "C" fn kqueue() -> i32
extern "C" fn kevent(port: i32, changes: *u8, change_count: i32, events: *u8, max: i32, limit: *u8) -> i32
extern "C" fn getrlimit(what: i32, limit: *u64) -> i32
extern "C" fn pthread_attr_init(attr: *u8) -> i32
extern "C" fn pthread_attr_setstacksize(attr: *u8, size: usize) -> i32

/// Nanoseconds since some time before the start of the program, by `CLOCK_UPTIME_RAW`, which the timers have too.
fn __clock() -> usize { unsafe { clock_gettime_nsec_np(8i32) }.to_usize() }

/// Sleeps if the word at `at` is `seen`, until something wakes it. It can also wake up for no reason.
fn __futex_wait(at: usize, seen: u32) {
    let _ = unsafe { os_sync_wait_on_address(__at(at), seen.to_u64(), 4usize, 0u32) }
}

fn __futex_wake_one(at: usize) {
    let _ = unsafe { os_sync_wake_by_address_any(__at(at), 4usize, 0u32) }
}

fn __futex_wake_all(at: usize) {
    let _ = unsafe { os_sync_wake_by_address_all(__at(at), 4usize, 0u32) }
}

/// `__futex_wait`, but for about `nanos` at most.
fn __futex_wait_for(at: usize, seen: u32, nanos: usize) {
    // 32 is `OS_CLOCK_MACH_ABSOLUTE_TIME`. No time at all is an error.
    let limit = if nanos == 0usize { 1u64 } else { nanos.to_u64() }
    let _ = unsafe { os_sync_wait_on_address_with_timeout(__at(at), seen.to_u64(), 4usize, 0u32, 32u32, limit) }
}

fn __cpus() -> usize {
    let n = unsafe { sysconf(58i32) }
    if n < 1i64 { 1usize } else { n.wrapping_to_usize() }
}

/// Fills the 64 bytes of a `pthread_attr_t`: a new thread gets the stack that the main one may have, as on Linux.
/// By itself it would have 512 KiB. `__ks_thread_spawn` of the compiler does the same.
fn __thread_attr(attr: *u8) -> *u8 {
    var limit: Array[u64, 2] = [0u64, 0u64]
    // `RLIMIT_STACK`. The size has to be a number of whole pages.
    let _ = unsafe { getrlimit(3i32, ptr_of(&limit).cast[u64]()) }
    let most = if limit[0] < 0x4000000u64 { limit[0] } else { 0x4000000u64 }
    let size = (if most > 0x100000u64 { most } else { 0x100000u64 }) & !0xFFFFu64
    let _ = unsafe { pthread_attr_init(attr) }
    let _ = unsafe { pthread_attr_setstacksize(attr, size.to_usize()) }
    attr
}

// A port: 0 the `kqueue`, 24 1 as soon as there is a socket, 64 a lock, 72 and 80 how many messages were sent and
// taken, 128 a ring of them, each a key and what it is about. There are never more messages than threads that sleep,
// plus one for each thread that waits for a frame.
fn __port_new() -> usize {
    let port = __lines_new(128usize + 1024usize * 16usize)
    let own = unsafe { kqueue() }
    __set_word(port, own.wrapping_to_usize())
    // `EVFILT_USER` with `EV_ADD | EV_CLEAR`.
    if own < 0i32 || __port_change(port, 1usize, 0x0021_FFF6usize, 0usize, 0usize) != 0i32 {
        __abort("the port for tasks could not be made")
    }
    port
}

/// Changes one event of the port. A `kevent` is what it is of, then the filter in 16 bits, the flags in 16 and those
/// of the filter in 32, a number, and what it is about. 0, or what went wrong.
fn __port_change(port: usize, of: usize, what: usize, number: usize, about: usize) -> i32 {
    var event: Array[usize, 4] = [of, what, number, about]
    let done = unsafe { kevent(__word(port).wrapping_to_i32(), ptr_of(&event).cast[u8](), 1i32, Ptr[u8].null(), 0i32, Ptr[u8].null()) }
    if done >= 0i32 { 0i32 } else { __io_errno() }
}

/// Lets the port tell of everything that happens at a socket, to `__ready_event` with `cell`.
fn __port_watch(port: usize, socket: usize, cell: usize) -> i32 {
    __atomic_store[usize](port + 24usize, 1usize, 0i32)
    // `EVFILT_READ` and `EVFILT_WRITE`, with `EV_ADD | EV_CLEAR`.
    let code = __port_change(port, socket, 0x0021_FFFFusize, 0usize, cell)
    if code != 0i32 { code } else { __port_change(port, socket, 0x0021_FFFEusize, 0usize, cell) }
}

fn __port_ring(port: usize) {
    // `EVFILT_USER` with `NOTE_TRIGGER`.
    let _ = __port_change(port, 1usize, 0x0100_0000_0000_FFF6usize, 0usize, 0usize)
}

fn __port_poke(port: usize, key: usize, about: usize) {
    __spin_lock(port + 64usize)
    let n = __word(port + 72usize)
    let slot = port + 128usize + (n & 1023usize) * 16usize
    __set_word(slot, key)
    __set_word(slot + 8usize, about)
    __atomic_store[usize](port + 72usize, n + 1usize, 0i32)
    __spin_unlock(port + 64usize)
    __port_ring(port)
}

/// Fills `entries` with up to `max` messages of 32 bytes. Waits up to `millis` for the first event.
fn __port_wait(port: usize, entries: usize, max: usize, millis: u32) -> usize {
    if millis == 0u32 && __atomic_load[usize](port + 24usize, 0i32) == 0usize && __atomic_load[usize](port + 72usize, 0i32) == __atomic_load[usize](port + 80usize, 0i32) {
        // Often asked, and there is nothing that could have happened.
        return 0usize
    }
    var events: Array[usize, 128] = Array.filled(0usize)
    let at = ptr_of(&events).addr()
    var limit: Array[usize, 2] = [(millis / 1000u32).to_usize(), (millis % 1000u32).to_usize() * 1000000usize]
    let until = if millis == !0u32 { 0usize } else { ptr_of(&limit).addr() }
    let n = unsafe { kevent(__word(port).wrapping_to_i32(), Ptr[u8].null(), 0i32, __at(at), 32i32, __at(until)) }
    var count = 0usize
    var has_messages = false
    for i in 0usize..(if n < 0i32 { 0usize } else { n.wrapping_to_usize() }) {
        let event = at + i * 32usize
        let what = __word(event + 8usize)
        let filter = what & 0xFFFFusize
        if filter == 0xFFF6usize {
            has_messages = true
        } else if filter == 0xFFF9usize {
            __set_word(entries, 4usize)
            count = 1usize
        } else {
            // With `EV_EOF` at the side that reads, it stays ready.
            let reads = filter == 0xFFFFusize
            __ready_event(__word(event + 24usize), reads, !reads, reads && what & 0x8000_0000usize != 0usize)
        }
    }
    if has_messages { __port_take(port, entries, count, max) } else { count }
}

/// Takes messages, behind the `count` that `entries` has.
fn __port_take(port: usize, entries: usize, count: usize, max: usize) -> usize {
    var made = count
    __spin_lock(port + 64usize)
    var n = __word(port + 80usize)
    let sent = __word(port + 72usize)
    while n != sent && made < max {
        let slot = port + 128usize + (n & 1023usize) * 16usize
        __set_word(entries + made * 32usize, __word(slot))
        __set_word(entries + made * 32usize + 8usize, __word(slot + 8usize))
        made += 1usize
        n += 1usize
    }
    __atomic_store[usize](port + 80usize, n, 0i32)
    __spin_unlock(port + 64usize)
    if n != sent {
        // The rest is for another thread.
        __port_ring(port)
    }
    made
}

/// Lets a message come at `when`. True if it is that late already. One timer is enough: see `tasks_linux.ks`.
fn __port_alarm(s: usize, w: usize, when: usize) -> bool {
    let now = __clock()
    if when <= now {
        return true
    }
    // For longer times some milliseconds do not matter, as for the limits of streams.
    if when - now > 1000000000usize {
        return false
    }
    // `EVFILT_TIMER` with `EV_ADD | EV_ONESHOT` and `NOTE_NSECONDS | NOTE_CRITICAL`: the system does not put it off.
    let _ = __port_change(__word(s + 24usize), 2usize, 0x0024_0011_FFF9usize, when - now, 0usize)
    false
}

/// Not needed: no event is about an operation.
fn __port_finish(event: usize) -> usize { 0usize }
