use std.sync.Ordering
use std.io.EventedIo
use std.sync.AtomicI64
use std.sync.Condvar
use std.sync.Mutex
use std.sync.channel
use std.thread.JoinHandle
use std.thread.thread_spawn
fn end[T](move x: T) {}
type Ticket { id: i64, name: String }
fn sums[I: Io + Sync](io: I, cap: usize, senders: i64, receivers: i64, each: i64) -> i64 {
    let total = AtomicI64.new(0)
    let count = AtomicI64.new(0)
    let (tx, rx) = channel[Ticket](cap)
    task_group g {
        for s in 0..senders {
            let tx = tx.clone()
            g.start(fn[move s, move tx]() {
                for i in 0..each {
                    let sent = tx.send_on(io, move Ticket(id: s * each + i, name: f"n{i}".to_string()))
                    assert(sent.is_ok())
                }
            })
        }
        end(move tx)
        for r in 0..receivers {
            let rx = rx.clone()
            g.start(fn[move rx]() {
                var mine = 0
                loop {
                    match rx.recv_on(io) {
                        Ok(t) => { mine += t.id }
                        Err(_) => break
                    }
                    let _ = count.fetch_add(1, Ordering.Relaxed)
                }
                let _ = total.fetch_add(mine, Ordering.Relaxed)
            })
        }
    }
    let n = senders * each
    assert(count.load(Ordering.Relaxed) == n)
    assert(total.load(Ordering.Relaxed) == n * (n - 1) / 2)
    n
}
fn meet[I: Io + Sync](io: I) -> i64 {
    let turn = Mutex[i64].new(0)
    let cv = Condvar.new()
    task_group g {
        for me in 0..5 {
            g.start(fn[move me]() {
                for round in 0..40 {
                    var guard = turn.lock()
                    while guard.value() % 5 != me { let _ = cv.wait_on(io, &guard) }
                    guard.value_mut() += 1
                    cv.notify_all()
                }
            })
        }
    }
    turn.into_inner()
}
fn joins[I: Io + Sync](io: I) -> i64 {
    var sum = 0
    var hs = List[JoinHandle[i64]].new()
    for i in 0..20 { hs.push(thread_spawn(fn[move i]() { i * 3 })) }
    for h in hs.into_iter() { sum += h.join_on(io) }
    sum
}
fn mixed[I: Io + Sync](io: I) -> i64 {
    let (tx, rx) = channel[i64](3usize)
    let h = thread_spawn(fn[move tx]() { for i in 0..2000 { let _ = tx.send(i) } })
    let back = channel[i64](0usize)
    let (btx, brx) = back
    let t = thread_spawn(fn[move brx]() {
        var s = 0
        loop { match brx.recv() { Ok(v) => { s += v }, Err(_) => break } }
        s
    })
    task_group g {
        for _ in 0..4 {
            let rx = rx.clone()
            let btx = btx.clone()
            g.start(fn[move rx, move btx]() {
                loop { match rx.recv_on(io) { Ok(v) => { let _ = btx.send_on(io, v) }, Err(_) => break } }
            })
        }
    }
    end(move btx)
    h.join_on(io)
    t.join_on(io)
}
fn all[I: Io + Sync](io: I) {
    let caps = [1usize, 2, 7, 64, 0]
    let sides = [(1, 1), (4, 1), (1, 4), (5, 5)]
    for cap in caps[..] {
        for (s, r) in sides[..] {
            io.println(f"{cap} {s} {r} {sums(io, cap, s, r, 150)}")
        }
    }
    io.println(f"{meet(io)} {joins(io)} {mixed(io)}")
}
fn main() { all(EventedIo.new()) }
