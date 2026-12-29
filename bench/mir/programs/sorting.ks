fn insertion(xs: SliceMut[i64]) { for i in 1..xs.len() { var j = i
        while j > 0 && xs[j - 1] > xs[j] { let t = xs[j]
            xs[j] = xs[j - 1]
            xs[j - 1] = t
            j -= 1 } } }
fn part(xs: SliceMut[i64]) -> usize { let last = xs.len() - 1
    let p = xs[checked last]
    var k = 0usize
    for i in 0..last { if xs[checked i] < p { let t = xs[checked i]
            xs[checked i] = xs[checked k]
            xs[checked k] = t
            k += 1 } }
    let t = xs[checked k]
    xs[checked k] = xs[checked last]
    xs[checked last] = t
    k }
fn quick(xs: SliceMut[i64]) { if xs.len() < 2 { return }
    let k = part(xs)
    quick(xs[checked ..k])
    quick(xs[checked k + 1..]) }
fn place(xs: Slice[i64], x: i64) -> usize { var (low, high) = (0usize, xs.len())
    while low < high { let m = low + (high - low) / 2
        if xs[checked m] < x { low = m + 1 } else { high = m } }
    low }
fn list(xs: Slice[i64]) -> List[i64] { var all = List[i64].new()
    for x in xs { all.push(x) }
    all }
fn main() {
    let io = BlockingIo.new()
    let of = [5, 3, 9, 1, 7, 7, -2, 4]
    var a = list(of[..])
    var b = list(of[..])
    insertion(a.as_slice_mut())
    quick(b.as_slice_mut())
    for i in 0..8 { io.println(f"{a[checked i]} {b[checked i]}") }
    io.println(f"{place(a[..], 7)} {place(a[..], 100)}")
}
