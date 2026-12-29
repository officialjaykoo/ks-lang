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

fn go(xs: List[i64], inout out: Array[i64, 24], from: i64, to: i64) {
    var all = 0
    vector for i in from..to { var x = i * i
        if x > 3 { x -= from } }
    for i in from..to { all += i * i }
    let (first, last) = (from.wrapping_to_usize(), to.wrapping_to_usize())
    vector for i in first..last { out[checked i] = xs[checked i] + all }
}
fn main() {
    let xs = ints(24, 1)
    for n in [0, 2, 4, 7, 24][..] {
        var out: Array[i64, 24] = Array.filled(0)
        go(xs, &out, n / 2, n)
        go(xs, &out, n, n / 2)
        for x in out[..] { show(x)
            put(32) }
        line()
    }
}
