@derive(Copy)
type Row { of: i64, by: (u8, bool) }
@derive(Copy, Eq)
enum Color { Red, Green, Blue }
comptime let PRIMES: Array[i64, 6] = [2, 3, 5, 7, 11, 13]
comptime let ROWS: Array[Row, 3] = [Row(of: 10, by: (1, true)), Row(of: 20, by: (2, false)), Row(of: 30, by: (3, true))]
comptime let ONE: Row = Row(of: 7, by: (9, false))
comptime let LIMIT: i64 = 5 * 5
fn month(i: usize) -> i64 { let days = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    if i < 12 { days[i] } else { 0 } }
fn primes(below: i64) -> i64 { var t = 0
    let all = PRIMES
    for p in all[..] { if p < below && p < LIMIT { t += p } }
    t }
fn rows() -> i64 { var t = ONE.of
    let all = ROWS
    for r in all[..] { t += if r.by.1 { r.of * r.by.0.to_i64() } else { 1 } }
    t }
fn color(n: i64) -> Color { if n == 0 { Color.Red } else if n == 1 { Color.Green } else { Color.Blue } }
fn few(i: usize) -> f64 { let a = [0.5, 1.5, 2.5]
    a[i % 3] }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{month(1)} {month(11)} {month(12)} {primes(12)} {rows()}")
    io.println(f"{color(1) == Color.Green} {color(2) == Color.Red} {few(0)} {few(5)}")
}
