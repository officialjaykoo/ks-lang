# Waiting for a condition

`Condvar`: sleep until another thread changes something.

Call `wait` in a `while` that tests the condition.

```pado
use std.sync.Condvar
use std.sync.Mutex
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    let mu = Mutex[bool].new(false)
    let cv = Condvar.new()

    thread_scope(fn(s: ThreadScope) {
        s.spawn(fn() {
            var g = mu.lock()
            while !g.value() {
                cv.wait[bool](&g)
            }
            assert(g.value())
        })
        s.spawn(fn() {
            var g = mu.lock()
            g.value_mut() = true
            cv.notify_one()
        })
    })
}
```

<!-- also: condition, wait, notify -->
