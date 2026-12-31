// spectral-norm edge benchmark in safe KS-Lang: `Simd[f64, 4]`, one division for 32 elements.
//
// A(i, j) = 1 / d(i, j) with d(i, j) = (i + j)(i + j + 1) / 2 + i + 1. Along a row (or a column) of A
// the difference between neighbors of d grows by 1, so additions of `f64` give every d, exactly up to 2^53.
// Eight vectors u / d join into one fraction, a/b + c/d = (a d + c b) / (b d), before the division.
// That is exact but for rounding, and faster than `approx_recip` for each vector or for four.
// The vectors have zeros up to a multiple of 32, so no row has a rest.

// The sum of u[j] / d(j), where d(0) = `first`, d(1) = `first + step`, d(2) = `first + step + (step + 1)`, ...
fn row(u: Slice[f64], first: f64, step: f64) -> f64 {
    let lane = Simd[f64, 4].from(0.0, 1.0, 2.0, 3.0)
    var d0 = lane.mul_add(Simd[f64, 4].splat(step), Simd[f64, 4].from(0.0, 0.0, 1.0, 3.0) + Simd[f64, 4].splat(first))
    // e<k> is d(j + 4 k) - d(j) in each lane: 4 k s + 4 k (4 k - 1) / 2, where s is the step at j.
    let s = Simd[f64, 4].splat(step) + lane
    var e1 = s.mul_add(Simd[f64, 4].splat(4.0), Simd[f64, 4].splat(6.0))
    var e2 = s.mul_add(Simd[f64, 4].splat(8.0), Simd[f64, 4].splat(28.0))
    var e3 = s.mul_add(Simd[f64, 4].splat(12.0), Simd[f64, 4].splat(66.0))
    var e4 = s.mul_add(Simd[f64, 4].splat(16.0), Simd[f64, 4].splat(120.0))
    var e5 = s.mul_add(Simd[f64, 4].splat(20.0), Simd[f64, 4].splat(190.0))
    var e6 = s.mul_add(Simd[f64, 4].splat(24.0), Simd[f64, 4].splat(276.0))
    var e7 = s.mul_add(Simd[f64, 4].splat(28.0), Simd[f64, 4].splat(378.0))
    var e8 = s.mul_add(Simd[f64, 4].splat(32.0), Simd[f64, 4].splat(496.0))
    var sum = Simd[f64, 4].splat(0.0)
    var rest = u
    while rest.len() >= 32usize {
        let d1 = d0 + e1
        let d2 = d0 + e2
        let d3 = d0 + e3
        let d4 = d0 + e4
        let d5 = d0 + e5
        let d6 = d0 + e6
        let d7 = d0 + e7
        // Two vectors in each fraction `n / p`, then four, then eight.
        let n01 = Simd[f64, 4].load(rest, 0usize).mul_add(d1, Simd[f64, 4].load(rest, 4usize) * d0)
        let n23 = Simd[f64, 4].load(rest, 8usize).mul_add(d3, Simd[f64, 4].load(rest, 12usize) * d2)
        let n45 = Simd[f64, 4].load(rest, 16usize).mul_add(d5, Simd[f64, 4].load(rest, 20usize) * d4)
        let n67 = Simd[f64, 4].load(rest, 24usize).mul_add(d7, Simd[f64, 4].load(rest, 28usize) * d6)
        let p01 = d0 * d1
        let p23 = d2 * d3
        let p45 = d4 * d5
        let p67 = d6 * d7
        let n03 = n01.mul_add(p23, n23 * p01)
        let n47 = n45.mul_add(p67, n67 * p45)
        let p03 = p01 * p23
        let p47 = p45 * p67
        sum = sum + n03.mul_add(p47, n47 * p03) / (p03 * p47)
        d0 = d0 + e8
        e1 = e1 + Simd[f64, 4].splat(128.0)
        e2 = e2 + Simd[f64, 4].splat(256.0)
        e3 = e3 + Simd[f64, 4].splat(384.0)
        e4 = e4 + Simd[f64, 4].splat(512.0)
        e5 = e5 + Simd[f64, 4].splat(640.0)
        e6 = e6 + Simd[f64, 4].splat(768.0)
        e7 = e7 + Simd[f64, 4].splat(896.0)
        e8 = e8 + Simd[f64, 4].splat(1024.0)
        rest = rest[32usize..]
    }
    sum.sum()
}

// `out = A u`, or `A^T u` if `transposed`.
fn times(u: Slice[f64], inout out: SliceMut[f64], n: usize, transposed: bool) requires n <= out.len() {
    par for i in 0..n {
        let k = i.to_f64()
        let t = k * (k + 1.0) * 0.5
        out[i] = if transposed { row(u, t + 1.0, k + 2.0) } else { row(u, t + k + 1.0, k + 1.0) }
    }
}

fn eval_ata_times_u(u: List[f64], inout v: List[f64], inout tmp: List[f64], n: usize)
    requires n <= v.len() && n <= tmp.len() {
    var tmp_m = tmp.as_slice_mut()
    times(u.as_slice(), &tmp_m, n, false)
    var v_m = v.as_slice_mut()
    times(tmp.as_slice(), &v_m, n, true)
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(100usize) } else { 100usize }
    let threads = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(1usize) } else { 1usize }
    par_set_threads(threads)
    io.eprintln(f"workers={threads}".to_string().as_str())

    let padded = (n + 31usize) / 32usize * 32usize
    assert(n <= padded)
    var u = List[f64].filled(padded, 0.0)
    var v = List[f64].filled(padded, 0.0)
    var tmp = List[f64].filled(padded, 0.0)
    for i in 0..n {
        u[i] = 1.0
    }

    for _ in 0..10 {
        eval_ata_times_u(u, &v, &tmp, n)
        eval_ata_times_u(v, &u, &tmp, n)
    }

    var v_bv = 0.0
    var vv = 0.0
    for i in 0..n {
        v_bv += u[i] * v[i]
        vv += v[i] * v[i]
    }

    io.println(f"{sqrt(v_bv / vv):.9}".to_string().as_str())
}
