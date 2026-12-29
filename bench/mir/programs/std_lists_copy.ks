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

fn go() {
    var a = List[i64].new()
    var b = List[u8].new()
    var c = List[(i64, bool)].new()
    for i in 0..10 { a.push(i)
        b.push(i.wrapping_to_u8() * 2)
        c.push((i, i % 2 == 0)) }
    a.insert(checked 3, 77)
    b.insert(checked 3, 77)
    let _ = c.remove(checked 4)
    a.extend_from_slice([1, 2, 3][..])
    show(a.pop().unwrap() + b.pop().unwrap().to_i64())
    a.retain(fn(x) => x % 2 == 1)
    b.retain(fn(x) => x % 4 == 0)
    for x in a { show(x) }
    line()
    for x in b { show(x.to_i64()) }
    line()
    for x in c { show(if x.1 { x.0 } else { 0 }) }
}
fn main() {
    go()
    line()
}
