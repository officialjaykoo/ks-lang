// What `std/tasks.ks` needs of the system: threads, their storage and a completion port.

extern "C" fn CreateThread(security: *u8, stack: usize, start: extern "C" fn(*u8) -> u32, arg: *u8, flags: u32, id: *u32) -> *u8
extern "C" fn CloseHandle(handle: *u8) -> i32
extern "C" fn TlsAlloc() -> u32
extern "C" fn TlsGetValue(slot: u32) -> *u8
extern "C" fn TlsSetValue(slot: u32, value: *u8) -> i32
extern "C" fn CreateIoCompletionPort(file: *u8, port: *u8, key: usize, threads: u32) -> *u8
extern "C" fn PostQueuedCompletionStatus(port: *u8, bytes: u32, key: usize, overlapped: *u8) -> i32
extern "C" fn GetQueuedCompletionStatusEx(port: *u8, entries: *u8, max: u32, n: *u32, millis: u32, alertable: i32) -> i32
extern "C" fn QueryPerformanceCounter(n: *u64) -> i32
extern "C" fn QueryPerformanceFrequency(n: *u64) -> i32
extern "C" fn Sleep(millis: u32)
extern "C" fn GetSystemInfo(info: *u8)
extern "C" fn GetEnvironmentVariableA(name: *u8, buf: *u8, size: u32) -> u32

fn __at(at: usize) -> *u8 {
    Ptr[u8].from_addr(at)
}

/// Nanoseconds since some time before the start of the program.
fn __clock() -> usize {
    var n = 0u64
    var rate = 0u64
    let _ = unsafe { QueryPerformanceCounter(ptr_of(&n)) }
    let _ = unsafe { QueryPerformanceFrequency(ptr_of(&rate)) }
    if rate == 10000000u64 {
        // The rate of all newer machines.
        return n.wrapping_mul(100u64).to_usize()
    }
    let r = if rate == 0u64 { 1u64 } else { rate }
    ((n / checked r).wrapping_mul(1000000000u64) + (n % checked r).wrapping_mul(1000000000u64) / checked r).to_usize()
}

/// Lets the thread sleep.
fn __thread_sleep(nanos: u64) {
    var left = nanos / 1000000u64 + (if nanos % 1000000u64 == 0u64 { 0u64 } else { 1u64 })
    while left > 0u64 {
        let part = if left > 86400000u64 { 86400000u64 } else { left }
        unsafe { Sleep(part.wrapping_to_u32()) }
        left -= part
    }
}

fn __slot_new() -> usize { unsafe { TlsAlloc() }.to_usize() }

fn __slot_set(slot: usize, w: usize) {
    let _ = unsafe { TlsSetValue(slot.wrapping_to_u32(), __at(w)) }
}

fn __slot_get(slot: usize) -> usize { unsafe { TlsGetValue(slot.wrapping_to_u32()) }.addr() }

fn __worker_main(arg: *u8) -> u32 {
    let s = __sched_state()
    __slot_set(__word(s + 40usize), arg.addr())
    __worker_loop(s, arg.addr(), 0usize)
    0u32
}

fn __worker_start(w: usize) {
    let thread = unsafe { CreateThread(__at(0usize), 0usize, __worker_main, __at(w), 0u32, Ptr[u32].null()) }
    if thread.is_null() {
        __abort("a thread for tasks could not start")
    }
    let _ = unsafe { CloseHandle(thread) }
}

/// `KS_RANDOM_SCHEDULE=N` runs the tasks of a program in an order that follows from chance, and wakes
/// them when nothing has happened. It finds code that relies on an order.
fn __sched_seed() -> usize { __env_number("KS_RANDOM_SCHEDULE\0") }

/// The number that a variable of the environment starts with, or 0.
fn __env_number(name: Str) -> usize {
    var text: Array[u8, 24] = Array.filled(0u8)
    let n = unsafe { GetEnvironmentVariableA(__str_raw_ptr(name), ptr_of(&text).cast[u8](), 24u32) }.to_usize()
    var number = 0usize
    for i in 0usize..24usize {
        if i >= n || text[i] < 48u8 || text[i] > 57u8 {
            break
        }
        number = number.wrapping_mul(10usize).wrapping_add((text[i] - 48u8).to_usize())
    }
    number
}

fn __cpus() -> usize {
    var info: Array[u32, 12] = Array.filled(0u32)
    unsafe { GetSystemInfo(ptr_of(&info).cast[u8]()) }
    info[8].to_usize()
}

fn __port_new() -> usize {
    let port = unsafe { CreateIoCompletionPort(__at(!0usize), __at(0usize), 0usize, 0u32) }
    if port.is_null() {
        __abort("the completion port for tasks could not be made")
    }
    port.addr()
}

/// Sends a message to one of the threads that wait. The key 0 is for the operations of the system.
fn __port_poke(port: usize, key: usize, about: usize) {
    if unsafe { PostQueuedCompletionStatus(__at(port), 0u32, key, __at(about)) } == 0i32 {
        __abort("the completion port for tasks failed")
    }
}

/// Fills `entries` with up to `max` events of 32 bytes. Waits up to `millis` for the first.
fn __port_wait(port: usize, entries: usize, max: usize, millis: u32) -> usize {
    var n = 0u32
    let got = unsafe { GetQueuedCompletionStatusEx(__at(port), __at(entries), max.wrapping_to_u32(), ptr_of(&n), millis, 0i32) }
    if got == 0i32 { 0usize } else { n.to_usize() }
}

// An operation that the system does, in the frame of the task that waits for it:
//  0  what the system calls OVERLAPPED; 0 is the status     32  the task     40  how many bytes     48  1 at the end

/// The task that waits for the operation behind an event. Its frame may be gone right after the store.
fn __port_finish(event: usize) -> usize {
    let op = __word(event + 8usize)
    let t = __word(op + 32usize)
    __set_word(op + 40usize, __ptr_read[u32](Ptr[u32].from_addr(event + 24usize), 0usize).to_usize())
    __atomic_store[u32](op + 48usize, 1u32, 2i32)
    t
}
