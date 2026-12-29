fn sum(xs: Slice[i64]) -> i64 { var t = 0
    for x in xs { t += x }
    t }
fn halves(xs: Slice[i64]) -> i64 { let m = xs.len() / 2
    sum(xs[..m]) * 1000 + sum(xs[m..]) }
fn window(xs: Slice[i64], from: usize, count: usize) -> i64 { sum(xs[checked from..from + count]) }
fn deepest(xs: Slice[i64]) -> i64 { if xs.len() < 2 { return if xs.len() == 1 { xs[0] } else { 0 } }
    deepest(xs[1..xs.len() - 1]) }
fn reverse(xs: SliceMut[i64]) { var (i, j) = (0usize, xs.len())
    while i + 1 < j {
        j -= 1
        let t = xs[i]
        xs[i] = xs[checked j]
        xs[checked j] = t
        i += 1
    } }
fn list(xs: Slice[i64]) -> List[i64] { var all = List[i64].new()
    for x in xs { all.push(x) }
    all }
fn main() {
    let io = BlockingIo.new()
    let of = [1, 2, 3, 4, 5, 6, 7]
    var a = list(of[..])
    io.println(f"{sum(a[..])} {halves(a[..])} {window(a[..], 2, 3)} {deepest(a[..])} {sum(a[checked 3..3])}")
    reverse(a.as_slice_mut())
    io.println(f"{a[checked 0]} {a[checked 1]} {a[checked 3]} {a[checked 6]}")
}
