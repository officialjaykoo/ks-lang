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
fn eat(move xs: List[i64]) -> usize { xs.len() }
fn pass(move s: S) -> S { s }
fn split(move s: S) -> List[i64] { s.b }
fn change(move s: S) -> i64 { var t = move s
    swap(&t.a, &t.b)
    t.a[checked 0] }
fn main() {
    let s = pass(S(a: list([1][..]), b: list([2, 3][..])))
    show(eat(s.a.clone()).wrapping_to_i64())
    show(change(S(a: list([1][..]), b: list([8][..]))))
    all(split(move s))
}
