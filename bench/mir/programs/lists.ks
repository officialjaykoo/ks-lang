fn sum(xs: List[i64]) -> i64 { var t = 0
    for i in 0..xs.len() { t += xs[i] }
    t }
fn doubled(inout xs: List[i64]) { for i in 0..xs.len() { xs[i] *= 2 } }
fn running(inout xs: List[i64]) { for i in 1..xs.len() { xs[i] += xs[i - 1] } }
fn times(a: List[f64], b: List[f64], inout c: List[f64], n: usize) {
    assert(n > 0 && n <= a.len() / n && n <= b.len() / n && n <= c.len() / n)
    for i in 0..n { for j in 0..n { var t = 0.0
            for k in 0..n { t += a[i * n + k] * b[k * n + j] }
            c[i * n + j] = t } } }
fn sieve(inout is_out: List[bool]) -> i64 { var count = 0
    for i in 2..is_out.len() { if is_out[i] { continue }
        count += 1
        var k = i * i
        while k < is_out.len() { is_out[k] = true
            k += i } }
    count }
fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    for i in 0..10 { xs.push(i * i) }
    doubled(&xs)
    running(&xs)
    io.println(f"{sum(xs)} {xs[checked 9]}")
    let a = List[f64].filled(9, 1.5)
    var c = List[f64].filled(9, 0.0)
    times(a, a, &c, 3)
    io.println(f"{c[0]} {c[8]}")
    var out = List[bool].filled(1000, false)
    io.println(f"{sieve(&out)}")
}
