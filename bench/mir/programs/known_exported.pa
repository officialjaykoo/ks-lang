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

@export("summary_twice") pub fn twice(n: i64) -> i64 { if n > 100 { n } else { helper(n) } }
fn helper(n: i64) -> i64 { show(n)
    put(32)
    twice(n * 3) }
fn main() { show(twice(2))
    line() }
