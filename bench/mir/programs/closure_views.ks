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

type P { x: i64, y: i64 }
fn go(k: i64) {
    var list = List[W].new()
    for i in 0..3 { list.push(w(i)) }
    for m in list.iter_mut() { m.with_mut(fn(inout v) { if v.n == k { v = w(40) } else { v.n += 10 } }) }
    for m in list.iter_mut() { show(m.with_ref(fn(v) => v.n + k)) }
    var ps = List[P].new()
    ps.push(P(x: 1, y: 2))
    ps.push(P(x: 3, y: 4))
    for m in ps.iter_mut() { m.with_mut(fn(inout p) { p.x += p.y * k }) }
    say(" ")
    show(ps[checked 0].x * 100 + ps[checked 1].x)
    say("end ")
}
fn main() {
    go(1)
    line()
    go(5)
    line()
}
