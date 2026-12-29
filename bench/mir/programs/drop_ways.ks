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

fn some(c: bool) {
    let x = w(1)
    let y = w(2)
    if c { let _ = eat(move x) }
    say("joined")
}
fn other(n: i64) {
    let x = w(3)
    let y = w(4)
    if n == 0 { let _ = eat(move x) } else if n == 1 { let _ = eat(move y) } else if n == 2 { let _ = both(move x, move y) }
    say("joined")
}
fn exit(n: i64) -> i64 {
    let x = w(5)
    if n > 0 { let _ = eat(move x) }
    if n > 1 { return 1 }
    say("end")
    2
}
fn chosen(c: bool) {
    let x = w(6)
    let y = if c { move x } else { w(7) }
    say("chosen")
    show(y.n)
}
fn main() {
    some(true)
    line()
    some(false)
    line()
    other(0)
    line()
    other(1)
    line()
    other(2)
    line()
    other(3)
    line()
    show(exit(0))
    line()
    show(exit(1))
    line()
    show(exit(2))
    line()
    chosen(true)
    line()
    chosen(false)
    line()
}
