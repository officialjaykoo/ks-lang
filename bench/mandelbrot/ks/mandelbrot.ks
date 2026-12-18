// Mandelbrot benchmark in KS-Lang (Stage 2, parallel via `par for` + `chunks_mut`).
// Same algorithm as Benchmarks Game Rust #4 (Rust-safe): 8-wide F64x8 inner loop,
// 12 * 4 + 1 = 49 iterations with non-short-circuiting vector divergence check
// (`bool.bit_and`) and branchless bit-packing (`bool.to_u8().shl(...)`).
// Single-threaded mode: run with KS_THREADS=1 (matches RAYON_NUM_THREADS=1).

fn check_divergence(z: Array[f64, 8]) -> bool {
    let lo = (z[0] > 4.0).bit_and(z[1] > 4.0).bit_and(z[2] > 4.0).bit_and(z[3] > 4.0)
    let hi = (z[4] > 4.0).bit_and(z[5] > 4.0).bit_and(z[6] > 4.0).bit_and(z[7] > 4.0)
    lo && hi
}

fn convert_to_bit(z: Array[f64, 8]) -> u8 {
    let b0 = (z[0] <= 4.0).to_u8()
    let b1 = (z[1] <= 4.0).to_u8().shl(1u8)
    let b2 = (z[2] <= 4.0).to_u8().shl(2u8)
    let b3 = (z[3] <= 4.0).to_u8().shl(3u8)
    let b4 = (z[4] <= 4.0).to_u8().shl(4u8)
    let b5 = (z[5] <= 4.0).to_u8().shl(5u8)
    let b6 = (z[6] <= 4.0).to_u8().shl(6u8)
    let b7 = (z[7] <= 4.0).to_u8().shl(7u8)
    b0.bit_or(b1).bit_or(b2).bit_or(b3).bit_or(b4).bit_or(b5).bit_or(b6).bit_or(b7)
}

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
            let absz: Array[f64, 8] = [
                tr[0] + ti[0],
                tr[1] + ti[1],
                tr[2] + ti[2],
                tr[3] + ti[3],
                tr[4] + ti[4],
                tr[5] + ti[5],
                tr[6] + ti[6],
                tr[7] + ti[7],
            ]
            if check_divergence(absz) {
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

    let absz: Array[f64, 8] = [
        tr[0] + ti[0],
        tr[1] + ti[1],
        tr[2] + ti[2],
        tr[3] + ti[3],
        tr[4] + ti[4],
        tr[5] + ti[5],
        tr[6] + ti[6],
        tr[7] + ti[7],
    ]
    convert_to_bit(absz)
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
    let xloc_s = xloc.as_slice()

    par for (y, out) in rows.chunks_mut(bpr) {
        let ci = y.to_f64() * inv - 1.0
        var last_char: u8 = 0u8
        for x in 0..bpr {
            last_char = mand8(xloc_s[x], ci, last_char)
            out[x] = last_char
        }
    }

    let header = f"P4\n{size} {size}\n".to_string()
    io.write_bytes(header.as_bytes())
    io.write_bytes(rows.as_slice())
}
