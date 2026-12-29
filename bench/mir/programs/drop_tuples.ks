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

fn pair(n: i64) -> (W, W) { (w(n), w(n + 1)) }
fn names() {
    let (a, b) = pair(1)
    say("named")
    let (c, _) = pair(3)
    say("one")
    let (_, d) = pair(5)
    say("other")
}
fn part() {
    let a = pair(7).0
    say("part")
    say("number")
    let c = ((w(11), w(12)), w(13)).0.1
    say("deep")
}
fn moved() -> (W, i64) {
    let t = (w(14), 3)
    let u = move t.0
    (move u, t.1)
}
fn main() {
    names()
    line()
    part()
    line()
    let r = moved()
    line()
}
