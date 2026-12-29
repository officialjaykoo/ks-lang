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

extern "C" fn qsort(base: *i64, n: usize, size: usize, by: extern "C" fn(*i64, *i64) -> i32)
extern "C" fn abs(n: i32) -> i32
fn by_value(a: *i64, b: *i64) -> i32 { unsafe { (a.read() - b.read()).wrapping_to_i32() } }
fn sorted(inout xs: List[i64]) {
    let n = xs.len()
    unsafe { qsort(xs.as_ptr(), n, 8, by_value) }
}
fn size(n: i32) -> i32 { unsafe { abs(n) } }
fn main() {
    var xs = list([5, 3, 9, 1][..])
    sorted(&xs)
    all(xs)
    show(size(-7).to_i64())
    line()
}
