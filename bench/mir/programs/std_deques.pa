use std.collections.Deque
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
    var d = Deque[W].new()
    for i in 0..5 { d.push_back(w(i))
        d.push_front(w(i + 10)) }
    show(d.pop_front().unwrap().end())
    show(d.pop_back().unwrap().end())
    match d.front() { Some(x) => show(x.n), None => {} }
    say("rest")
    for x in d.iter() { show(x.n) }
    say("end")
}
fn small() {
    var d = Deque[i64].with_capacity(2)
    var sum = 0
    for i in 0..50 { d.push_back(i)
        if i % 3 == 0 { sum += d.pop_front().unwrap_or(0) * i } }
    show(sum)
}
fn main() {
    go()
    line()
    small()
    line()
}
