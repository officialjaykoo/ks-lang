// What a function does to its parameters, for its callers.
use std.io.EventedIo
use std.time.Duration
use std.sync.AtomicI64
use std.sync.Ordering
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n < 0 { put(45) }
    let m = if n < 0 { -n } else { n }
    if m >= 10 { show(m / 10) }
    put((48 + m % 10).wrapping_to_i32())
}
fn line() { put(10) }

fn nap(io: Io, n: u64) -> i64 { match io.sleep(Duration.from_millis(n)) { Ok(_) => 1, Err(_) => 0 } }
fn long(io: Io, n: u64) -> i64 { nap(io, n) + nap(io, n) }
fn group[I: Io + Sync](io: I, out: AtomicI64) {
    task_group g { for i in 1..4 { g.start(fn [move i]() { let _ = out.fetch_add(long(io, 1) * i, Ordering.SeqCst) }) } }
}
fn outer[I: Io + Sync](io: I, out: AtomicI64) { group(io, out) }
fn quiet(out: AtomicI64) { task_group g { for _ in 0..3 { g.start(fn() { let _ = out.fetch_add(100, Ordering.SeqCst) }) } } }
fn main() {
    let io = EventedIo.new()
    let out = AtomicI64.new(0)
    outer(io, out)
    quiet(out)
    show(out.load(Ordering.SeqCst))
    line()
}
