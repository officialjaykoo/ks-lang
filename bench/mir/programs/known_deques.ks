// What a function does to its parameters, for its callers.
use std.collections.Deque
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n < 0 { put(45) }
    let m = if n < 0 { -n } else { n }
    if m >= 10 { show(m / 10) }
    put((48 + m % 10).wrapping_to_i32())
}
fn line() { put(10) }

fn feed(inout q: Deque[i64], n: i64) { if n > 0 { q.push_back(n)
        drain(&q, n - 1) } }
fn drain(inout q: Deque[i64], n: i64) { if n % 3 == 0 { let _ = q.pop_front() }
    feed(&q, n) }
fn look(q: Deque[i64]) -> usize { q.len() }
fn main() {
    var q = Deque[i64].new()
    feed(&q, 10)
    show(look(q).wrapping_to_i64())
    line()
}
