use std.sync.Ordering
use std.time.Duration
use std.io.EventedIo
use std.sync.AtomicI64
fn fib[I: Io + Sync](io: I, n: i64, out: AtomicI64) {
    if n < 2 {
        let _ = io.sleep(Duration.from_nanos(1u64))
        let _ = out.fetch_add(n, Ordering.Relaxed)
        return
    }
    task_group g {
        g.start(fn[move n]() { fib(io, n - 1, out) })
        g.start(fn[move n]() { fib(io, n - 2, out) })
    }
}
fn main() {
    let io = EventedIo.new()
    let out = AtomicI64.new(0)
    fib(io, 20, out)
    io.println(f"{out.load(Ordering.Relaxed)}")
    let xs = [1, 2, 3, 4]
    let total = xs[..].iter().map(fn(x) {
        let _ = io.sleep(Duration.from_millis(1u64))
        x * 2
    }).sum()
    io.println(f"{total}")
}
