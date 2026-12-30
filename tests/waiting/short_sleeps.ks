use std.sync.Ordering
use std.time.Duration
use std.io.EventedIo
use std.sync.AtomicI64
// Tasks with short sleeps of all lengths, among others that keep the workers busy.
fn work(n: i64) -> i64 {
    var x = n
    for i in 0..3000 { x = x ^ (x << 13u32) ^ (x.wrapping_mul(i)) }
    x & 1
}

fn sleeps[I: Io + Sync](io: I, n: i64) -> (i64, i64) {
    let ended = AtomicI64.new(0)
    let early = AtomicI64.new(0)
    task_group g {
        for i in 0..n {
            g.start(fn[move i]() {
                for r in 0..8 {
                    let want = Duration.from_micros(((i * 37 + r * 211) % 2500).wrapping_to_u64())
                    let begin = io.now()
                    let _ = io.sleep(want)
                    if io.now().since(begin) < want { let _ = early.fetch_add(1, Ordering.Relaxed) }
                    if (i + r) % 5 == 0 { let _ = early.fetch_add(work(i) & 2, Ordering.Relaxed) }
                }
                let _ = ended.fetch_add(1, Ordering.Relaxed)
            })
        }
    }
    (ended.load(Ordering.Relaxed), early.load(Ordering.Relaxed))
}

fn main() {
    let io = EventedIo.new()
    for n in [1, 3, 40, 400][..] {
        let (ended, early) = sleeps(io, n)
        io.println(f"{ended} {early}")
    }
}
