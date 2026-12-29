@derive(Copy)
type Body { x: Array[f64, 3], v: Array[f64, 3], mass: f64 }
fn step(inout all: Array[Body, 3], dt: f64) { for i in 0..3 { for j in i + 1..3 {
            var d: Array[f64, 3] = Array.filled(0.0)
            for k in 0..3 { d[k] = all[i].x[k] - all[j].x[k] }
            let r2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
            let mag = dt / (r2 * sqrt(r2))
            for k in 0..3 { all[i].v[k] -= d[k] * all[j].mass * mag
                all[j].v[k] += d[k] * all[i].mass * mag } } }
    for i in 0..3 { for k in 0..3 { all[i].x[k] += dt * all[i].v[k] } } }
fn energy(all: Array[Body, 3]) -> f64 { var e = 0.0
    for b in all[..] { e += 0.5 * b.mass * (b.v[0] * b.v[0] + b.v[1] * b.v[1] + b.v[2] * b.v[2]) }
    e }
fn start(x: f64, m: f64) -> Body { Body(x: [x, x * 2.0, 1.0], v: [0.0, 0.1, 0.0], mass: m) }
fn run(n: i64) -> f64 { var all = [start(0.0, 10.0), start(3.0, 1.0), start(-5.0, 0.5)]
    for _ in 0..n { step(&all, 0.01) }
    energy(all) }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{run(0)} {run(1000)}")
}
