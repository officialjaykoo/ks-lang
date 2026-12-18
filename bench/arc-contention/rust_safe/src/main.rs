// Problem 14: Arc clone/drop contention across threads (Rust-safe, zero unsafe).
// Usage: arc-contention <total_ops> <num_threads>

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::thread;

struct Payload {
    data: [i64; 16],
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let total_ops: i64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1_000_000);
    let num_threads: i64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    assert!(total_ops > 0 && num_threads > 0);

    let mut data = [0i64; 16];
    for i in 0..16 {
        data[i] = ((i as i64) + 1) * 7;
    }
    let shared = Arc::new(Payload { data });
    let total_sum = AtomicI64::new(0);

    thread::scope(|s| {
        for t in 0..num_threads {
            let start = (t * total_ops) / num_threads;
            let end = ((t + 1) * total_ops) / num_threads;
            let shared_ref = &shared;
            let sum_ref = &total_sum;
            s.spawn(move || {
                let mut local_sum: i64 = 0;
                for op in start..end {
                    let c = Arc::clone(shared_ref);
                    let idx = (op & 15) as usize;
                    local_sum = local_sum.wrapping_add(c.data[idx]);
                    drop(c);
                }
                sum_ref.fetch_add(local_sum, Ordering::Relaxed);
            });
        }
    });

    println!("{} {}", total_sum.load(Ordering::SeqCst), Arc::strong_count(&shared));
}
