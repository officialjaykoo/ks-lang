# Threads

The methods of locks and atomics take `self`, so no `var` is needed to share one. See [threads](../threads.md), [locks](../locks.md), [channels](../channels.md).

```text
functions
    thread_scope(f: fn(ThreadScope))  // [A] waits for all threads started in it
    thread_spawn[T: Sendable](f: fn() -> T) -> JoinHandle[T]  // [A] starts a thread with a `fn[move x]() { ... }`
    channel[T](cap: usize) -> (Sender[T], Receiver[T])  // [A] room for `cap` values; 0: no limit
built in: thread functions
    par_set_threads(n: usize)  // threads for `par for` and `task_group`
    par_num_threads() -> usize  // how many those are
JoinHandle[T]  // a started thread
    join(move self) -> T  // waits for the thread; a drop waits too
    join_on(move self, io: Io) -> T  // the same; a task leaves its thread to others
ThreadScope  // in `thread_scope`
TaskGroup  // in `task_group g { ... }`
    cancel_all(self)  // asks all its tasks to stop, does not wait
built in: ThreadScope
    spawn(self, f: fn())  // [A] starts a thread that can read the variables around it
built in: TaskGroup
    start(self, f: fn() -> T) -> Task[T]  // starts a task on the threads of `par for`; `()` if `f` returns nothing
Task[T]  // a started task
    cancel(self)  // asks it to stop, does not wait
    wait(move self, io: Io) -> T  // waits for the task; a drop does not wait
    is_done(self) -> bool  // true if `wait` would not wait
Mutex[T]  // a value for one thread at a time
    new(move val: T) -> Mutex[T]  // unlocked
    lock(self) -> MutexGuard[T]  // waits; unlocks when the guard is dropped
    try_lock(self) -> Option[MutexGuard[T]]  // `None` if it is locked
    into_inner(move self) -> T  // takes the value out
MutexGuard[T], RwLockWriteGuard[T]  // a lock that is held
    value(self) -> let T  // the value in place, to read
    value_mut(inout self) -> inout T  // the value in place: `g.value_mut() += 1`
    swap(inout self, move val: T) -> T  // puts a value in, returns the old one
RwLock[T]  // a value for several readers or one writer
    new(move val: T) -> RwLock[T]  // [A] unlocked
    read(self) -> RwLockReadGuard[T]  // waits for a writer; several can read
    write(self) -> RwLockWriteGuard[T]  // waits for all others
    into_inner(move self) -> T  // takes the value out
RwLockReadGuard[T]  // a lock that is held to read
    value(self) -> let T  // the value in place, to read
Condvar  // waits for a change
    new() -> Condvar  // nobody waits
    wait[T](self, inout guard: MutexGuard[T])  // unlocks, sleeps, locks again; call it in a `while`
    wait_on[T](self, io: Io, inout guard: MutexGuard[T]) -> Result[(), IoError]  // the same; a task leaves its thread to others; can be canceled
    notify_one(self)  // wakes one
    notify_all(self)  // wakes all
Sender[T]  // the end of a channel that sends
    send(self, move val: T) -> Result[(), SendError]  // waits if it is full; [G] without a limit
    send_on(self, io: Io, move val: T) -> Result[(), SendError]  // the same; a task leaves its thread to others
    try_send(self, move val: T) -> Result[(), TrySendError]  // does not wait
    close(inout self)  // ends the channel for all senders
    is Clone  // `clone()` gives one more
Receiver[T]  // the end of a channel that receives
    recv(self) -> Result[T, RecvError]  // waits; an error when it is closed and empty
    recv_on(self, io: Io) -> Result[T, RecvError]  // the same; a task leaves its thread to others
    recv_within(self, io: Io, limit: Duration) -> Result[T, RecvTimeoutError]  // waits at most `limit`; on `EventedIo` leaves its thread to others
    try_recv(self) -> Result[T, TryRecvError]  // does not wait
    is Clone  // `clone()` gives one more
enum SendError: Disconnected, Canceled  // all receivers are gone, or `send_on` was canceled
enum TrySendError: Full, Disconnected  // bounded channel is full, or all receivers are gone
enum RecvError: Disconnected, Canceled  // the channel is closed and empty, or `recv_on` was canceled
enum RecvTimeoutError: TimedOut, Disconnected, Canceled  // `limit` elapsed, channel closed and empty, or canceled
enum TryRecvError: Empty, Disconnected  // nothing there yet, or closed
enum Ordering: Relaxed, Acquire, Release, AcqRel, SeqCst  // the memory order of an atomic
AtomicI64
    new(v: V) -> AtomicI64  // `V` is `i64`
AtomicU64
    new(v: V) -> AtomicU64  // `V` is `u64`
AtomicUsize
    new(v: V) -> AtomicUsize  // `V` is `usize`
AtomicBool
    new(v: V) -> AtomicBool  // `V` is `bool`
AtomicPtr[T]
    new(p: V) -> AtomicPtr[T]  // `V` is `*T`
    store(self, p: V, ord: Ordering)  // writes
    swap(self, p: V, ord: Ordering) -> V  // writes, returns the old value
AtomicI64, AtomicU64, AtomicUsize, AtomicBool
    store(self, v: V, ord: Ordering)  // writes
    swap(self, v: V, ord: Ordering) -> V  // writes, returns the old value
AtomicI64, AtomicU64, AtomicUsize, AtomicBool, AtomicPtr[T]  // numbers and flags that threads share
    load(self, ord: Ordering) -> V  // reads
    compare_exchange(self, current: V, new: V, success: Ordering, failure: Ordering) -> Result[V, V]  // writes `new` if it holds `current`: `Ok(old)`, else `Err(old)`
AtomicI64, AtomicU64, AtomicUsize
    fetch_add(self, v: V, ord: Ordering) -> V  // adds, returns the old value
    fetch_sub(self, v: V, ord: Ordering) -> V  // subtracts, returns the old value
```

```pado
use std.sync.AtomicI64
use std.sync.Ordering
use std.thread.ThreadScope
use std.thread.thread_scope
use std.thread.thread_spawn
@test
fn test_threads() {
    par_set_threads(2usize)
    assert(par_num_threads() == 2)
    let hits = AtomicI64.new(0)
    thread_scope(fn(s: ThreadScope) {
        s.spawn(fn() {
            let _ = hits.fetch_add(1, Ordering.Relaxed)
        })
    })
    task_group g {
        g.start(fn() {
            let _ = hits.fetch_add(1, Ordering.Relaxed)
        })
    }
    assert(hits.load(Ordering.SeqCst) == 2 && thread_spawn(fn() => 5).join() == 5)

    var xs = List[i64].filled(4, 1)
    par for (i, part) in xs.chunks_mut(2usize) {
        for x in part.iter_mut() {
            x.set(i.wrapping_to_i64())
        }
    }
    let ends: Array[usize, 3] = [0, 1, 4]
    par for part in xs.split_at_offsets_mut(ends) {
        part.sort()
    }
    assert(xs.iter().sum() == 2)
}
```
