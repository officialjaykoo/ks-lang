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

fn run(f: fn(i64) -> i64, n: i64) -> i64 { f(n) }
fn main() {
    let xs = ints(13, 4)
    let by = 3
    let f = fn(k: i64) -> i64 {
        var out = ints(13, 0)
        let mine = ints(13, 4)
        let times = by
        vector for i in 0..mine.len() { out[checked i] = mine[i] * times + k }
        var s = 0
        for x in out { s = (s * 7 + x) % 10007 }
        s
    }
    show(run(f, 1))
    put(32)
    let t = par for r in 0..40usize reduce(+: 0) {
        var out = ints(9, 1)
        let mine = ints(9, 2)
        vector for i in 0..9usize { out[checked i] += mine[checked i] * 3 }
        out[checked r % 9]
    }
    show(t)
    line()
}
