// Idiomatic safe Rust version of spectral-norm (no unsafe, no intrinsics).

use rayon::prelude::*;

#[inline]
fn eval_a(i: usize, j: usize) -> f64 {
    let ij = i + j;
    1.0 / ((ij * (ij + 1) / 2 + i + 1) as f64)
}

fn eval_a_times_u(u: &[f64], au: &mut [f64]) {
    au.par_iter_mut().enumerate().for_each(|(i, out)| {
        let mut sum = 0.0;
        for (j, &uj) in u.iter().enumerate() {
            sum += eval_a(i, j) * uj;
        }
        *out = sum;
    });
}

fn eval_at_times_u(u: &[f64], atu: &mut [f64]) {
    atu.par_iter_mut().enumerate().for_each(|(i, out)| {
        let mut sum = 0.0;
        for (j, &uj) in u.iter().enumerate() {
            sum += eval_a(j, i) * uj;
        }
        *out = sum;
    });
}

fn eval_ata_times_u(u: &[f64], v: &mut [f64], tmp: &mut [f64]) {
    eval_a_times_u(u, tmp);
    eval_at_times_u(tmp, v);
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(100);
    let threads: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("build rayon pool");
    eprintln!("workers={}", pool.current_num_threads());

    let mut u = vec![1.0; n];
    let mut v = vec![0.0; n];
    let mut tmp = vec![0.0; n];

    pool.install(|| {
        for _ in 0..10 {
            eval_ata_times_u(&u, &mut v, &mut tmp);
            eval_ata_times_u(&v, &mut u, &mut tmp);
        }
    });

    let mut v_bv = 0.0;
    let mut vv = 0.0;
    for (&ui, &vi) in u.iter().zip(v.iter()) {
        v_bv += ui * vi;
        vv += vi * vi;
    }

    println!("{:.9}", (v_bv / vv).sqrt());
}
