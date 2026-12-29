// Prints what each lane gives, for lengths of 0, below one vector, of whole vectors, and with a rest.
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n < 0 { put(45) }
    let m = if n < 0 { -n } else { n }
    if m >= 10 { show(m / 10) }
    put((48 + m % 10).wrapping_to_i32())
}
fn line() { put(10) }
fn ints(n: usize, by: i64) -> List[i64] {
    var xs = List[i64].new()
    for i in 0..n { xs.push(i.wrapping_to_i64() * by % 17 - 5) }
    xs
}

fn main() {
    let xs = ints(10, 1)
    var out = ints(10, 0)
    let far = xs.len() + 1
    vector for i in 0..far { out[checked i] = xs[checked i] }
}
