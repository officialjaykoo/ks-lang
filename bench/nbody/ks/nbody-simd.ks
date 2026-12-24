// n-body edge benchmark in safe KS-Lang using portable Simd[f64, 4] (Stage 4.0 step 8b)
//
// Layout: Sun (body 0) in scalar f64; the 4 planets (Jupiter, Saturn, Uranus, Neptune)
// packed in SoA Simd[f64, 4] vectors (px, py, pz, vx, vy, vz, pm).
// All 10 pairwise interactions per step reduce to 3 Simd[f64, 4] kernels:
//   1. Sun vs 4 planets (4 pairs, 0 shuffles)
//   2. Cyclic-adjacent planet pairs via shuffle(1, 2, 3, 0) (4 pairs)
//   3. Diagonal planet pairs via shuffle(2, 3, 0, 1) (2 pairs + symmetric reactions)
// Uses `approx_recip_sqrt` (f32 estimate and one higher-order step, as Rust-best) and zero unsafe.

type System {
    x0: f64,
    y0: f64,
    z0: f64,
    vx0: f64,
    vy0: f64,
    vz0: f64,
    m0: f64,
    px: Simd[f64, 4],
    py: Simd[f64, 4],
    pz: Simd[f64, 4],
    vx: Simd[f64, 4],
    vy: Simd[f64, 4],
    vz: Simd[f64, 4],
    pm: Simd[f64, 4],
}

fn init_system() -> System {
    let pi = 3.141592653589793
    let solar_mass = 4.0 * pi * pi
    let days_per_year = 365.24

    let px = Simd[f64, 4].from(
        4.84143144246472090e+00,
        8.34336671824457987e+00,
        1.28943695621391310e+01,
        1.53796971148509165e+01,
    )
    let py = Simd[f64, 4].from(
        -1.16032004402742839e+00,
        4.12479856412430479e+00,
        -1.51111514016986312e+01,
        -2.59193146099879641e+01,
    )
    let pz = Simd[f64, 4].from(
        -1.03622044471123109e-01,
        -4.03523417114321381e-01,
        -2.23307578892655734e-01,
        1.79258772950371181e-01,
    )

    let vx = Simd[f64, 4].from(
        1.66007664274403694e-03 * days_per_year,
        -2.76742510726862411e-03 * days_per_year,
        2.96460137564761618e-03 * days_per_year,
        2.68067772490389322e-03 * days_per_year,
    )
    let vy = Simd[f64, 4].from(
        7.69901118419740425e-03 * days_per_year,
        4.99852801234917238e-03 * days_per_year,
        2.37847173959480950e-03 * days_per_year,
        1.62824170038242295e-03 * days_per_year,
    )
    let vz = Simd[f64, 4].from(
        -6.90460016972063023e-05 * days_per_year,
        2.30417297573763929e-05 * days_per_year,
        -2.96589568540237556e-05 * days_per_year,
        -9.51592254519715870e-05 * days_per_year,
    )

    let pm = Simd[f64, 4].from(
        9.54791938424326609e-04 * solar_mass,
        2.85885980666130812e-04 * solar_mass,
        4.36624404335156298e-05 * solar_mass,
        5.15138902046611451e-05 * solar_mass,
    )

    let vx0 = -(vx * pm).sum() / solar_mass
    let vy0 = -(vy * pm).sum() / solar_mass
    let vz0 = -(vz * pm).sum() / solar_mass

    System(
        x0: 0.0,
        y0: 0.0,
        z0: 0.0,
        vx0: vx0,
        vy0: vy0,
        vz0: vz0,
        m0: solar_mass,
        px: px,
        py: py,
        pz: pz,
        vx: vx,
        vy: vy,
        vz: vz,
        pm: pm,
    )
}

fn energy(s: System) -> f64 {
    let xs: Array[f64, 5] = [s.x0, s.px.get(0), s.px.get(1), s.px.get(2), s.px.get(3)]
    let ys: Array[f64, 5] = [s.y0, s.py.get(0), s.py.get(1), s.py.get(2), s.py.get(3)]
    let zs: Array[f64, 5] = [s.z0, s.pz.get(0), s.pz.get(1), s.pz.get(2), s.pz.get(3)]
    let vxs: Array[f64, 5] = [s.vx0, s.vx.get(0), s.vx.get(1), s.vx.get(2), s.vx.get(3)]
    let vys: Array[f64, 5] = [s.vy0, s.vy.get(0), s.vy.get(1), s.vy.get(2), s.vy.get(3)]
    let vzs: Array[f64, 5] = [s.vz0, s.vz.get(0), s.vz.get(1), s.vz.get(2), s.vz.get(3)]
    let ms: Array[f64, 5] = [s.m0, s.pm.get(0), s.pm.get(1), s.pm.get(2), s.pm.get(3)]

    var e = 0.0
    for i in 0..5 {
        let vx = vxs[i]
        let vy = vys[i]
        let vz = vzs[i]
        e += 0.5 * ms[i] * (vx * vx + vy * vy + vz * vz)
        for j in (i + 1)..5 {
            let dx = xs[i] - xs[j]
            let dy = ys[i] - ys[j]
            let dz = zs[i] - zs[j]
            let dist = sqrt(dx * dx + dy * dy + dz * dz)
            e -= (ms[i] * ms[j]) / dist
        }
    }
    e
}

@fast_math
fn advance(inout s: System, n: i64, dt: f64) {
    var x0 = s.x0
    var y0 = s.y0
    var z0 = s.z0
    var vx0 = s.vx0
    var vy0 = s.vy0
    var vz0 = s.vz0
    let m0 = s.m0
    let m0_v = Simd[f64, 4].splat(m0)

    var px = s.px
    var py = s.py
    var pz = s.pz
    var vx = s.vx
    var vy = s.vy
    var vz = s.vz
    let pm = s.pm
    let pm_rot1 = pm.shuffle(1, 2, 3, 0)
    let pm_rot2 = pm.shuffle(2, 3, 0, 1)
    let dt_v = Simd[f64, 4].splat(dt)

    for _ in 0..n {
        // 1. Sun (body 0) vs 4 planets (bodies 1..4): 4 pairs
        let dx0 = Simd[f64, 4].splat(x0) - px
        let dy0 = Simd[f64, 4].splat(y0) - py
        let dz0 = Simd[f64, 4].splat(z0) - pz
        let d2_0 = dx0.mul_add(dx0, dy0.mul_add(dy0, dz0 * dz0))
        let inv0 = d2_0.approx_recip_sqrt()
        let mag0 = (inv0 * inv0 * inv0) * dt_v

        let pm_mag0 = pm * mag0
        vx0 -= (dx0 * pm_mag0).sum()
        vy0 -= (dy0 * pm_mag0).sum()
        vz0 -= (dz0 * pm_mag0).sum()

        let m0_mag0 = m0_v * mag0
        vx = dx0.mul_add(m0_mag0, vx)
        vy = dy0.mul_add(m0_mag0, vy)
        vz = dz0.mul_add(m0_mag0, vz)

        // 2. Cyclic-adjacent planet pairs: (1,2), (2,3), (3,4), (4,1)
        let dx1 = px - px.shuffle(1, 2, 3, 0)
        let dy1 = py - py.shuffle(1, 2, 3, 0)
        let dz1 = pz - pz.shuffle(1, 2, 3, 0)
        let d2_1 = dx1.mul_add(dx1, dy1.mul_add(dy1, dz1 * dz1))
        let inv1 = d2_1.approx_recip_sqrt()
        let mag1 = (inv1 * inv1 * inv1) * dt_v

        let mi_mag1 = pm * mag1
        let mj_mag1 = pm_rot1 * mag1
        vx = vx - dx1 * mj_mag1 + (dx1 * mi_mag1).shuffle(3, 0, 1, 2)
        vy = vy - dy1 * mj_mag1 + (dy1 * mi_mag1).shuffle(3, 0, 1, 2)
        vz = vz - dz1 * mj_mag1 + (dz1 * mi_mag1).shuffle(3, 0, 1, 2)

        // 3. Diagonal planet pairs: (1,3), (2,4) plus their symmetric reactions (3,1), (4,2)
        let dx2 = px - px.shuffle(2, 3, 0, 1)
        let dy2 = py - py.shuffle(2, 3, 0, 1)
        let dz2 = pz - pz.shuffle(2, 3, 0, 1)
        let d2_2 = dx2.mul_add(dx2, dy2.mul_add(dy2, dz2 * dz2))
        let inv2 = d2_2.approx_recip_sqrt()
        let mag2 = (inv2 * inv2 * inv2) * dt_v

        let mj_mag2 = pm_rot2 * mag2
        vx = vx - dx2 * mj_mag2
        vy = vy - dy2 * mj_mag2
        vz = vz - dz2 * mj_mag2

        // 4. Advance positions
        x0 += dt * vx0
        y0 += dt * vy0
        z0 += dt * vz0
        px = vx.mul_add(dt_v, px)
        py = vy.mul_add(dt_v, py)
        pz = vz.mul_add(dt_v, pz)
    }

    s.x0 = x0
    s.y0 = y0
    s.z0 = z0
    s.vx0 = vx0
    s.vy0 = vy0
    s.vz0 = vz0
    s.px = px
    s.py = py
    s.pz = pz
    s.vx = vx
    s.vy = vy
    s.vz = vz
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(1000) } else { 1000 }
    var s = init_system()
    io.println(f"{energy(s):.9}".to_string().as_str())
    advance(&s, n, 0.01)
    io.println(f"{energy(s):.9}".to_string().as_str())
}
