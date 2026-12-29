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

enum E { One(W), Pair(W, W), Num(i64), Nothing }
fn e(n: i64) -> E { if n == 0 { E.One(w(1)) } else if n == 1 { E.Pair(w(2), w(3)) } else if n == 2 { E.Num(4) } else { E.Nothing } }
fn looks(x: E) -> i64 { match x { E.One(a) => a.n, E.Pair(a, b) => a.n + b.n, E.Num(n) => n, E.Nothing => 0 } }
fn takes(move x: E) -> i64 {
    let r = match x { E.One(a) => { say("one")
            eat(move a) }
        E.Pair(a, _) => { say("pair")
            a.n }
        _ => { say("other")
            0 } }
    say("end")
    r
}
fn of_moment(n: i64) -> i64 {
    let r = match e(n) { E.Pair(a, b) => eat(move b) + a.n, E.One(_) => 7, E.Num(k) => k, E.Nothing => 8 }
    say("end")
    r
}
fn gives(n: i64) -> W {
    let x = match e(n) { E.One(a) => move a, E.Pair(a, b) => if a.n > 5 { move a } else { move b }, _ => w(9) }
    say("given")
    move x
}
fn main() {
    for i in 0..4 { show(looks(e(i))) }
    line()
    for i in 0..4 { show(takes(e(i))) }
    line()
    for i in 0..4 { show(of_moment(i)) }
    line()
    for i in 0..4 { let x = gives(i) }
    line()
}
