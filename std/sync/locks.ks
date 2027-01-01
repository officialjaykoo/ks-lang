// ---------------------------------------------------------------------------
// Mutex[T] and MutexGuard[T]
// ---------------------------------------------------------------------------
@align(64)
@lang(Mutex) pub type Mutex[T] {
    state: UnsafeCell[u32],
    data: UnsafeCell[T],
}

unsafe impl [T: Sendable] Sync for Mutex[T] {}

@lang(MutexGuard, second_class) pub type MutexGuard[T] {
    lock: *u32,
    data: *T,
}

impl [T] Mutex[T] {
    pub fn new(move val: T) -> Mutex[T] {
        Mutex[T](state: UnsafeCell[u32].new(0u32), data: UnsafeCell[T].new(move val))
    }

    pub fn lock(self) -> MutexGuard[T] {
        let lk = self.state.get()
        let dp = self.data.get()
        __mutex_lock(lk.addr())
        MutexGuard[T](lock: lk, data: dp)
    }

    pub fn try_lock(self) -> Option[MutexGuard[T]] {
        let lk = self.state.get()
        if __mutex_trylock(lk.addr()) {
            let dp = self.data.get()
            Some(MutexGuard[T](lock: lk, data: dp))
        } else {
            None
        }
    }

    pub fn into_inner(move self) -> T {
        let dp = self.data.get()
        let val = __ptr_read[T](dp, 0usize)
        __mem_forget[Mutex[T]](move self)
        val
    }
}

impl [T] Drop for Mutex[T] {
    fn drop(inout self) {}
}

impl [T] MutexGuard[T] {
    pub fn value(self) -> let T {
        __place_at[T](self.data, 0usize)
    }

    pub fn value_mut(inout self) -> inout T {
        __place_at[T](self.data, 0usize)
    }

    pub fn swap(inout self, move val: T) -> T {
        let old = __ptr_read[T](self.data, 0usize)
        __ptr_write[T](self.data, 0usize, move val)
        old
    }
}

impl [T] Drop for MutexGuard[T] {
    fn drop(inout self) {
        if !self.lock.is_null() {
            __mutex_unlock(self.lock.addr())
            self.lock = Ptr[u32].null()
        }
    }
}

// ---------------------------------------------------------------------------
// RwLock[T], RwLockReadGuard[T], and RwLockWriteGuard[T]
// ---------------------------------------------------------------------------
@lang(RwLock) pub type RwLock[T] {
    lock: *u8,
    data: *T,
}

@lang(RwLockReadGuard, second_class) pub type RwLockReadGuard[T] {
    lock: *u8,
    data: *T,
}

@lang(RwLockWriteGuard, second_class) pub type RwLockWriteGuard[T] {
    lock: *u8,
    data: *T,
}

unsafe impl [T: Sendable] Sendable for RwLock[T] {}
unsafe impl [T: Sendable + Sync] Sync for RwLock[T] {}

impl [T] RwLock[T] {
    pub fn new(move val: T) -> RwLock[T] {
        let lk = Ptr[u8].from_addr(__rwlock_new())
        let dp = __ptr_alloc[T](1usize)
        __ptr_write[T](dp, 0usize, move val)
        RwLock[T](lock: lk, data: dp)
    }

    pub fn read(self) -> RwLockReadGuard[T] {
        __rwlock_read(self.lock.addr())
        RwLockReadGuard[T](lock: self.lock, data: self.data)
    }

    pub fn write(self) -> RwLockWriteGuard[T] {
        __rwlock_write(self.lock.addr())
        RwLockWriteGuard[T](lock: self.lock, data: self.data)
    }

    pub fn into_inner(move self) -> T {
        let lk = self.lock
        let dp = self.data
        self.lock = Ptr[u8].null()
        self.data = Ptr[T].null()
        __mem_forget[RwLock[T]](move self)
        let val = __ptr_read[T](dp, 0usize)
        __ptr_dealloc[T](dp, 1usize)
        __rwlock_free(lk.addr())
        val
    }
}

impl [T] Drop for RwLock[T] {
    fn drop(inout self) {
        if !self.data.is_null() {
            __ptr_drop_in_place[T](self.data, 0usize)
            __ptr_dealloc[T](self.data, 1usize)
            self.data = Ptr[T].null()
        }
        if !self.lock.is_null() {
            __rwlock_free(self.lock.addr())
            self.lock = Ptr[u8].null()
        }
    }
}

impl [T] RwLockReadGuard[T] {
    pub fn value(self) -> let T {
        __place_at[T](self.data, 0usize)
    }
}

impl [T] Drop for RwLockReadGuard[T] {
    fn drop(inout self) {
        if !self.lock.is_null() {
            __rwlock_unlock_read(self.lock.addr())
            self.lock = Ptr[u8].null()
        }
    }
}

impl [T] RwLockWriteGuard[T] {
    pub fn value(self) -> let T {
        __place_at[T](self.data, 0usize)
    }

    pub fn value_mut(inout self) -> inout T {
        __place_at[T](self.data, 0usize)
    }

    pub fn swap(inout self, move val: T) -> T {
        let old = __ptr_read[T](self.data, 0usize)
        __ptr_write[T](self.data, 0usize, move val)
        old
    }
}

impl [T] Drop for RwLockWriteGuard[T] {
    fn drop(inout self) {
        if !self.lock.is_null() {
            __rwlock_unlock_write(self.lock.addr())
            self.lock = Ptr[u8].null()
        }
    }
}

// ---------------------------------------------------------------------------
// Condvar (sequence-counter futex condition variable)
// ---------------------------------------------------------------------------
@align(64)
@lang(Condvar) pub type Condvar {
    seq: UnsafeCell[u32],
}

unsafe impl Sync for Condvar {}

impl Drop for Condvar {
    fn drop(inout self) {}
}

impl Condvar {
    pub fn new() -> Condvar {
        Condvar(seq: UnsafeCell[u32].new(0u32))
    }

    pub fn notify_one(self) {
        let p = self.seq.get().addr()
        let _ = __atomic_fetch_add[u32](p, 1u32, 4i32)
        __wake_one(p)
    }

    pub fn notify_all(self) {
        let p = self.seq.get().addr()
        let _ = __atomic_fetch_add[u32](p, 1u32, 4i32)
        __wake_all(p)
    }

    /// `wait` with `io`: a task that waits with an `EventedIo` leaves its thread to the others. No other lock may
    /// be held. Only this one can be canceled, and then the lock is held again too.
    pub fn wait_on[T](self, io: Io, inout guard: MutexGuard[T]) -> Result[(), IoError] {
        io.check_canceled()?
        let p = self.seq.get().addr()
        let lk = guard.lock.addr()
        let observed = __atomic_load[u32](p, 4i32)
        __mutex_unlock(lk)
        let is_woken = io.__wait_on(p, observed, true)
        __mutex_lock(lk)
        if is_woken { Ok(()) } else { Err(IoError.Canceled) }
    }

    pub fn wait[T](self, inout guard: MutexGuard[T]) {
        __thread_blocks()
        let p = self.seq.get().addr()
        let lk = guard.lock.addr()
        let observed = __atomic_load[u32](p, 4i32)
        __mutex_unlock(lk)
        __futex_wait(p, observed)
        __mutex_lock(lk)
    }
}
