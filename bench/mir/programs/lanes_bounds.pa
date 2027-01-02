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
fn all(xs: List[i64]) {
    for x in xs { show(x)
        put(32) }
    line()
}
fn ints(n: usize, by: i64) -> List[i64] {
    var xs = List[i64].new()
    for i in 0..n { xs.push(i.wrapping_to_i64() * by % 17 - 5) }
    xs
}

fn main() {
    var xs = ints(20, 1)
    let far = xs.len() - 13
    vector for i in 3..3usize { xs[checked i] = 100 }
    vector for i in far..2usize { xs[checked i] = 100 }
    vector for (width: 8) i in 2..19usize { xs[checked i] *= 2 }
    all(xs)
}
