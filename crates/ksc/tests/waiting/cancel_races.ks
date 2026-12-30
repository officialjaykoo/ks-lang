// A cancel that meets the end of the wait: a wait has either its result or `Canceled`, and nothing is lost.
use std.io.EventedIo
use std.sync.AtomicI64
use std.sync.Ordering
use std.sync.Receiver
use std.sync.Sender
use std.sync.channel
use std.task.Task
use std.time.Duration

type Ticket { id: i64, name: String }

// Values that were sent are received or still there. `sent` and `got` are sums.
fn channels[I: Io + Sync](io: I, cap: usize, rounds: i64) {
    let (tx, rx) = channel[Ticket](cap)
    let sent = AtomicI64.new(0)
    let got = AtomicI64.new(0)
    var n = 0
    for round in 0..rounds {
        task_group g {
            let a = g.start(fn() => receive(io, rx, got))
            let b = g.start(fn() => receive(io, rx, got))
            let c = g.start(fn() => send(io, tx, sent, round, 3))
            let d = g.start(fn() => send(io, tx, sent, round, 6))
            if round % 3 == 0 { let _ = io.sleep(Duration.from_micros(50u64)) }
            a.cancel()
            c.cancel()
            // The others go on: a wake that went to a canceled wait goes to one of them.
            if round % 2 == 0 {
                n += d.wait(io)
                b.cancel()
            }
            g.cancel_all()
        }
        loop {
            match rx.try_recv() {
                Ok(t) => { let _ = got.fetch_add(t.id, Ordering.Relaxed) }
                Err(_) => break
            }
        }
        assert(sent.load(Ordering.Relaxed) == got.load(Ordering.Relaxed))
    }
    assert(n == rounds / 2 * 6)
}

fn receive(io: Io, rx: Receiver[Ticket], got: AtomicI64) -> i64 {
    var n = 0
    loop {
        match rx.recv_on(io) {
            Ok(t) => {
                assert(t.name.byte_len() > 20)
                let _ = got.fetch_add(t.id, Ordering.Relaxed)
                n += 1
            }
            Err(_) => return n
        }
    }
}

fn send(io: Io, tx: Sender[Ticket], sent: AtomicI64, round: i64, n: i64) -> i64 {
    for i in 1..n + 1 {
        match tx.send_on(io, Ticket(id: round * 10 + i, name: f"the ticket with the number {i}".to_string())) {
            Ok(_) => { let _ = sent.fetch_add(round * 10 + i, Ordering.Relaxed) }
            Err(_) => return i - 1
        }
    }
    n
}

// A timer that ends while its task is canceled, and one that cancels another.
fn sleeps[I: Io + Sync](io: I, rounds: i64) {
    let ends = AtomicI64.new(0)
    for round in 0..rounds {
        task_group g {
            var tasks = List[Task[bool]].new()
            for i in 0..8 {
                let t = g.start(fn[move i]() -> bool {
                    let slept = io.sleep(Duration.from_micros((i * 40).wrapping_to_u64()))
                    let _ = ends.fetch_add(1, Ordering.Relaxed)
                    slept.is_ok()
                })
                tasks.push(move t)
            }
            if round % 2 == 0 { g.cancel_all() }
            for t in tasks { t.cancel() }
        }
    }
    assert(ends.load(Ordering.Relaxed) == rounds * 8)
}

// Tasks end, start and open groups while their group is canceled from two sides.
fn tree[I: Io + Sync](io: I, depth: i64, leaves: AtomicI64) {
    if depth == 0 {
        let _ = io.sleep(Duration.from_micros(20u64))
        let _ = leaves.fetch_add(1, Ordering.Relaxed)
        return
    }
    task_group g {
        for i in 0..3 { g.start(fn() { let _ = grow(io, depth - 1, leaves) }) }
    }
}

fn grow[I: Io + Sync](io: I, depth: i64, leaves: AtomicI64) -> bool {
    tree(io, depth, leaves)
    true
}

fn trees[I: Io + Sync](io: I, rounds: i64) {
    let leaves = AtomicI64.new(0)
    for round in 0..rounds {
        task_group g {
            let a = g.start(fn() => grow(io, 4, leaves))
            let b = g.start(fn() => grow(io, 4, leaves))
            a.cancel()
            if round % 2 == 0 { let _ = io.sleep(Duration.from_micros(30u64)) }
            b.cancel()
            g.cancel_all()
            assert(b.wait(io) && a.wait(io))
        }
    }
    assert(leaves.load(Ordering.Relaxed) == rounds * 162)
}

fn test[I: Io + Sync](io: I) {
    channels(io, 1, 60)
    channels(io, 3, 60)
    channels(io, 0, 60)
    sleeps(io, 60)
    trees(io, 12)
    io.println("ok")
}

fn main() { test(EventedIo.new()) }
