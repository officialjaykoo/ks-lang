// Idiomatic safe Rust thread contention benchmark (no unsafe, no intrinsics).
// Multiple scoped threads updating one shared AtomicI64 counter and one shared
// Mutex<HashMap<i64, i64>>.
// Usage: thread-contention-rust-safe <total_ops> <num_threads>

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

const NUM_KEYS: i64 = 1024;
const ATOMICS_PER_OP: i64 = 16;

fn main() {
    let mut args = std::env::args().skip(1);
    let total_ops: i64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(200_000);
    let num_threads: i64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    assert!(total_ops > 0 && num_threads > 0);

    let counter = AtomicI64::new(0);
    let map_mu: Mutex<HashMap<i64, i64>> = Mutex::new(HashMap::with_capacity(NUM_KEYS as usize));

    std::thread::scope(|s| {
        for t in 0..num_threads {
            let start = (t * total_ops) / num_threads;
            let end = ((t + 1) * total_ops) / num_threads;
            let counter_ref = &counter;
            let map_ref = &map_mu;
            s.spawn(move || {
                for op in start..end {
                    for _ in 0..ATOMICS_PER_OP {
                        counter_ref.fetch_add(1, Ordering::Relaxed);
                    }
                    let key = op % NUM_KEYS;
                    let mut g = map_ref.lock().unwrap();
                    *g.entry(key).or_insert(0) += 1;
                }
            });
        }
    });

    let total_atomic = counter.load(Ordering::SeqCst);
    let map = map_mu.into_inner().unwrap();
    let mut map_sum: i64 = 0;
    let mut weighted: i64 = 0;
    for k in 0..NUM_KEYS {
        if let Some(&v) = map.get(&k) {
            map_sum += v;
            weighted += k * v;
        }
    }
    println!("{} {} {}", total_atomic, map_sum, weighted);
}
