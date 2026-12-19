// Problem 17: float-reduce (edge: @relaxed FP reduction).
// Dot product and sum of squares over f64 arrays, parallelized across chunks.
// CLI: float-reduce <n> <iters> <threads>

fn main() {
    let io = BlockingIo.new();
    let args = io.args();
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(131072usize) } else { 131072usize };
    let iters = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(1000usize) } else { 1000usize };
    let threads = if args.len() > 3usize { args[3usize].try_parse_usize().unwrap_or(1usize) } else { 1usize };
    par_set_threads(threads);
    io.eprintln(f"workers={threads}".to_string().as_str());

    let mut a = List[f64].with_capacity(n);
    let mut b = List[f64].with_capacity(n);
    for i in 0usize..n {
        let ai = ((i % 997usize) + 1usize).to_f64() * 0.001;
        let bi = ((i % 991usize) + 1usize).to_f64() * 0.0005 + 0.25;
        a.push(ai);
        b.push(bi)
    }

    let chunk: usize = 16384usize;
    let n_chunks = (n + chunk - 1usize) / chunk;
    let mut out_dot = List[f64].with_capacity(n_chunks);
    let mut out_sq = List[f64].with_capacity(n_chunks);
    for _ in 0usize..n_chunks {
        out_dot.push(0.0);
        out_sq.push(0.0)
    }

    let mut total_dot = 0.0;
    let mut total_sq = 0.0;
    for it in 0usize..iters {
        let a_sl = a.as_slice();
        let b_sl = b.as_slice();
        par for c in 0usize..n_chunks {
            let start = c * chunk;
            let end_raw = start + chunk;
            let end = if end_raw < n { end_raw } else { n };
            let mut d = 0.0;
            let mut s = 0.0;
            @relaxed {
                for i in start..end {
                    let x = a_sl[i];
                    d += x * b_sl[i];
                    s += x * x;
                }
            }
            out_dot[c] = d;
            out_sq[c] = s;
        }
        let mut iter_dot = 0.0;
        let mut iter_sq = 0.0;
        for c in 0usize..n_chunks {
            iter_dot += out_dot[c];
            iter_sq += out_sq[c];
        }
        total_dot += iter_dot;
        total_sq += iter_sq;
        a[it % n] += 1.0e-7;
    }

    let denom = (n * iters).to_f64();
    io.println(f"{total_dot / denom:.9} {total_sq / denom:.9}".to_string().as_str())
}
