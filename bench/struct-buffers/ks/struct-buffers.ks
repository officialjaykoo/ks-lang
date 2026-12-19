// Problem 15: Struct-owned multi-buffer Verlet cell update (KS-Lang: proven-exclusive `List` fields of `inout self`, zero unsafe).
// Usage: struct-buffers <num_cells> <iters>

type CellState {
    x: List[f64],
    y: List[f64],
    z: List[f64],
    vx: List[f64],
    vy: List[f64],
    vz: List[f64],
    ax: List[f64],
    ay: List[f64],
    az: List[f64],
}

fn make_cell(seed: usize, n: usize) -> CellState {
    let mut x = List[f64].with_capacity(n);
    let mut y = List[f64].with_capacity(n);
    let mut z = List[f64].with_capacity(n);
    let mut vx = List[f64].with_capacity(n);
    let mut vy = List[f64].with_capacity(n);
    let mut vz = List[f64].with_capacity(n);
    let mut ax = List[f64].with_capacity(n);
    let mut ay = List[f64].with_capacity(n);
    let mut az = List[f64].with_capacity(n);
    for i in 0usize..n {
        let k = (seed * 31usize + i) % 97usize;
        let f = k.to_f64() * 0.01 - 0.5;
        x.push(f);
        y.push(f * 0.5 + 0.1);
        z.push(-f * 0.25);
        vx.push(0.01 * (i % 7usize).to_f64());
        vy.push(-0.01 * (i % 5usize).to_f64());
        vz.push(0.005 * (i % 11usize).to_f64());
        ax.push(0.001 * (((k + 3usize) % 13usize).to_f64() - 6.0));
        ay.push(0.001 * (((k + 7usize) % 13usize).to_f64() - 6.0));
        az.push(0.001 * (((k + 11usize) % 13usize).to_f64() - 6.0))
    }
    CellState(x: move x, y: move y, z: move z, vx: move vx, vy: move vy, vz: move vz, ax: move ax, ay: move ay, az: move az)
}

fn step_cell(inout self_c: CellState, dt: f64) {
    let half_dt2 = 0.5 * dt * dt;
    let n = self_c.x.len();
    if n == 0usize {
        return
    }
    assert(
        self_c.y.len() == n
            && self_c.z.len() == n
            && self_c.vx.len() == n
            && self_c.vy.len() == n
            && self_c.vz.len() == n
            && self_c.ax.len() == n
            && self_c.ay.len() == n
            && self_c.az.len() == n
    );
    for i in 0usize..n {
        self_c.x[i] = self_c.x[i] + dt * self_c.vx[i] + half_dt2 * self_c.ax[i];
        self_c.y[i] = self_c.y[i] + dt * self_c.vy[i] + half_dt2 * self_c.ay[i];
        self_c.z[i] = self_c.z[i] + dt * self_c.vz[i] + half_dt2 * self_c.az[i];
        self_c.vx[i] = self_c.vx[i] + dt * self_c.ax[i];
        self_c.vy[i] = self_c.vy[i] + dt * self_c.ay[i];
        self_c.vz[i] = self_c.vz[i] + dt * self_c.az[i];
    }
}

fn cell_checksum(c: CellState) -> f64 {
    let mut s = 0.0;
    let n = c.x.len();
    for i in 0usize..n {
        s += c.x[i] + c.y[i] + c.z[i] + 0.1 * (c.vx[i] + c.vy[i] + c.vz[i]);
    }
    s
}

fn main() {
    let args = env.args();
    let mut num_cells: usize = 512usize;
    let mut iters: usize = 100usize;
    let mut threads: usize = 1usize;
    if args.len() >= 2usize {
        match args[1usize].try_parse_usize() {
            Some(v) => { num_cells = v; },
            None => {},
        }
    }
    if args.len() >= 3usize {
        match args[2usize].try_parse_usize() {
            Some(v) => { iters = v; },
            None => {},
        }
    }
    if args.len() >= 4usize {
        match args[3usize].try_parse_usize() {
            Some(v) => { threads = v; },
            None => {},
        }
    }
    assert(threads >= 1usize);
    par_set_threads(threads);
    let io = BlockingIo.new();
    let actual_workers = par_num_threads();
    io.eprintln(f"workers={actual_workers}".to_string().as_str());

    let cell_size: usize = 16usize;
    let dt = 0.01;

    let mut cells = List[CellState].with_capacity(num_cells);
    for c in 0usize..num_cells {
        cells.push(make_cell(c + 1usize, cell_size))
    }

    for _ in 0usize..iters {
        par for (_, chunk) in cells.chunks_mut(1usize) {
            step_cell(&chunk[0usize], dt)
        }
    }

    let mut total = 0.0;
    for c in 0usize..num_cells {
        total += cell_checksum(cells[c]);
    }
    io.println(f"{total:.9}".to_string().as_str())
}
