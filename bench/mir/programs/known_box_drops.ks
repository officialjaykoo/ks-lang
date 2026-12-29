// What a function does to its parameters, for its callers.
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n < 0 { put(45) }
    let m = if n < 0 { -n } else { n }
    if m >= 10 { show(m / 10) }
    put((48 + m % 10).wrapping_to_i32())
}
fn line() { put(10) }

type W { n: i64 }
impl Drop for W { fn drop(inout self) { show(self.n)
        put(46) } }
fn keep(move w: W) -> Box[fn() -> i64] { Box.new(fn[move w]() -> i64 { w.n }) }
fn ends(move f: Box[fn() -> i64]) -> i64 { f() }
fn main() {
    let f = keep(W(n: 5))
    show(f())
    put(32)
    show(ends(move f))
    line()
}
