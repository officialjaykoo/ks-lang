# Threads

`thread_spawn`, `thread_scope`, and what may be shared.

For loops over data, `par for` is simpler and starts no threads of its own: [par-for](par-for.md).

`thread_spawn` starts a thread with a closure that owns all it captures. That and its result must be `Sendable` (E0033): pointers, views and lock guards are not. `join()` waits for the result; dropping the handle waits too.

```ks
use std.thread.thread_spawn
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

Threads of a `thread_scope` end before it returns, so they can read the variables around them. They cannot change them (E0033): share an atomic or a lock, see [atomics](atomics.md) and [locks](locks.md).

```ks
use std.sync.AtomicI64
use std.sync.Ordering
use std.thread.ThreadScope
use std.thread.thread_scope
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

<!-- also: thread, spawn, concurrency, race -->
