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

type S { a: List[i64], b: List[i64], n: i64 }
fn turn(inout s: S) { swap(&s.a, &s.b) }
fn far(inout s: S, n: i64) { if n == 0 { turn(&s) } else { near(&s, n - 1) } }
fn near(inout s: S, n: i64) { far(&s, n) }
fn count(inout s: S) { s.n += 1
    s.a[checked 0] += 1 }
fn fill(inout s: S) {
    s.a = list([7, 8][..])
    s.b.push(3)
}
fn main() {
    var s = S(a: list([1, 2][..]), b: list([3][..]), n: 0)
    far(&s, 2)
    count(&s)
    all(s.a)
    all(s.b)
    fill(&s)
    count(&s)
    turn(&s)
    all(s.a)
    all(s.b)
    show(s.n)
    line()
}
