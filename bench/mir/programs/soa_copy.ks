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
fn few(i: i64) -> List[i64] { var l = List[i64].new()
    l.push(i)
    l.push(i + 1)
    l }
@soa @derive(Copyable) type Q { name: String, k: i64, more: List[i64], two: (i64, bool) }
fn main() {
    var qs = List[Q].new()
    let none = qs.copy()
    show(none.len().wrapping_to_i64())
    for i in 0..3 { qs.push(Q(name: "ab".to_string(), k: i, more: few(i), two: (i, i == 1))) }
    var rs = qs.copy()
    rs[checked 0].k = 9
    rs[checked 1].name.push_str("cd")
    rs.truncate(2)
    for q in qs { say(q.name.as_str())
        show(q.k + q.more[checked 1])
        show(if q.two.1 { q.two.0 } else { 7 }) }
    line()
    for q in rs { say(q.name.as_str())
        show(q.k) }
    line()
}
