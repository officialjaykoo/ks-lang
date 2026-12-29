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

fn go(n: i64) -> Result[i64, i64] {
    let a = w(1)
    errdefer { say("undo a") }
    if n == 0 { return Err(1) }
    if n == 1 { return Ok(2) }
    let b = make(n - 2)
    errdefer { say("undo b") }
    let c = step(n)?
    {
        errdefer { say("inner") }
        if n == 4 { return Err(5) }
        say("in")
    }
    if n == 5 { Err(6) } else { Ok(c) }
}
fn step(n: i64) -> Result[i64, i64] { if n == 3 { Err(3) } else { Ok(n) } }
fn shown(r: Result[i64, i64]) { match r { Ok(v) => { say("ok")
            show(v) }
        Err(e) => { say("err")
            show(e) } } }
fn owned(n: i64) -> Result[W, W] {
    let a = w(7)
    errdefer { say("undo") }
    let b = make(n)?
    if n == 2 { return Err(move a) }
    Ok(move b)
}
fn main() {
    for i in 0..7 { shown(go(i)) }
    line()
    for i in 0..4 { let r = owned(i) }
    line()
}
