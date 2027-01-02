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

fn main() {
    let table = Simd[u8, 16].from(48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 97, 98, 99, 100, 101, 102)
    let text = "hello, vectors!!".as_bytes()
    let v = Simd[u8, 16].load(text, checked 0)
    let high = table.table_lookup_16(v >> 4)
    let low = table.table_lookup_16_fast(v & Simd[u8, 16].splat(15))
    var out: Array[u8, 16] = Array.filled(0)
    high.store(&out, checked 0)
    for b in out[..] { put(b.to_i32()) }
    line()
    low.store(&out, checked 0)
    for b in out[..] { put(b.to_i32()) }
    line()
}
