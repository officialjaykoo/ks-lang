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
        self.value_mut() = move val
    }

    pub fn swap(inout self, move val: T) -> T {
        let old = __ptr_read[T](self.data, 0usize)
        __ptr_write[T](self.data, 0usize, move val)
        old
    }

    pub fn read_with[R](self, f: fn(T) -> R) -> R {
        f(self.value())
    }
}

impl[T: Copyable] MutexGuard[T] {
    pub fn get(self) -> T {
        self.value().copy()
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
    pub fn value(self) -> let T {
        __place_at[T](self.data, 0usize)
    }

    pub fn read_with[R](self, f: fn(T) -> R) -> R {
        f(self.value())
    }
}

impl[T: Copyable] RwLockReadGuard[T] {
    pub fn get(self) -> T {
        self.value().copy()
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
    pub fn value(self) -> let T {
        __place_at[T](self.data, 0usize)
    }

    pub fn value_mut(inout self) -> inout T {
        __place_at[T](self.data, 0usize)
    }

    pub fn set(inout self, move val: T) {
        self.value_mut() = move val
    }

    pub fn swap(inout self, move val: T) -> T {
        let old = __ptr_read[T](self.data, 0usize)
        __ptr_write[T](self.data, 0usize, move val)
        old
    }

    pub fn read_with[R](self, f: fn(T) -> R) -> R {
        f(self.value())
    }
}

impl[T: Copyable] RwLockWriteGuard[T] {
    pub fn get(self) -> T {
        self.value().copy()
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
    closed: bool,
    senders: usize,
    receivers: usize,
}

// `Sender` and `Receiver`, the only ways to reach this, ask for `T: Sendable`.
unsafe impl[T] Sendable for ChannelInner[T] {}

impl[T] ChannelInner[T] {
    fn push_ring(inout self, move val: T) {
        if self.len == self.cap {
            let new_cap = if self.cap == 0usize { 8usize } else { self.cap * 2usize }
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

// Bounded channels: the array queue of crossbeam-channel (after Dmitry Vyukov's bounded MPMC
// queue). `head` and `tail` hold a slot index in the bits below `mark` and a lap count in the bits
// above it. A slot's stamp tells whose turn it is: the tail position for the next writer, that
// plus one for the next reader. The `mark` bit of `tail` says that the channel is closed.
@align(64)
type ChannelPos {
    at: UnsafeCell[usize],
}

// Threads that sleep until the channel changes. A sleeper adds itself to `count`, reads `seq`,
// tries again, and only then sleeps while `seq` is unchanged. The other side changes the channel
// first and reads `count` second. All four are `SeqCst`, so one of the two sees the other.
@align(64)
type ChannelSleepers {
    count: UnsafeCell[u32],
    seq: UnsafeCell[u32],
}

impl ChannelSleepers {
    fn new() -> ChannelSleepers {
        ChannelSleepers(count: UnsafeCell[u32].new(0u32), seq: UnsafeCell[u32].new(0u32))
    }

    fn enter(self) -> u32 {
        let _ = __atomic_fetch_add[u32](self.count.get().addr(), 1u32, 4i32)
        __atomic_load[u32](self.seq.get().addr(), 4i32)
    }

    fn leave(self) {
        let _ = __atomic_fetch_sub[u32](self.count.get().addr(), 1u32, 4i32)
    }

    fn sleep(self, seen: u32) {
        __futex_wait(self.seq.get().addr(), seen)
    }

    fn wake_one(self) {
        if __atomic_load[u32](self.count.get().addr(), 4i32) != 0u32 {
            let p = self.seq.get().addr()
            let _ = __atomic_fetch_add[u32](p, 1u32, 4i32)
            __futex_wake_one(p)
        }
    }

    fn wake_all(self) {
        let p = self.seq.get().addr()
        let _ = __atomic_fetch_add[u32](p, 1u32, 4i32)
        __futex_wake_all(p)
    }
}

// Waits a little longer each time: first in place, then by letting other threads run.
fn __channel_pause(step: u32) {
    if step > 6u32 {
        __thread_yield()
        return
    }
    for _ in 0u32..step * step {
        __spin_hint()
    }
}

type ChannelSlot[T] {
    stamp: UnsafeCell[usize],
    val: UnsafeCell[T],
}

enum ChannelTry {
    Done,
    Blocked,
    Closed,
}

impl ChannelTry {
    fn is_done(self) -> bool {
        match self { ChannelTry.Done => true, _ => false }
    }

    fn is_blocked(self) -> bool {
        match self { ChannelTry.Blocked => true, _ => false }
    }
}

type ChannelRing[T] {
    head: ChannelPos,
    tail: ChannelPos,
    recv_sleep: ChannelSleepers,
    send_sleep: ChannelSleepers,
    slots: *ChannelSlot[T],
    cap: usize,
    mark: usize,
    senders: UnsafeCell[usize],
    receivers: UnsafeCell[usize],
}

impl[T] ChannelRing[T] {
    fn new(cap: usize) -> ChannelRing[T] {
        var mark = 1usize
        while mark <= cap {
            mark *= 2usize
        }
        var slots = Ptr[ChannelSlot[T]].null()
        if cap > 0usize {
            slots = __ptr_alloc[ChannelSlot[T]](cap)
        }
        let ring = ChannelRing[T](
            head: ChannelPos(at: UnsafeCell[usize].new(0usize)),
            tail: ChannelPos(at: UnsafeCell[usize].new(0usize)),
            recv_sleep: ChannelSleepers.new(),
            send_sleep: ChannelSleepers.new(),
            slots: slots,
            cap: cap,
            mark: mark,
            senders: UnsafeCell[usize].new(1usize),
            receivers: UnsafeCell[usize].new(1usize),
        )
        for i in 0usize..cap {
            __ptr_write[usize](ring.slot(i).stamp.get(), 0usize, i)
        }
        ring
    }

    fn slot(self, i: usize) -> let ChannelSlot[T] {
        __place_at[ChannelSlot[T]](self.slots, i)
    }

    /// The position after `pos`: the next slot, or the first one of the next lap.
    fn after(self, pos: usize) -> usize {
        if (pos & (self.mark - 1usize)) + 1usize < self.cap {
            return pos + 1usize
        }
        (pos & !(self.mark * 2usize - 1usize)) + self.mark * 2usize
    }

    /// `Done`: `at` is now the slot to write, and its stamp to publish is `next`.
    fn claim_send(self, inout at: usize, inout next: usize) -> ChannelTry {
        let tail_p = self.tail.at.get().addr()
        let head_p = self.head.at.get().addr()
        let lap = self.mark * 2usize
        var step = 0u32
        var tail = __atomic_load[usize](tail_p, 0i32)
        loop {
            if (tail & self.mark) != 0usize {
                return ChannelTry.Closed
            }
            let i = tail & (self.mark - 1usize)
            let stamp = __atomic_load[usize](self.slot(i).stamp.get().addr(), 1i32)
            if stamp == tail {
                let (ok, seen) = __atomic_cmpxchg[usize](tail_p, tail, self.after(tail), 4i32, 0i32)
                if ok {
                    at = i
                    next = tail + 1usize
                    return ChannelTry.Done
                }
                tail = seen
            } else {
                if stamp + lap == tail + 1usize && __atomic_load[usize](head_p, 4i32) + lap == tail {
                    break
                }
                tail = __atomic_load[usize](tail_p, 4i32)
            }
            step += 1u32
            __channel_pause(step)
        }
        ChannelTry.Blocked
    }

    /// `Done`: `at` is now the slot to read, and its stamp to publish is `next`.
    fn claim_recv(self, inout at: usize, inout next: usize) -> ChannelTry {
        let tail_p = self.tail.at.get().addr()
        let head_p = self.head.at.get().addr()
        let lap = self.mark * 2usize
        var step = 0u32
        var head = __atomic_load[usize](head_p, 0i32)
        loop {
            let i = head & (self.mark - 1usize)
            let stamp = __atomic_load[usize](self.slot(i).stamp.get().addr(), 1i32)
            if stamp == head + 1usize {
                let (ok, seen) = __atomic_cmpxchg[usize](head_p, head, self.after(head), 4i32, 0i32)
                if ok {
                    at = i
                    next = head + lap
                    return ChannelTry.Done
                }
                head = seen
            } else {
                if stamp == head {
                    let tail = __atomic_load[usize](tail_p, 4i32)
                    if (tail & !self.mark) == head {
                        if tail == head {
                            break
                        }
                        return ChannelTry.Closed
                    }
                }
                head = __atomic_load[usize](head_p, 4i32)
            }
            step += 1u32
            __channel_pause(step)
        }
        ChannelTry.Blocked
    }

    /// `claim_send`, but sleeps while the channel is full. False if it is closed.
    fn wait_send(self, inout at: usize, inout next: usize) -> bool {
        var got = self.claim_send(&at, &next)
        var step = 0u32
        while got.is_blocked() {
            step += 1u32
            if step <= 10u32 {
                __channel_pause(step)
                got = self.claim_send(&at, &next)
                continue
            }
            let seen = self.send_sleep.enter()
            got = self.claim_send(&at, &next)
            if got.is_blocked() {
                self.send_sleep.sleep(seen)
            }
            self.send_sleep.leave()
        }
        got.is_done()
    }

    /// `claim_recv`, but sleeps while the channel is empty. False if it is also closed.
    fn wait_recv(self, inout at: usize, inout next: usize) -> bool {
        var got = self.claim_recv(&at, &next)
        var step = 0u32
        while got.is_blocked() {
            step += 1u32
            if step <= 10u32 {
                __channel_pause(step)
                got = self.claim_recv(&at, &next)
                continue
            }
            let seen = self.recv_sleep.enter()
            got = self.claim_recv(&at, &next)
            if got.is_blocked() {
                self.recv_sleep.sleep(seen)
            }
            self.recv_sleep.leave()
        }
        got.is_done()
    }

    fn put(self, at: usize, next: usize, move val: T) {
        __ptr_write[T](self.slot(at).val.get(), 0usize, move val)
        __atomic_store[usize](self.slot(at).stamp.get().addr(), next, 2i32)
        self.recv_sleep.wake_one()
    }

    fn take(self, at: usize, next: usize) -> T {
        let val = __ptr_read[T](self.slot(at).val.get(), 0usize)
        __atomic_store[usize](self.slot(at).stamp.get().addr(), next, 2i32)
        self.send_sleep.wake_one()
        val
    }

    fn close(self) {
        let tail_p = self.tail.at.get().addr()
        var tail = __atomic_load[usize](tail_p, 4i32)
        while (tail & self.mark) == 0usize {
            let (ok, seen) = __atomic_cmpxchg[usize](tail_p, tail, tail | self.mark, 4i32, 4i32)
            if ok {
                break
            }
            tail = seen
        }
        self.recv_sleep.wake_all()
        self.send_sleep.wake_all()
    }
}

impl[T] Drop for ChannelRing[T] {
    // The last handle is gone: no other thread is here, and every claimed slot is finished.
    fn drop(inout self) {
        if self.cap == 0usize {
            return
        }
        let tail = __atomic_load[usize](self.tail.at.get().addr(), 0i32) & !self.mark
        var head = __atomic_load[usize](self.head.at.get().addr(), 0i32)
        while head != tail {
            __ptr_drop_in_place[T](self.slot(head & (self.mark - 1usize)).val.get(), 0usize)
            head = self.after(head)
        }
        __ptr_dealloc[ChannelSlot[T]](self.slots, self.cap)
    }
}

// A bounded channel uses only `ring`; an unbounded one (`ring.cap == 0`) only `mu` and `not_empty`.
type ChannelShared[T] {
    ring: ChannelRing[T],
    mu: Mutex[ChannelInner[T]],
    not_empty: Condvar,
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
        closed: false,
        senders: 1usize,
        receivers: 1usize,
    )
    let shared = ChannelShared[T](
        ring: ChannelRing[T].new(cap),
        mu: Mutex[ChannelInner[T]].new(move inner),
        not_empty: Condvar.new(),
    )
    let arc1 = Arc[ChannelShared[T]].new(move shared)
    let arc2 = arc1.clone()
    (Sender[T](shared: arc1, active: true), Receiver[T](shared: arc2, active: true))
}

impl[T] Sender[T] {
    pub fn clone(self) -> Sender[T] {
        if self.shared.__value().ring.cap > 0usize {
            let p = self.shared.__value().ring.senders.get().addr()
            let _ = __atomic_fetch_add[usize](p, 1usize, 0i32)
        } else {
            var g = self.shared.__value().mu.lock()
            g.value_mut().senders += 1usize
        }
        Sender[T](shared: self.shared.clone(), active: true)
    }

    pub fn send(self, move val: T) -> Result[(), SendError] {
        if self.shared.__value().ring.cap > 0usize {
            var at = 0usize
            var next = 0usize
            if !self.shared.__value().ring.wait_send(&at, &next) {
                return Err(SendError.Disconnected)
            }
            self.shared.__value().ring.put(at, next, move val)
            return Ok(())
        }
        var g = self.shared.__value().mu.lock()
        if g.value().closed || g.value().receivers == 0usize {
            return Err(SendError.Disconnected)
        }
        g.value_mut().push_ring(move val)
        self.shared.__value().not_empty.notify_one()
        Ok(())
    }

    pub fn close(inout self) {
        if !self.active {
            return
        }
        self.active = false
        if self.shared.__value().ring.cap > 0usize {
            self.shared.__value().ring.close()
            return
        }
        var g = self.shared.__value().mu.lock()
        g.value_mut().closed = true
        self.shared.__value().not_empty.notify_all()
    }
}

impl[T] Drop for Sender[T] {
    fn drop(inout self) {
        if self.active {
            self.active = false
            if self.shared.__value().ring.cap > 0usize {
                let p = self.shared.__value().ring.senders.get().addr()
                if __atomic_fetch_sub[usize](p, 1usize, 3i32) == 1usize {
                    self.shared.__value().ring.close()
                }
                return
            }
            var g = self.shared.__value().mu.lock()
            if g.value().senders > 0usize {
                g.value_mut().senders -= 1usize
            }
            if g.value().senders == 0usize {
                g.value_mut().closed = true
            }
            if g.value().closed {
                self.shared.__value().not_empty.notify_all()
            }
        }
    }
}

impl[T] Receiver[T] {
    pub fn clone(self) -> Receiver[T] {
        if self.shared.__value().ring.cap > 0usize {
            let p = self.shared.__value().ring.receivers.get().addr()
            let _ = __atomic_fetch_add[usize](p, 1usize, 0i32)
        } else {
            var g = self.shared.__value().mu.lock()
            g.value_mut().receivers += 1usize
        }
        Receiver[T](shared: self.shared.clone(), active: true)
    }

    pub fn recv(self) -> Result[T, RecvError] {
        if self.shared.__value().ring.cap > 0usize {
            var at = 0usize
            var next = 0usize
            if !self.shared.__value().ring.wait_recv(&at, &next) {
                return Err(RecvError.Disconnected)
            }
            return Ok(self.shared.__value().ring.take(at, next))
        }
        var g = self.shared.__value().mu.lock()
        while g.value().len == 0usize {
            if g.value().closed || g.value().senders == 0usize {
                return Err(RecvError.Disconnected)
            }
            self.shared.__value().not_empty.wait[ChannelInner[T]](&g)
        }
        Ok(g.value_mut().pop_ring())
    }

    pub fn try_recv(self) -> Result[T, TryRecvError] {
        if self.shared.__value().ring.cap > 0usize {
            var at = 0usize
            var next = 0usize
            return match self.shared.__value().ring.claim_recv(&at, &next) {
                ChannelTry.Done => Ok(self.shared.__value().ring.take(at, next)),
                ChannelTry.Blocked => Err(TryRecvError.Empty),
                ChannelTry.Closed => Err(TryRecvError.Disconnected),
            }
        }
        var g = self.shared.__value().mu.lock()
        if g.value().len == 0usize {
            let is_closed = g.value().closed || g.value().senders == 0usize
            return if is_closed { Err(TryRecvError.Disconnected) } else { Err(TryRecvError.Empty) }
        }
        Ok(g.value_mut().pop_ring())
    }
}

impl[T] Drop for Receiver[T] {
    fn drop(inout self) {
        if self.active {
            self.active = false
            if self.shared.__value().ring.cap > 0usize {
                let p = self.shared.__value().ring.receivers.get().addr()
                if __atomic_fetch_sub[usize](p, 1usize, 3i32) == 1usize {
                    self.shared.__value().ring.close()
                }
                return
            }
            var g = self.shared.__value().mu.lock()
            if g.value().receivers > 0usize {
                g.value_mut().receivers -= 1usize
            }
            if g.value().receivers == 0usize {
                g.value_mut().closed = true
            }
        }
    }
}
