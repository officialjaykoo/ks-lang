// Idiomatic scalar safe Rust version of mandelbrot (no manual SIMD struct, no unsafe).
// Same algorithm and 49-iteration escape test as Benchmarks Game Rust #4, parallelized with rayon.
// CLI: mandelbrot <size> <threads>

use rayon::prelude::*;
use std::env;
use std::io::{self, Write};

fn main() {
    let raw_size = env::args()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(200usize);
    let threads = env::args()
        .nth(2)
        .and_then(|t| t.parse().ok())
        .unwrap_or(1usize);

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("build rayon pool");
    eprintln!("workers={}", pool.current_num_threads());

    let size = (raw_size / 8) * 8;
    let bpr = size / 8;
    let inv = 2.0 / size as f64;

    let cr_row: Vec<f64> = (0..size).map(|x| x as f64 * inv - 1.5).collect();
    let mut rows = vec![0u8; size * bpr];

    pool.install(|| {
        rows.par_chunks_mut(bpr).enumerate().for_each(|(y, out)| {
            let ci = y as f64 * inv - 1.0;
            for bx in 0..bpr {
                let base = bx * 8;
                let mut byte = 0u8;
                for k in 0..8 {
                    let cr = cr_row[base + k];
                    let mut zr = cr;
                    let mut zi = ci;
                    let mut tr = zr * zr;
                    let mut ti = zi * zi;
                    let mut iter = 0;
                    while iter < 49 && (tr + ti <= 4.0) {
                        zi = (zr + zr) * zi + ci;
                        zr = tr - ti + cr;
                        tr = zr * zr;
                        ti = zi * zi;
                        iter += 1;
                    }
                    if tr + ti <= 4.0 {
                        byte |= 1u8 << (7 - k);
                    }
                }
                out[bx] = byte;
            }
        });
    });

    println!("P4\n{} {}", size, size);
    io::stdout().write_all(&rows).unwrap();
}
