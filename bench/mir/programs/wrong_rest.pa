// Errors of the prover next to others: only in functions that reach none of these.
fn bad() -> i64 { missing }
fn calls_bad(xs: List[i64]) -> i64 {
    let _ = bad()
    xs[7]
}
fn calls_that(xs: List[i64]) -> i64 { calls_bad(xs) + xs[8] }
fn is_alone(xs: List[i64], i: usize) -> i64 { xs[i] }
fn divides(a: i64, b: i64) -> i64 { a / b }
fn in_closure(xs: List[i64]) -> i64 {
    let f = fn(i: usize) -> i64 => xs[i]
    f(2)
}
fn in_wrong_closure(xs: List[i64]) -> i64 {
    let f = fn(i: usize) -> i64 => xs[i] + bad()
    f(2) + xs[3]
}
fn in_loop(xs: List[i64], inout ys: List[i64]) {
    par for i in 0usize..ys.len() { ys[i] = xs[i] }
}
fn needs(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn does_not_say(xs: List[i64], i: usize) -> i64 { needs(xs, i) + needs(xs, checked i) }
fn at_one_place(xs: List[i64], i: usize) -> bool { xs[i] == "a" }
type T { xs: List[i64] }
impl T {
    fn right(self) -> i64 { self.xs[0] }
    fn wrong(self) -> i64 { self.xs[0] + self.ys[0] }
}
fn main() {
    let xs = List[i64].new()
    let _ = calls_that(xs)
}
