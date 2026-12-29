// Two parameters of the same type, of which no field leads to a list of another field.
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
type S { xs: List[i64], n: i64 }
fn low(inout a: S, inout b: S) { swap(&a.xs, &b.xs) }
fn high(inout a: S, inout b: S) { low(&a, &b) }
fn one(inout a: S) { a.xs.push(1) }
fn made(inout a: S) -> S {
    var b = S(xs: List.new(), n: 0)
    high(&a, &b)
    b
}
fn main() {
    var a = S(xs: List.new(), n: 1)
    var b = S(xs: List.new(), n: 2)
    one(&a)
    one(&a)
    high(&a, &b)
    put((48 + b.xs.len().wrapping_to_i64()).wrapping_to_i32())
    let c = made(&b)
    put((48 + a.xs.len().wrapping_to_i64() + b.xs.len().wrapping_to_i64()).wrapping_to_i32())
    put((48 + c.xs.len().wrapping_to_i64()).wrapping_to_i32())
    put(10)
}
