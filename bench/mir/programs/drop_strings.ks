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

fn text(n: i64) -> String { f"number {n}".to_string() }
fn joined(n: i64) -> String {
    var s = String.new()
    for i in 0..n { let t = text(i)
        s.push_str(t.as_str())
        if i == 2 { continue }
        s.push_str(",") }
    move s
}
fn chosen(n: i64) -> String {
    let a = text(1)
    let b = text(2)
    if n == 0 { move a } else if n == 1 { move b } else { text(3) }
}
fn pieces() -> usize { let all = [text(1), text(22), text(333)]
    var n = 0usize
    for s in all[..] { n += s.byte_len() }
    n }
fn main() {
    say(joined(4).as_str())
    line()
    for i in 0..3 { say(chosen(i).as_str()) }
    line()
    show(pieces().wrapping_to_i64())
    line()
}
