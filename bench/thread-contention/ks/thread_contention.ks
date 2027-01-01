use std.sync.Ordering
use std.thread.ThreadScope
use std.sync.AtomicI64
use std.sync.Mutex
use std.thread.thread_scope
// Thread contention benchmark in KS-Lang (Stage 2: thread_scope, AtomicI64, Mutex[Map]).
// Same workload as Rust-safe: multiple scoped threads updating one shared AtomicI64
// counter and one shared Mutex[Map[i64, i64]].
// Usage: thread-contention <total_ops> <num_threads>

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let total_ops = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(200000) } else { 200000 }
    let num_threads = if args.len() > 2usize { args[2usize].try_parse_i64().unwrap_or(1) } else { 1 }
    assert(total_ops > 0 && num_threads > 0)

    let num_keys: i64 = 1024
    let atomics_per_op: i64 = 16

    let counter = AtomicI64.new(0)
    let map_mu = Mutex.new(Map[i64, i64].with_capacity(num_keys.wrapping_to_usize()))

    thread_scope(fn(s: ThreadScope) {
        for t in 0..num_threads {
            let start = (t * total_ops) / checked num_threads
            let end = ((t + 1) * total_ops) / checked num_threads
            s.spawn(fn [move start, move end]() {
                for op in start..end {
                    for _ in 0..atomics_per_op {
                        let _ = counter.fetch_add(1, Ordering.Relaxed)
                    }
                    let key = op % checked num_keys
                    var g = map_mu.lock()
                    g.value_mut().update(key, 0, fn(v) => v + 1)
                }
            })
        }
    })

    let total_atomic = counter.load(Ordering.SeqCst)
    let map = map_mu.into_inner()
    var map_sum: i64 = 0
    var weighted: i64 = 0
    for k in 0..num_keys {
        match map.get(k) {
            Some(v) => {
                map_sum += v
                weighted += k * v
            }
            None => {}
        }
    }
    io.println(f"{total_atomic} {map_sum} {weighted}".to_string().as_str())
}
