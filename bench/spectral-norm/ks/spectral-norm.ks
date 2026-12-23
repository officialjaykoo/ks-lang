// spectral-norm benchmark in KS-Lang (Stage 2, parallel via `par for`).
// Same algorithm as Rust-safe: dynamically sized buffers, parallel outer loop.
// Single-threaded mode: run with KS_THREADS=1 (matches RAYON_NUM_THREADS=1).

fn eval_a(i: usize, j: usize) -> f64 {
    let ij = i + j
    let denom = (ij * (ij + 1usize) / 2usize + i + 1usize).to_f64()
    1.0 / denom
}

fn eval_a_times_u(u: Slice[f64], inout au: SliceMut[f64], n: usize) requires n <= u.len() && n <= au.len() {
    par for i in 0..n {
        var sum = 0.0
        @fast_math {
            for j in 0..n {
                sum += eval_a(i, j) * u[j]
            }
        }
        au[i] = sum
    }
}

fn eval_at_times_u(u: Slice[f64], inout atu: SliceMut[f64], n: usize) requires n <= u.len() && n <= atu.len() {
    par for i in 0..n {
        var sum = 0.0
        @fast_math {
            for j in 0..n {
                sum += eval_a(j, i) * u[j]
            }
        }
        atu[i] = sum
    }
}

fn eval_ata_times_u(u: List[f64], inout v: List[f64], inout tmp: List[f64], n: usize)
    requires n <= u.len() && n <= v.len() && n <= tmp.len()
{
    var tmp_m = tmp.as_slice_mut()
    eval_a_times_u(u.as_slice(), &tmp_m, n)
    var v_m = v.as_slice_mut()
    eval_at_times_u(tmp.as_slice(), &v_m, n)
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(100usize) } else { 100usize }
    let threads = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(1usize) } else { 1usize }
    par_set_threads(threads)
    io.eprintln(f"workers={threads}".to_string().as_str())

    var u = List[f64].with_capacity(n)
    var v = List[f64].with_capacity(n)
    var tmp = List[f64].with_capacity(n)
    for _ in 0..n {
        u.push(1.0)
        v.push(0.0)
        tmp.push(0.0)
    }

    for _ in 0..10 {
        eval_ata_times_u(u, &v, &tmp, checked n)
        eval_ata_times_u(v, &u, &tmp, checked n)
    }

    var v_bv = 0.0
    var vv = 0.0
    for i in 0..n {
        v_bv += u[checked i] * v[checked i]
        vv += v[i] * v[i]
    }

    io.println(f"{sqrt(v_bv / vv):.9}".to_string().as_str())
}
