// Prints what each lane gives, for lengths of 0, below one vector, of whole vectors, and with a rest.
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n < 0 { put(45) }
    let m = if n < 0 { -n } else { n }
    if m >= 10 { show(m / 10) }
    put((48 + m % 10).wrapping_to_i32())
}
fn line() { put(10) }
fn all(xs: List[i64]) {
    for x in xs { show(x)
        put(32) }
    line()
}
fn ints(n: usize, by: i64) -> List[i64] {
    var xs = List[i64].new()
    for i in 0..n { xs.push(i.wrapping_to_i64() * by % 17 - 5) }
    xs
}

fn go(xs: List[i64], inout out: List[i64]) {
    let n = xs.len()
    assert(out.len() == n)
    vector for i in 0..n {
        var r = 0
        if i > 0 { r += xs[checked i - 1] }
        if i + 1 < n { r += 100 * xs[checked i + 1] }
        if xs[i] > 2 { r += 10000 * xs[checked 0] }
        out[i] = r
    }
}
fn main() {
    for n in [0usize, 1, 3, 4, 5, 8, 11, 16, 23][..] {
        var out = ints(n, 2)
        go(ints(n, 3), &out)
        all(out)
    }
}
