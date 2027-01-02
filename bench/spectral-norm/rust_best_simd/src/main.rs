// Rust-best for `spectral-norm-simd`: the method of `pado/spectral_norm_simd.pa` with `std::arch`
// and `unsafe`. The denominators come from additions of `f64`, and eight vectors u / d join into
// one fraction before the division. The vectors have zeros up to a multiple of 32.

use rayon::prelude::*;
use std::arch::x86_64::*;

const BLOCK: usize = 32;

#[derive(Clone, Copy)]
#[repr(C, align(64))]
struct Block([f64; BLOCK]);

/// The sum of u[j] / d(j), where d(0) = `first` and the difference of neighbors is `step`, `step + 1`, ...
#[target_feature(enable = "avx2,fma")]
fn row(u: &[Block], first: f64, step: f64) -> f64 {
    let lane = _mm256_setr_pd(0.0, 1.0, 2.0, 3.0);
    let tri = _mm256_setr_pd(0.0, 0.0, 1.0, 3.0);
    let mut d0 = _mm256_fmadd_pd(lane, _mm256_set1_pd(step), _mm256_add_pd(tri, _mm256_set1_pd(first)));
    // e[k - 1] is d(j + 4 k) - d(j) in each lane, and grows by 128 k for each block.
    let s = _mm256_add_pd(_mm256_set1_pd(step), lane);
    let mut e = [_mm256_setzero_pd(); 8];
    let mut grow = [_mm256_setzero_pd(); 8];
    for k in 0..8 {
        let m = 4.0 * (k as f64 + 1.0);
        e[k] = _mm256_fmadd_pd(s, _mm256_set1_pd(m), _mm256_set1_pd(m * (m - 1.0) / 2.0));
        grow[k] = _mm256_set1_pd(32.0 * m);
    }
    let mut sum = _mm256_setzero_pd();
    for block in u {
        let p = block.0.as_ptr();
        // SAFETY: `k < 8`, so the vector lies in the 32 elements of the block, which is aligned.
        let u = |k: usize| unsafe { _mm256_load_pd(p.add(4 * k)) };
        let d1 = _mm256_add_pd(d0, e[0]);
        let d2 = _mm256_add_pd(d0, e[1]);
        let d3 = _mm256_add_pd(d0, e[2]);
        let d4 = _mm256_add_pd(d0, e[3]);
        let d5 = _mm256_add_pd(d0, e[4]);
        let d6 = _mm256_add_pd(d0, e[5]);
        let d7 = _mm256_add_pd(d0, e[6]);
        // a / b + c / d = (a d + c b) / (b d)
        let n01 = _mm256_fmadd_pd(u(0), d1, _mm256_mul_pd(u(1), d0));
        let n23 = _mm256_fmadd_pd(u(2), d3, _mm256_mul_pd(u(3), d2));
        let n45 = _mm256_fmadd_pd(u(4), d5, _mm256_mul_pd(u(5), d4));
        let n67 = _mm256_fmadd_pd(u(6), d7, _mm256_mul_pd(u(7), d6));
        let p01 = _mm256_mul_pd(d0, d1);
        let p23 = _mm256_mul_pd(d2, d3);
        let p45 = _mm256_mul_pd(d4, d5);
        let p67 = _mm256_mul_pd(d6, d7);
        let n03 = _mm256_fmadd_pd(n01, p23, _mm256_mul_pd(n23, p01));
        let n47 = _mm256_fmadd_pd(n45, p67, _mm256_mul_pd(n67, p45));
        let p03 = _mm256_mul_pd(p01, p23);
        let p47 = _mm256_mul_pd(p45, p67);
        let n = _mm256_fmadd_pd(n03, p47, _mm256_mul_pd(n47, p03));
        sum = _mm256_add_pd(sum, _mm256_div_pd(n, _mm256_mul_pd(p03, p47)));
        d0 = _mm256_add_pd(d0, e[7]);
        for k in 0..8 {
            e[k] = _mm256_add_pd(e[k], grow[k]);
        }
    }
    let half = _mm_add_pd(_mm256_castpd256_pd128(sum), _mm256_extractf128_pd::<1>(sum));
    _mm_cvtsd_f64(_mm_hadd_pd(half, half))
}

/// `out = A u`, or `A^T u` if `transposed`, for the first `n` elements.
fn times(u: &[Block], out: &mut [Block], n: usize, transposed: bool) {
    out.par_iter_mut().enumerate().for_each(|(b, block)| {
        for (l, x) in block.0.iter_mut().enumerate().take(n - b * BLOCK) {
            let k = (b * BLOCK + l) as f64;
            let t = k * (k + 1.0) * 0.5;
            let (first, step) = if transposed { (t + 1.0, k + 2.0) } else { (t + k + 1.0, k + 1.0) };
            // SAFETY: `main` checked the CPU.
            *x = unsafe { row(u, first, step) };
        }
    });
}

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(100);
    let threads = std::env::args().nth(2).and_then(|t| t.parse().ok()).unwrap_or(1);
    assert!(is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma"), "this needs AVX2 and FMA");
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("build rayon pool");
    eprintln!("workers={}", pool.current_num_threads());

    let zero = Block([0.0; BLOCK]);
    let mut u = vec![zero; n.div_ceil(BLOCK)];
    let mut v = u.clone();
    let mut tmp = u.clone();
    for x in u.iter_mut().flat_map(|b| &mut b.0).take(n) {
        *x = 1.0;
    }
    pool.install(|| {
        for _ in 0..10 {
            times(&u, &mut tmp, n, false);
            times(&tmp, &mut v, n, true);
            times(&v, &mut tmp, n, false);
            times(&tmp, &mut u, n, true);
        }
    });
    let (mut v_bv, mut vv) = (0.0, 0.0);
    for (a, b) in u.iter().flat_map(|b| b.0).zip(v.iter().flat_map(|b| b.0)) {
        v_bv += a * b;
        vv += b * b;
    }
    println!("{:.9}", (v_bv / vv).sqrt());
}
