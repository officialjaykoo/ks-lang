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

fn bytes(xs: List[u8], inout out: List[u8]) {
    let n = xs.len()
    assert(out.len() == n)
    vector for (width: 16) i in 0..n { let x = xs[i]
        out[i] = if x >= 97 && x <= 122 { x - 32 } else { x } }
}
fn halves(xs: Slice[f32], inout out: Array[f32, 11]) {
    assert(xs.len() == 11)
    vector for (width: 8) i in 0..11usize { out[i] = xs[i] * 0.5 }
}
fn main() {
    let text = "The quick brown fox jumps over 13 lazy dogs"
    for n in [0usize, 5, 16, 32, 43][..] {
        var xs = List[u8].new()
        var out = List[u8].new()
        for i in 0..n { xs.push(text.as_bytes()[checked i])
            out.push(0) }
        bytes(xs, &out)
        for b in out { put(b.to_i32()) }
        line()
    }
    let fs = List[f32].filled(11, 3.0)
    var hs: Array[f32, 11] = Array.filled(0.0)
    halves(fs[..], &hs)
    for h in hs[..] { show((h * 10.0).truncated_to_i64()) }
    line()
}
