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

type Pair[T] { a: T, b: T }
fn swap_parts[T](move p: Pair[T]) -> Pair[T] { Pair(a: move p.b, b: move p.a) }
fn pick[T](move p: Pair[T], c: bool) -> T { if c { return move p.a }
    move p.b }
fn keep[T](move x: T, n: i64) -> Option[T] {
    if n == 0 { return None }
    let k = give(n - 1)?
    Some(move x)
}
fn main() {
    let a = swap_parts(Pair(a: w(1), b: w(2)))
    line()
    let b = pick(Pair(a: w(3), b: w(4)), true)
    line()
    let c = pick(Pair(a: w(5), b: w(6)), false)
    line()
    show(pick(Pair(a: 7, b: 8), false))
    line()
    let d = keep(w(9), 0)
    line()
    let e = keep(w(10), 1)
    line()
    let f = keep(w(11), 2)
    line()
}
