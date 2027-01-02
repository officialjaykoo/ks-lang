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

// A `drop` calls the function that drops the value.
type Node { n: i64, next: Option[Box[Node]] }
type Guard { n: i64 }
impl Drop for Guard { fn drop(inout self) { if self.n > 0 { step(self.n - 1) } } }
fn step(n: i64) { show(n)
    let _g = Guard(n: n) }
fn chain(n: i64) -> Option[Box[Node]] { if n == 0 { None } else { Some(Box.new(Node(n: n, next: chain(n - 1)))) } }
fn main() {
    step(4)
    line()
    let c = chain(5)
    match c { Some(_) => show(1), None => {} }
    line()
}
