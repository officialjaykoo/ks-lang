use std.sync.Ordering
use std.sync.AtomicI64
use std.sync.AtomicU64
// Groups of tasks that do not wait, in each other, with results that are waited for out of order or dropped,
// and with loops in them.
fn fib[I: Io + Sync](io: I, n: i64) -> i64 {
    if n < 2 { return n }
    task_group g {
        let a = g.start(fn() { fib(io, n - 1) })
        let b = fib(io, n - 2)
        a.wait(io) + b
    }
}
fn many[I: Io + Sync](io: I, depth: i64, wide: i64) -> i64 {
    if depth == 0 { return 1 }
    let total = AtomicI64.new(0)
    task_group g {
        for i in 0..wide {
            g.start(fn() { let _ = total.fetch_add(many(io, depth - 1, wide), Ordering.Relaxed) })
        }
        // Dropped results, and one that is waited for behind others.
        let first = g.start(fn() { f"{many(io, depth - 1, 1)}".to_string() })
        let second = g.start(fn() { many(io, depth - 1, 2) })
        let _third = g.start(fn() { "x".to_string() })
        let _ = total.fetch_add(second.wait(io), Ordering.Relaxed)
        let _ = total.fetch_add(first.wait(io).try_parse_i64().unwrap(), Ordering.Relaxed)
    }
    total.load(Ordering.Relaxed)
}
fn loops(n: usize) -> u64 {
    let total = AtomicU64.new(0u64)
    task_group g {
        for k in 0..n {
            g.start(fn() {
                var xs = List[u64].filled(3000usize, 1u64)
                par for i in 0..xs.len() { xs[i] = i.to_u64() + k.to_u64() }
                var h = 0u64
                for x in xs { h += x }
                let _ = total.fetch_add(h, Ordering.Relaxed)
            })
        }
    }
    total.load(Ordering.Relaxed)
}
fn main() {
    let io = BlockingIo.new()
    for _ in 0..5 {
        io.println(f"{fib(io, 18)} {many(io, 4, 5)} {loops(40)}")
    }
}
