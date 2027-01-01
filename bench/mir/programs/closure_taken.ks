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

fn apply(f: fn(i64) -> i64, n: i64) -> i64 { f(n) }
fn twice(f: fn(i64) -> i64, n: i64) -> i64 { f(n) * 1000 + f(n + 1) }
fn each(f: fn(i64), n: i64) { for i in 0..n { f(i) } }
fn owns(k: i64) -> i64 {
    let x = two(k)
    let y = w(k + 5)
    let f = fn [move x, move k](n: i64) -> i64 { x.a.n + x.b.n * n + k }
    say("made ")
    let r = f(2) + f(3) + y.n
    show(r)
    r
}
fn early(k: i64) -> i64 {
    let x = w(k)
    let f = fn [move x](n: i64) -> i64 { x.n + n }
    if k > 5 { return f(1) }
    let g = f
    g(2)
}
fn main() {
    show(owns(1))
    line()
    show(early(3))
    line()
    show(early(9))
    line()
}
