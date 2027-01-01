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

trait Number { fn number(self) -> i64 }
impl Number for W { fn number(self) -> i64 { self.n } }
impl Number for Two { fn number(self) -> i64 { self.a.n * 10 + self.b.n } }
impl Number for i64 { fn number(self) -> i64 { self } }
impl Number for u8 { fn number(self) -> i64 { self.to_i64() } }
impl Number for bool { fn number(self) -> i64 { if self { 1 } else { 0 } } }
impl Number for String { fn number(self) -> i64 { self.byte_len().wrapping_to_i64() } }
impl [T: Number] Number for Option[T] { fn number(self) -> i64 { match self { Some(x) => x.number() + 1000, None => 7 } } }
type Pair[A, B] { a: A, b: B }
impl [A: Number, B: Number] Pair[A, B] {
    fn sum(self) -> i64 { self.a.number() * 100 + self.b.number() }
    fn turned(move self) -> Pair[B, A] { Pair(a: self.b, b: self.a) }
    fn first(move self) -> A { self.a }
}
impl [A: Number, B] Number for Pair[A, B] { fn number(self) -> i64 { self.a.number() } }
fn go[A: Number, B: Number](move a: A, move b: B) {
    let p = Pair(a: move a, b: move b)
    show(p.sum())
    let q = p.turned()
    show(q.sum())
    show(q.first().number())
}
fn main() {
    go(w(1), w(2))
    line()
    go(w(1), 2)
    line()
    go(1, w(2))
    line()
    go(3, 4u8)
    line()
    go(4u8, 3)
    line()
    go("ab".to_string(), Some(w(6)))
    line()
    go(Pair(a: w(7), b: 1), w(8))
    line()
}
