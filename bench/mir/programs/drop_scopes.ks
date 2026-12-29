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

fn blocks() {
    let a = w(1)
    {
        let b = w(2)
        let c = w(3)
        say("inner")
    }
    let d = w(4)
    say("end")
}
fn values() -> i64 {
    let x = { let a = w(5)
        let b = w(6)
        a.n + b.n }
    let y = { let a = w(7)
        move a }
    let z = { let t = two(8)
        move t.b }
    say("got")
    show(x + y.n + z.n)
    y.n
}
fn moments() {
    say("a")
    let n = w(10).get() + w(11).get()
    say("b")
    let m = w(12).end() + look(w(13))
    show(n + m)
    let _ = w(14)
    say("c")
    if look(w(15)) > 3 && look(w(16)) > 3 { say("both") }
    if look(w(17)) > 30 && look(w(18)) > 3 { say("never") }
}
fn main() {
    blocks()
    line()
    show(values())
    line()
    moments()
    line()
}
