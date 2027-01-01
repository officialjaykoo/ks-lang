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
fn list(xs: Slice[i64]) -> List[i64] {
    var ys = List[i64].new()
    for x in xs { ys.push(x) }
    ys
}

fn twice(f: fn() -> i64) -> i64 { f() * 100 + f() }
fn go(n: i64) -> i64 {
    var k = n
    let xs = list([n, n + 1][..])
    twice(fn [move k, move xs]() -> i64 { k += xs[checked 0]
        k })
}
fn main() { show(go(2))
    line() }
