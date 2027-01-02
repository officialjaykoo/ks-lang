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

fn sum(xs: List[f64]) -> f64 {
    var all = Simd[f64, 4].splat(0.0)
    var i = 0usize
    while i + 4 <= xs.len() { all = all + Simd[f64, 4].load(xs, i) * Simd[f64, 4].splat(2.0)
        i += 4 }
    var rest = 0.0
    while i < xs.len() { rest += xs[i] * 2.0
        i += 1 }
    all.sum() + rest
}
fn main() {
    for n in [0usize, 1, 3, 4, 5, 8, 11, 16, 23][..] { show((sum(floats(n)) * 10.0).truncated_to_i64())
        put(32) }
    line()
}
