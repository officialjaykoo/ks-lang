fn at(xs: Slice[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn all(xs: Slice[i64], n: usize) -> i64 { var t = 0
    for i in 0..n { t += at(xs, checked i) }
    t }
fn main() {
    let io = BlockingIo.new()
    let a = [4, 5, 6]
    io.println(f"{all(a[..], 3)}")
    io.println(f"{all(a[..], 4)}")
}
