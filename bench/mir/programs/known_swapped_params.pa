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

// The parameters change places in each round, so what happens to one happens to both.
fn go(inout xs: List[i64], inout ys: List[i64], n: i64) {
    if n == 0 { return }
    if n == 1 { xs.push(9) }
    go(&ys, &xs, n - 1)
}
fn stay(inout xs: List[i64], inout ys: List[i64], n: i64) {
    if n == 0 { return }
    xs[checked 0] += n
    stay(&ys, &xs, n - 1)
}
fn main() {
    var (xs, ys) = (list([1][..]), list([2][..]))
    go(&xs, &ys, 4)
    stay(&xs, &ys, 5)
    all(xs)
    all(ys)
}
