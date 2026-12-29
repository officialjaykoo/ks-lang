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

fn call(f: Box[fn(i64) -> i64], n: i64) -> i64 { f(n) }
fn round(f: Box[fn(i64) -> i64], n: i64) -> i64 { if n <= 0 { 1 } else { call(f, n - 1) + 1 } }
fn made(k: i64) -> Box[fn(i64) -> i64] { Box.new(fn[move k](n: i64) -> i64 { if n <= 0 { k } else { let g = made(k + 1)
            round(g, n - 1) } }) }
fn main() {
    show(round(made(10), 5))
    line()
}
