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

@soa type P { a: W, k: i64, b: W }
fn p(n: i64) -> P { P(a: w(n), k: n, b: w(n + 100)) }
fn some(n: i64) -> List[P] {
    var ps = List[P].new()
    for i in 0..n { ps.push(p(i)) }
    ps
}
fn main() {
    var ps = some(4)
    let x = ps.pop()
    line()
    match ps.pop() { Some(e) => show(e.a.n + e.b.n), None => show(0) }
    line()
    let _ = ps.pop()
    line()
    ps.push(p(50))
    while ps.len() > 0 { let _ = ps.pop().unwrap() }
    line()
    show(if ps.pop().is_none() { 1 } else { 0 })
    show(if x.is_some() { 1 } else { 0 })
    line()
}
