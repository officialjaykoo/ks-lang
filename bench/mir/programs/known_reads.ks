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
fn list(xs: Slice[i64]) -> List[i64] {
    var ys = List[i64].new()
    for x in xs { ys.push(x) }
    ys
}

fn links() -> List[u32] { var xs = List[u32].new()
    for x in [0u32, 2, 3, 0][..] { xs.push(x) }
    xs }
// These do nothing but read, but for the last one.
type T { keys: List[i64], left: List[u32] }
impl T {
    fn has(self, i: u32) -> bool { i != 0 && i.to_usize() < self.left.len() }
    fn next(self, i: u32) -> u32 { if self.has(i) { self.left[checked i.to_usize()] } else { 0 } }
}
fn depth(t: T, i: u32) -> i64 { if t.has(i) { depth(t, t.next(i)) + 1 } else { 0 } }
fn is_odd(n: i64) -> bool { if n == 0 { false } else { is_even(n - 1) } }
fn is_even(n: i64) -> bool { if n == 0 { true } else { is_odd(n - 1) } }
fn told(n: i64) -> bool { show(n)
    is_odd(n) }
fn main() {
    let t = T(keys: list([1, 2][..]), left: links())
    show(depth(t, 1))
    if told(7) && !is_even(3) { line() }
    show(t.keys[checked 1])
    line()
}
