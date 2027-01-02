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

fn simple() {
    var x = w(1)
    x = w(2)
    say("a")
    x = w(x.n + 1)
    say("b")
    let _ = eat(move x)
    say("c")
    x = w(4)
    say("d")
}
fn maybe(c: bool) {
    var x = w(5)
    if c { let _ = eat(move x) }
    x = w(6)
    say("new")
}
fn next(inout i: usize) -> usize { i += 1
    i }
fn arrays() {
    var a = [w(7), w(8), w(9)]
    a[1] = w(10)
    say("set")
    var i = 0usize
    a[checked next(&i)] = w(11)
    say("set")
}
fn exits(n: i64) -> Option[i64] {
    var a = [w(12), w(13)]
    a[checked give(n)?.wrapping_to_usize()] = w(14)
    a[0] = w(give(n - 1)?)
    Some(1)
}
fn main() {
    simple()
    line()
    maybe(true)
    line()
    maybe(false)
    line()
    arrays()
    line()
    let a = exits(0)
    line()
    let b = exits(1)
    line()
}
