fn f(inout n: i64) -> i64 { n += 1
    assert(n < 5)
    n }
fn store(xs: SliceMut[i64], i: usize) { var n = 0
    for k in 0..9usize { xs[checked i + k] = f(&n) } }
fn list(xs: Slice[i64]) -> List[i64] { var all = List[i64].new()
    for x in xs { all.push(x) }
    all }
fn main() {
    let io = BlockingIo.new()
    let of = [1, 2]
    var a = list(of[..])
    io.println("before")
    store(a.as_slice_mut(), 1)
    io.println(f"{a[checked 0]}")
}
