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

fn lanes(v: Simd[f64, 4]) {
    show((v.get(0) * 1000.0).truncated_to_i64())
    put(32)
    show((v.get(1) * 1000.0).truncated_to_i64())
    put(32)
    show((v.get(2) * 1000.0).truncated_to_i64())
    put(32)
    show((v.get(3) * 1000.0).truncated_to_i64())
    line()
}
fn main() {
    let a = Simd[f64, 4].from(1.5, -2.25, 9.0, 0.5)
    let b = Simd[f64, 4].from(4.0, 3.0, -1.0, 0.5)
    lanes(a.min(b))
    lanes(a.max(b))
    lanes(a.min_fast(b) + a.max_fast(b))
    lanes(a.abs().sqrt())
    lanes(a.floor() - a.ceil())
    lanes(a.round())
    lanes((b.abs().approx_recip_sqrt() * b.abs().sqrt() * Simd[f64, 4].splat(8.0)).round())
    lanes(a.mul_add(b, a))
    lanes(a.shuffle(3, 0, 0, 2))
    lanes(a.set(2, 7.0))
    lanes(-a / b)
    lanes(b.approx_recip().round())
    show((a.product() * 1000.0).truncated_to_i64())
    show((a.reduce_min() + a.reduce_max()).truncated_to_i64())
    line()
}
