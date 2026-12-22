# Chapter 18: Threads and Synchronization

KS-Lang provides OS threads, scoped threads, `Mutex[T]`, `RwLock[T]`, `Condvar`, bounded/unbounded MPMC channels, and `Atomic*` types with compile-time data-race safety.

## Unscoped Threads (`thread_spawn` and `JoinHandle[T]`)

`thread_spawn` launches a new OS thread running a zero-parameter `move`-only closure and returns a `JoinHandle[T]`. Every captured variable and the return type `T` must be `Sendable` (owned value types such as primitives, `String`, `List[T]`, `Map[K, V]`, `Mutex[T]`, and `Atomic*` are `Sendable`; raw pointers `*T`, views, and lock guards are not — violations fail at compile time with `E0033`).

Call `.join()` to wait for the thread and retrieve its return value. If a `JoinHandle[T]` is dropped without calling `.join()`, its `Drop` implementation joins the thread automatically.

```ks
fn main() {
    var nums = List[i64].new()
    nums.push(10)
    nums.push(20)
    nums.push(30)

    let handle = thread_spawn(fn[move nums]() -> i64 {
        var total: i64 = 0
        for x in nums.iter() {
            total += x
        }
        total
    })

    let sum = handle.join()
    assert(sum == 60)
}
```

## Scoped Threads (`thread_scope`)

`thread_scope(fn(s: ThreadScope) { ... })` guarantees that every thread spawned via `s.spawn(...)` is joined before `thread_scope` returns. Because the spawned threads cannot outlive the enclosing stack frame, their closures may borrow outer `Sync` variables read-only (`let` capture).

Mutable `&` captures are forbidden in `s.spawn(...)` (`E0033`) to prevent data races. Share mutable state through `Mutex[T]`, `RwLock[T]`, or `Atomic*` types instead.

```ks
fn main() {
    let counter = AtomicI64.new(0)
    let shared_label = String.from_str("worker")

    thread_scope(fn(s: ThreadScope) {
        var i: i64 = 0
        while i < 4 {
            s.spawn(fn() {
                assert(shared_label.byte_len() == 6usize)
                var k: i64 = 0
                while k < 1000 {
                    let _ = counter.fetch_add(1, Ordering.Relaxed)
                    k += 1
                }
            })
            i += 1
        }
    })

    assert(counter.load(Ordering.SeqCst) == 4000)
}
```

## `Mutex[T]` and `RwLock[T]`

`Mutex[T]` provides mutually exclusive access to a `Sendable` value `T`. Calling `mu.lock()` returns a second-class `MutexGuard[T]` that automatically unlocks when it leaves scope (`Drop`). Use `.with_mut(fn(inout v) { ... })` for zero-move in-place mutation under the lock, `.get()` (for `Copyable` types), `.set(move v)`, `.swap(move v)`, or `.read_with(fn(v: T) -> R)`. `g.value()` and `g.value_mut()` are the protected value as a place: `g.value_mut() += 1`, `while !g.value() { cv.wait[bool](&g) }`. The guards of `RwLock[T]` work the same way; a read guard has only `value()`. So do `Box[T]` and `RegionBox[T]`.

`RwLock[T]` allows multiple concurrent readers (`rw.read()`) or a single exclusive writer (`rw.write()`, which also supports `.with_mut(fn(inout v) { ... })`), also unlocked automatically via `Drop`.

```ks
fn main() {
    let mu = Mutex.new(0i64)
    let rw = RwLock.new(100i64)

    thread_scope(fn(s: ThreadScope) {
        var i: i64 = 0
        while i < 4 {
            s.spawn(fn() {
                let rg = rw.read()
                let base = rg.get()
                var g = mu.lock()
                g.set(g.get() + base)
            })
            i += 1
        }
    })

    assert(mu.into_inner() == 400)
    assert(rw.into_inner() == 100)
}
```

## Atomics (`Ordering` and `Atomic*`)

KS-Lang provides `AtomicI64`, `AtomicU64`, `AtomicUsize`, `AtomicBool`, and `AtomicPtr[T]` with explicit C++/LLVM memory orderings (`Ordering.Relaxed`, `Ordering.Acquire`, `Ordering.Release`, `Ordering.AcqRel`, `Ordering.SeqCst`). Atomics are stored inline (zero heap allocation) and are non-`Copy`.

```ks
fn main() {
    let a = AtomicU64.new(10u64)
    assert(a.fetch_add(5u64, Ordering.SeqCst) == 10u64)
    assert(a.fetch_sub(3u64, Ordering.SeqCst) == 15u64)
    assert(a.load(Ordering.Acquire) == 12u64)

    match a.compare_exchange(12u64, 42u64, Ordering.SeqCst, Ordering.Relaxed) {
        Ok(prev) => assert(prev == 12u64),
        Err(_) => assert(false),
    }
    assert(a.load(Ordering.SeqCst) == 42u64)
}
```

## Condition Variables (`Condvar`)

`Condvar` is a cache-line-aligned (`@align(64)`) sequence-counter futex condition variable (`WaitOnAddress`/`WakeByAddress*` on Windows, `SYS_futex` on Linux). Call `cv.wait[T](&guard)` inside a predicate `while` loop to atomically release `guard`, sleep until notified, and re-acquire `guard`. Wake one waiter with `cv.notify_one()` or all waiters with `cv.notify_all()`.

```ks
fn main() {
    let mu = Mutex[bool].new(false)
    let cv = Condvar.new()

    thread_scope(fn(s: ThreadScope) {
        s.spawn(fn() {
            var g = mu.lock()
            while !g.get() {
                cv.wait[bool](&g)
            }
            assert(g.get())
        })
        s.spawn(fn() {
            var g = mu.lock()
            g.set(true)
            cv.notify_one()
        })
    })
}
```

## MPMC Channels (`channel`, `Sender[T]`, `Receiver[T]`)

`channel[T](cap: usize)` returns a `(Sender[T], Receiver[T])` pair backed by a ring buffer, `Mutex`, and two `Condvar`s. Pass `0usize` for an unbounded channel or a positive capacity for a bounded channel with backpressure. Both `Sender[T]` and `Receiver[T]` can be cloned for multi-producer, multi-consumer communication (`Sendable + Sync` iff `T: Sendable`). Dropping the last active `Sender` (or calling `tx.close()`) closes the channel and wakes waiting receivers; `rx.recv()` returns `Err(RecvError.Disconnected)` once drained, and `rx.try_recv()` returns `Err(TryRecvError.Empty)` or `Err(TryRecvError.Disconnected)` without blocking.

```ks
fn main() {
    let (tx, rx) = channel[i64](4usize)
    let total = AtomicI64.new(0)

    thread_scope(fn(s: ThreadScope) {
        let tx1 = tx.clone()
        s.spawn(fn[move tx1]() {
            var i: i64 = 1
            while i <= 20 {
                match tx1.send(i) {
                    Ok(_) => {}
                    Err(_) => assert(false),
                }
                i += 1
            }
            var closer = tx1.clone()
            closer.close()
        })
        s.spawn(fn() {
            loop {
                match rx.recv() {
                    Ok(v) => {
                        let _ = total.fetch_add(v, Ordering.Relaxed)
                    }
                    Err(_) => break,
                }
            }
        })
    })

    assert(total.load(Ordering.Acquire) == 210)
}
```

## Writing Your Own Lock: `UnsafeCell` and `unsafe impl`

A type is `Sendable` or `Sync` if all its fields are. Raw pointers are neither, and `UnsafeCell[T]`, the only type whose contents may change behind a shared reference, is never `Sync`. A type that synchronizes the access itself says so with `unsafe impl`. The compiler checks the bounds (`T: Sendable` here) at each use, but not the claim itself.

```ks
type SpinLock[T] {
    held: AtomicBool,
    data: UnsafeCell[T],
}

unsafe impl[T: Sendable] Sync for SpinLock[T] {}

impl[T] SpinLock[T] {
    fn new(move val: T) -> SpinLock[T] {
        SpinLock[T](held: AtomicBool.new(false), data: UnsafeCell[T].new(move val))
    }

    fn update(self, f: fn(T) -> T) {
        while self.held.swap(true, Ordering.Acquire) {}
        unsafe {
            let p = self.data.get()
            p.write(f(p.read()))
        }
        self.held.store(false, Ordering.Release)
    }
}

fn main() {
    let l = SpinLock[i64].new(0)
    thread_scope(fn(s: ThreadScope) {
        for _ in 0..4 {
            s.spawn(fn() {
                for _ in 0..1000 { l.update(fn(x) => x + 1) }
            })
        }
    })
    l.update(fn(x) {
        assert(x == 4000)
        x
    })
}
```
