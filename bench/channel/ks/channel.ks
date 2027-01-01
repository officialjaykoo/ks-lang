use std.sync.Ordering
use std.thread.ThreadScope
use std.sync.AtomicU64
use std.sync.channel
use std.thread.thread_scope
// Channel benchmark in KS-Lang: one bounded channel (1024 slots) shared by all threads.
// Same workload as Rust-safe: `threads / 2` producers send u64s, `threads / 2` consumers sum
// them. With 1 thread, that thread fills the channel and drains it, over and over.
// Usage: channel <messages> <threads>

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let messages = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(200000) } else { 200000 }
    let threads = if args.len() > 2usize { args[2usize].try_parse_i64().unwrap_or(1) } else { 1 }
    assert(messages > 0 && threads > 0)

    let slots: i64 = 1024
    let (tx, rx) = channel[u64](slots.wrapping_to_usize())
    let total = AtomicU64.new(0u64)

    if threads == 1 {
        var sum = 0u64
        var sent: i64 = 0
        while sent < messages {
            let batch = if messages - sent < slots { messages - sent } else { slots }
            for i in 0..batch {
                assert(tx.send((sent + i).wrapping_to_u64()).is_ok())
            }
            for _ in 0..batch {
                sum += rx.recv().unwrap()
            }
            sent += batch
        }
        total.store(sum, Ordering.Relaxed)
    } else {
        let pairs = threads / 2
        let each = messages / checked pairs
        thread_scope(fn(s: ThreadScope) {
            for _ in 0..pairs {
                s.spawn(fn [move each]() {
                    for i in 0..each {
                        assert(tx.send(i.wrapping_to_u64()).is_ok())
                    }
                })
                s.spawn(fn [move each]() {
                    var sum = 0u64
                    for _ in 0..each {
                        sum += rx.recv().unwrap()
                    }
                    let _ = total.fetch_add(sum, Ordering.Relaxed)
                })
            }
        })
    }
    io.println(f"{total.load(Ordering.SeqCst)}".to_string().as_str())
}
