fn late(n: i64) -> i64 { assert(n > 100)
    n }
fn set(inout a: i64, v: i64) { a = v }
fn run(xs: SliceMut[i64], i: usize) { var ys = xs
    set(&ys[checked i], late(3)) }
fn list(xs: Slice[i64]) -> List[i64] { var all = List[i64].new()
    for x in xs { all.push(x) }
    all }
fn main() {
    let io = BlockingIo.new()
    let of = [1, 2]
    var a = list(of[..])
    io.println("before")
    run(a.as_slice_mut(), 5)
    io.println(f"{a[checked 0]}")
}
