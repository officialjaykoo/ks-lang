fn length(x: f64, y: f64) -> f64 { sqrt(x * x + y * y) }
fn half(x: f32) -> f32 { x / 2.0 - 0.1 }
fn mean(xs: Slice[f64]) -> f64 {
    var t = 0.0
    for i in 0..xs.len() { t += xs[i] }
    t / xs.len().to_f64()
}
@fast_math
fn dot(xs: Slice[f64], ys: Slice[f64]) -> f64 {
    assert(xs.len() == ys.len())
    var t = 0.0
    for i in 0..xs.len() { t += xs[i] * ys[i] }
    t
}
fn clamp(x: f64) -> f64 { if x < 0.0 { 0.0 } else if x > 1.0 { 1.0 } else { -(-x) } }
fn main() {
    let io = BlockingIo.new()
    let a = [1.0, 2.5, -3.0, 4.0]
    io.println(f"{length(3.0, 4.0)} {half(3.0)} {mean(a[..])}")
    io.println(f"{dot(a[..], a[..])} {clamp(-1.0)} {clamp(0.25)} {clamp(7.0)}")
}
