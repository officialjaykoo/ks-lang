// A task cancels the group that it is in, and one below it the group around its own.

use std.io.EventedIo
use std.time.Duration

fn long(io: Io) -> bool { io.sleep(Duration.from_secs(100u64)).is_err() }

// The first one that is done stops the others.
fn first[I: Io + Sync](io: I) -> (i64, bool, bool) {
    task_group g {
        let a = g.start(fn() -> i64 {
            if io.sleep(Duration.from_millis(2u64)).is_err() { return 0 }
            g.cancel_all()
            // It is a task of the group too.
            if long(io) { 7 } else { 0 }
        })
        let b = g.start(fn() => long(io))
        let c = g.start(fn() => long(io))
        (a.wait(io), b.wait(io), c.wait(io))
    }
}

fn from_below[I: Io + Sync](io: I) -> bool {
    task_group g {
        let a = g.start(fn() => long(io))
        g.start(fn() {
            task_group inner {
                for i in 0..4 { inner.start(fn() { if i == 2 { g.cancel_all() } else { let _ = long(io) } }) }
            }
        })
        a.wait(io)
    }
}

fn main() {
    let io = EventedIo.new()
    let (a, b, c) = first(io)
    io.println(f"{a} {b} {c} {from_below(io)}")
}
