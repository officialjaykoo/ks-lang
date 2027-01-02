@derive(Copy)
enum Cell { Empty, Full(i64), Pair(i64, i64) }
fn total(xs: Slice[Cell]) -> i64 { var t = 0
    for i in 0..xs.len() { t = t * 3 + (match xs[i] { Cell.Empty => 1, Cell.Full(n) => n, Cell.Pair(a, b) => a - b }) }
    t }
fn grid(g: Array[Array[Cell, 2], 2], i: usize, j: usize) -> i64 { match g[checked i][checked j] { Cell.Full(n) => n, _ => 0 } }
fn proven(xs: Slice[i64], at: Option[usize]) -> i64 { match at { Some(i) => if i < xs.len() { xs[i] } else { -1 }, None => -2 } }
fn kinds(xs: Slice[u8]) -> i64 { var (i, t) = (0usize, 0)
    while i < xs.len() {
        match xs[i] {
            92 => { i += 2 }
            34 => { t += 1
                i += 1 }
            _ => { i += 1 }
        }
    }
    t }
fn main() {
    let io = BlockingIo.new()
    let a = [Cell.Empty, Cell.Full(5), Cell.Pair(9, 2)]
    let g = [[Cell.Full(1), Cell.Empty], [Cell.Pair(1, 2), Cell.Full(4)]]
    let xs = [3, 4]
    io.println(f"{total(a[..])} {grid(g, 0, 0)} {grid(g, 1, 0)} {grid(g, 1, 1)} {proven(xs[..], Some(1))} {proven(xs[..], Some(2))} {proven(xs[..], None)}")
    let (c, d) = (kinds("a\\\"b".as_bytes()), kinds("a\"b\"".as_bytes()))
    io.println(f"{c} {d}")
}
