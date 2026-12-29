type Table { cells: Array[i64, 12], width: usize }
fn at(xs: Slice[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn pair(xs: Slice[i64], i: usize, n: usize) -> i64 requires i + n < xs.len() && n > 0 { xs[i] + xs[i + n] }
fn part(n: i64, d: i64) -> i64 requires d != 0 { n / d }
fn wide(t: Table) -> i64 requires t.width <= 12 { var s = 0
    for i in 0..t.width { s += t.cells[i] }
    s }
fn all(xs: Slice[i64]) -> i64 { var t = 0
    for i in 0..xs.len() { t += at(xs, i) }
    t }
fn data(xs: Slice[i64], i: usize, n: usize, d: i64) -> i64 { at(xs, checked i) * 100 + pair(xs, checked i, checked n) + part(1000, checked d) }
fn filled(n: usize) -> i64 { var t = Table(cells: Array.filled(3), width: 4)
    t.cells[2] = 10
    t.width = if n < 12 { n } else { 12 }
    wide(t) }
fn main() {
    let io = BlockingIo.new()
    let a = [1, 2, 3, 4, 5]
    io.println(f"{all(a[..])} {data(a[..], 1, 3, 7)} {filled(5)} {filled(50)}")
}
