// Blocked dense f64 matrix multiply in KS-Lang (Stage 2, parallel via `par for`).
// Same BLIS-style 3-level cache blocking (BS=64, i-k-j order) as Rust-safe.
// Single-threaded mode: run with KS_THREADS=1 (matches RAYON_NUM_THREADS=1).

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let raw_n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(256usize) } else { 256usize }
    let bs: usize = 64usize
    let n = (raw_n / bs) * bs
    assert(n > 0usize)

    var a = List[f64].with_capacity(n * n)
    var b = List[f64].with_capacity(n * n)
    var c = List[f64].with_capacity(n * n)
    for i in 0..n {
        for j in 0..n {
            a.push(((i * 131usize + j * 7usize) % 100usize).to_f64() * 0.01)
            b.push(((i * 17usize + j * 31usize) % 100usize).to_f64() * 0.01)
            c.push(0.0)
        }
    }

    let a_s = a.as_slice()
    let b_s = b.as_slice()
    var c_m = c.as_slice_mut()
    let n_blocks = n / bs
    let band_stride = bs * n

    par for(grain: 1) bi in 0..n_blocks {
        let ii = bi * bs
        var band = List[f64].with_capacity(band_stride)
        for _ in 0..band_stride {
            band.push(0.0)
        }
        var band_m = band.as_slice_mut()

        var kk: usize = 0usize
        while kk < n {
            var jj: usize = 0usize
            while jj < n {
                for li in 0..bs {
                    let a_row = (ii + li) * n
                    let c_row = li * n
                    for k in kk..(kk + bs) {
                        let a_ik = a_s[a_row + k]
                        let b_row = k * n
                        for j in 0..bs {
                            band_m[c_row + jj + j] += a_ik * b_s[b_row + jj + j]
                        }
                    }
                }
                jj += bs
            }
            kk += bs
        }

        for idx in 0..band_stride {
            c_m[bi * band_stride + idx] = band_m[idx]
        }
    }

    var total = 0.0
    var trace = 0.0
    for i in 0..n {
        trace += c[i * n + i]
        let row = i * n
        for j in 0..n {
            total += c[row + j]
        }
    }
    io.println(f"{total:.6} {trace:.6}".to_string().as_str())
}
