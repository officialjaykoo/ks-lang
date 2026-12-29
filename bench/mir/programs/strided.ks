fn blur(xs: Slice[f64], out: SliceMut[f64]) { assert(xs.len() == out.len())
    if xs.len() < 3 { return }
    for i in 1..xs.len() - 1 { out[i] = (xs[i - 1] + xs[i] + xs[i + 1]) / 3.0 } }
fn cells(xs: Slice[i64], width: usize, height: usize) -> i64 { assert(width > 0 && height <= xs.len() / width)
    var t = 0
    for y in 0..height { for x in 0..width { t = t * 7 % 1000003 + xs[y * width + x] } }
    t }
fn odd(xs: Slice[i64]) -> i64 { var (i, t) = (1usize, 0)
    while i < xs.len() { t += xs[i]
        i += 2 }
    t }
fn back(xs: Slice[i64]) -> i64 { var (i, t) = (xs.len(), 0)
    while i > 0 { i -= 1
        t = t * 2 + xs[i] }
    t }
fn main() {
    let io = BlockingIo.new()
    let a = [1.0, 2.0, 6.0, 4.0, 5.0]
    var b = List[f64].filled(5, 0.0)
    blur(a[..], b.as_slice_mut())
    let c = [1, 2, 3, 4, 5, 6]
    io.println(f"{b[checked 0]} {b[checked 1]} {b[checked 2]} {b[checked 3]} {cells(c[..], 3, 2)} {odd(c[..])} {back(c[..])}")
}
