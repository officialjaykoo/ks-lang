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

fn holds(k: i64) -> Box[fn(i64) -> i64] {
    let x = w(k)
    Box.new(fn [move x](n: i64) -> i64 => x.n * n)
}
type Table { fs: List[Box[fn(i64) -> i64]], name: W }
fn next(inout n: i64) -> i64 { n += 1
    n }
fn go() {
    var t = Table(fs: List.new(), name: w(99))
    for i in 1..4 { t.fs.push(holds(i)) }
    var n = 1
    show(t.fs[checked 0](5) + t.fs[checked 2](next(&n)))
    say(" ")
    var sum = 0
    for f in t.fs { sum += f(10) }
    show(sum)
    let last = t.fs.pop()
    say(" ")
    match last { Some(f) => show(f(7)), None => {} }
    say("end ")
}
fn main() {
    go()
    line()
}
