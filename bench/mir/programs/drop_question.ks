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

fn first(n: i64) -> Option[i64] {
    let a = w(1)
    let r = both(w(2), w(give(n)?))
    say("on")
    Some(r)
}
fn second(n: i64, m: i64) -> Result[i64, W] {
    let a = make(n)?
    let b = w(3)
    let c = Two(a: w(4), b: make(m)?)
    say("on")
    Ok(a.n + eat(move c.b))
}
fn whole(n: i64) -> Result[W, W] {
    let r = make(n)
    say("made")
    let v = r?
    say("good")
    Ok(move v)
}
fn list(n: i64) -> Option[Array[W, 3]] { Some([w(5), w(give(n)?), w(6)]) }
fn shown(r: Result[i64, W]) { match r { Ok(v) => show(v), Err(e) => { say("err")
        show(e.n) } } }
fn main() {
    let a = first(0)
    line()
    let b = first(9)
    line()
    shown(second(0, 1))
    line()
    shown(second(1, 0))
    line()
    shown(second(7, 8))
    line()
    let c = whole(0)
    line()
    let d = whole(1)
    line()
    let e = list(0)
    line()
    let f = list(7)
    line()
}
