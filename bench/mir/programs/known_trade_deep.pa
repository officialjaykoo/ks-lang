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

type In { a: List[i64], b: List[i64] }
type Out { x: In, c: List[i64], d: List[i64] }
fn low(inout i: In) { swap(&i.a, &i.b) }
fn high(inout o: Out) { low(&o.x) }
fn cross(inout o: Out) { swap(&o.x.a, &o.d) }
fn look(o: Out) -> i64 { o.c[checked 0] + o.d[checked 0] }
fn main() {
    var o = Out(x: In(a: list([1][..]), b: list([2, 2][..])), c: list([3][..]), d: list([4, 4][..]))
    high(&o)
    all(o.x.a)
    cross(&o)
    all(o.x.a)
    all(o.d)
    show(look(o))
    line()
}
