use std.io.EventedIo
use std.task.Task
use std.time.Duration
fn label(i: i64) -> String { f"task {i}".to_string() }

fn results(io: Io) {
    let base = List[i64].filled(100usize, 3)
    task_group g {
        let a = g.start(fn() { base[..].iter().sum() })
        let b = g.start(fn() { label(7) })
        let c = g.start(fn() { (1u8, label(8), 2.5) })
        let d = g.start(fn() { [1, 2, 3, 4, 5, 6, 7, 8, 9] })
        let _ = g.start(fn() { label(9) })
        let unwanted = g.start(fn() { label(10) })
        let last = b.wait(io)
        let (x, y, z) = c.wait(io)
        let ds = d.wait(io)
        io.println(f"{a.wait(io)} {last} {x} {y} {z} {ds[8]}")
    }
    var sum = 0
    for round in 0..200 {
        task_group g {
            var ts = List[Task[i64]].new()
            for i in 0..20 { ts.push(g.start(fn[move i]() { i * i })) }
            for t in ts.into_iter() { sum += t.wait(io) }
        }
    }
    io.println(f"{sum}")
}

fn fib[I: Io + Sync](io: I, n: i64) -> i64 {
    if n < 2 { return n }
    var r = 0
    task_group g {
        let a = g.start(fn() { fib(io, n - 1) })
        r = fib(io, n - 2) + a.wait(io)
    }
    r
}

fn slow[I: Io + Sync](io: I) -> i64 {
    task_group g {
        let a = g.start(fn() { let _ = io.sleep(Duration.from_millis(20u64))
            5
        })
        let done = a.is_done()
        assert(!done)
        a.wait(io)
    }
}

fn main() {
    let l = alloc_count() - dealloc_count()
    results(BlockingIo.new())
    results(EventedIo.new())
    BlockingIo.new().println(f"{fib(BlockingIo.new(), 24)} {slow(BlockingIo.new())} {slow(EventedIo.new())}")
    BlockingIo.new().println(f"{alloc_count() - dealloc_count() - l}")
}
