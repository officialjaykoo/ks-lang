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

type S { n: i64, k: usize, xs: List[i64], t: (i64, List[i64]) }
fn number(inout s: S) { s.n += 1 }
fn size(inout s: S) { s.k = s.xs.len() }
fn pair(inout s: S) { s.t.0 = 5 }
fn deep(inout s: S) { s.t.1.push(4) }
fn add(inout n: i64) { n += 1 }
fn through(inout s: S) { add(&s.n)
    add(&s.t.0) }
fn all_new(inout s: S) { s = S(n: 0, k: 0, xs: List.new(), t: (0, List.new())) }
fn main() {
    var s = S(n: 1, k: 0, xs: list([1, 2][..]), t: (3, List.new()))
    number(&s)
    size(&s)
    pair(&s)
    deep(&s)
    through(&s)
    show(s.n * 100 + s.t.0)
    show(s.k.wrapping_to_i64() + s.t.1.len().wrapping_to_i64())
    line()
    all_new(&s)
    show(s.xs.len().wrapping_to_i64())
    line()
}
