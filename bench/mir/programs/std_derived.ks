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

@derive(Eq, Ord, Hash, Copyable, Show)
type Key { name: String, n: i64, kind: K }
@derive(Eq, Ord, Hash, Copyable, Show)
enum K { None, One(i64), Two(a: bool, b: Str) }
fn key(n: i64) -> Key { Key(name: f"k{n % 3}".to_string(), n: n % 2, kind: if n % 4 == 0 { K.None } else if n % 4 == 1 { K.One(n) } else { K.Two(a: n > 5, b: "z") }) }
fn go() {
    var all = List[Key].new()
    for i in 0..8 { all.push(key(i)) }
    all.sort()
    for x in all { say(f"{x}".to_string().as_str()) }
    var m = Map[Key, i64].new()
    for x in all { let _ = m.insert(x.copy(), x.n) }
    show(m.len().wrapping_to_i64())
    show(if key(1) == key(1) && key(1) != key(2) && key(1) < key(2) { 1 } else { 0 })
}
fn main() {
    go()
    line()
}
