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

type S { a: List[i64], b: List[i64] }
fn take(inout s: S) -> List[i64] {
    var out = List[i64].new()
    swap(&s.a, &out)
    out
}
fn put_back(inout s: S, move xs: List[i64]) { s.b = move xs }
fn main() {
    var s = S(a: list([1, 2, 3][..]), b: list([4][..]))
    let xs = take(&s)
    show(s.a.len().wrapping_to_i64())
    put_back(&s, move xs)
    all(s.b)
}
