// What `std/core/tasks.ks` needs of Linux: a clock, something to sleep on, and a port, which is an `epoll`.
//
// Any worker may sleep in the `epoll`. Everything in it is edge-triggered, so that the system wakes one of
// them for each event and none twice. A message lies in a ring, and an `eventfd` says that there is one. A
// `timerfd` is the alarm. The other events belong to sockets: see `std/io/ready_posix.ks`.

extern "C" fn clock_gettime(clock: i32, now: *i64) -> i32
extern "C" fn sysconf(name: i32) -> i64
extern "C" fn syscall(number: i64, at: *u8, does: i64, value: u64, until: *u8) -> i64
extern "C" fn epoll_create1(flags: i32) -> i32
extern "C" fn epoll_ctl(port: i32, does: i32, file: i32, event: *u8) -> i32
extern "C" fn epoll_wait(port: i32, events: *u8, max: i32, millis: i32) -> i32
extern "C" fn eventfd(start: u32, flags: i32) -> i32
extern "C" fn timerfd_create(clock: i32, flags: i32) -> i32
extern "C" fn timerfd_settime(timer: i32, flags: i32, time: *i64, old: *i64) -> i32

/// Nanoseconds since some time before the start of the program.
fn __clock() -> usize {
    var now: Array[i64, 2] = [0i64, 0i64]
    let _ = unsafe { clock_gettime(1i32, ptr_of(&now).cast[i64]()) }
    (now[0].wrapping_mul(1000000000i64) + now[1]).wrapping_to_usize()
}

/// 128 says that no other process has the word.
fn __futex(at: usize, does: i64, value: u64, limit: usize) {
    let _ = unsafe { syscall(__futex_number(), __at(at), 128i64 + does, value, __at(limit)) }
}

/// Sleeps if the word at `at` is `seen`, until something wakes it. It can also wake up for no reason.
fn __futex_wait(at: usize, seen: u32) { __futex(at, 0i64, seen.to_u64(), 0usize) }

fn __futex_wake_one(at: usize) { __futex(at, 1i64, 1u64, 0usize) }

fn __futex_wake_all(at: usize) { __futex(at, 1i64, 0x7FFF_FFFFu64, 0usize) }

/// `__futex_wait`, but for about `nanos` at most.
fn __futex_wait_for(at: usize, seen: u32, nanos: usize) {
    var limit: Array[usize, 2] = [nanos / 1000000000usize, nanos % 1000000000usize]
    __futex(at, 0i64, seen.to_u64(), ptr_of(&limit).addr())
}

fn __cpus() -> usize {
    let n = unsafe { sysconf(84i32) }
    if n < 1i64 { 1usize } else { n.wrapping_to_usize() }
}

/// How a new thread is made: glibc gives it the stack that the main one may have.
fn __thread_attr(attr: *u8) -> *u8 { __at(0usize) }

// A port: 0 the `epoll`, 8 the `eventfd`, 16 the `timerfd`, 24 1 as soon as there is a socket, 64 a lock, 72 and
// 80 how many messages were sent and taken, 128 a ring of them, each a key and what it is about. There are never
// more messages than threads that sleep, plus one for each thread that waits for a frame.
fn __port_new() -> usize {
    let port = __lines_new(128usize + 1024usize * 16usize)
    let own = unsafe { epoll_create1(0x80000i32) }
    let bell = unsafe { eventfd(0u32, 0x80800i32) }
    let timer = unsafe { timerfd_create(1i32, 0x80800i32) }
    __set_word(port, own.wrapping_to_usize())
    __set_word(port + 8usize, bell.wrapping_to_usize())
    __set_word(port + 16usize, timer.wrapping_to_usize())
    // `EPOLLIN | EPOLLET`.
    if own < 0i32 || __port_add(port, bell, 0x8000_0001u32, 1usize) != 0i32 || __port_add(port, timer, 0x8000_0001u32, 2usize) != 0i32 {
        __abort("the port for tasks could not be made")
    }
    port
}

/// Lets the port tell of `events` of a file, as `about`. 0, or what went wrong.
fn __port_add(port: usize, file: i32, events: u32, about: usize) -> i32 {
    var event: Array[u32, 4] = [events, 0u32, 0u32, 0u32]
    let at = ptr_of(&event).cast[u32]()
    __ptr_write[u32](at, __event_about(), about.wrapping_to_u32())
    __ptr_write[u32](at, __event_about() + 1usize, (about >> 32u32).wrapping_to_u32())
    if unsafe { epoll_ctl(__word(port).wrapping_to_i32(), 1i32, file, at.cast[u8]()) } == 0i32 { 0i32 } else { __io_errno() }
}

/// Lets the port tell of everything that happens at a socket, to `__ready_event` with `cell`.
fn __port_watch(port: usize, socket: usize, cell: usize) -> i32 {
    __atomic_store[usize](port + 24usize, 1usize, 0i32)
    // `EPOLLIN | EPOLLOUT | EPOLLRDHUP | EPOLLET`.
    __port_add(port, socket.wrapping_to_i32(), 0x8000_2005u32, cell)
}

fn __port_ring(port: usize) {
    var one = 1u64
    // Nobody reads the number: each write is an event.
    let _ = unsafe { write(__word(port + 8usize).wrapping_to_i32(), ptr_of(&one).cast[u8](), 8usize) }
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
    var events: Array[u32, 128] = Array.filled(0u32)
    let at = ptr_of(&events).addr()
    let limit = if millis == !0u32 { -1i32 } else if millis > 0x7FFF_FFFFu32 { 0x7FFF_FFFFi32 } else { millis.wrapping_to_i32() }
    let n = unsafe { epoll_wait(__word(port).wrapping_to_i32(), __at(at), 32i32, limit) }
    var count = 0usize
    var has_messages = false
    for i in 0usize..(if n < 0i32 { 0usize } else { n.wrapping_to_usize() }) {
        let event = Ptr[u32].from_addr(at + i * __event_size())
        let what = __ptr_read[u32](event, 0usize)
        let about = __ptr_read[u32](event, __event_about()).to_usize() | (__ptr_read[u32](event, __event_about() + 1usize).to_usize() << 32u32)
        if about == 1usize {
            has_messages = true
        } else if about == 2usize {
            __set_word(entries, 4usize)
            count = 1usize
        } else {
            // `EPOLLERR | EPOLLHUP` are for both sides. With them or `EPOLLRDHUP` it stays ready.
            __ready_event(about, what & 0x2019u32 != 0u32, what & 0x1Cu32 != 0u32, what & 0x2018u32 != 0u32)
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

/// Lets a message come at `when`. True if it is that late already. One timer is enough: only one worker at a
/// time waits for a deadline, and if two change places, one of them wakes up some milliseconds late.
fn __port_alarm(s: usize, w: usize, when: usize) -> bool {
    let now = __clock()
    if when <= now {
        return true
    }
    // For longer times some milliseconds do not matter, as for the limits of streams.
    if when - now > 1000000000usize {
        return false
    }
    var time: Array[i64, 4] = [0i64, 0i64, (when / 1000000000usize).wrapping_to_i64(), (when % 1000000000usize).wrapping_to_i64()]
    let _ = unsafe { timerfd_settime(__word(__word(s + 24usize) + 16usize).wrapping_to_i32(), 1i32, ptr_of(&time).cast[i64](), Ptr[i64].null()) }
    false
}

/// Not needed: no event is about an operation.
fn __port_finish(event: usize) -> usize { 0usize }
