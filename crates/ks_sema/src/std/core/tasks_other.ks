// What `std/core/tasks.ks` needs of the system: threads, their storage and something to sleep on. There is
// no evented `Io` on this platform yet, so the port is only a counter that wakes a worker.

extern "C" fn pthread_create(id: *u64, attr: *u8, start: extern "C" fn(*u8) -> *u8, arg: *u8) -> i32
extern "C" fn pthread_detach(id: u64) -> i32
extern "C" fn pthread_key_create(key: *u32, drop: *u8) -> i32
extern "C" fn pthread_getspecific(key: u32) -> *u8
extern "C" fn pthread_setspecific(key: u32, value: *u8) -> i32
extern "C" fn sem_init(sem: *u8, shared: i32, value: u32) -> i32
extern "C" fn sem_post(sem: *u8) -> i32
extern "C" fn sem_trywait(sem: *u8) -> i32
extern "C" fn sem_timedwait(sem: *u8, until: *i64) -> i32
extern "C" fn sem_wait(sem: *u8) -> i32
extern "C" fn clock_gettime(clock: i32, now: *i64) -> i32
extern "C" fn usleep(micros: u32) -> i32
extern "C" fn sysconf(name: i32) -> i64
extern "C" fn getenv(name: *u8) -> *u8
extern "C" fn syscall(number: i64, at: *u8, does: i64, value: u64, until: *u8) -> i64
extern "C" fn pthread_rwlock_init(lock: *u8, how: *u8) -> i32
extern "C" fn pthread_rwlock_rdlock(lock: *u8) -> i32
extern "C" fn pthread_rwlock_wrlock(lock: *u8) -> i32
extern "C" fn pthread_rwlock_unlock(lock: *u8) -> i32
extern "C" fn pthread_rwlock_destroy(lock: *u8) -> i32

fn __at(at: usize) -> *u8 {
    Ptr[u8].from_addr(at)
}

/// Nanoseconds since some time before the start of the program.
fn __clock() -> usize {
    var now: Array[i64, 2] = [0i64, 0i64]
    let _ = unsafe { clock_gettime(1i32, ptr_of(&now).cast[i64]()) }
    (now[0].wrapping_mul(1000000000i64) + now[1]).wrapping_to_usize()
}

/// Lets the thread sleep.
fn __thread_sleep(nanos: u64) {
    var left = nanos / 1000u64 + (if nanos % 1000u64 == 0u64 { 0u64 } else { 1u64 })
    while left > 0u64 {
        let part = if left > 500000u64 { 500000u64 } else { left }
        let _ = unsafe { usleep(part.wrapping_to_u32()) }
        left -= part
    }
}

/// `futex` of Linux on x86-64, which has another number on ARM. 128 says that no other process has the word.
fn __futex(at: usize, does: i64, value: u64) {
    let _ = unsafe { syscall(202i64, __at(at), 128i64 + does, value, __at(0usize)) }
}

/// Sleeps if the word at `at` is `seen`, until something wakes it. It can also wake up for no reason.
fn __futex_wait(at: usize, seen: u32) { __futex(at, 0i64, seen.to_u64()) }

fn __futex_wake_one(at: usize) { __futex(at, 1i64, 1u64) }

fn __futex_wake_all(at: usize) { __futex(at, 1i64, 0x7FFF_FFFFu64) }

/// The lock of an `RwLock`, in at least as much memory as a `pthread_rwlock_t` has on any system.
fn __rwlock_new() -> usize {
    let lock = unsafe { calloc(1usize, 256usize) }
    let _ = unsafe { pthread_rwlock_init(lock, __at(0usize)) }
    lock.addr()
}

fn __rwlock_read(lock: usize) { let _ = unsafe { pthread_rwlock_rdlock(__at(lock)) } }

fn __rwlock_write(lock: usize) { let _ = unsafe { pthread_rwlock_wrlock(__at(lock)) } }

fn __rwlock_unlock_read(lock: usize) { let _ = unsafe { pthread_rwlock_unlock(__at(lock)) } }

fn __rwlock_unlock_write(lock: usize) { let _ = unsafe { pthread_rwlock_unlock(__at(lock)) } }

fn __rwlock_free(lock: usize) {
    let _ = unsafe { pthread_rwlock_destroy(__at(lock)) }
    unsafe { free(__at(lock)) }
}

/// Sleeps for up to 10 ms if the word at `at` is `seen`: the caller looks again.
fn __futex_wait_for(at: usize, seen: u32, nanos: usize) {
    if __atomic_load[u32](at, 4i32) == seen {
        __thread_sleep(if nanos < 10000000usize { nanos.to_u64() } else { 10000000u64 })
    }
}

fn __slot_new() -> usize {
    var key = 0u32
    let _ = unsafe { pthread_key_create(ptr_of(&key), __at(0usize)) }
    key.to_usize()
}

fn __slot_set(slot: usize, w: usize) {
    let _ = unsafe { pthread_setspecific(slot.wrapping_to_u32(), __at(w)) }
}

fn __slot_get(slot: usize) -> usize { unsafe { pthread_getspecific(slot.wrapping_to_u32()) }.addr() }

fn __worker_main(arg: *u8) -> *u8 {
    let s = __sched_state()
    __slot_set(__word(s + 40usize), arg.addr())
    __worker_loop(s, arg.addr(), 0usize)
    arg
}

fn __worker_start(w: usize) {
    var id = 0u64
    if unsafe { pthread_create(ptr_of(&id), __at(0usize), __worker_main, __at(w)) } != 0i32 {
        __abort("a thread for tasks could not start")
    }
    let _ = unsafe { pthread_detach(id) }
}

/// See the same functions for Windows.
fn __sched_seed() -> usize { __env_number("KS_RANDOM_SCHEDULE\0") }

fn __env_number(name: Str) -> usize {
    let text = unsafe { getenv(__str_raw_ptr(name)) }
    var number = 0usize
    var i = 0usize
    while !text.is_null() && __ptr_read[u8](text, i) >= 48u8 && __ptr_read[u8](text, i) <= 57u8 {
        number = number.wrapping_mul(10usize).wrapping_add((__ptr_read[u8](text, i) - 48u8).to_usize())
        i += 1usize
    }
    number
}

fn __cpus() -> usize {
    let n = unsafe { sysconf(84i32) }
    if n < 1i64 { 1usize } else { n.wrapping_to_usize() }
}

// A port: a semaphore, 64 a lock, 72 and 80 how many messages were sent and taken, 128 a ring of them,
// each a key and what it is about. There are never more messages than threads that sleep, plus one for
// each thread that waits for a frame.
fn __port_new() -> usize {
    let port = __lines_new(128usize + 1024usize * 16usize)
    let _ = unsafe { sem_init(__at(port), 0i32, 0u32) }
    port
}

fn __port_poke(port: usize, key: usize, about: usize) {
    __spin_lock(port + 64usize)
    let n = __word(port + 72usize)
    __set_word(port + 72usize, n + 1usize)
    let slot = port + 128usize + (n & 1023usize) * 16usize
    __set_word(slot, key)
    __set_word(slot + 8usize, about)
    __spin_unlock(port + 64usize)
    let _ = unsafe { sem_post(__at(port)) }
}

fn __port_wait(port: usize, entries: usize, max: usize, millis: u32) -> usize {
    let got = if millis == 0u32 {
        unsafe { sem_trywait(__at(port)) }
    } else if millis == !0u32 {
        unsafe { sem_wait(__at(port)) }
    } else {
        var until: Array[i64, 2] = [0i64, 0i64]
        let _ = unsafe { clock_gettime(0i32, ptr_of(&until).cast[i64]()) }
        let nanos = until[1] + (millis % 1000u32).to_i64() * 1000000i64
        until[0] = until[0] + (millis / 1000u32).to_i64() + nanos / 1000000000i64
        until[1] = nanos % 1000000000i64
        unsafe { sem_timedwait(__at(port), ptr_of(&until).cast[i64]()) }
    }
    if got != 0i32 {
        return 0usize
    }
    __spin_lock(port + 64usize)
    let n = __word(port + 80usize)
    __set_word(port + 80usize, n + 1usize)
    let slot = port + 128usize + (n & 1023usize) * 16usize
    __set_word(entries, __word(slot))
    __set_word(entries + 8usize, __word(slot + 8usize))
    __spin_unlock(port + 64usize)
    1usize
}

/// Not needed: `sem_timedwait` is exact.
fn __port_alarm(s: usize, w: usize, when: usize) -> bool { false }

fn __port_finish(event: usize) -> usize { 0usize }
