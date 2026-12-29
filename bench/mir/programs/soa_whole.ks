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
@derive(Copy) @soa type V { x: i64, y: (i64, i64), z: bool }
fn sum(v: V) -> i64 { v.x + v.y.0 * v.y.1 + (if v.z { 1000 } else { 0 }) }
fn next(inout n: usize) -> usize { n += 1
    n }
fn main() {
    var vs = List[V].new()
    for i in 0..8 { vs.push(V(x: i, y: (i, i + 1), z: i % 2 == 0)) }
    show(sum(vs[checked 2]))
    let pair = (vs[checked 1], vs[checked 3])
    show(sum(pair.0) + sum(pair.1))
    line()
    var n = 0usize
    show(sum(vs[checked n]) * 10000 + sum(vs[checked next(&n)]))
    let all = [vs[checked n], vs[checked next(&n)]]
    show(sum(all[1]))
    vs[checked n] = vs[checked n + 1]
    show(sum(vs[checked n]))
    vs[checked 0].y = vs[checked 5].y
    show(vs[checked 0].y.1)
    line()
}
