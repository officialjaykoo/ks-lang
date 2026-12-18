// Problem 17: float-reduce (Rust-safe: idiomatic iterator zip/map/sum).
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
                    let d: f64 = a_sl.iter().zip(b_sl.iter()).map(|(&x, &y)| x * y).sum();
                    let s: f64 = a_sl.iter().map(|&x| x * x).sum();
                    (d, s)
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
