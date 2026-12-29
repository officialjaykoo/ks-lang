fn sum(xs: Slice[i64]) -> i64 { var t = 0
    for x in xs { t += x }
    t }
fn part(xs: Slice[i64], a: usize, b: usize) -> i64 { sum(xs[checked a..b]) }
fn main() {
    let io = BlockingIo.new()
    let a = [4, 5, 6]
    io.println(f"{part(a[..], 1, 3)} {part(a[..], 3, 3)}")
    io.println(f"{part(a[..], 2, 1)}")
}
