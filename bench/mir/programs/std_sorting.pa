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
    var a = List[i64].new()
    var x = 17
    for _ in 0..200 { x = (x * 1103 + 12345) % 10007
        a.push(x) }
    var b = a.clone()
    var c = a.clone()
    a.sort()
    b.sort_by(fn(x, y) => x > y)
    c.sort_by_key(fn(x) => x % 100)
    var sum = 0
    for i in 0..a.len() { sum = (sum * 31 + a[i] * 7 + b[checked i] * 3 + c[checked i]) % 1000003 }
    show(sum)
    show(match a.binary_search(a[checked 50]) { Ok(_) => 1, Err(_) => 0 })
}
fn owned() {
    var a = List[W].new()
    for i in 0..30 { a.push(w(i * 7 % 31)) }
    a.sort_by(fn(x, y) => x.n < y.n)
    say("sorted")
    for x in a { show(x.n) }
}
fn main() {
    go()
    line()
    owned()
    line()
}
