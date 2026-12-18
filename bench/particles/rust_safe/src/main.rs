// Problem 16: particles (Rust-safe baseline — idiomatic Vec<Particle> AoS with iterators).
// CLI: particles <count> <steps>

struct Particle {
    x: f64,
    y: f64,
    z: f64,
    vx: f64,
    vy: f64,
    vz: f64,
    mass: f64,
    charge: f32,
    flags: u32,
}

#[inline(never)]
fn advance(particles: &mut Vec<Particle>, dt: f64, steps: usize) {
    for _ in 0..steps {
        for p in particles.iter_mut() {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.z += p.vz * dt;
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(2_000_000);
    let steps: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(100);
    let dt: f64 = 0.015625; // exact power of two (1/64)

    let mut particles: Vec<Particle> = Vec::with_capacity(n);
    for i in 0..n {
        let fi = ((i % 1024) as f64) * 0.001;
        particles.push(Particle {
            x: fi,
            y: fi * 1.5 - 0.5,
            z: fi * 0.25 + 1.0,
            vx: 0.125 + fi * 0.0625,
            vy: -0.0625 + fi * 0.03125,
            vz: 0.03125 - fi * 0.015625,
            mass: 1.0 + fi * 0.5,
            charge: if (i & 1) == 0 { 1.0f32 } else { -1.0f32 },
            flags: (i as u32) & 0xFF,
        });
    }

    advance(&mut particles, dt, steps);

    let mut sum_pos = 0.0f64;
    for p in particles.iter() {
        sum_pos += p.x + p.y + p.z;
    }
    let meta = particles[0].mass + (particles[n - 1].charge as f64) + (particles[n - 1].flags as f64);
    println!("{:.9} {:.6}", sum_pos, meta);
}
