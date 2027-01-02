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

fn fill() -> List[W] {
    var l = List[W].new()
    for i in 0..4 { l.push(w(i)) }
    move l
}
fn changes() {
    var l = fill()
    l[checked 1] = w(10)
    say("set")
    let last = l.pop()
    say("popped")
    let gone = l.remove(checked 0)
    say("removed")
    l.clear()
    say("cleared")
}
fn goes() {
    for x in fill().into_iter() {
        if x.n == 1 { continue }
        if x.n == 2 { break }
        say("body")
    }
    say("end")
}
fn looks() {
    let l = fill()
    var t = 0
    for x in l { t += x.n }
    show(t)
}
fn both_lists(c: bool) {
    let l = fill()
    var all = List[List[W]].new()
    if c { all.push(move l) }
    say("end")
}
fn main() {
    changes()
    line()
    goes()
    line()
    looks()
    line()
    both_lists(true)
    line()
    both_lists(false)
    line()
}
