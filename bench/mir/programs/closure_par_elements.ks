// Each `W` says its number when it ends, so one that ends twice or never shows.
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n >= 10 { show(n / 10) }
    put((48 + n % 10).wrapping_to_i32())
}
fn say(s: Str) {
    for i in 0usize..s.byte_len() { put(s.as_bytes()[checked i].to_i32()) }
    put(32)
}
type W { n: i64 }
impl Drop for W {
    fn drop(inout self) {
        put(45)
        show(self.n)
        put(32)
    }
}
impl W {
    fn get(self) -> i64 { self.n }
    fn end(move self) -> i64 { self.n }
}
type Two { a: W, b: W }
fn w(n: i64) -> W { W(n: n) }
fn two(n: i64) -> Two { Two(a: w(n), b: w(n + 1)) }
fn look(x: W) -> i64 { x.n }
fn eat(move x: W) -> i64 { x.n }
fn both(move x: W, move y: W) -> i64 { x.n * 100 + y.n }
fn give(n: i64) -> Option[i64] { if n > 0 { Some(n) } else { None } }
fn make(n: i64) -> Result[W, W] { if n > 0 { Ok(w(n)) } else { Err(w(100 - n)) } }
fn line() { put(10) }

fn plus(a: (i64, i64), b: (i64, i64)) -> (i64, i64) { (a.0 + b.0, if a.1 > b.1 { a.1 } else { b.1 }) }
fn go(n: i64) {
    var xs = List[i64].new()
    for i in 0..n { xs.push(i * 7 % 11) }
    show(par for x in xs reduce(+: 0) { x })
    say(" ")
    let r = par for (grain: 3) x in xs[..] reduce(plus: (1, 2)) { if x == 4 { continue }
        (x, x * 2) }
    show(r.0)
    say(" ")
    show(r.1)
    say(" ")
    let add = fn(a: i64, b: i64) -> i64 => a + b
    show(par for (i, x) in xs reduce(+: 1) { x * i.wrapping_to_i64() })
}
fn main() {
    go(0)
    line()
    go(1)
    line()
    go(500)
    line()
}
