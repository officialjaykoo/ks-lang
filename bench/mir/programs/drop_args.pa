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

fn three(move a: W, b: W, move c: W) -> i64 { a.n + b.n + c.n }
fn order() { show(three(w(1), w(2), w(3))) }
fn exits(n: i64) -> Option[i64] {
    let k = w(4)
    let x = w(5)
    let r = three(move x, w(6), w(give(n)?))
    say("on")
    Some(r)
}
fn leaves(n: i64) -> i64 {
    for i in 0..3 {
        let x = w(10 + i)
        let r = both(move x, if i == n { break } else { w(20 + i) })
        show(r)
    }
    say("end")
    0
}
fn blocks() {
    let x = w(30)
    let t = two(31)
    let a = look({ move x })
    say("a")
    let b = look({ move t.b })
    say("b")
    let c = ({ let u = two(33)
        move u.b }).get()
    say("c")
    show(a + b + c)
}
fn main() {
    order()
    line()
    let a = exits(0)
    line()
    let b = exits(7)
    line()
    show(leaves(0))
    line()
    show(leaves(2))
    line()
    blocks()
    line()
}
