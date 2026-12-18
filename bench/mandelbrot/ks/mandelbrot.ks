// Mandelbrot benchmark in KS-Lang (Stage 3.3: `par for` + `vector for(width: 8)`).
// Uses front-end SPMD `vector for(width: 8)` with active-lane masking and early exit
// on the Mandelbrot escape loop — no manual F64x8 boilerplate.
// CLI: mandelbrot <size> <threads>

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let raw_size = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(200usize) } else { 200usize }
    let threads = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(1usize) } else { 1usize }
    par_set_threads(threads)
    io.eprintln(f"workers={threads}".to_string().as_str())

    let size = (raw_size / 8usize) * 8usize
    let bpr = size / 8usize
    let inv = 2.0 / size.to_f64()

    var cr_row = List[f64].with_capacity(size)
    for x in 0usize..size {
        cr_row.push(x.to_f64() * inv - 1.5)
    }

    var rows = List[u8].with_capacity(size * bpr)
    for _ in 0usize..(size * bpr) {
        rows.push(0u8)
    }
    let cr_s = cr_row.as_slice()

    par for (y, out) in rows.chunks_mut(bpr) {
        let ci = y.to_f64() * inv - 1.0
        for bx in 0usize..bpr {
            let base = bx * 8usize
            var bits: Array[u8, 8] = Array.filled(0u8)
            vector for(width: 8) k in 0usize..8usize {
                let cr = cr_s[base + k]
                var zr = cr
                var zi = ci
                var tr = zr * zr
                var ti = zi * zi
                var iter = 0
                while iter < 12 && (tr + ti <= 4.0) {
                    for _ in 0..4 {
                        zi = (zr + zr) * zi + ci
                        zr = tr - ti + cr
                        tr = zr * zr
                        ti = zi * zi
                    }
                    iter += 1
                }
                zi = (zr + zr) * zi + ci
                zr = tr - ti + cr
                tr = zr * zr
                ti = zi * zi
                bits[k] = if tr + ti <= 4.0 { 1u8 } else { 0u8 }
            }
            let lo = bits[7usize].bit_or(bits[6usize].shl(1u8)).bit_or(bits[5usize].shl(2u8)).bit_or(bits[4usize].shl(3u8))
            let hi = bits[3usize].shl(4u8).bit_or(bits[2usize].shl(5u8)).bit_or(bits[1usize].shl(6u8)).bit_or(bits[0usize].shl(7u8))
            out[bx] = lo.bit_or(hi)
        }
    }

    let header = f"P4\n{size} {size}\n".to_string()
    io.write_bytes(header.as_bytes())
    io.write_bytes(rows.as_slice())
}
