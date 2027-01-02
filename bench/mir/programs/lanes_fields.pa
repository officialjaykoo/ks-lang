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

type G { xs: List[f64], ys: List[f64], rows: List[List[f64]] }
fn go(inout g: G, r: usize, by: f64) {
    let n = g.xs.len()
    vector for i in 0..n { g.ys[checked i] = g.xs[i] * by + g.rows[checked r][checked i] }
}
fn main() {
    var g = G(xs: floats(7), ys: floats(7), rows: List.new())
    for _ in 0..2 { g.rows.push(floats(9)) }
    go(&g, 1, 2.0)
    shown(g.ys)
}
