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

fn first(p: *i64) -> i64 { unsafe { p.read() } }
fn write(p: *i64, n: i64) { unsafe { p.write(n) } }
fn point(inout n: i64) { unsafe { ptr_of(&n).write(7) } }
type S { n: i64, xs: List[i64] }
fn inside(inout s: S) { unsafe { ptr_of(&s.n).write(8) } }
fn main() {
    var n = 3
    point(&n)
    show(n)
    var s = S(n: 1, xs: list([4, 5][..]))
    inside(&s)
    show(s.n)
    write(s.xs.as_ptr(), 6)
    show(first(s.xs.as_ptr()))
    line()
}
