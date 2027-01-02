# Atomics

Counters and flags shared by threads without a lock.

There are `AtomicI64`, `AtomicU64`, `AtomicUsize`, `AtomicBool` and `AtomicPtr[T]`. The memory orders are those of C++ and Rust. All methods: [`AtomicI64`](std/threads.md).

```pado
use std.sync.AtomicU64
use std.sync.Ordering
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

<!-- also: atomic, Relaxed, Acquire, Release, SeqCst -->
