use std.sync.Ordering
use std.time.Duration
use std.io.EventedIo
use std.sync.AtomicU64
// Tasks that compute for a while, sleep, and compute again.
// Usage: mixed <tasks> <rounds>
fn work(seed: u64) -> u64 {
    var x = seed
    for _ in 0..20000 {
        x = x ^ (x << 13u32)
        x = x ^ (x >> 7u32)
        x = x ^ (x << 17u32)
    }
    x
}

fn all[I: Io + Sync](io: I, tasks: i64, rounds: i64) -> u64 {
    let sum = AtomicU64.new(0u64)
    task_group g {
        for i in 0..tasks {
            g.start(fn [move i]() {
                var x = i.wrapping_to_u64() + 1u64
                for _ in 0..rounds {
                    x = work(x)
                    let _ = io.sleep(Duration.from_millis(1u64))
                }
                let _ = sum.fetch_add(x, Ordering.Relaxed)
            })
        }
    }
    sum.load(Ordering.Relaxed)
}

fn main() {
    let io = EventedIo.new()
    let args = io.args()
    let sum = all(io, args[checked 1].try_parse_i64().unwrap(), args[checked 2].try_parse_i64().unwrap())
    io.println(f"{sum}")
}
