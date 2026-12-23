// Blocked dense f64 matrix multiply in KS-Lang (Stage 2, parallel via `par for` + `chunks_mut`).
// Same BLIS-style 3-level cache blocking (BS=64, i-k-j order) as Rust-safe, writing
// directly into disjoint mutable row-band chunks with zero per-block allocation or copy.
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
    let band_stride = bs * n

    par for(grain: 1) (bi, c_band) in c.chunks_mut(band_stride) {
        let ii = bi * bs
        var kk: usize = 0usize
        while kk < n {
            var jj: usize = 0usize
            while jj < n {
                for li in 0..bs {
                    let a_row = (ii + li) * n
                    let c_row = li * n
                    for k in kk..(kk + bs) {
                        let a_ik = a_s[checked a_row + k]
                        let b_row = k * n
                        let c_off = c_row + jj
                        let b_off = b_row + jj
                        for j in 0..bs {
                            c_band[checked c_off + j] += a_ik * b_s[checked b_off + j]
                        }
                    }
                }
                jj += bs
            }
            kk += bs
        }
    }

    var total = 0.0
    var trace = 0.0
    for i in 0..n {
        trace += c[checked i * n + i]
        let row = i * n
        for j in 0..n {
            total += c[checked row + j]
        }
    }
    io.println(f"{total:.6} {trace:.6}".to_string().as_str())
}
