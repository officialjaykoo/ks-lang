// What a function does to its parameters, for its callers.
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n < 0 { put(45) }
    let m = if n < 0 { -n } else { n }
    if m >= 10 { show(m / 10) }
    put((48 + m % 10).wrapping_to_i32())
}
fn line() { put(10) }

type P { n: i64, xs: List[i64] }
type Box2 { p: P, q: P }
impl Box2 {
    fn at(inout self, first: bool) -> inout P { if first { return self.p }
        self.q }
    fn seen(self) -> let P { self.p }
}
fn grow(inout b: Box2, first: bool) { b.at(first).xs.push(1) }
fn number(inout b: Box2) { b.at(true).n = 9 }
fn look(b: Box2) -> i64 { b.seen().n }
fn main() {
    var b = Box2(p: P(n: 1, xs: List.new()), q: P(n: 2, xs: List.new()))
    grow(&b, true)
    grow(&b, false)
    number(&b)
    show(look(b) * 100 + b.p.xs.len().wrapping_to_i64() * 10 + b.q.xs.len().wrapping_to_i64())
    line()
}
