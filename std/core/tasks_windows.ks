// What `std/core/tasks.ks` needs of the system: threads, their storage and a completion port.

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
extern "C" fn WaitOnAddress(at: *u8, seen: *u8, size: usize, millis: u32) -> i32
extern "C" fn WakeByAddressSingle(at: *u8)
extern "C" fn WakeByAddressAll(at: *u8)
extern "C" fn AcquireSRWLockShared(lock: *u8)
extern "C" fn AcquireSRWLockExclusive(lock: *u8)
extern "C" fn ReleaseSRWLockShared(lock: *u8)
extern "C" fn ReleaseSRWLockExclusive(lock: *u8)
extern "C" fn GetSystemInfo(info: *u8)
extern "C" fn GetModuleHandleA(name: *u8) -> *u8
extern "C" fn GetModuleHandleExA(flags: u32, name: *u8, out: **u8) -> i32
extern "C" fn GetProcAddress(module: *u8, name: *u8) -> *u8
extern "C" fn CreateWaitableTimerExW(security: *u8, name: *u8, flags: u32, access: u32) -> *u8
extern "C" fn SetWaitableTimer(timer: *u8, due: *i64, period: i32, done: *u8, arg: *u8, resume: i32) -> i32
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

/// Sleeps if the word at `at` is `seen`, until something wakes it. It can also wake up for no reason.
fn __futex_wait(at: usize, seen: u32) {
    var word = seen
    let _ = unsafe { WaitOnAddress(__at(at), ptr_of(&word).cast[u8](), 4usize, !0u32) }
}

fn __futex_wake_one(at: usize) { unsafe { WakeByAddressSingle(__at(at)) } }

fn __futex_wake_all(at: usize) { unsafe { WakeByAddressAll(__at(at)) } }

/// The lock of an `RwLock`: a word that is 0 at first.
fn __rwlock_new() -> usize { unsafe { calloc(1usize, 8usize) }.addr() }

fn __rwlock_read(lock: usize) { unsafe { AcquireSRWLockShared(__at(lock)) } }

fn __rwlock_write(lock: usize) { unsafe { AcquireSRWLockExclusive(__at(lock)) } }

fn __rwlock_unlock_read(lock: usize) { unsafe { ReleaseSRWLockShared(__at(lock)) } }

fn __rwlock_unlock_write(lock: usize) { unsafe { ReleaseSRWLockExclusive(__at(lock)) } }

fn __rwlock_free(lock: usize) { unsafe { free(__at(lock)) } }

/// `__futex_wait`, but for about `nanos` at most.
fn __futex_wait_for(at: usize, seen: u32, nanos: usize) {
    var word = seen
    let millis = (nanos - 1usize) / 1000000usize + 1usize
    let part = if millis > 86400000usize { 86400000u32 } else { millis.wrapping_to_u32() }
    let _ = unsafe { WaitOnAddress(__at(at), ptr_of(&word).cast[u8](), 4usize, part) }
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
    // Pin the module (DLL) while worker threads exist so FreeLibrary never hangs or unmaps running workers.
    var hmod = Ptr[u8].null()
    let _ = unsafe { GetModuleHandleExA(5u32, __at(__sched_state()), ptr_of(&hmod)) }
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

// An alarm: a timer of high resolution that sends a message with the key 4 to the port. After Go, whose
// netpoll_windows.go does the same. Without it a wait of 1 ms ends at the next tick of the system, which
// may be 16 ms away. Each worker has a timer and the packet that ties it to the port.

fn __ntdll(name: Str) -> usize {
    let module = unsafe { GetModuleHandleA(__str_raw_ptr("ntdll.dll\0")) }
    if module.is_null() { 0usize } else { unsafe { GetProcAddress(module, __str_raw_ptr(name)) }.addr() }
}

/// Finds the calls, which older systems do not have.
@cold
fn __alarm_calls(s: usize) -> usize {
    let create = __ntdll("NtCreateWaitCompletionPacket\0")
    let tie = __ntdll("NtAssociateWaitCompletionPacket\0")
    let cancel = __ntdll("NtCancelWaitCompletionPacket\0")
    __atomic_store[usize](s + 544usize, tie, 0i32)
    __atomic_store[usize](s + 552usize, cancel, 0i32)
    let found = if create == 0usize || tie == 0usize || cancel == 0usize { 1usize } else { create }
    __atomic_store[usize](s + 536usize, found, 2i32)
    found
}

/// Makes the alarm of worker `w`. If that fails, it has none.
@cold
fn __alarm_new(w: usize, create: usize) {
    __set_word(w + 168usize, 1usize)
    let timer = unsafe { CreateWaitableTimerExW(__at(0usize), __at(0usize), 2u32, 0x100003u32) }
    if timer.is_null() {
        return
    }
    var packet = 0usize
    let _ = __call_c(create, ptr_of(&packet).addr(), 0x10000000usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize)
    if packet == 0usize {
        let _ = unsafe { CloseHandle(timer) }
        return
    }
    __set_word(w + 176usize, packet)
    __set_word(w + 168usize, timer.addr())
}

/// Lets a message come at `when`, if the system can do that. True if it is that late already.
fn __port_alarm(s: usize, w: usize, when: usize) -> bool {
    let now = __clock()
    if when <= now {
        return true
    }
    // For longer times some milliseconds do not matter, as for the limits of streams.
    if when - now > 1000000000usize {
        return false
    }
    let known = __atomic_load[usize](s + 536usize, 1i32)
    let create = if known != 0usize { known } else { __alarm_calls(s) }
    if create == 1usize {
        return false
    }
    if __word(w + 168usize) == 0usize {
        __alarm_new(w, create)
    }
    let timer = __word(w + 168usize)
    if timer == 1usize {
        return false
    }
    // The last alarm may still be to come. It fails while another thread is taking its message.
    let status = __call_c(__atomic_load[usize](s + 552usize, 0i32), __word(w + 176usize), 1usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize)
    if status != 0i32 && status != -1073741536i32 {
        return false
    }
    var due = 0i64 - ((when - now + 99usize) / 100usize).wrapping_to_i64()
    if unsafe { SetWaitableTimer(__at(timer), ptr_of(&due), 0i32, __at(0usize), __at(0usize), 0i32) } == 0i32 {
        return false
    }
    var is_over = 0usize
    let port = __word(s + 24usize)
    let tied = __call_c(__atomic_load[usize](s + 544usize, 0i32), __word(w + 176usize), port, timer, 4usize, 0usize, 0usize, 0usize, ptr_of(&is_over).addr())
    tied == 0i32 && is_over != 0usize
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
