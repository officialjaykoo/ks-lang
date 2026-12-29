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
fn list(xs: Slice[i64]) -> List[i64] {
    var ys = List[i64].new()
    for x in xs { ys.push(x) }
    ys
}

enum E { A(i64), B(List[i64]), C }
fn change(inout e: E) { e = E.C }
fn grow(inout e: E) { match e { E.B(xs) => { e = E.A(xs.len().wrapping_to_i64()) }
        _ => {} } }
fn read(e: E) -> i64 { match e { E.A(n) => n, E.B(xs) => xs[checked 0], E.C => -1 } }
fn main() {
    var e = E.B(list([6, 7][..]))
    show(read(e))
    grow(&e)
    show(read(e))
    change(&e)
    show(read(e))
    line()
}
