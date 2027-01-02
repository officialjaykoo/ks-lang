fn at(xs: Slice[i64], i: usize) -> Option[i64] { if i > 5 { None } else { Some(xs[checked i]) } }
fn sum(xs: Slice[i64], n: usize) -> Option[i64] { var t = 0
    for i in 0..n { t += at(xs, i)? }
    Some(t) }
fn main() {
    let io = BlockingIo.new()
    let a = [1, 2, 3]
    io.println(f"{sum(a[..], 3).unwrap_or(0)}")
    io.println(f"{sum(a[..], 9).unwrap_or(0)}")
}
