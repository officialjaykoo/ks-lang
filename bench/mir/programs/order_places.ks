fn next(inout i: usize) -> usize { i += 1
    i }
fn set(inout a: i64, v: i64) -> i64 { a = v
    a }
fn two(inout a: i64, inout b: i64, v: i64) -> i64 { a += v
    b += v * 10
    a + b }
fn elements(xs: Slice[i64]) -> i64 { var i = 0usize
    xs[checked i] + xs[checked next(&i)] * 100 + xs[checked i] * 10000 }
fn grid(g: Array[Array[i64, 3], 3]) -> i64 { var i = 0usize
    g[i][checked next(&i)] * 10 + g[checked i][checked next(&i)] }
fn target(xs: SliceMut[i64]) -> i64 { var i = 0usize
    xs[checked i] = { i = 2
        50 }
    xs[checked next(&i)] = i.wrapping_to_i64()
    i.wrapping_to_i64() }
fn changed(xs: SliceMut[i64]) -> i64 { var i = 1usize
    xs[checked i] += { i = 0
        7 }
    xs[checked next(&i)] *= 2
    i.wrapping_to_i64() }
fn lent(xs: SliceMut[i64]) -> i64 { var i = 1usize
    var ys = xs
    let r = set(&ys[checked i], next(&i).wrapping_to_i64())
    r * 10 + i.wrapping_to_i64() }
fn bounds(xs: Slice[i64]) -> usize { var i = 1usize
    xs[checked i..next(&i) + 1].len() * 10 + i }
fn held(inout xs: Array[i64, 4], inout ys: Array[i64, 4]) -> i64 { var i = 0usize
    two(&xs[checked i], &ys[checked next(&i)], i.wrapping_to_i64()) }
fn list(xs: Slice[i64]) -> List[i64] { var all = List[i64].new()
    for x in xs { all.push(x) }
    all }
fn main() {
    let io = BlockingIo.new()
    let of = [1, 2, 3, 4]
    var a = list(of[..])
    var c = [1, 2, 3, 4]
    var d = [5, 6, 7, 8]
    io.println(f"{elements(a[..])} {grid([[1, 2, 3], [4, 5, 6], [7, 8, 9]])} {bounds(a[..])}")
    io.println(f"{target(a.as_slice_mut())} {a[checked 0]} {a[checked 1]} {a[checked 2]} {a[checked 3]}")
    io.println(f"{changed(a.as_slice_mut())} {a[checked 0]} {a[checked 1]} {a[checked 2]} {a[checked 3]}")
    io.println(f"{lent(a.as_slice_mut())} {a[checked 0]} {a[checked 1]} {a[checked 2]} {a[checked 3]}")
    io.println(f"{held(&c, &d)} {c[0]} {d[0]} {d[1]}")
}
