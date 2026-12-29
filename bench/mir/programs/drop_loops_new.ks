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

fn renew() {
    var x = w(1)
    for i in 0..3 {
        let _ = eat(move x)
        x = w(10 + i)
    }
    say("end")
}
fn some_turns() {
    var x = w(2)
    for i in 0..4 {
        if i % 2 == 0 { x = w(20 + i) }
        say("turn")
    }
    say("end")
}
fn leaves(n: i64) {
    let x = w(3)
    var i = 0
    while true {
        if i == n { let _ = eat(move x)
            break }
        i += 1
        if i == 3 { break }
    }
    say("end")
}
fn build() -> W {
    var best = w(0)
    for i in 1..4 { let c = w(i * 7 % 5)
        if c.n > best.n { best = move c } }
    move best
}
fn main() {
    renew()
    line()
    some_turns()
    line()
    leaves(1)
    line()
    leaves(5)
    line()
    let b = build()
    line()
}
