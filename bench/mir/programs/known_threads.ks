// What a function does to its parameters, for its callers.
use std.thread.thread_scope
use std.thread.ThreadScope
use std.thread.thread_spawn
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
fn list(xs: Slice[i64]) -> List[i64] {
    var ys = List[i64].new()
    for x in xs { ys.push(x) }
    ys
}
fn all(xs: List[i64]) {
    for x in xs { show(x)
        put(32) }
    line()
}

fn work(n: i64, out: AtomicI64) { if n > 0 { thread_scope(fn(s: ThreadScope) { s.spawn(fn() { more(n - 1, out) }) }) }
    let _ = out.fetch_add(1, Ordering.SeqCst) }
fn more(n: i64, out: AtomicI64) { work(n, out) }
fn main() {
    let out = AtomicI64.new(0)
    work(4, out)
    show(out.load(Ordering.SeqCst))
    let h = thread_spawn(fn() -> List[i64] { list([1, 2, 3][..]) })
    all(h.join())
    line()
}
