// The hints of errors of the prover: what is known, and what to write instead.
type G { w: usize, cells: List[i64] }
fn last(xs: List[i64]) -> i64 { xs[xs.len() - 1] }
fn row(xs: List[i64], w: usize, y: usize, x: usize) -> i64 { if y * w + x < xs.len() { xs[y * w + x + 1] } else { 0 } }
fn next(xs: List[i64], i: usize) -> i64 { if i + 2 < xs.len() { xs[i] } else { 0 } }
fn half(xs: List[i64], h: usize) -> i64 { if 2 * h <= xs.len() && h > 0 { xs[h] } else { 0 } }
fn mean(sum: i64, n: i64) -> i64 { sum / (n + 1) }
fn share(sum: usize, n: usize) -> usize { sum % (n + 1) }
fn zero(a: i64) -> i64 { a / (3 - 3) }
fn large(a: u128, b: u128) -> u128 { a / b }
fn of_field(g: G, i: usize) -> i64 { if i <= g.w { g.cells[i] } else { 0 } }
fn of_text(s: String, i: usize) -> u8 { s.as_bytes()[i] }
fn cut(s: Str, a: usize, b: usize) -> usize { s.as_bytes()[a..b].len() }
fn cut_end(xs: List[i64], a: usize) -> usize { xs[a..].len() }
fn of_list(xs: List[List[i64]], i: usize) -> i64 { if i < xs.len() { xs[i][3] } else { 0 } }
fn of_call(xs: List[i64], ys: List[i64]) -> i64 { xs[place(ys)] }
fn place(ys: List[i64]) -> usize { ys.len() }
fn of_tuple(t: (usize, List[i64])) -> i64 { t.1[t.0] }
fn known(xs: List[i64], ys: List[i64], n: usize, i: usize) -> i64 {
    if i >= n || n > ys.len() || xs.len() < 3 { return 0 }
    xs[i] + ys[i]
}
fn after_push(inout xs: List[i64], i: usize) -> i64 {
    if i > xs.len() { return 0 }
    xs.push(1)
    xs[i] + xs[i + 1]
}
fn array(xs: Array[i64, 8], i: usize) -> i64 { if i < 9 { xs[i] } else { 0 } }
fn generic[T: Copy](xs: List[T], i: usize) -> T { xs[i] }
fn captured(xs: List[i64], n: usize) -> i64 {
    let f = fn(i: usize) -> i64 => if i < n { xs[i] } else { 0 }
    f(1)
}
fn main() {
    let xs = List[i64].filled(3, 1)
    let _ = generic(xs, 1) + generic(List[u8].filled(3, 1), 1).to_i64()
}
