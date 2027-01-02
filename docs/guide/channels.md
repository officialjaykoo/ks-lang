# Channels

Send values from thread to thread.

`channel[T](cap)` gives a sender and a receiver; both can be cloned. With a capacity, `send` waits while it is full. The channel closes when the last sender is dropped or one calls `close()`. After that, `recv` returns what is left and then an `Err`. Use `recv_on(io)` to wait without blocking a worker thread on `EventedIo`, or `recv_within(io, limit)` to stop waiting after a `Duration` (`RecvTimeoutError.TimedOut`).

```pado
use std.sync.AtomicI64
use std.sync.Ordering
use std.sync.channel
use std.thread.ThreadScope
use std.thread.thread_scope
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
                        total.fetch_add(v, Ordering.Relaxed)
                    }
                    Err(_) => break,
                }
            }
        })
    })

    assert(total.load(Ordering.Acquire) == 210)
}
```

<!-- also: queue, mpmc, mpsc, producer, consumer -->
