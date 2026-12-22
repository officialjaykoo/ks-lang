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

@lang(JoinHandle, owns_memory) pub type JoinHandle[T] {
    handle: usize,
    result_ptr: *T,
}

unsafe impl[T: Sendable] Sendable for JoinHandle[T] {}
unsafe impl[T: Sendable] Sync for JoinHandle[T] {}

impl[T] JoinHandle[T] {
    pub fn join(move self) -> T {
        let h = self.handle
        let rp = self.result_ptr
        self.handle = 0usize
        self.result_ptr = Ptr[T].null()
        __mem_forget[JoinHandle[T]](move self)
        if h != 0usize {
            __thread_join(h)
        }
        let val = __ptr_read[T](rp, 0usize)
        __ptr_dealloc[T](rp, 1usize)
        val
    }
}

impl[T] Drop for JoinHandle[T] {
    fn drop(inout self) {
        if self.handle != 0usize {
            __thread_join(self.handle)
            self.handle = 0usize
        }
        if !self.result_ptr.is_null() {
            __ptr_drop_in_place[T](self.result_ptr, 0usize)
            __ptr_dealloc[T](self.result_ptr, 1usize)
            self.result_ptr = Ptr[T].null()
        }
    }
}

@lang(ThreadScope, second_class) pub type ThreadScope {
    handles_ptr: *List[usize],
}

impl ThreadScope {
    fn __push_handle(self, h: usize) {
        var xs = __ptr_read[List[usize]](self.handles_ptr, 0usize)
        xs.push(h)
        __ptr_write[List[usize]](self.handles_ptr, 0usize, move xs)
    }
}

impl Drop for ThreadScope {
    fn drop(inout self) {
        if !self.handles_ptr.is_null() {
            let xs = __ptr_read[List[usize]](self.handles_ptr, 0usize)
            var i: usize = 0usize
            while i < xs.len() {
                __thread_join(xs[i])
                i += 1usize
            }
            __ptr_dealloc[List[usize]](self.handles_ptr, 1usize)
            self.handles_ptr = Ptr[List[usize]].null()
        }
    }
}

pub fn thread_scope(f: fn(ThreadScope)) {
    let ptr = __ptr_alloc[List[usize]](1usize)
    __ptr_write[List[usize]](ptr, 0usize, List[usize].new())
    let s = ThreadScope(handles_ptr: ptr)
    f(s)
}

@lang(TaskGroup, second_class) pub type TaskGroup {
    ptr: *u8,
}

impl Drop for TaskGroup {
    fn drop(inout self) {
        if !self.ptr.is_null() {
            __tg_wait(self.ptr.addr())
            self.ptr = Ptr[u8].null()
        }
    }
}

// ---------------------------------------------------------------------------
// Mutex[T] and MutexGuard[T]
// ---------------------------------------------------------------------------

@align(64)
@lang(Mutex) pub type Mutex[T] {
    state: UnsafeCell[u32],
    data: UnsafeCell[T],
}

unsafe impl[T: Sendable] Sync for Mutex[T] {}

@lang(MutexGuard, second_class) pub type MutexGuard[T] {
    lock: *u32,
    data: *T,
}

impl[T] Mutex[T] {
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

impl[T] Drop for Mutex[T] {
    fn drop(inout self) {}
}

impl[T] MutexGuard[T] {
    pub fn value(self) -> let T {
        __place_at[T](self.data, 0usize)
    }

    pub fn value_mut(inout self) -> inout T {
        __place_at[T](self.data, 0usize)
    }

    pub fn set(inout self, move val: T) {
        __ptr_drop_in_place[T](self.data, 0usize)
        __ptr_write[T](self.data, 0usize, move val)
    }

    pub fn swap(inout self, move val: T) -> T {
        let old = __ptr_read[T](self.data, 0usize)
        __ptr_write[T](self.data, 0usize, move val)
        old
    }

    pub fn read_with[R](self, f: fn(T) -> R) -> R {
        let val = __ptr_read[T](self.data, 0usize)
        let res = f(val)
        __mem_forget[T](move val)
        res
    }
}

impl[T: Copyable] MutexGuard[T] {
    pub fn get(self) -> T {
        let val = __ptr_read[T](self.data, 0usize)
        let out = val.copy()
        __mem_forget[T](move val)
        out
    }
}

impl[T] Drop for MutexGuard[T] {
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

unsafe impl[T: Sendable] Sendable for RwLock[T] {}
unsafe impl[T: Sendable + Sync] Sync for RwLock[T] {}

impl[T] RwLock[T] {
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

impl[T] Drop for RwLock[T] {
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

impl[T] RwLockReadGuard[T] {
    pub fn read_with[R](self, f: fn(T) -> R) -> R {
        let val = __ptr_read[T](self.data, 0usize)
        let res = f(val)
        __mem_forget[T](move val)
        res
    }
}

impl[T: Copyable] RwLockReadGuard[T] {
    pub fn get(self) -> T {
        let val = __ptr_read[T](self.data, 0usize)
        let out = val.copy()
        __mem_forget[T](move val)
        out
    }
}

impl[T] Drop for RwLockReadGuard[T] {
    fn drop(inout self) {
        if !self.lock.is_null() {
            __rwlock_unlock_read(self.lock.addr())
            self.lock = Ptr[u8].null()
        }
    }
}

impl[T] RwLockWriteGuard[T] {
    pub fn set(inout self, move val: T) {
        __ptr_drop_in_place[T](self.data, 0usize)
        __ptr_write[T](self.data, 0usize, move val)
    }

    pub fn swap(inout self, move val: T) -> T {
        let old = __ptr_read[T](self.data, 0usize)
        __ptr_write[T](self.data, 0usize, move val)
        old
    }

    pub fn read_with[R](self, f: fn(T) -> R) -> R {
        let val = __ptr_read[T](self.data, 0usize)
        let res = f(val)
        __mem_forget[T](move val)
        res
    }
}

impl[T: Copyable] RwLockWriteGuard[T] {
    pub fn get(self) -> T {
        let val = __ptr_read[T](self.data, 0usize)
        let out = val.copy()
        __mem_forget[T](move val)
        out
    }
}

impl[T] Drop for RwLockWriteGuard[T] {
    fn drop(inout self) {
        if !self.lock.is_null() {
            __rwlock_unlock_write(self.lock.addr())
            self.lock = Ptr[u8].null()
        }
    }
}

// ---------------------------------------------------------------------------
// Atomics: AtomicI64, AtomicU64, AtomicUsize, AtomicBool, AtomicPtr[T]
// Inline storage (zero heap allocation); non-Copy via Drop; interior-mutable.
// ---------------------------------------------------------------------------

@lang(AtomicI64) pub type AtomicI64 {
    val: UnsafeCell[i64],
}

unsafe impl Sync for AtomicI64 {}

impl Drop for AtomicI64 {
    fn drop(inout self) {}
}

impl AtomicI64 {
    pub fn new(v: i64) -> AtomicI64 {
        AtomicI64(val: UnsafeCell[i64].new(v))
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
        )
        if ok { Ok(prev) } else { Err(prev) }
    }
}

@lang(AtomicU64) pub type AtomicU64 {
    val: UnsafeCell[u64],
}

unsafe impl Sync for AtomicU64 {}

impl Drop for AtomicU64 {
    fn drop(inout self) {}
}

impl AtomicU64 {
    pub fn new(v: u64) -> AtomicU64 {
        AtomicU64(val: UnsafeCell[u64].new(v))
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
        )
        if ok { Ok(prev) } else { Err(prev) }
    }
}

@lang(AtomicUsize) pub type AtomicUsize {
    val: UnsafeCell[usize],
}

unsafe impl Sync for AtomicUsize {}

impl Drop for AtomicUsize {
    fn drop(inout self) {}
}

impl AtomicUsize {
    pub fn new(v: usize) -> AtomicUsize {
        AtomicUsize(val: UnsafeCell[usize].new(v))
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
        )
        if ok { Ok(prev) } else { Err(prev) }
    }
}

@lang(AtomicBool) pub type AtomicBool {
    val: UnsafeCell[u8],
}

unsafe impl Sync for AtomicBool {}

impl Drop for AtomicBool {
    fn drop(inout self) {}
}

impl AtomicBool {
    pub fn new(v: bool) -> AtomicBool {
        AtomicBool(val: UnsafeCell[u8].new(if v { 1u8 } else { 0u8 }))
    }

    pub fn load(self, ord: Ordering) -> bool {
        __atomic_load[u8](__sync_addr_of[AtomicBool](self), __ord_code(ord)) != 0u8
    }

    pub fn store(self, v: bool, ord: Ordering) {
        let b: u8 = if v { 1u8 } else { 0u8 }
        __atomic_store[u8](__sync_addr_of[AtomicBool](self), b, __ord_code(ord))
    }

    pub fn swap(self, v: bool, ord: Ordering) -> bool {
        let b: u8 = if v { 1u8 } else { 0u8 }
        __atomic_swap[u8](__sync_addr_of[AtomicBool](self), b, __ord_code(ord)) != 0u8
    }

    pub fn compare_exchange(self, current: bool, new: bool, success: Ordering, failure: Ordering) -> Result[bool, bool] {
        let c: u8 = if current { 1u8 } else { 0u8 }
        let n: u8 = if new { 1u8 } else { 0u8 }
        let (ok, prev) = __atomic_cmpxchg[u8](
            __sync_addr_of[AtomicBool](self),
            c,
            n,
            __ord_code(success),
            __ord_code(failure),
        )
        let pv = prev != 0u8
        if ok { Ok(pv) } else { Err(pv) }
    }
}

@lang(AtomicPtr, region_ref) pub type AtomicPtr[T] {
    val: UnsafeCell[*T],
}

unsafe impl[T] Sendable for AtomicPtr[T] {}
unsafe impl[T] Sync for AtomicPtr[T] {}

impl[T] Drop for AtomicPtr[T] {
    fn drop(inout self) {}
}

impl[T] AtomicPtr[T] {
    pub fn new(p: *T) -> AtomicPtr[T] {
        AtomicPtr[T](val: UnsafeCell[*T].new(p))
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
        )
        let pv = Ptr[T].from_addr(prev)
        if ok { Ok(pv) } else { Err(pv) }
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
        __futex_wake_one(p)
    }

    pub fn notify_all(self) {
        let p = self.seq.get().addr()
        let _ = __atomic_fetch_add[u32](p, 1u32, 4i32)
        __futex_wake_all(p)
    }

    pub fn wait[T](self, inout guard: MutexGuard[T]) {
        let p = self.seq.get().addr()
        let lk = guard.lock.addr()
        let observed = __atomic_load[u32](p, 4i32)
        __mutex_unlock(lk)
        __futex_wait(p, observed)
        __mutex_lock(lk)
    }
}

// ---------------------------------------------------------------------------
// MPMC Channels: Sender[T], Receiver[T], and channel[T](cap)
// `cap == 0` creates an unbounded channel; `cap > 0` creates a bounded channel.
// ---------------------------------------------------------------------------

pub enum SendError {
    Disconnected,
}

pub enum RecvError {
    Disconnected,
}

pub enum TryRecvError {
    Empty,
    Disconnected,
}

type ChannelInner[T] {
    buf_ptr: *T,
    head: usize,
    len: usize,
    cap: usize,
    max_cap: usize,
    closed: bool,
    senders: usize,
    receivers: usize,
}

// `Sender` and `Receiver`, the only ways to reach this, ask for `T: Sendable`.
unsafe impl[T] Sendable for ChannelInner[T] {}

impl[T] ChannelInner[T] {
    fn push_ring(inout self, move val: T) {
        if self.len == self.cap {
            var new_cap: usize = 8usize
            if self.cap == 0usize {
                if self.max_cap > 0usize && self.max_cap < 8usize {
                    new_cap = self.max_cap
                }
            } else {
                new_cap = self.cap * 2usize
                if self.max_cap > 0usize && new_cap > self.max_cap {
                    new_cap = self.max_cap
                }
            }
            let new_ptr = __ptr_alloc[T](new_cap)
            var i: usize = 0usize
            while i < self.len {
                let old_idx = (self.head + i) % self.cap
                let moved = __ptr_read[T](self.buf_ptr, old_idx)
                __ptr_write[T](new_ptr, i, move moved)
                i += 1usize
            }
            if !self.buf_ptr.is_null() {
                __ptr_dealloc[T](self.buf_ptr, self.cap)
            }
            self.buf_ptr = new_ptr
            self.head = 0usize
            self.cap = new_cap
        }
        let tail = (self.head + self.len) % self.cap
        __ptr_write[T](self.buf_ptr, tail, move val)
        self.len += 1usize
    }

    fn pop_ring(inout self) -> T {
        let idx = self.head
        let item = __ptr_read[T](self.buf_ptr, idx)
        self.head = (idx + 1usize) % self.cap
        self.len -= 1usize
        item
    }
}

impl[T] Drop for ChannelInner[T] {
    fn drop(inout self) {
        if !self.buf_ptr.is_null() {
            var i: usize = 0usize
            while i < self.len {
                let idx = (self.head + i) % self.cap
                __ptr_drop_in_place[T](self.buf_ptr, idx)
                i += 1usize
            }
            __ptr_dealloc[T](self.buf_ptr, self.cap)
            self.buf_ptr = Ptr[T].null()
            self.len = 0usize
            self.cap = 0usize
        }
    }
}

type ChannelShared[T] {
    mu: Mutex[ChannelInner[T]],
    not_empty: Condvar,
    not_full: Condvar,
}

@lang(Sender) pub type Sender[T] {
    shared: Arc[ChannelShared[T]],
    active: bool,
}

@lang(Receiver) pub type Receiver[T] {
    shared: Arc[ChannelShared[T]],
    active: bool,
}

unsafe impl[T: Sendable] Sendable for Sender[T] {}
unsafe impl[T: Sendable] Sync for Sender[T] {}
unsafe impl[T: Sendable] Sendable for Receiver[T] {}
unsafe impl[T: Sendable] Sync for Receiver[T] {}

pub fn channel[T](cap: usize) -> (Sender[T], Receiver[T]) {
    let inner = ChannelInner[T](
        buf_ptr: Ptr[T].null(),
        head: 0usize,
        len: 0usize,
        cap: 0usize,
        max_cap: cap,
        closed: false,
        senders: 1usize,
        receivers: 1usize,
    )
    let shared = ChannelShared[T](
        mu: Mutex[ChannelInner[T]].new(move inner),
        not_empty: Condvar.new(),
        not_full: Condvar.new(),
    )
    let arc1 = Arc[ChannelShared[T]].new(move shared)
    let arc2 = arc1.clone()
    (Sender[T](shared: arc1, active: true), Receiver[T](shared: arc2, active: true))
}

impl[T] Sender[T] {
    pub fn clone(self) -> Sender[T] {
        let s = self.shared.clone()
        s.with_ref(fn(sh) {
            var g = sh.mu.lock()
            var inner = __ptr_read[ChannelInner[T]](g.data, 0usize)
            inner.senders += 1usize
            __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
        })
        Sender[T](shared: s, active: true)
    }

    pub fn send(self, move val: T) -> Result[(), SendError] {
        let vp = Ptr[T].from_addr(__sync_addr_of[T](val))
        let res = self.shared.with_ref(fn(sh) -> Result[(), SendError] {
            var g = sh.mu.lock()
            var disconnected = false
            loop {
                var inner = __ptr_read[ChannelInner[T]](g.data, 0usize)
                if inner.closed || inner.receivers == 0usize {
                    disconnected = true
                    __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
                    break
                }
                if inner.max_cap > 0usize && inner.len >= inner.max_cap {
                    __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
                    sh.not_full.wait[ChannelInner[T]](&g)
                    continue
                }
                let item = __ptr_read[T](vp, 0usize)
                inner.push_ring(move item)
                __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
                sh.not_empty.notify_one()
                break
            }
            if disconnected { Err(SendError.Disconnected) } else { Ok(()) }
        })
        match res {
            Ok(_) => {
                __mem_forget[T](move val)
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    pub fn close(inout self) {
        if !self.active {
            return
        }
        self.active = false
        self.shared.with_ref(fn(sh) {
            var g = sh.mu.lock()
            var inner = __ptr_read[ChannelInner[T]](g.data, 0usize)
            inner.closed = true
            __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
            sh.not_empty.notify_all()
            sh.not_full.notify_all()
        })
    }
}

impl[T] Drop for Sender[T] {
    fn drop(inout self) {
        if self.active {
            self.active = false
            self.shared.with_ref(fn(sh) {
                var g = sh.mu.lock()
                var inner = __ptr_read[ChannelInner[T]](g.data, 0usize)
                if inner.senders > 0usize {
                    inner.senders -= 1usize
                }
                if inner.senders == 0usize {
                    inner.closed = true
                }
                let should_wake = inner.closed
                __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
                if should_wake {
                    sh.not_empty.notify_all()
                }
            })
        }
    }
}

impl[T] Receiver[T] {
    pub fn clone(self) -> Receiver[T] {
        let s = self.shared.clone()
        s.with_ref(fn(sh) {
            var g = sh.mu.lock()
            var inner = __ptr_read[ChannelInner[T]](g.data, 0usize)
            inner.receivers += 1usize
            __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
        })
        Receiver[T](shared: s, active: true)
    }

    pub fn recv(self) -> Result[T, RecvError] {
        self.shared.with_ref(fn(sh) -> Result[T, RecvError] {
            var g = sh.mu.lock()
            var out: Option[T] = None
            loop {
                var inner = __ptr_read[ChannelInner[T]](g.data, 0usize)
                if inner.len > 0usize {
                    let elem = inner.pop_ring()
                    let wake_sender = inner.max_cap > 0usize
                    __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
                    if wake_sender {
                        sh.not_full.notify_one()
                    }
                    out = Some(elem)
                    break
                }
                if inner.closed || inner.senders == 0usize {
                    __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
                    break
                }
                __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
                sh.not_empty.wait[ChannelInner[T]](&g)
            }
            match out {
                Some(v) => Ok(v),
                None => Err(RecvError.Disconnected),
            }
        })
    }

    pub fn try_recv(self) -> Result[T, TryRecvError] {
        self.shared.with_ref(fn(sh) -> Result[T, TryRecvError] {
            var g = sh.mu.lock()
            var inner = __ptr_read[ChannelInner[T]](g.data, 0usize)
            if inner.len > 0usize {
                let elem = inner.pop_ring()
                let wake_sender = inner.max_cap > 0usize
                __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
                if wake_sender {
                    sh.not_full.notify_one()
                }
                Ok(elem)
            } else {
                let is_closed = inner.closed || inner.senders == 0usize
                __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
                if is_closed { Err(TryRecvError.Disconnected) } else { Err(TryRecvError.Empty) }
            }
        })
    }
}

impl[T] Drop for Receiver[T] {
    fn drop(inout self) {
        if self.active {
            self.active = false
            self.shared.with_ref(fn(sh) {
                var g = sh.mu.lock()
                var inner = __ptr_read[ChannelInner[T]](g.data, 0usize)
                if inner.receivers > 0usize {
                    inner.receivers -= 1usize
                }
                if inner.receivers == 0usize {
                    inner.closed = true
                }
                let should_wake = inner.closed
                __ptr_write[ChannelInner[T]](g.data, 0usize, move inner)
                if should_wake {
                    sh.not_full.notify_all()
                }
            })
        }
    }
}
