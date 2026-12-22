// Idiomatic safe Rust channel benchmark (std only): one `mpsc::sync_channel` with 1024 slots.
// `mpsc` has a single receiver, so the consumers share it behind a `Mutex`.
// `threads / 2` producers send u64s, `threads / 2` consumers sum them. With 1 thread, that thread
// fills the channel and drains it, over and over.
// Usage: channel-rust-safe <messages> <threads>

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::Mutex;

const SLOTS: u64 = 1024;

fn main() {
    let mut args = std::env::args().skip(1);
    let messages: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(200_000);
    let threads: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    assert!(messages > 0 && threads > 0);

    let (tx, rx) = sync_channel::<u64>(SLOTS as usize);
    let total = AtomicU64::new(0);

    if threads == 1 {
        let mut sum = 0u64;
        let mut sent = 0u64;
        while sent < messages {
            let batch = SLOTS.min(messages - sent);
            for i in 0..batch {
                tx.send(sent + i).unwrap();
            }
            for _ in 0..batch {
                sum += rx.recv().unwrap();
            }
            sent += batch;
        }
        total.store(sum, Ordering::Relaxed);
    } else {
        let pairs = threads / 2;
        let each = messages / pairs;
        let rx = Mutex::new(rx);
        std::thread::scope(|s| {
            for _ in 0..pairs {
                s.spawn(|| {
                    for i in 0..each {
                        tx.send(i).unwrap();
                    }
                });
                s.spawn(|| {
                    let mut sum = 0u64;
                    for _ in 0..each {
                        sum += rx.lock().unwrap().recv().unwrap();
                    }
                    total.fetch_add(sum, Ordering::Relaxed);
                });
            }
        });
    }
    println!("{}", total.load(Ordering::SeqCst));
}
