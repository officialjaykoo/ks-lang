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

trait Area { fn area(self) -> i64
    fn name(self) -> String { "shape".to_string() }
    fn both(self) -> String { f"{self.name()} {self.area()}".to_string() } }
type Sq { w: W }
@derive(Copy)
type Re { a: i64, b: i64 }
impl Area for Sq { fn area(self) -> i64 { self.w.n * self.w.n } }
impl Area for Re { fn area(self) -> i64 { self.a * self.b }
    fn name(self) -> String { "re".to_string() } }
fn largest[T: Area](list: List[T]) -> i64 { var most = 0
    for x in list { if x.area() > most { most = x.area() }
        say(x.both().as_str()) }
    most }
fn main() {
    { var list = List[Sq].new()
        for i in 2..5 { list.push(Sq(w: w(i))) }
        show(largest(list)) }
    line()
    { var list = List[Re].new()
        list.push(Re(a: 2, b: 3))
        show(largest(list)) }
    line()
}
