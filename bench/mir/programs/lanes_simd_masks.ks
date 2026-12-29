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

fn main() {
    let a = Simd[i32, 8].from(1, 2, 3, 4, 5, 6, 7, 8)
    let b = Simd[i32, 8].splat(4)
    let m = a < b
    let k = a == b
    show(m.to_bitmask().wrapping_to_i64())
    put(32)
    show(((m | k) ^ k).to_bitmask().wrapping_to_i64() + (!m).to_bitmask().wrapping_to_i64())
    put(32)
    show(if m.any() { 1 } else { 0 })
    show(if m.all() { 1 } else { 0 })
    show(if (m & k).any() { 1 } else { 0 })
    let c = m.select(a, b)
    show(c.sum().to_i64())
    put(32)
    show((c << 2).sum().to_i64() + (a >> 1).sum().to_i64() + (a & b).sum().to_i64())
    line()
}
