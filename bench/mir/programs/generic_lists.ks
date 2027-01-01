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
type Stack[T] { items: List[T], most: usize }
impl [T: Number] Stack[T] {
    fn new(most: usize) -> Stack[T] { Stack(items: List[T].new(), most: most) }
    fn push(inout self, move x: T) -> Option[T] { if self.items.len() == self.most { return Some(move x) }
        self.items.push(move x)
        None }
    fn total(self) -> i64 { var n = 0
        for x in self.items { n = n * 3 + x.number() }
        n }
}
fn go[T: Number](make: fn(i64) -> T) {
    var s = Stack[T].new(3)
    for i in 0..4 { match s.push(make(i)) { Some(x) => { say("full")
        show(x.number()) }, None => {} } }
    show(s.total())
}
fn main() {
    go(fn(i) => w(i))
    line()
    go(fn(i) => i * 2)
    line()
    go(fn(i) => f"{i * 40}".to_string())
    line()
    go(fn(i) => i.wrapping_to_u8())
    line()
    go(fn(i) => if i == 1 { Option[W].None } else { Some(w(i)) })
    line()
}
