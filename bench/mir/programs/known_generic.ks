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
fn all(xs: List[i64]) {
    for x in xs { show(x)
        put(32) }
    line()
}

// One instance makes the list longer, and the other does not.
trait Step { fn step(self, inout xs: List[i64]) }
type Grow { n: i64 }
type Keep { n: i64 }
impl Step for Grow { fn step(self, inout xs: List[i64]) { xs.push(self.n) } }
impl Step for Keep { fn step(self, inout xs: List[i64]) { xs[checked 0] += self.n } }
fn run[T: Step](t: T, inout xs: List[i64], n: i64) { if n > 0 { t.step(&xs)
        run[T](t, &xs, n - 1) } }
fn main() {
    var xs = list([1][..])
    run(Keep(n: 2), &xs, 3)
    all(xs)
    run(Grow(n: 4), &xs, 3)
    all(xs)
}
