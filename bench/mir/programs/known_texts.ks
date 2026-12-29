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

fn add(inout s: String, n: i64) { if n > 0 { s.push_str("ab")
        add(&s, n - 1) } }
fn clear(inout s: String) { s.clear() }
fn size(s: String) -> i64 { s.byte_len().wrapping_to_i64() }
fn sort(inout xs: List[String]) { xs.sort() }
fn main() {
    var s = String.new()
    add(&s, 4)
    show(size(s))
    clear(&s)
    show(size(s))
    var xs = List[String].new()
    xs.push("bcd".to_string())
    xs.push("a".to_string())
    sort(&xs)
    show(size(xs[checked 0]))
    line()
}
