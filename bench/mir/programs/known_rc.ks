// What a function does to its parameters, for its callers.
use std.rc.Rc
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n < 0 { put(45) }
    let m = if n < 0 { -n } else { n }
    if m >= 10 { show(m / 10) }
    put((48 + m % 10).wrapping_to_i32())
}
fn line() { put(10) }

@derive(Copyable)
type S { xs: List[i64], n: i64 }
fn add(inout r: Rc[S]) { r.make_mut(fn(inout s: S) { s.xs.push(4) }) }
fn see(r: Rc[S]) -> i64 { r.with_ref(fn(s: S) -> i64 { s.xs.len().wrapping_to_i64() + s.n }) }
fn main() {
    var r = Rc.new(S(xs: List.new(), n: 5))
    let old = r.copy()
    add(&r)
    show(see(r) * 10 + see(old))
    line()
}
