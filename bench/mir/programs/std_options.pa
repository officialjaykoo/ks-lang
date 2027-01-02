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

fn go(n: i64) {
    var o = Some(w(n))
    let old = o.replace(w(n + 1))
    show(old.unwrap().end())
    let taken = o.take()
    show(if o.is_none() { 1 } else { 0 })
    show(taken.unwrap_or(w(90)).end())
    show(o.unwrap_or(w(80)).end())
}
fn results(n: i64) {
    let r = make(n)
    show(if r.is_ok() { 1 } else { 0 })
    match r.ok() { Some(x) => show(x.n), None => say("none") }
    match make(n).err() { Some(x) => show(x.n), None => say("none") }
    show(make(n).unwrap_or(w(70)).end())
}
fn main() {
    go(1)
    line()
    results(1)
    line()
    results(0)
    line()
}
