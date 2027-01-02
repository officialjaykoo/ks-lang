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

fn go(n: i64) -> i64 {
    let a = w(1)
    if n == 0 { return a.n }
    let b = w(2)
    if n == 1 { return eat(move b) }
    {
        let c = w(3)
        if n == 2 { return c.n + a.n }
        if n == 3 { return look(move a) }
        let _ = eat(move a)
    }
    say("last")
    b.n
}
fn nested(n: i64) -> W {
    let a = w(4)
    let b = if n > 0 { let c = w(5)
        if n > 1 { return move c }
        move c } else { return move a }
    say("after")
    move b
}
fn main() {
    show(go(0))
    line()
    show(go(1))
    line()
    show(go(2))
    line()
    show(go(3))
    line()
    show(go(4))
    line()
    let x = nested(0)
    line()
    let y = nested(1)
    line()
    let z = nested(2)
    line()
}
