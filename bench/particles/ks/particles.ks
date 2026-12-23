// Problem 16: particles (KS-Lang — identical struct & iterator loop to Rust-safe;
// the only difference is `@soa` on `type Particle`).
// CLI: particles <count> <steps>

@soa
type Particle {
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

fn advance(inout particles: List[Particle], dt: f64, steps: usize) {
    for _ in 0usize..steps {
        for m in particles.iter_mut() {
            m.with_mut(fn(inout p) {
                p.x += p.vx * dt
                p.y += p.vy * dt
                p.z += p.vz * dt
            })
        }
    }
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(2000000usize) } else { 2000000usize }
    let steps = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(100usize) } else { 100usize }
    let dt: f64 = 0.015625

    var particles = List[Particle].with_capacity(n)
    for i in 0usize..n {
        let fi = (i % 1024usize).to_f64() * 0.001
        let ch: f32 = if (i % 2usize) == 0usize { 1.0 } else { -1.0 }
        let fl: u32 = (i % 256usize).wrapping_to_u32()
        particles.push(Particle(
            x: fi,
            y: fi * 1.5 - 0.5,
            z: fi * 0.25 + 1.0,
            vx: 0.125 + fi * 0.0625,
            vy: -0.0625 + fi * 0.03125,
            vz: 0.03125 - fi * 0.015625,
            mass: 1.0 + fi * 0.5,
            charge: ch,
            flags: fl,
        ))
    }

    advance(&particles, dt, steps)

    var sum_pos = 0.0
    for p in particles.iter() {
        sum_pos += p.x + p.y + p.z
    }
    assert(particles.len() > 0usize)
    let last = particles.len() - 1usize
    let meta = particles[0usize].mass + particles[last].charge.to_f64() + particles[last].flags.to_f64()
    let line = f"{sum_pos:.9} {meta:.6}".to_string()
    io.println(line.as_str())
}
