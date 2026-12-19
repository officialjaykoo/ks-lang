// Concurrency & Synchronization (Stage 2, Milestone 6)
// Threads (`JoinHandle`, `ThreadScope`, `thread_scope`), `Mutex[T]`, `RwLock[T]`,
// and `Atomic*` with explicit C++/LLVM memory orderings.

pub enum Ordering {
    Relaxed,
    Acquire,
    Release,
    AcqRel,
    SeqCst,
}

fn __ord_code(ord: Ordering) -> i32 {
    match ord {
        Ordering.Relaxed => 0i32,
        Ordering.Acquire => 1i32,
        Ordering.Release => 2i32,
        Ordering.AcqRel => 3i32,
        Ordering.SeqCst => 4i32,
    }
}

// ---------------------------------------------------------------------------
// Threads: JoinHandle[T] and ThreadScope
// ---------------------------------------------------------------------------

pub type JoinHandle[T] {
    handle: usize,
    result_ptr: usize,
}

impl[T] JoinHandle[T] {
    pub fn join(sink self) -> T {
        let h = self.handle;
        let rp = self.result_ptr;
        self.handle = 0usize;
        self.result_ptr = 0usize;
        __mem_forget[JoinHandle[T]](move self);
        if h != 0usize {
            __thread_join(h)
        }
        let val = __mem_read[T](rp, 0usize);
        __mem_dealloc[T](rp, 1usize);
        val
    }
}

impl[T] Drop for JoinHandle[T] {
    fn drop(inout self) {
        if self.handle != 0usize {
            __thread_join(self.handle);
            self.handle = 0usize;
        }
        if self.result_ptr != 0usize {
            __mem_drop_in_place[T](self.result_ptr, 0usize);
            __mem_dealloc[T](self.result_ptr, 1usize);
            self.result_ptr = 0usize;
        }
    }
}

pub type ThreadScope {
    handles_ptr: usize,
}

impl ThreadScope {
    pub fn __push_handle(self, h: usize) {
        let mut xs = __mem_read[List[usize]](self.handles_ptr, 0usize);
        xs.push(h);
        __mem_write[List[usize]](self.handles_ptr, 0usize, move xs)
    }
}

impl Drop for ThreadScope {
    fn drop(inout self) {
        if self.handles_ptr != 0usize {
            let xs = __mem_read[List[usize]](self.handles_ptr, 0usize);
            let mut i: usize = 0usize;
            while i < xs.len() {
                __thread_join(xs[i]);
                i += 1usize;
            }
            __mem_dealloc[List[usize]](self.handles_ptr, 1usize);
            self.handles_ptr = 0usize;
        }
    }
}

pub fn thread_scope(f: fn(ThreadScope)) {
    let ptr = __mem_alloc[List[usize]](1usize);
    __mem_write[List[usize]](ptr, 0usize, List[usize].new());
    let s = ThreadScope(handles_ptr: ptr);
    f(s)
}

pub type TaskGroup {
    ptr: usize,
}

impl Drop for TaskGroup {
    fn drop(inout self) {
        if self.ptr != 0usize {
            __tg_wait(self.ptr);
            self.ptr = 0usize;
        }
    }
}

// ---------------------------------------------------------------------------
// Mutex[T] and MutexGuard[T]
// ---------------------------------------------------------------------------

pub type Mutex[T] {
    lock: usize,
    data: usize,
}

pub type MutexGuard[T] {
    lock: usize,
    data: usize,
}

impl[T] Mutex[T] {
    pub fn new(sink val: T) -> Mutex[T] {
        let lk = __mutex_new();
        let dp = __mem_alloc[T](1usize);
        __mem_write[T](dp, 0usize, move val);
        Mutex[T](lock: lk, data: dp)
    }

    pub fn lock(self) -> MutexGuard[T] {
        __mutex_lock(self.lock);
        MutexGuard[T](lock: self.lock, data: self.data)
    }

    pub fn try_lock(self) -> Option[MutexGuard[T]] {
        if __mutex_trylock(self.lock) {
            Some(MutexGuard[T](lock: self.lock, data: self.data))
        } else {
            None
        }
    }

    pub fn into_inner(sink self) -> T {
        let lk = self.lock;
        let dp = self.data;
        self.lock = 0usize;
        self.data = 0usize;
        __mem_forget[Mutex[T]](move self);
        let val = __mem_read[T](dp, 0usize);
        __mem_dealloc[T](dp, 1usize);
        __mutex_free(lk);
        val
    }
}

impl[T] Drop for Mutex[T] {
    fn drop(inout self) {
        if self.data != 0usize {
            __mem_drop_in_place[T](self.data, 0usize);
            __mem_dealloc[T](self.data, 1usize);
            self.data = 0usize;
        }
        if self.lock != 0usize {
            __mutex_free(self.lock);
            self.lock = 0usize;
        }
    }
}

impl[T] MutexGuard[T] {
    pub fn set(inout self, sink val: T) {
        __mem_drop_in_place[T](self.data, 0usize);
        __mem_write[T](self.data, 0usize, move val)
    }

    pub fn swap(inout self, sink val: T) -> T {
        let old = __mem_read[T](self.data, 0usize);
        __mem_write[T](self.data, 0usize, move val);
        old
    }

    pub fn read_with[R](self, f: fn(T) -> R) -> R {
        let val = __mem_read[T](self.data, 0usize);
        let res = f(val);
        __mem_forget[T](move val);
        res
    }
}

impl[T: Copyable] MutexGuard[T] {
    pub fn get(self) -> T {
        let val = __mem_read[T](self.data, 0usize);
        let out = val.copy();
        __mem_forget[T](move val);
        out
    }
}

impl[T] Drop for MutexGuard[T] {
    fn drop(inout self) {
        if self.lock != 0usize {
            __mutex_unlock(self.lock);
            self.lock = 0usize;
        }
    }
}

// ---------------------------------------------------------------------------
// RwLock[T], RwLockReadGuard[T], and RwLockWriteGuard[T]
// ---------------------------------------------------------------------------

pub type RwLock[T] {
    lock: usize,
    data: usize,
}

pub type RwLockReadGuard[T] {
    lock: usize,
    data: usize,
}

pub type RwLockWriteGuard[T] {
    lock: usize,
    data: usize,
}

impl[T] RwLock[T] {
    pub fn new(sink val: T) -> RwLock[T] {
        let lk = __rwlock_new();
        let dp = __mem_alloc[T](1usize);
        __mem_write[T](dp, 0usize, move val);
        RwLock[T](lock: lk, data: dp)
    }

    pub fn read(self) -> RwLockReadGuard[T] {
        __rwlock_read(self.lock);
        RwLockReadGuard[T](lock: self.lock, data: self.data)
    }

    pub fn write(self) -> RwLockWriteGuard[T] {
        __rwlock_write(self.lock);
        RwLockWriteGuard[T](lock: self.lock, data: self.data)
    }

    pub fn into_inner(sink self) -> T {
        let lk = self.lock;
        let dp = self.data;
        self.lock = 0usize;
        self.data = 0usize;
        __mem_forget[RwLock[T]](move self);
        let val = __mem_read[T](dp, 0usize);
        __mem_dealloc[T](dp, 1usize);
        __rwlock_free(lk);
        val
    }
}

impl[T] Drop for RwLock[T] {
    fn drop(inout self) {
        if self.data != 0usize {
            __mem_drop_in_place[T](self.data, 0usize);
            __mem_dealloc[T](self.data, 1usize);
            self.data = 0usize;
        }
        if self.lock != 0usize {
            __rwlock_free(self.lock);
            self.lock = 0usize;
        }
    }
}

impl[T] RwLockReadGuard[T] {
    pub fn read_with[R](self, f: fn(T) -> R) -> R {
        let val = __mem_read[T](self.data, 0usize);
        let res = f(val);
        __mem_forget[T](move val);
        res
    }
}

impl[T: Copyable] RwLockReadGuard[T] {
    pub fn get(self) -> T {
        let val = __mem_read[T](self.data, 0usize);
        let out = val.copy();
        __mem_forget[T](move val);
        out
    }
}

impl[T] Drop for RwLockReadGuard[T] {
    fn drop(inout self) {
        if self.lock != 0usize {
            __rwlock_unlock_read(self.lock);
            self.lock = 0usize;
        }
    }
}

impl[T] RwLockWriteGuard[T] {
    pub fn set(inout self, sink val: T) {
        __mem_drop_in_place[T](self.data, 0usize);
        __mem_write[T](self.data, 0usize, move val)
    }

    pub fn swap(inout self, sink val: T) -> T {
        let old = __mem_read[T](self.data, 0usize);
        __mem_write[T](self.data, 0usize, move val);
        old
    }

    pub fn read_with[R](self, f: fn(T) -> R) -> R {
        let val = __mem_read[T](self.data, 0usize);
        let res = f(val);
        __mem_forget[T](move val);
        res
    }
}

impl[T: Copyable] RwLockWriteGuard[T] {
    pub fn get(self) -> T {
        let val = __mem_read[T](self.data, 0usize);
        let out = val.copy();
        __mem_forget[T](move val);
        out
    }
}

impl[T] Drop for RwLockWriteGuard[T] {
    fn drop(inout self) {
        if self.lock != 0usize {
            __rwlock_unlock_write(self.lock);
            self.lock = 0usize;
        }
    }
}

// ---------------------------------------------------------------------------
// Atomics: AtomicI64, AtomicU64, AtomicUsize, AtomicBool, AtomicPtr[T]
// Inline storage (zero heap allocation); non-Copy via Drop; interior-mutable.
// ---------------------------------------------------------------------------

pub type AtomicI64 {
    val: i64,
}

impl Drop for AtomicI64 {
    fn drop(inout self) {}
}

impl AtomicI64 {
    pub fn new(v: i64) -> AtomicI64 {
        AtomicI64(val: v)
    }

    pub fn load(self, ord: Ordering) -> i64 {
        __atomic_load[i64](__sync_addr_of[AtomicI64](self), __ord_code(ord))
    }

    pub fn store(self, v: i64, ord: Ordering) {
        __atomic_store[i64](__sync_addr_of[AtomicI64](self), v, __ord_code(ord))
    }

    pub fn swap(self, v: i64, ord: Ordering) -> i64 {
        __atomic_swap[i64](__sync_addr_of[AtomicI64](self), v, __ord_code(ord))
    }

    pub fn fetch_add(self, v: i64, ord: Ordering) -> i64 {
        __atomic_fetch_add[i64](__sync_addr_of[AtomicI64](self), v, __ord_code(ord))
    }

    pub fn fetch_sub(self, v: i64, ord: Ordering) -> i64 {
        __atomic_fetch_sub[i64](__sync_addr_of[AtomicI64](self), v, __ord_code(ord))
    }

    pub fn compare_exchange(self, current: i64, new: i64, success: Ordering, failure: Ordering) -> Result[i64, i64] {
        let (ok, prev) = __atomic_cmpxchg[i64](
            __sync_addr_of[AtomicI64](self),
            current,
            new,
            __ord_code(success),
            __ord_code(failure),
        );
        if ok { Ok(prev) } else { Err(prev) }
    }
}

pub type AtomicU64 {
    val: u64,
}

impl Drop for AtomicU64 {
    fn drop(inout self) {}
}

impl AtomicU64 {
    pub fn new(v: u64) -> AtomicU64 {
        AtomicU64(val: v)
    }

    pub fn load(self, ord: Ordering) -> u64 {
        __atomic_load[u64](__sync_addr_of[AtomicU64](self), __ord_code(ord))
    }

    pub fn store(self, v: u64, ord: Ordering) {
        __atomic_store[u64](__sync_addr_of[AtomicU64](self), v, __ord_code(ord))
    }

    pub fn swap(self, v: u64, ord: Ordering) -> u64 {
        __atomic_swap[u64](__sync_addr_of[AtomicU64](self), v, __ord_code(ord))
    }

    pub fn fetch_add(self, v: u64, ord: Ordering) -> u64 {
        __atomic_fetch_add[u64](__sync_addr_of[AtomicU64](self), v, __ord_code(ord))
    }

    pub fn fetch_sub(self, v: u64, ord: Ordering) -> u64 {
        __atomic_fetch_sub[u64](__sync_addr_of[AtomicU64](self), v, __ord_code(ord))
    }

    pub fn compare_exchange(self, current: u64, new: u64, success: Ordering, failure: Ordering) -> Result[u64, u64] {
        let (ok, prev) = __atomic_cmpxchg[u64](
            __sync_addr_of[AtomicU64](self),
            current,
            new,
            __ord_code(success),
            __ord_code(failure),
        );
        if ok { Ok(prev) } else { Err(prev) }
    }
}

pub type AtomicUsize {
    val: usize,
}

impl Drop for AtomicUsize {
    fn drop(inout self) {}
}

impl AtomicUsize {
    pub fn new(v: usize) -> AtomicUsize {
        AtomicUsize(val: v)
    }

    pub fn load(self, ord: Ordering) -> usize {
        __atomic_load[usize](__sync_addr_of[AtomicUsize](self), __ord_code(ord))
    }

    pub fn store(self, v: usize, ord: Ordering) {
        __atomic_store[usize](__sync_addr_of[AtomicUsize](self), v, __ord_code(ord))
    }

    pub fn swap(self, v: usize, ord: Ordering) -> usize {
        __atomic_swap[usize](__sync_addr_of[AtomicUsize](self), v, __ord_code(ord))
    }

    pub fn fetch_add(self, v: usize, ord: Ordering) -> usize {
        __atomic_fetch_add[usize](__sync_addr_of[AtomicUsize](self), v, __ord_code(ord))
    }

    pub fn fetch_sub(self, v: usize, ord: Ordering) -> usize {
        __atomic_fetch_sub[usize](__sync_addr_of[AtomicUsize](self), v, __ord_code(ord))
    }

    pub fn compare_exchange(self, current: usize, new: usize, success: Ordering, failure: Ordering) -> Result[usize, usize] {
        let (ok, prev) = __atomic_cmpxchg[usize](
            __sync_addr_of[AtomicUsize](self),
            current,
            new,
            __ord_code(success),
            __ord_code(failure),
        );
        if ok { Ok(prev) } else { Err(prev) }
    }
}

pub type AtomicBool {
    val: u8,
}

impl Drop for AtomicBool {
    fn drop(inout self) {}
}

impl AtomicBool {
    pub fn new(v: bool) -> AtomicBool {
        AtomicBool(val: if v { 1u8 } else { 0u8 })
    }

    pub fn load(self, ord: Ordering) -> bool {
        __atomic_load[u8](__sync_addr_of[AtomicBool](self), __ord_code(ord)) != 0u8
    }

    pub fn store(self, v: bool, ord: Ordering) {
        let b: u8 = if v { 1u8 } else { 0u8 };
        __atomic_store[u8](__sync_addr_of[AtomicBool](self), b, __ord_code(ord))
    }

    pub fn swap(self, v: bool, ord: Ordering) -> bool {
        let b: u8 = if v { 1u8 } else { 0u8 };
        __atomic_swap[u8](__sync_addr_of[AtomicBool](self), b, __ord_code(ord)) != 0u8
    }

    pub fn compare_exchange(self, current: bool, new: bool, success: Ordering, failure: Ordering) -> Result[bool, bool] {
        let c: u8 = if current { 1u8 } else { 0u8 };
        let n: u8 = if new { 1u8 } else { 0u8 };
        let (ok, prev) = __atomic_cmpxchg[u8](
            __sync_addr_of[AtomicBool](self),
            c,
            n,
            __ord_code(success),
            __ord_code(failure),
        );
        let pv = prev != 0u8;
        if ok { Ok(pv) } else { Err(pv) }
    }
}

pub type AtomicPtr[T] {
    val: usize,
}

impl[T] Drop for AtomicPtr[T] {
    fn drop(inout self) {}
}

impl[T] AtomicPtr[T] {
    pub fn new(p: *T) -> AtomicPtr[T] {
        AtomicPtr[T](val: p.addr())
    }

    pub fn load(self, ord: Ordering) -> *T {
        Ptr[T].from_addr(__atomic_load[usize](__sync_addr_of[AtomicPtr[T]](self), __ord_code(ord)))
    }

    pub fn store(self, p: *T, ord: Ordering) {
        __atomic_store[usize](__sync_addr_of[AtomicPtr[T]](self), p.addr(), __ord_code(ord))
    }

    pub fn swap(self, p: *T, ord: Ordering) -> *T {
        Ptr[T].from_addr(__atomic_swap[usize](__sync_addr_of[AtomicPtr[T]](self), p.addr(), __ord_code(ord)))
    }

    pub fn compare_exchange(self, current: *T, new: *T, success: Ordering, failure: Ordering) -> Result[*T, *T] {
        let (ok, prev) = __atomic_cmpxchg[usize](
            __sync_addr_of[AtomicPtr[T]](self),
            current.addr(),
            new.addr(),
            __ord_code(success),
            __ord_code(failure),
        );
        let pv = Ptr[T].from_addr(prev);
        if ok { Ok(pv) } else { Err(pv) }
    }
}
