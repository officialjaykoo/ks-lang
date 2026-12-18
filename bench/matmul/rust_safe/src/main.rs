// Idiomatic safe Rust blocked dense f64 matrix multiply (no unsafe, no intrinsics).
// Simple BLIS-style 3-level cache blocking (BS=64, i-k-j order), parallelized over
// row-blocks via rayon. Run with RAYON_NUM_THREADS=1 for single-threaded baseline.

use rayon::prelude::*;

const BS: usize = 64;

fn main() {
    let raw_n: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(256);
    let n = (raw_n / BS) * BS;
    assert!(n > 0);

    let mut a = vec![0.0f64; n * n];
    let mut b = vec![0.0f64; n * n];
    for i in 0..n {
        let row = i * n;
        for j in 0..n {
            a[row + j] = ((i * 131 + j * 7) % 100) as f64 * 0.01;
            b[row + j] = ((i * 17 + j * 31) % 100) as f64 * 0.01;
        }
    }

    let mut c = vec![0.0f64; n * n];
    let band_stride = BS * n;

    c.par_chunks_mut(band_stride).enumerate().for_each(|(bi, c_band)| {
        let ii = bi * BS;
        let mut kk = 0;
        while kk < n {
            let mut jj = 0;
            while jj < n {
                for li in 0..BS {
                    let a_row = (ii + li) * n;
                    let c_row = li * n;
                    for k in kk..(kk + BS) {
                        let a_ik = a[a_row + k];
                        let b_row = k * n;
                        let c_slice = &mut c_band[(c_row + jj)..(c_row + jj + BS)];
                        let b_slice = &b[(b_row + jj)..(b_row + jj + BS)];
                        for j in 0..BS {
                            c_slice[j] += a_ik * b_slice[j];
                        }
                    }
                }
                jj += BS;
            }
            kk += BS;
        }
    });

    let mut total = 0.0f64;
    let mut trace = 0.0f64;
    for i in 0..n {
        trace += c[i * n + i];
        let row = i * n;
        for j in 0..n {
            total += c[row + j];
        }
    }
    println!("{:.6} {:.6}", total, trace);
}
