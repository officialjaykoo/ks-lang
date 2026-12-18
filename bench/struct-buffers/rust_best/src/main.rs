// Problem 15: Struct-owned multi-buffer Verlet cell update (Rust-best: manual field-split slices for noalias).
// Usage: struct-buffers <num_cells> <iters>

use rayon::prelude::*;

struct CellState {
    x: Vec<f64>,
    y: Vec<f64>,
    z: Vec<f64>,
    vx: Vec<f64>,
    vy: Vec<f64>,
    vz: Vec<f64>,
    ax: Vec<f64>,
    ay: Vec<f64>,
    az: Vec<f64>,
}

#[allow(clippy::too_many_arguments)]
fn step_slices(
    x: &mut [f64],
    y: &mut [f64],
    z: &mut [f64],
    vx: &mut [f64],
    vy: &mut [f64],
    vz: &mut [f64],
    ax: &[f64],
    ay: &[f64],
    az: &[f64],
    dt: f64,
) {
    let half_dt2 = 0.5 * dt * dt;
    let n = x.len();
    assert!(
        y.len() == n
            && z.len() == n
            && vx.len() == n
            && vy.len() == n
            && vz.len() == n
            && ax.len() == n
            && ay.len() == n
            && az.len() == n
    );
    for i in 0..n {
        x[i] += dt * vx[i] + half_dt2 * ax[i];
        y[i] += dt * vy[i] + half_dt2 * ay[i];
        z[i] += dt * vz[i] + half_dt2 * az[i];
        vx[i] += dt * ax[i];
        vy[i] += dt * ay[i];
        vz[i] += dt * az[i];
    }
}

impl CellState {
    fn new(seed: usize, n: usize) -> Self {
        let mut x = Vec::with_capacity(n);
        let mut y = Vec::with_capacity(n);
        let mut z = Vec::with_capacity(n);
        let mut vx = Vec::with_capacity(n);
        let mut vy = Vec::with_capacity(n);
        let mut vz = Vec::with_capacity(n);
        let mut ax = Vec::with_capacity(n);
        let mut ay = Vec::with_capacity(n);
        let mut az = Vec::with_capacity(n);
        for i in 0..n {
            let k = (seed * 31 + i) % 97;
            let f = (k as f64) * 0.01 - 0.5;
            x.push(f);
            y.push(f * 0.5 + 0.1);
            z.push(-f * 0.25);
            vx.push(0.01 * ((i % 7) as f64));
            vy.push(-0.01 * ((i % 5) as f64));
            vz.push(0.005 * ((i % 11) as f64));
            ax.push(0.001 * (((k + 3) % 13) as f64 - 6.0));
            ay.push(0.001 * (((k + 7) % 13) as f64 - 6.0));
            az.push(0.001 * (((k + 11) % 13) as f64 - 6.0));
        }
        Self { x, y, z, vx, vy, vz, ax, ay, az }
    }

    fn step(&mut self, dt: f64) {
        step_slices(
            &mut self.x,
            &mut self.y,
            &mut self.z,
            &mut self.vx,
            &mut self.vy,
            &mut self.vz,
            &self.ax,
            &self.ay,
            &self.az,
            dt,
        );
    }

    fn checksum(&self) -> f64 {
        let mut s = 0.0;
        for i in 0..self.x.len() {
            s += self.x[i] + self.y[i] + self.z[i] + 0.1 * (self.vx[i] + self.vy[i] + self.vz[i]);
        }
        s
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let num_cells: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(512);
    let iters: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(100);
    let threads: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
    assert!(threads >= 1);

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("build rayon thread pool");
    eprintln!("workers={}", pool.current_num_threads());

    let cell_size: usize = 16;
    let dt = 0.01;

    let mut cells: Vec<CellState> = (0..num_cells)
        .map(|c| CellState::new(c + 1, cell_size))
        .collect();

    pool.install(|| {
        for _ in 0..iters {
            cells.par_iter_mut().for_each(|cell| {
                cell.step(dt);
            });
        }
    });

    let mut total = 0.0;
    for cell in &cells {
        total += cell.checksum();
    }
    println!("{:.9}", total);
}
