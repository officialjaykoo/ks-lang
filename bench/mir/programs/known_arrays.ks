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

fn fill(inout a: Array[i64, 4]) { for i in 0..4usize { a[i] = i.wrapping_to_i64() } }
fn whole(inout a: Array[i64, 4]) { a = [7, 7, 7, 7] }
fn look(a: Array[i64, 4]) -> i64 { a[0] + a[3] }
type S { a: Array[i64, 4], xs: List[i64] }
fn inside(inout s: S) { fill(&s.a)
    s.a[2] = 8 }
fn main() {
    var s = S(a: [0, 0, 0, 0], xs: list([1][..]))
    inside(&s)
    show(look(s.a))
    whole(&s.a)
    show(look(s.a))
    all(s.xs)
    var a: Array[i64, 4] = [1, 1, 1, 1]
    fill(&a)
    show(a[1])
    line()
}
