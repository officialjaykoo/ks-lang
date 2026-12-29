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

type T { n: i64 }
fn deep(n: i64) -> i64 {
    var sum = 0
    for i in 0..3 {
        region r { let t = r.alloc(T(n: i))
            sum += t.with_ref(fn(x: T) -> i64 { x.n }) }
        if n > 0 { sum += deep(n - 1) }
    }
    sum
}
fn flat(n: i64) -> i64 {
    var sum = 0
    for i in 0..n { region r { let t = r.alloc(T(n: i))
            sum += t.with_ref(fn(x: T) -> i64 { x.n }) } }
    sum
}
fn main() { show(deep(3))
    put(32)
    show(flat(9))
    line() }
