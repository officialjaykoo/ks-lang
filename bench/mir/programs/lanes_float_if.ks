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
fn floats(n: usize) -> List[f64] {
    var xs = List[f64].new()
    for i in 0..n { xs.push(i.wrapping_to_i64().to_f64() * 1.5 - 4.0) }
    xs
}
fn shown(xs: List[f64]) {
    for x in xs { show((x * 100.0).truncated_to_i64())
        put(32) }
    line()
}

fn go(xs: List[f64], ys: List[f64], inout out: List[f64]) {
    let n = xs.len()
    assert(out.len() == n && ys.len() == n)
    vector for (width: 8) i in 0..n {
        var x = xs[i]
        if !(x > 0.0) { x = -x * 0.25 }
        let big = x > 5.0 && x < 20.0
        if big { x += ys[i] }
        out[i] = x
    }
}
fn main() {
    for n in [0usize, 1, 3, 4, 5, 8, 11, 16, 23][..] {
        var out = floats(n)
        go(floats(n), floats(n), &out)
        shown(out)
    }
}
