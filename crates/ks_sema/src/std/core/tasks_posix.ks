// What `std/core/tasks.ks` needs of every system but Windows: threads and their storage. `tasks_linux.ks`
// and `tasks_macos.ks` have the clock and what a thread sleeps on.

extern "C" fn pthread_create(id: *u64, attr: *u8, start: extern "C" fn(*u8) -> *u8, arg: *u8) -> i32
extern "C" fn pthread_detach(id: u64) -> i32
extern "C" fn pthread_key_create(key: *u64, drop: *u8) -> i32
extern "C" fn pthread_getspecific(key: u64) -> *u8
extern "C" fn pthread_setspecific(key: u64, value: *u8) -> i32
extern "C" fn usleep(micros: u32) -> i32
extern "C" fn getenv(name: *u8) -> *u8
extern "C" fn pthread_rwlock_init(lock: *u8, how: *u8) -> i32
extern "C" fn pthread_rwlock_rdlock(lock: *u8) -> i32
extern "C" fn pthread_rwlock_wrlock(lock: *u8) -> i32
extern "C" fn pthread_rwlock_unlock(lock: *u8) -> i32
extern "C" fn pthread_rwlock_destroy(lock: *u8) -> i32

fn __at(at: usize) -> *u8 {
    Ptr[u8].from_addr(at)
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

// A key has 32 bits on Linux and 64 on macOS.

fn __slot_new() -> usize {
    var key = 0u64
    let _ = unsafe { pthread_key_create(ptr_of(&key), __at(0usize)) }
    key.to_usize()
}

fn __slot_set(slot: usize, w: usize) {
    let _ = unsafe { pthread_setspecific(slot.to_u64(), __at(w)) }
}

fn __slot_get(slot: usize) -> usize { unsafe { pthread_getspecific(slot.to_u64()) }.addr() }

fn __worker_main(arg: *u8) -> *u8 {
    let s = __sched_state()
    __slot_set(__word(s + 40usize), arg.addr())
    __worker_loop(s, arg.addr(), 0usize)
    arg
}

fn __worker_start(w: usize) {
    var id = 0u64
    var attr: Array[u64, 8] = Array.filled(0u64)
    if unsafe { pthread_create(ptr_of(&id), __thread_attr(ptr_of(&attr).cast[u8]()), __worker_main, __at(w)) } != 0i32 {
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
