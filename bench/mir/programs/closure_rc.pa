use std.rc.Rc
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
    var a = Rc.new(two(1))
    show(a.with_ref(fn(t) => t.a.n * 10 + t.b.n))
    a.with_ref(fn(t) { show(t.b.n) })
    let r = a.get_mut(fn(inout t) { t.a = w(5)
        t.a.n })
    show(r.unwrap())
    let b = a.clone()
    let none = a.get_mut(fn(inout t) { t.a = w(6)
        t.a.n })
    say(if none.is_none() { "none" } else { "some" })
    show(b.with_ref(fn(t) => t.a.n))
    say("end ")
}
fn numbers() {
    var a = Rc.new([1, 2, 3])
    var b = a.clone()
    b.make_mut(fn(inout x) { x[1] = 20 })
    show(a.with_ref(fn(x) => x[1]) * 100 + b.with_ref(fn(x) => x[1]))
}
fn main() {
    go()
    line()
    numbers()
    line()
}
