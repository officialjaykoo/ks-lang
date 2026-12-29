fn share(a: i64, n: i64) -> i64 { a / checked n }
fn all(n: i64) -> i64 { var t = 0
    for i in 0..4 { t += share(12, n - i) }
    t }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{all(9)}")
    io.println(f"{all(3)}")
}
