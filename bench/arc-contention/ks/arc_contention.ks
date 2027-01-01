use std.sync.Ordering
use std.thread.ThreadScope
use std.sync.Arc
use std.sync.AtomicI64
use std.thread.thread_scope
// Problem 14: Arc clone/drop contention across threads (KS-Lang, zero unsafe).
// Usage: arc-contention <total_ops> <num_threads>

type Payload {
    data: Array[i64, 16],
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let total_ops = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(1000000) } else { 1000000 }
    let num_threads = if args.len() > 2usize { args[2usize].try_parse_i64().unwrap_or(1) } else { 1 }
    assert(total_ops > 0 && num_threads > 0)

    let shared = Arc.new(Payload(data: [7, 14, 21, 28, 35, 42, 49, 56, 63, 70, 77, 84, 91, 98, 105, 112]))
    let total_sum = AtomicI64.new(0)

    thread_scope(fn(s: ThreadScope) {
        for t in 0..num_threads {
            let start = (t * total_ops) / checked num_threads
            let end = ((t + 1) * total_ops) / checked num_threads
            s.spawn(fn [move start, move end]() {
                var local_sum: i64 = 0
                for op in start..end {
                    let c = shared.clone()
                    let idx = (op.wrapping_to_u64().bit_and(15u64)).to_usize()
                    let v = c.with_ref(fn(p) -> i64 { p.data[idx] })
                    local_sum += v
                }
                let _ = total_sum.fetch_add(local_sum, Ordering.Relaxed)
            })
        }
    })

    let sum_out = total_sum.load(Ordering.SeqCst)
    let sc = shared.strong_count()
    io.println(f"{sum_out} {sc}".to_string().as_str())
}
