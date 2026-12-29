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

type Log { name: i64, w: W }
impl Drop for Log { fn drop(inout self) { say("log")
        show(self.name)
        put(32) } }
fn log(n: i64) -> Log { Log(name: n, w: w(n + 100)) }
enum Slot { Free, Used(Log) }
fn go(c: bool) {
    let a = log(1)
    var s = Slot.Free
    if c { s = Slot.Used(move a) }
    say("mid")
    s = Slot.Free
    say("end")
}
fn arrays() {
    let a = [log(3), log(4)]
    let b = (log(5), [Slot.Free, Slot.Used(log(6))])
    say("end")
}
fn main() {
    go(true)
    line()
    go(false)
    line()
    arrays()
    line()
}
