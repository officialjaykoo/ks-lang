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
    // Of `std/core/cells.ks`: done as soon as the result is there.
    cell: usize,
}

unsafe impl[T: Sendable] Sendable for JoinHandle[T] {}
unsafe impl[T: Sendable] Sync for JoinHandle[T] {}

impl[T] JoinHandle[T] {
    /// Waits until the thread has ended, and takes its result.
    pub fn join(move self) -> T {
        __thread_blocks()
        self.__end()
    }

    /// The same with `io`: a task that waits with an `IocpIo` leaves its thread to the others.
    pub fn join_on(move self, io: Io) -> T {
        __cell_wait(io, self.cell)
        self.__end()
    }

    fn __end(move self) -> T {
        let h = self.handle
        let rp = self.result_ptr
        let cell = self.cell
        self.handle = 0usize
        self.result_ptr = Ptr[T].null()
        __mem_forget[JoinHandle[T]](move self)
        if h != 0usize {
            __thread_join(h)
        }
        __cell_give(cell)
        let val = __ptr_read[T](rp, 0usize)
        __ptr_dealloc[T](rp, 1usize)
        val
    }
}

impl[T] Drop for JoinHandle[T] {
    fn drop(inout self) {
        if self.handle != 0usize {
            __thread_blocks()
            __thread_join(self.handle)
            self.handle = 0usize
        }
        if !self.result_ptr.is_null() {
            __ptr_drop_in_place[T](self.result_ptr, 0usize)
            __ptr_dealloc[T](self.result_ptr, 1usize)
            self.result_ptr = Ptr[T].null()
            __cell_give(self.cell)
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
            __thread_blocks()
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
            __jobs_wait(self.ptr.addr())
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

    pub fn swap(inout self, move val: T) -> T {
        let old = __ptr_read[T](self.data, 0usize)
        __ptr_write[T](self.data, 0usize, move val)
        old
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

    pub fn swap(inout self, move val: T) -> T {
        let old = __ptr_read[T](self.data, 0usize)
        __ptr_write[T](self.data, 0usize, move val)
        old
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
        __wake_one(p)
    }

    pub fn notify_all(self) {
        let p = self.seq.get().addr()
        let _ = __atomic_fetch_add[u32](p, 1u32, 4i32)
        __wake_all(p)
    }

    /// `wait` with `io`: a task that waits with an `IocpIo` leaves its thread to the others. No other lock may
    /// be held.
    pub fn wait_on[T](self, io: Io, inout guard: MutexGuard[T]) {
        let p = self.seq.get().addr()
        let lk = guard.lock.addr()
        let observed = __atomic_load[u32](p, 4i32)
        __mutex_unlock(lk)
        io.__wait_on(p, observed)
        __mutex_lock(lk)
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


    fn wake_one(self) {
        if __atomic_load[u32](self.count.get().addr(), 4i32) != 0u32 {
            let p = self.seq.get().addr()
            let _ = __atomic_fetch_add[u32](p, 1u32, 4i32)
            __wake_one(p)
        }
    }

    fn wake_all(self) {
        let p = self.seq.get().addr()
        let _ = __atomic_fetch_add[u32](p, 1u32, 4i32)
        __wake_all(p)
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

trait ChannelQueue {
    /// Takes the next value for this thread; `at` and `next` say where it is.
    fn claim_recv(self, inout at: usize, inout next: usize) -> ChannelTry
}

/// `claim_recv`, but sleeps while the channel is empty. False if it is also closed.
fn __channel_wait_recv[Q: ChannelQueue](io: Io, q: Q, sleepers: ChannelSleepers, inout at: usize, inout next: usize) -> bool {
    var got = q.claim_recv(&at, &next)
    var step = 0u32
    while got.is_blocked() {
        step += 1u32
        if step <= io.__patience() {
            __channel_pause(step)
            got = q.claim_recv(&at, &next)
            continue
        }
        let seen = sleepers.enter()
        got = q.claim_recv(&at, &next)
        if got.is_blocked() {
            io.__wait_on(sleepers.seq.get().addr(), seen)
        }
        sleepers.leave()
    }
    got.is_done()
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
        // Positions count up to twice the mark, which is above `cap`.
        assert(cap < 4611686018427387904usize)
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

    /// `claim_send`, but sleeps while the channel is full. False if it is closed.
    fn wait_send(self, io: Io, inout at: usize, inout next: usize) -> bool {
        var got = self.claim_send(&at, &next)
        var step = 0u32
        while got.is_blocked() {
            step += 1u32
            if step <= io.__patience() {
                __channel_pause(step)
                got = self.claim_send(&at, &next)
                continue
            }
            let seen = self.send_sleep.enter()
            got = self.claim_send(&at, &next)
            if got.is_blocked() {
                io.__wait_on(self.send_sleep.seq.get().addr(), seen)
            }
            self.send_sleep.leave()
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

impl[T] ChannelQueue for ChannelRing[T] {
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

// Unbounded channels: the linked blocks of crossbeam-channel. `head` and `tail` count nodes from the
// second bit up. Every 32nd position is no node: it is passed while the next block is linked, and
// its `state` holds the address of that block. The lowest bit of `tail` says that the channel is
// closed, that of `head` that a next block exists, so receivers need not look at `tail`.
type ChannelNode[T] {
    // 1: written, 2: read, 4: the reader of this node must free the rest of the block.
    state: UnsafeCell[usize],
    val: UnsafeCell[T],
}

@align(64)
type ChannelEnd {
    at: UnsafeCell[usize],
    block: UnsafeCell[usize],
}

type ChannelList[T] {
    head: ChannelEnd,
    tail: ChannelEnd,
    first: *ChannelNode[T],
}

impl[T] ChannelList[T] {
    /// An unused list, for a bounded channel, has no block.
    fn new(used: bool) -> ChannelList[T] {
        var first = Ptr[ChannelNode[T]].null()
        if used {
            first = ChannelList[T].new_block()
        }
        ChannelList[T](
            head: ChannelEnd(at: UnsafeCell[usize].new(0usize), block: UnsafeCell[usize].new(first.addr())),
            tail: ChannelEnd(at: UnsafeCell[usize].new(0usize), block: UnsafeCell[usize].new(first.addr())),
            first: first,
        )
    }

    fn new_block() -> *ChannelNode[T] {
        let block = __ptr_alloc[ChannelNode[T]](32usize)
        for i in 0usize..32usize {
            __ptr_write[usize](__place_at[ChannelNode[T]](block, i).state.get(), 0usize, 0usize)
        }
        block
    }

    fn node(self, block: usize, i: usize) -> let ChannelNode[T] {
        __place_at[ChannelNode[T]](Ptr[ChannelNode[T]].from_addr(block), i)
    }

    /// The address of the state of node `i`.
    fn state(self, block: usize, i: usize) -> usize {
        self.node(block, i).state.get().addr()
    }

    /// False if the channel is closed. Never waits for a receiver.
    fn send(self, move val: T) -> bool {
        let at_p = self.tail.at.get().addr()
        let block_p = self.tail.block.get().addr()
        var step = 0u32
        var tail = __atomic_load[usize](at_p, 1i32)
        var block = __atomic_load[usize](block_p, 1i32)
        var spare = Ptr[ChannelNode[T]].null()
        var sent = false
        while (tail & 1usize) == 0usize {
            let i = (tail >> 1usize) % 32usize
            if i == 31usize {
                step += 1u32
                __channel_pause(step)
                tail = __atomic_load[usize](at_p, 1i32)
                block = __atomic_load[usize](block_p, 1i32)
                continue
            }
            if i == 30usize && spare.is_null() {
                spare = ChannelList[T].new_block()
            }
            let (ok, seen) = __atomic_cmpxchg[usize](at_p, tail, tail + 2usize, 4i32, 1i32)
            if ok {
                if i == 30usize {
                    __atomic_store[usize](block_p, spare.addr(), 2i32)
                    let _ = __atomic_fetch_add[usize](at_p, 2usize, 2i32)
                    __atomic_store[usize](self.state(block, 31usize), spare.addr(), 2i32)
                    spare = Ptr[ChannelNode[T]].null()
                }
                __ptr_write[T](self.node(block, i).val.get(), 0usize, move val)
                let _ = __atomic_fetch_add[usize](self.state(block, i), 1usize, 2i32)
                sent = true
                break
            }
            tail = seen
            block = __atomic_load[usize](block_p, 1i32)
            step += 1u32
            __channel_pause(step)
        }
        if !spare.is_null() {
            __ptr_dealloc[ChannelNode[T]](spare, 32usize)
        }
        sent
    }

    fn take(self, block: usize, i: usize) -> T {
        let state_p = self.state(block, i)
        var step = 0u32
        while (__atomic_load[usize](state_p, 1i32) & 1usize) == 0usize {
            step += 1u32
            __channel_pause(step)
        }
        let val = __ptr_read[T](self.node(block, i).val.get(), 0usize)
        // The reader of the last node frees the block. Where it meets a node that is still being
        // read, the reader of that node goes on.
        if i == 30usize {
            self.free_from(block, 0usize)
        } else {
            if (__atomic_fetch_add[usize](state_p, 2usize, 3i32) & 4usize) != 0usize {
                self.free_from(block, i + 1usize)
            }
        }
        val
    }

    fn free_from(self, block: usize, start: usize) {
        for i in start..30usize {
            let p = self.state(block, i)
            if (__atomic_load[usize](p, 1i32) & 2usize) == 0usize && (__atomic_fetch_add[usize](p, 4usize, 3i32) & 2usize) == 0usize {
                return
            }
        }
        __ptr_dealloc[ChannelNode[T]](Ptr[ChannelNode[T]].from_addr(block), 32usize)
    }

    fn close(self) {
        let p = self.tail.at.get().addr()
        var tail = __atomic_load[usize](p, 4i32)
        while (tail & 1usize) == 0usize {
            let (ok, seen) = __atomic_cmpxchg[usize](p, tail, tail | 1usize, 4i32, 4i32)
            if ok {
                break
            }
            tail = seen
        }
    }
}

impl[T] ChannelQueue for ChannelList[T] {
    /// `Done`: the value is node `next` of the block at address `at`.
    fn claim_recv(self, inout at: usize, inout next: usize) -> ChannelTry {
        let at_p = self.head.at.get().addr()
        let block_p = self.head.block.get().addr()
        var step = 0u32
        var head = __atomic_load[usize](at_p, 1i32)
        var block = __atomic_load[usize](block_p, 1i32)
        loop {
            let i = (head >> 1usize) % 32usize
            if i == 31usize {
                step += 1u32
                __channel_pause(step)
                head = __atomic_load[usize](at_p, 1i32)
                block = __atomic_load[usize](block_p, 1i32)
                continue
            }
            var new_head = head + 2usize
            if (head & 1usize) == 0usize {
                let tail = __atomic_load[usize](self.tail.at.get().addr(), 4i32)
                if (head >> 1usize) == (tail >> 1usize) {
                    return if (tail & 1usize) != 0usize { ChannelTry.Closed } else { ChannelTry.Blocked }
                }
                if (head >> 6usize) != (tail >> 6usize) {
                    new_head |= 1usize
                }
            }
            let (ok, seen) = __atomic_cmpxchg[usize](at_p, head, new_head, 4i32, 1i32)
            if ok {
                if i == 30usize {
                    let link_p = self.state(block, 31usize)
                    var link = __atomic_load[usize](link_p, 1i32)
                    while link == 0usize {
                        step += 1u32
                        __channel_pause(step)
                        link = __atomic_load[usize](link_p, 1i32)
                    }
                    var after = (new_head & !1usize) + 2usize
                    if __atomic_load[usize](self.state(link, 31usize), 0i32) != 0usize {
                        after |= 1usize
                    }
                    __atomic_store[usize](block_p, link, 2i32)
                    __atomic_store[usize](at_p, after, 2i32)
                }
                at = block
                next = i
                return ChannelTry.Done
            }
            head = seen
            block = __atomic_load[usize](block_p, 1i32)
            step += 1u32
            __channel_pause(step)
        }
    }
}

impl[T] Drop for ChannelList[T] {
    // The last handle is gone: no other thread is here, and every claimed node is finished.
    fn drop(inout self) {
        if self.first.is_null() {
            return
        }
        let tail = __atomic_load[usize](self.tail.at.get().addr(), 0i32) >> 1usize
        var head = __atomic_load[usize](self.head.at.get().addr(), 0i32) >> 1usize
        var block = __atomic_load[usize](self.head.block.get().addr(), 0i32)
        while head != tail {
            let i = head % 32usize
            if i == 31usize {
                let link = __atomic_load[usize](self.state(block, 31usize), 0i32)
                __ptr_dealloc[ChannelNode[T]](Ptr[ChannelNode[T]].from_addr(block), 32usize)
                block = link
            } else {
                __ptr_drop_in_place[T](self.node(block, i).val.get(), 0usize)
            }
            head += 1usize
        }
        __ptr_dealloc[ChannelNode[T]](Ptr[ChannelNode[T]].from_addr(block), 32usize)
    }
}

// A bounded channel keeps its values in `ring`, an unbounded one (`ring.cap == 0`) in `list`. Both
// count their handles and sleeping receivers in `ring`.
type ChannelShared[T] {
    ring: ChannelRing[T],
    list: ChannelList[T],
}

impl[T] ChannelShared[T] {
    fn close(self) {
        if self.ring.cap == 0usize {
            self.list.close()
        }
        // Closing the unused ring only wakes the sleepers.
        self.ring.close()
    }
}

// Functions of their own: written out in `send` and `recv` they made bounded channels 1% slower.
fn __channel_list_send[T](shared: ChannelShared[T], move val: T) -> Result[(), SendError] {
    if !shared.list.send(move val) {
        return Err(SendError.Disconnected)
    }
    shared.ring.recv_sleep.wake_one()
    Ok(())
}

fn __channel_list_recv[T](io: Io, shared: ChannelShared[T]) -> Result[T, RecvError] {
    var at = 0usize
    var next = 0usize
    if !__channel_wait_recv[ChannelList[T]](io, shared.list, shared.ring.recv_sleep, &at, &next) {
        return Err(RecvError.Disconnected)
    }
    Ok(shared.list.take(at, next))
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
    let shared = ChannelShared[T](ring: ChannelRing[T].new(cap), list: ChannelList[T].new(cap == 0usize))
    let arc1 = Arc[ChannelShared[T]].new(move shared)
    let arc2 = arc1.clone()
    (Sender[T](shared: arc1, active: true), Receiver[T](shared: arc2, active: true))
}

impl[T] Sender[T] {
    pub fn clone(self) -> Sender[T] {
        let _ = __atomic_fetch_add[usize](self.shared.__value().ring.senders.get().addr(), 1usize, 0i32)
        Sender[T](shared: self.shared.clone(), active: true)
    }

    /// Waits while a bounded channel is full.
    pub fn send(self, move val: T) -> Result[(), SendError] {
        self.send_on(BlockingIo.new(), move val)
    }

    /// `send` with `io`: a task that waits with an `IocpIo` leaves its thread to the others.
    pub fn send_on(self, io: Io, move val: T) -> Result[(), SendError] {
        if self.shared.__value().ring.cap > 0usize {
            var at = 0usize
            var next = 0usize
            if !self.shared.__value().ring.wait_send(io, &at, &next) {
                return Err(SendError.Disconnected)
            }
            self.shared.__value().ring.put(at, next, move val)
            return Ok(())
        }
        __channel_list_send[T](self.shared.__value(), move val)
    }

    pub fn close(inout self) {
        if self.active {
            self.active = false
            self.shared.__value().close()
        }
    }
}

impl[T] Drop for Sender[T] {
    fn drop(inout self) {
        if self.active {
            self.active = false
            let p = self.shared.__value().ring.senders.get().addr()
            if __atomic_fetch_sub[usize](p, 1usize, 3i32) == 1usize {
                self.shared.__value().close()
            }
        }
    }
}

impl[T] Receiver[T] {
    pub fn clone(self) -> Receiver[T] {
        let _ = __atomic_fetch_add[usize](self.shared.__value().ring.receivers.get().addr(), 1usize, 0i32)
        Receiver[T](shared: self.shared.clone(), active: true)
    }

    /// Waits while the channel is empty and not closed.
    pub fn recv(self) -> Result[T, RecvError] {
        self.recv_on(BlockingIo.new())
    }

    /// `recv` with `io`: a task that waits with an `IocpIo` leaves its thread to the others.
    pub fn recv_on(self, io: Io) -> Result[T, RecvError] {
        var at = 0usize
        var next = 0usize
        if self.shared.__value().ring.cap > 0usize {
            if !__channel_wait_recv[ChannelRing[T]](io, self.shared.__value().ring, self.shared.__value().ring.recv_sleep, &at, &next) {
                return Err(RecvError.Disconnected)
            }
            return Ok(self.shared.__value().ring.take(at, next))
        }
        __channel_list_recv[T](io, self.shared.__value())
    }

    pub fn try_recv(self) -> Result[T, TryRecvError] {
        var at = 0usize
        var next = 0usize
        let bounded = self.shared.__value().ring.cap > 0usize
        let got = if bounded {
            self.shared.__value().ring.claim_recv(&at, &next)
        } else {
            self.shared.__value().list.claim_recv(&at, &next)
        }
        match got {
            ChannelTry.Done => {
                if bounded {
                    Ok(self.shared.__value().ring.take(at, next))
                } else {
                    Ok(self.shared.__value().list.take(at, next))
                }
            }
            ChannelTry.Blocked => Err(TryRecvError.Empty),
            ChannelTry.Closed => Err(TryRecvError.Disconnected),
        }
    }
}

impl[T] Drop for Receiver[T] {
    fn drop(inout self) {
        if self.active {
            self.active = false
            let p = self.shared.__value().ring.receivers.get().addr()
            if __atomic_fetch_sub[usize](p, 1usize, 3i32) == 1usize {
                self.shared.__value().close()
            }
        }
    }
}
