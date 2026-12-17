// Idiomatic safe Rust version of mandelbrot (no unsafe, no intrinsics).

use rayon::prelude::*;
use std::env;
use std::io::{self, Write};

fn mandelbrot_byte(x0: usize, ci: f64, inv: f64) -> u8 {
    let mut byte = 0u8;
    for bit in 0..8 {
        let cr = ((x0 + bit) as f64) * inv - 1.5;
        let mut zr = 0.0;
        let mut zi = 0.0;
        let mut tr = 0.0;
        let mut ti = 0.0;

        for _ in 0..50 {
            zi = 2.0 * zr * zi + ci;
            zr = tr - ti + cr;
            tr = zr * zr;
            ti = zi * zi;
            if tr + ti > 4.0 {
                break;
            }
        }

        byte <<= 1;
        if tr + ti <= 4.0 {
            byte |= 1;
        }
    }
    byte
}

fn main() {
    let size: usize = env::args()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(200);
    let size = (size / 8) * 8;
    let inv = 2.0 / (size as f64);
    let row_bytes = size / 8;

    let mut rows = vec![0u8; size * row_bytes];
    rows.par_chunks_mut(row_bytes)
        .enumerate()
        .for_each(|(y, out)| {
            let ci = (y as f64) * inv - 1.0;
            for x in 0..row_bytes {
                out[x] = mandelbrot_byte(x * 8, ci, inv);
            }
        });

    println!("P4\n{} {}", size, size);
    io::stdout().write_all(&rows).unwrap();
}
