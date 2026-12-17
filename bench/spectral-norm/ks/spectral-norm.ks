// spectral-norm benchmark in KS-Lang (Stage 1, single-threaded; par for arrives in stage 2)

fn eval_a(i: usize, j: usize) -> f64 {
    let ij = i + j
    let denom = (ij * (ij + 1) / 2 + i + 1).to_f64()
    1.0 / denom
}

fn eval_a_times_u(u: Array[f64, 5500], inout au: Array[f64, 5500], n: usize) {
    for i in 0..n {
        var sum = 0.0
        for j in 0..n {
            sum += eval_a(i, j) * u[j]
        }
        au[i] = sum
    }
}

fn eval_at_times_u(u: Array[f64, 5500], inout atu: Array[f64, 5500], n: usize) {
    for i in 0..n {
        var sum = 0.0
        for j in 0..n {
            sum += eval_a(j, i) * u[j]
        }
        atu[i] = sum
    }
}

fn eval_ata_times_u(
    u: Array[f64, 5500],
    inout v: Array[f64, 5500],
    inout tmp: Array[f64, 5500],
    n: usize,
) {
    eval_a_times_u(u, &tmp, n)
    eval_at_times_u(tmp, &v, n)
}

fn main() {
    let n = arg_i64(1, 100).to_usize()
    var u: Array[f64, 5500] = Array.filled(1.0)
    var v: Array[f64, 5500] = Array.filled(0.0)
    var tmp: Array[f64, 5500] = Array.filled(0.0)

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

    print_f64(sqrt(v_bv / vv), 9)
}
