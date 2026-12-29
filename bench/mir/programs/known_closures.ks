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
fn all(xs: List[i64]) {
    for x in xs { show(x)
        put(32) }
    line()
}

fn run(f: fn() -> i64) -> i64 { f() + f() }
fn go(inout xs: List[i64]) -> i64 {
    let grow = fn[&xs]() -> i64 { xs.push(1)
        xs.len().wrapping_to_i64() }
    run(grow)
}
fn look(xs: List[i64]) -> i64 { run(fn() -> i64 { xs[checked 0] }) }
fn write(inout xs: List[i64]) -> i64 { run(fn[&xs]() -> i64 { xs[checked 0] += 5
        xs[checked 0] }) }
fn main() {
    var xs = list([4, 5][..])
    show(go(&xs))
    put(32)
    show(write(&xs))
    put(32)
    show(look(xs))
    line()
    all(xs)
}
