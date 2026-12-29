fn pair(a: Option[i64], b: Option[i64]) -> i64 {
    match (a, b) {
        (Some(x), Some(y)) => x * 10 + y,
        (Some(x), None) => x,
        (None, Some(y)) => -y,
        (None, None) => 0,
    }
}
fn holes(a: i64, b: i64, c: bool) -> i64 {
    match (a, b, c) {
        (0, _, true) => 1,
        (_, 0, true) => 2,
        (0, 0, _) => 3,
        (x, 1, false) => x,
        (1, y, _) => y * 100,
        _ => 4,
    }
}
fn nested(v: Option[Option[(i64, bool)]]) -> i64 { match v { None => 0, Some(None) => 1, Some(Some((n, true))) => n, Some(Some((5, _))) => 50, Some(Some(p)) => p.0 * 2 } }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{pair(Some(1), Some(2))} {pair(Some(3), None)} {pair(None, Some(4))} {pair(None, None)}")
    for i in 0..12 { io.print(f"{holes(i % 3, i / 4, i % 2 == 0)} ") }
    io.println("")
    io.println(f"{nested(None)} {nested(Some(None))} {nested(Some(Some((7, true))))} {nested(Some(Some((5, false))))} {nested(Some(Some((6, false))))}")
}
