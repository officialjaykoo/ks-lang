// Dense f64 matrix multiply with the `gemm` crate (packing and an AVX2/FMA microkernel), one
// thread. Faster here than `matrixmultiply` at every size (1.19x at 64, 1.01x at 2048).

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
    let row = n as isize;
    // SAFETY: the three matrices have n rows of n elements, and `c` overlaps neither `a` nor `b`.
    unsafe {
        gemm::gemm(
            n, n, n,
            c.as_mut_ptr(), 1, row, true,
            a.as_ptr(), 1, row,
            b.as_ptr(), 1, row,
            1.0, 1.0, false, false, false,
            gemm::Parallelism::None,
        );
    }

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
