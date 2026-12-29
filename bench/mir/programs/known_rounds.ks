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
fn all(xs: List[i64]) {
    for x in xs { show(x)
        put(32) }
    line()
}

// The last of three that call each other makes the list longer.
fn a(inout xs: List[i64], n: i64) { if n > 0 { xs[checked 0] += 1
        b(&xs, n - 1) } }
fn b(inout xs: List[i64], n: i64) { if n > 0 { c(&xs, n - 1) } }
fn c(inout xs: List[i64], n: i64) { if n > 0 { xs.push(n)
        a(&xs, n - 1) } }
// Here none does.
fn p(inout xs: List[i64], n: i64) { if n > 0 { xs[checked 0] += n
        q(&xs, n - 1) } }
fn q(inout xs: List[i64], n: i64) { if n > 0 { p(&xs, n - 1) } }
fn main() {
    var xs = list([5, 6][..])
    a(&xs, 7)
    all(xs)
    let n = xs.len()
    p(&xs, 5)
    assert(xs.len() == n)
    all(xs)
}
