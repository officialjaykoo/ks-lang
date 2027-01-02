fn f(inout n: i64) -> i64 { n += 1
    n * 10 }
fn g(inout i: usize, inout n: i64) -> usize { n += 1
    i += 1
    i - 1 }
fn store(xs: SliceMut[i64], i: usize) -> i64 { var n = 0
    if i < xs.len() { xs[i] = f(&n) }
    n }
fn moved(xs: SliceMut[i64]) -> i64 { var (i, n) = (0usize, 0)
    while i < xs.len() {
        xs[checked g(&i, &n)] = f(&n)
    }
    n * 100 + i.wrapping_to_i64() }
fn operator(xs: SliceMut[i64]) -> i64 { var (i, n) = (0usize, 0)
    xs[checked g(&i, &n)] += f(&n)
    xs[checked g(&i, &n)] -= xs[checked g(&i, &n)]
    n * 100 + i.wrapping_to_i64() }
fn same(xs: SliceMut[i64], i: usize) { xs[checked i] = xs[checked i] + xs[checked i]
    if i + 1 < xs.len() { xs[i] = xs[i + 1]
        xs[i + 1] = xs[i] * 2 } }
fn list(xs: Slice[i64]) -> List[i64] { var all = List[i64].new()
    for x in xs { all.push(x) }
    all }
fn main() {
    let io = BlockingIo.new()
    let of = [1, 2, 3, 4]
    var a = list(of[..])
    io.println(f"{store(a.as_slice_mut(), 1)} {store(a.as_slice_mut(), 9)} {a[checked 1]}")
    io.println(f"{moved(a.as_slice_mut())} {a[checked 0]} {a[checked 1]} {a[checked 2]} {a[checked 3]}")
    io.println(f"{operator(a.as_slice_mut())} {a[checked 0]} {a[checked 1]} {a[checked 2]} {a[checked 3]}")
    same(a.as_slice_mut(), 2)
    io.println(f"{a[checked 2]} {a[checked 3]}")
}
