// Every wait here would last for ever, or longer than the test may, if canceling did not end it.
use std.io.EventedIo
use std.sync.AtomicI64
use std.sync.Condvar
use std.sync.Mutex
use std.sync.Ordering
use std.sync.RecvError
use std.sync.SendError
use std.sync.channel
use std.time.Duration

fn naps(io: Io) -> bool {
    match io.sleep(Duration.from_secs(1000u64)) {
        Err(IoError.Canceled) => true,
        _ => false,
    }
}

fn waits[I: Io + Sync](io: I) -> i64 {
    let (_tx, rx) = channel[String](4)
    let (_tx0, rx0) = channel[i64](0)
    let (full, _rx1) = channel[String](2)
    let lock = Mutex[i64].new(7)
    let cv = Condvar.new()
    let count = AtomicI64.new(0)
    task_group g {
        for i in 0..3 {
            g.start(fn() {
                if naps(io) { let _ = count.fetch_add(1, Ordering.Relaxed) }
            })
            g.start(fn() {
                match rx.recv_on(io) {
                    Err(RecvError.Canceled) => { let _ = count.fetch_add(10, Ordering.Relaxed) }
                    _ => {}
                }
            })
            g.start(fn() {
                match rx0.recv_on(io) {
                    Err(RecvError.Canceled) => { let _ = count.fetch_add(100, Ordering.Relaxed) }
                    _ => {}
                }
            })
            g.start(fn() {
                loop {
                    match full.send_on(io, "a text on the heap, not in its value".to_string()) {
                        Ok(_) => {}
                        Err(SendError.Canceled) => {
                            let _ = count.fetch_add(1000, Ordering.Relaxed)
                            break
                        }
                        Err(_) => break
                    }
                }
            })
            g.start(fn() {
                var guard = lock.lock()
                loop {
                    match cv.wait_on(io, &guard) {
                        Ok(_) => {}
                        Err(_) => break
                    }
                }
                // The lock is held again.
                guard.value_mut() += 1
                let _ = count.fetch_add(10000, Ordering.Relaxed)
            })
            g.start(fn() {
                while io.check_canceled().is_ok() {
                    let _ = cancel_shield { io.sleep(Duration.from_micros(100u64)) }
                }
                let _ = count.fetch_add(100000, Ordering.Relaxed)
            })
            // A task that waits for tasks cancels them.
            g.start(fn() {
                task_group inner {
                    let a = inner.start(fn() => naps(io))
                    let b = inner.start(fn() => naps(io))
                    if a.wait(io) && b.wait(io) { let _ = count.fetch_add(1000000, Ordering.Relaxed) }
                }
            })
            g.start(fn() {
                task_group inner {
                    for k in 0..3 {
                        inner.start(fn() {
                            task_group most {
                                most.start(fn() { if naps(io) { let _ = count.fetch_add(10000000, Ordering.Relaxed) } })
                            }
                        })
                    }
                }
            })
        }
        let _ = io.sleep(Duration.from_millis(3u64))
        g.cancel_all()
    }
    assert(lock.lock().value() == 10)
    count.load(Ordering.Relaxed)
}

// What was there before the cancel stays there: nothing is taken and lost.
fn keeps[I: Io + Sync](io: I) -> i64 {
    let (tx, rx) = channel[i64](8)
    for i in 1..5 { assert(tx.send_on(io, i).is_ok()) }
    task_group g {
        g.cancel_all()
        let t = g.start(fn() -> i64 {
            match rx.recv_on(io) {
                Err(RecvError.Canceled) => {}
                _ => return -1
            }
            let one = cancel_shield { rx.recv_on(io).unwrap_or(-10) }
            let two = rx.try_recv().unwrap_or(-10)
            let three = rx.try_recv().unwrap_or(-10)
            if !naps(io) { return -2 }
            one * 100 + two * 10 + three
        })
        t.wait(io)
    }
}

fn test[I: Io + Sync](io: I) { io.println(f"{waits(io)} {keeps(io)}") }

fn main() { test(EventedIo.new()) }
