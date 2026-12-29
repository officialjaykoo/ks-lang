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

fn double(inout xs: List[i64]) { par for i in 0..xs.len() { xs[i] *= 2 } }
fn sum(xs: List[i64]) -> i64 { par for i in 0..xs.len() reduce(+: 0) { xs[i] } }
type S { xs: List[i64], ys: List[i64] }
fn both(inout s: S) { double(&s.xs)
    double(&s.ys) }
fn main() {
    var s = S(xs: list([1, 2, 3][..]), ys: list([4][..]))
    both(&s)
    show(sum(s.xs) * 100 + sum(s.ys))
    line()
}
