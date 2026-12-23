// Problem 17: float-reduce (edge: @fast_math FP reduction).
// Dot product and sum of squares over f64 arrays, parallelized across chunks.
// CLI: float-reduce <n> <iters> <threads>

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(131072usize) } else { 131072usize }
    let iters = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(1000usize) } else { 1000usize }
    let threads = if args.len() > 3usize { args[3usize].try_parse_usize().unwrap_or(1usize) } else { 1usize }
    par_set_threads(threads)
    io.eprintln(f"workers={threads}".to_string().as_str())

    var a = List[f64].with_capacity(n)
    var b = List[f64].with_capacity(n)
    for i in 0usize..n {
        let ai = ((i % 997usize) + 1usize).to_f64() * 0.001
        let bi = ((i % 991usize) + 1usize).to_f64() * 0.0005 + 0.25
        a.push(ai)
        b.push(bi)
    }

    let chunk: usize = 16384usize
    let n_chunks = (n + chunk - 1usize) / chunk
    var out_dot = List[f64].with_capacity(n_chunks)
    var out_sq = List[f64].with_capacity(n_chunks)
    for _ in 0usize..n_chunks {
        out_dot.push(0.0)
        out_sq.push(0.0)
    }

    var total_dot = 0.0
    var total_sq = 0.0
    for it in 0usize..iters {
        let a_sl = a.as_slice()
        let b_sl = b.as_slice()
        par for c in 0usize..n_chunks {
            let start = c * chunk
            let end_raw = start + chunk
            let end = if end_raw < n { end_raw } else { n }
            var d = 0.0
            var s = 0.0
            @fast_math {
                for i in start..end {
                    let x = a_sl[i]
                    d += x * b_sl[i]
                    s += x * x
                }
            }
            out_dot[checked c] = d
            out_sq[checked c] = s
        }
        var iter_dot = 0.0
        var iter_sq = 0.0
        for c in 0usize..n_chunks {
            iter_dot += out_dot[checked c]
            iter_sq += out_sq[checked c]
        }
        total_dot += iter_dot
        total_sq += iter_sq
        a[it % n] += 1.0e-7
    }

    let denom = (n * iters).to_f64()
    io.println(f"{total_dot / denom:.9} {total_sq / denom:.9}".to_string().as_str())
}
