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

type Holder { data: List[i64], few: Array[i64, 8] }
fn next(inout n: usize) -> usize { n += 1
    n }
fn part(xs: Slice[i64], i: usize) -> Simd[i64, 4] { Simd[i64, 4].load(xs, checked i) }
fn main() {
    var h = Holder(data: ints(12, 3), few: [1, 2, 3, 4, 5, 6, 7, 8])
    var n = 0usize
    let a = Simd[i64, 4].load(h.data, checked next(&n))
    let b = Simd[i64, 4].load(h.few, checked next(&n))
    (a + b).store(&h.data, checked next(&n) + 2)
    (a - b).store(&h.few, checked 4)
    a.store(&h.data, checked 0)
    all(h.data)
    for x in h.few[..] { show(x)
        put(32) }
    line()
    show(part(h.data[..], 8).sum())
    var rows = List[List[i64]].new()
    for i in 0..3 { rows.push(ints(6, i)) }
    part(rows[checked n - 1][..], 1).store(&rows[checked n - 2], checked 2)
    for row in rows { all(row) }
    unsafe {
        let c = Simd[i64, 4].load_unchecked(h.data, 2)
        c.store_unchecked(&h.data, 6)
    }
    all(h.data)
    let _ = part(h.data[..], 9)
}
