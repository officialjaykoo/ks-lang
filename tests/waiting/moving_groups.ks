use std.sync.Ordering
use std.time.Duration
use std.io.EventedIo
use std.sync.AtomicI64
// The body of a group waits between the starts of tasks that never wait, so the function goes on in
// another worker before the group ends.
fn one(io: Io, sum: AtomicI64, id: i64) {
    for round in 0..20 {
        task_group g {
            for i in 0..8 {
                g.start(fn() { let _ = sum.fetch_add(1, Ordering.Relaxed) })
                if i % 3 == id % 3 { let _ = io.sleep(Duration.from_micros(1u64)) }
            }
            let last = g.start(fn[move id]() { id })
            assert(last.wait(io) == id)
        }
    }
}
fn all[I: Io + Sync](io: I) {
    let sum = AtomicI64.new(0)
    task_group g {
        for id in 0..50 { g.start(fn[move id]() { one(io, sum, id) }) }
    }
    io.println(f"{sum.load(Ordering.Relaxed)}")
}
fn main() { all(EventedIo.new()) }
