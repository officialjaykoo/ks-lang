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
@derive(Copy) @soa type V { x: f64, y: f64, tag: u8 }
fn v(n: i64) -> V { V(x: n.to_f64(), y: (n * n).to_f64(), tag: (n % 7).wrapping_to_u8()) }
fn total(vs: List[V]) -> f64 {
    var sum = 0.0
    for i in 0..vs.len() { sum += vs[i].x * vs[i].y }
    sum
}
fn main() {
    var vs = List[V].new()
    for i in 0..20 { vs.push(v(i)) }
    show(total(vs).truncated_to_i64())
    line()
    let a = vs[checked 3]
    vs[checked 4] = a
    vs[checked 5] = V(x: 1.0, y: a.y, tag: 9)
    show((vs[checked 4].x + vs[checked 5].y).truncated_to_i64())
    line()
    for x in vs.iter().filter(fn(x) => x.tag == 3) { show(x.y.truncated_to_i64()) }
    line()
    show(match vs.get(4) { Some(x) => x.y.truncated_to_i64(), None => 0 })
    show(match vs.get(40) { Some(x) => x.y.truncated_to_i64(), None => 0 })
    show(vs.first().unwrap().y.truncated_to_i64() + vs.last().unwrap().y.truncated_to_i64())
    line()
}
