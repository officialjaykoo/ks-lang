// Mandelbrot benchmark in KS-Lang (Stage 2, parallel via `par for`).
// Same algorithm as Benchmarks Game Rust #4 (Rust-safe): 8-wide F64x8 inner loop,
// 12 * 4 + 1 = 49 iterations with early divergence check when last_char == 0.
// Single-threaded mode: run with KS_THREADS=1 (matches RAYON_NUM_THREADS=1).

fn mand8(cr: Array[f64, 8], ci: f64, last_char: u8) -> u8 {
    var zr = cr
    var zi: Array[f64, 8] = Array.filled(ci)
    var tr: Array[f64, 8] = [
        zr[0] * zr[0],
        zr[1] * zr[1],
        zr[2] * zr[2],
        zr[3] * zr[3],
        zr[4] * zr[4],
        zr[5] * zr[5],
        zr[6] * zr[6],
        zr[7] * zr[7],
    ]
    var ti: Array[f64, 8] = [
        zi[0] * zi[0],
        zi[1] * zi[1],
        zi[2] * zi[2],
        zi[3] * zi[3],
        zi[4] * zi[4],
        zi[5] * zi[5],
        zi[6] * zi[6],
        zi[7] * zi[7],
    ]

    for _ in 0..12 {
        for _ in 0..4 {
            for k in 0..8 {
                let zrk = zr[k]
                let zik = zi[k]
                let nzi = (zrk + zrk) * zik + ci
                let nzr = tr[k] - ti[k] + cr[k]
                zi[k] = nzi
                zr[k] = nzr
                tr[k] = nzr * nzr
                ti[k] = nzi * nzi
            }
        }
        if last_char == 0u8 {
            let d0 = (tr[0] + ti[0]) > 4.0
            let d1 = (tr[1] + ti[1]) > 4.0
            let d2 = (tr[2] + ti[2]) > 4.0
            let d3 = (tr[3] + ti[3]) > 4.0
            let d4 = (tr[4] + ti[4]) > 4.0
            let d5 = (tr[5] + ti[5]) > 4.0
            let d6 = (tr[6] + ti[6]) > 4.0
            let d7 = (tr[7] + ti[7]) > 4.0
            if d0 && d1 && d2 && d3 && d4 && d5 && d6 && d7 {
                return 0u8
            }
        }
    }

    for k in 0..8 {
        let zrk = zr[k]
        let zik = zi[k]
        let nzi = (zrk + zrk) * zik + ci
        let nzr = tr[k] - ti[k] + cr[k]
        zi[k] = nzi
        zr[k] = nzr
        tr[k] = nzr * nzr
        ti[k] = nzi * nzi
    }

    var bits: u8 = 0u8
    if (tr[0] + ti[0]) <= 4.0 { bits = bits.bit_or(1u8) }
    if (tr[1] + ti[1]) <= 4.0 { bits = bits.bit_or(2u8) }
    if (tr[2] + ti[2]) <= 4.0 { bits = bits.bit_or(4u8) }
    if (tr[3] + ti[3]) <= 4.0 { bits = bits.bit_or(8u8) }
    if (tr[4] + ti[4]) <= 4.0 { bits = bits.bit_or(16u8) }
    if (tr[5] + ti[5]) <= 4.0 { bits = bits.bit_or(32u8) }
    if (tr[6] + ti[6]) <= 4.0 { bits = bits.bit_or(64u8) }
    if (tr[7] + ti[7]) <= 4.0 { bits = bits.bit_or(128u8) }
    bits
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let raw_size = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(200usize) } else { 200usize }
    let size = (raw_size / 8usize) * 8usize
    let bpr = size / 8usize
    let inv = 2.0 / size.to_f64()

    var xloc = List[Array[f64, 8]].with_capacity(bpr)
    for i in 0..bpr {
        let base = i * 8usize
        let v: Array[f64, 8] = [
            (base + 7usize).to_f64() * inv - 1.5,
            (base + 6usize).to_f64() * inv - 1.5,
            (base + 5usize).to_f64() * inv - 1.5,
            (base + 4usize).to_f64() * inv - 1.5,
            (base + 3usize).to_f64() * inv - 1.5,
            (base + 2usize).to_f64() * inv - 1.5,
            (base + 1usize).to_f64() * inv - 1.5,
            (base + 0usize).to_f64() * inv - 1.5,
        ]
        xloc.push(move v)
    }

    var rows = List[u8].with_capacity(size * bpr)
    for _ in 0..(size * bpr) {
        rows.push(0u8)
    }
    var rows_m = rows.as_slice_mut()
    let xloc_s = xloc.as_slice()

    par for y in 0..size {
        let ci = y.to_f64() * inv - 1.0
        var last_char: u8 = 0u8
        for x in 0..bpr {
            last_char = mand8(xloc_s[x], ci, last_char)
            rows_m[y * bpr + x] = last_char
        }
    }

    let header = f"P4\n{size} {size}\n".to_string()
    io.write_bytes(header.as_bytes())
    io.write_bytes(rows.as_slice())
}
