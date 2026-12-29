fn half(n: i64) -> Option[i64] { if n % 2 == 0 { Some(n / 2) } else { None } }
fn twice(n: i64) -> Option[i64] { Some(half(half(n)?)? + 1) }
fn parse(n: i64) -> Result[i64, i32] { if n < 0 { Err(7) } else { Ok(n + 1) } }
fn check(n: i64) -> Result[(), i32] { if n > 10 { Err(9) } else { Ok(()) } }
fn both(n: i64, m: i64) -> Result[(i64, i64), i32] {
    check(n)?
    let a = parse(n)?
    check(a + m)?
    Ok((a, parse(m)?))
}
fn shown(r: Result[(i64, i64), i32]) -> i64 { match r { Ok((a, b)) => a * 100 + b, Err(e) => -e.to_i64() } }
fn total(xs: Slice[i64]) -> Option[i64] { var t = 0
    for i in 0..xs.len() { t += half(xs[i])? }
    Some(t) }
fn later(n: i64) -> Option[i64] { var x = 1
    let v = x + ({ x = 5
        half(n)? }) * 10
    Some(v + x) }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{twice(8).unwrap_or(-1)} {twice(6).unwrap_or(-1)} {twice(3).unwrap_or(-1)}")
    io.println(f"{shown(both(1, 2))} {shown(both(11, 2))} {shown(both(-1, 2))} {shown(both(9, 5))} {shown(both(1, -2))}")
    let (a, b) = ([2, 4, 6], [2, 3])
    io.println(f"{total(a[..]).unwrap_or(-1)} {total(b[..]).unwrap_or(-1)} {later(4).unwrap_or(-1)} {later(5).unwrap_or(-1)}")
}
