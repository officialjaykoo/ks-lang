// Problem 17: float-reduce (Rust-best: 100% safe manual 8-way multi-accumulator).
// CLI: float-reduce <n> <iters> <threads>

use rayon::prelude::*;

fn main() {
    let mut args = std::env::args().skip(1);
    let n: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(131072);
    let iters: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(1000);
    let threads: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("build rayon pool");
    eprintln!("workers={}", pool.current_num_threads());

    let mut a: Vec<f64> = (0..n).map(|i| ((i % 997) + 1) as f64 * 0.001).collect();
    let b: Vec<f64> = (0..n).map(|i| ((i % 991) + 1) as f64 * 0.0005 + 0.25).collect();

    let chunk: usize = 16384;
    let n_chunks = (n + chunk - 1) / chunk;

    let mut total_dot = 0.0f64;
    let mut total_sq = 0.0f64;

    pool.install(|| {
        for it in 0..iters {
            let (iter_dot, iter_sq) = (0..n_chunks)
                .into_par_iter()
                .map(|c| {
                    let start = c * chunk;
                    let end = (start + chunk).min(n);
                    let a_sl = &a[start..end];
                    let b_sl = &b[start..end];
                    let mut d = [0.0f64; 8];
                    let mut s = [0.0f64; 8];
                    let a_ch = a_sl.chunks_exact(8);
                    let b_ch = b_sl.chunks_exact(8);
                    let a_rem = a_ch.remainder();
                    let b_rem = b_ch.remainder();
                    for (ax, bx) in a_ch.zip(b_ch) {
                        for k in 0..8 {
                            let x = ax[k];
                            d[k] = x.mul_add(bx[k], d[k]);
                            s[k] = x.mul_add(x, s[k]);
                        }
                    }
                    let mut d_tot = ((d[0] + d[1]) + (d[2] + d[3])) + ((d[4] + d[5]) + (d[6] + d[7]));
                    let mut s_tot = ((s[0] + s[1]) + (s[2] + s[3])) + ((s[4] + s[5]) + (s[6] + s[7]));
                    for (&x, &y) in a_rem.iter().zip(b_rem.iter()) {
                        d_tot += x * y;
                        s_tot += x * x;
                    }
                    (d_tot, s_tot)
                })
                .reduce(|| (0.0, 0.0), |(d1, s1), (d2, s2)| (d1 + d2, s1 + s2));
            total_dot += iter_dot;
            total_sq += iter_sq;
            a[it % n] += 1.0e-7;
        }
    });

    let denom = (n * iters) as f64;
    println!("{:.9} {:.9}", total_dot / denom, total_sq / denom);
}
