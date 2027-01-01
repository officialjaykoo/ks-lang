use std.sync.Ordering
use std.time.Duration
use std.io.EventedIo
use std.sync.Arc
use std.sync.AtomicI64
// Tasks that clone and drop an `Arc`, with a wait now and then.
// Usage: arc shared <clones>  64 tasks, all with the same Arc
//        arc own <clones>     64 tasks, each with an Arc of its own
fn run[I: Io + Sync](io: I, is_shared: bool, clones: i64) -> i64 {
    let sum = AtomicI64.new(0)
    let one = Arc.new(1)
    task_group g {
        for i in 0..64 {
            let mine = if is_shared { one.clone() } else { Arc.new(1) }
            g.start(fn [move mine]() {
                var n = 0
                for _ in 0..clones / 64 / 1000 {
                    for _ in 0..1000 {
                        let other = mine.clone()
                        n += other.get()
                    }
                    let _ = io.sleep(Duration.from_nanos(0u64))
                }
                let _ = sum.fetch_add(n, Ordering.Relaxed)
            })
        }
    }
    sum.load(Ordering.Relaxed)
}

fn main() {
    let io = EventedIo.new()
    let args = io.args()
    let sum = run(io, args[checked 1].as_str() == "shared", args[checked 2].try_parse_i64().unwrap())
    io.println(f"{sum}")
}
