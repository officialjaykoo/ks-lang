# Locks

`Mutex` and `RwLock`: change a value from several threads.

`lock()` gives a guard, which unlocks at the end of its block. `g.value()` and `g.value_mut()` are the value in place: `g.value_mut().push(x)`, `let n = g.value().len()`. An `RwLock` lets several threads read at once. All methods: [`Mutex`](std/threads.md), [`RwLock`](std/threads.md).

```pado
use std.sync.Mutex
use std.sync.RwLock
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    let mu = Mutex.new(0i64)
    let rw = RwLock.new(100i64)

    thread_scope(fn(s: ThreadScope) {
        var i: i64 = 0
        while i < 4 {
            s.spawn(fn() {
                let rg = rw.read()
                let base = rg.value()
                var g = mu.lock()
                g.value_mut() += base
            })
            i += 1
        }
    })

    assert(mu.into_inner() == 400)
    assert(rw.into_inner() == 100)
}
```

<!-- also: lock, mutex, rwlock, guard, synchronized -->
