// Problem 16: particles (Rust-best reference — manual SoA in 100% safe Rust).
// CLI: particles <count> <steps>

struct ParticlesSoa {
    x: Vec<f64>,
    y: Vec<f64>,
    z: Vec<f64>,
    vx: Vec<f64>,
    vy: Vec<f64>,
    vz: Vec<f64>,
    mass: Vec<f64>,
    charge: Vec<f32>,
    flags: Vec<u32>,
}

#[inline(never)]
fn advance(ps: &mut ParticlesSoa, dt: f64, steps: usize) {
    for _ in 0..steps {
        for (x, vx) in ps.x.iter_mut().zip(ps.vx.iter()) {
            *x += *vx * dt;
        }
        for (y, vy) in ps.y.iter_mut().zip(ps.vy.iter()) {
            *y += *vy * dt;
        }
        for (z, vz) in ps.z.iter_mut().zip(ps.vz.iter()) {
            *z += *vz * dt;
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(2_000_000);
    let steps: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(100);
    let dt: f64 = 0.015625;

    let mut ps = ParticlesSoa {
        x: Vec::with_capacity(n),
        y: Vec::with_capacity(n),
        z: Vec::with_capacity(n),
        vx: Vec::with_capacity(n),
        vy: Vec::with_capacity(n),
        vz: Vec::with_capacity(n),
        mass: Vec::with_capacity(n),
        charge: Vec::with_capacity(n),
        flags: Vec::with_capacity(n),
    };
    for i in 0..n {
        let fi = ((i % 1024) as f64) * 0.001;
        ps.x.push(fi);
        ps.y.push(fi * 1.5 - 0.5);
        ps.z.push(fi * 0.25 + 1.0);
        ps.vx.push(0.125 + fi * 0.0625);
        ps.vy.push(-0.0625 + fi * 0.03125);
        ps.vz.push(0.03125 - fi * 0.015625);
        ps.mass.push(1.0 + fi * 0.5);
        ps.charge.push(if (i & 1) == 0 { 1.0f32 } else { -1.0f32 });
        ps.flags.push((i as u32) & 0xFF);
    }

    advance(&mut ps, dt, steps);

    let mut sum_pos = 0.0f64;
    for i in 0..n {
        sum_pos += ps.x[i] + ps.y[i] + ps.z[i];
    }
    let meta = ps.mass[0] + (ps.charge[n - 1] as f64) + (ps.flags[n - 1] as f64);
    println!("{:.9} {:.6}", sum_pos, meta);
}
