// The lock of a `Mutex` and of the standard input: a `u32` that is 0 if it is free, 1 if a thread has it, and 2 if others may wait for it. After
// "Futexes Are Tricky" by Ulrich Drepper, and as in std of Rust.

fn __mutex_trylock(at: usize) -> bool { __atomic_cmpxchg[u32](at, 0u32, 1u32, 1i32, 0i32).0 }

fn __mutex_lock(at: usize) {
    if !__mutex_trylock(at) {
        __mutex_wait(at)
    }
}

fn __mutex_unlock(at: usize) {
    if __atomic_swap[u32](at, 0u32, 2i32) == 2u32 {
        __mutex_wake(at)
    }
}

@cold
fn __mutex_wake(at: usize) { __futex_wake_one(at) }

@cold
fn __mutex_wait(at: usize) {
    var state = __mutex_look(at)
    if state == 0u32 {
        let (is_mine, found) = __atomic_cmpxchg[u32](at, 0u32, 1u32, 1i32, 0i32)
        if is_mine {
            return
        }
        state = found
    }
    loop {
        // It stays 2 for this thread, as nobody knows how many others wait.
        if state != 2u32 && __atomic_swap[u32](at, 2u32, 1i32) == 0u32 {
            return
        }
        __futex_wait(at, 2u32)
        state = __mutex_look(at)
    }
}

/// Most locks are free again soon: looks for a while, unless others wait already.
fn __mutex_look(at: usize) -> u32 {
    var left = 100u32
    loop {
        let state = __atomic_load[u32](at, 0i32)
        if state != 1u32 || left == 0u32 {
            return state
        }
        __spin_hint()
        left -= 1u32
    }
}
