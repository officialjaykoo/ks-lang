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

fn take(move x: Option[(W, Option[W])]) -> i64 {
    match x { Some((a, Some(b))) => { say("both")
            eat(move b) }
        Some((_, None)) => { say("one")
            1 }
        None => 2 }
}
fn build(n: i64) -> Option[(W, Option[W])] { if n == 0 { None } else if n == 1 { Some((w(1), None)) } else { Some((w(2), Some(w(3)))) } }
fn whole(move x: Option[Two]) -> Option[W] {
    match x { Some(Two(a, b: _)) => Some(move a), None => None }
}
fn some_ways(n: i64) {
    let x = build(n)
    if n > 1 { match x { Some((a, b)) => { let _ = eat(move a) }
        None => {} } }
    say("end")
}
fn exits(n: i64) -> Option[i64] {
    let k = w(8)
    let r = match build(n) { Some((a, Some(b))) => { let _ = give(b.n - 3)?
            1 }
        Some((a, None)) => return Some(eat(move a)),
        None => 4 }
    say("on")
    Some(r)
}
fn main() {
    for i in 0..3 { show(take(build(i))) }
    line()
    let a = whole(Some(two(5)))
    line()
    let b = whole(None)
    line()
    for i in 0..3 { some_ways(i) }
    line()
    for i in 0..3 { let r = exits(i) }
    line()
}
