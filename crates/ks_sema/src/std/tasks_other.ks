// What `std/tasks.ks` needs of the system: threads, their storage and something to sleep on. There is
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
extern "C" fn getenv(name: *u8) -> *u8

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

fn __slot_new() -> usize {
    var key = 0u32
    let _ = unsafe { pthread_key_create(ptr_of(&key), __at(0usize)) }
    key.to_usize()
}

fn __slot_get(slot: usize) -> usize { unsafe { pthread_getspecific(slot.wrapping_to_u32()) }.addr() }

fn __worker_main(arg: *u8) -> *u8 {
    let s = __sched_state()
    let _ = unsafe { pthread_setspecific(__word(s + 40usize).wrapping_to_u32(), arg) }
    __worker_loop(s, arg.addr())
    arg
}

fn __worker_start(w: usize) {
    var id = 0u64
    if unsafe { pthread_create(ptr_of(&id), __at(0usize), __worker_main, __at(w)) } != 0i32 {
        __abort("a thread for tasks could not start")
    }
    let _ = unsafe { pthread_detach(id) }
}

/// See the same function for Windows.
fn __sched_seed() -> usize {
    let text = unsafe { getenv(__str_raw_ptr("KS_RANDOM_SCHEDULE\0")) }
    var seed = 0usize
    var i = 0usize
    while !text.is_null() && __ptr_read[u8](text, i) >= 48u8 && __ptr_read[u8](text, i) <= 57u8 {
        seed = seed.wrapping_mul(10usize).wrapping_add((__ptr_read[u8](text, i) - 48u8).to_usize())
        i += 1usize
    }
    seed
}

fn __port_new() -> usize {
    let port = __lines_new(64usize)
    let _ = unsafe { sem_init(__at(port), 0i32, 0u32) }
    port
}

fn __port_poke(port: usize) {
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
    __set_word(entries, 1usize)
    1usize
}

fn __port_finish(event: usize) -> usize { 0usize }
