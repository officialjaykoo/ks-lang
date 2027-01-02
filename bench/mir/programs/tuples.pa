fn split(n: u64) -> (u64, u64) { (n / 10, n % 10) }
fn turned(p: (i64, f64, bool)) -> (bool, i64, f64) { (p.2, p.0, p.1) }
fn sums(n: i64) -> (i64, (i64, i64)) {
    var all = (0, (0, 0))
    for i in 0..n {
        all.0 += i
        if i % 2 == 0 { all.1.0 += i } else { all.1.1 += i }
    }
    all
}
fn digits(n: u64) -> u64 {
    var (rest, count) = (n, 0u64)
    while rest > 0 {
        let (next, digit) = split(rest)
        rest = next
        count += digit
    }
    count
}
fn main() {
    let io = BlockingIo.new()
    let s = sums(10)
    let t = turned((4, 0.5, true))
    io.println(f"{split(123).0} {split(123).1} {s.0} {s.1.0} {s.1.1} {t.0} {t.1} {t.2} {digits(98765)}")
}
