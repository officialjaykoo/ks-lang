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

@soa type P { x: i64, y: i64 }
type S { a: List[P], b: List[P] }
fn move_all(inout ps: List[P], by: i64) { for i in 0..ps.len() { ps[i].x += by } }
fn add(inout ps: List[P]) { ps.push(P(x: 1, y: 2)) }
fn turn(inout s: S) { swap(&s.a, &s.b) }
fn step(inout s: S) { move_all(&s.a, 3) }
fn main() {
    var s = S(a: List.new(), b: List.new())
    add(&s.a)
    add(&s.a)
    step(&s)
    turn(&s)
    show(s.b[checked 0].x * 10 + s.a.len().wrapping_to_i64())
    line()
}
