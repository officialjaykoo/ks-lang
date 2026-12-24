// C += A * B for dense `f64` matrices in rows, in the layout of BLIS (Van Zee and van de Geijn):
// B is cut into parts of `KC` rows, which are packed into panels of `NR` columns (level 3 cache),
// A into parts of `MC` rows, packed into panels of `MR` rows (level 2), and a microkernel keeps
// an `MR` x `NR` block of C in registers while it runs down one panel of each (level 1).
// Only `__mm_kernel` and the constants depend on the CPU.

/// Lanes of a vector: 4 for AVX2, 8 for AVX-512.
comptime let __MM_LANES: usize = 4
/// Vectors in a row of the block: `MR * VECS` sums, `VECS` of B and 1 of A fit in 16 registers.
comptime let __MM_VECS: usize = 2
comptime let __MM_NR: usize = __MM_LANES * __MM_VECS
comptime let __MM_MR: usize = 6
comptime let __MM_BLOCK: usize = __MM_MR * __MM_NR
// The values of BLIS for AVX2. Others were slower on a P-core with 48 KB and 1.25 MB of cache:
// MC 120 by 4%, MC 240 by 6% to 15%, KC 192 by 1% to 3%, KC 384 by 0% to 3%.
comptime let __MM_MC: usize = 72
comptime let __MM_KC: usize = 256
comptime let __MM_NC: usize = 4080
/// A B of up to this many elements is read where it is, as is A: packing would cost more than it
/// gives (measured: 1.1x slower at 64 x 64, 1.06x at 112 x 112, but 1.05x faster at 128 x 128).
comptime let __MM_SMALL: usize = 16000

// Row `i` of A is `a[i * a_row + p * a_col]` for `p` in `0..kc`; row `p` of B starts at
// `b[p * b_row]`. With `PACKED` the three strides are those of the panels, known here.
unsafe fn __mm_kernel[comptime M: usize, comptime PACKED: bool](
    kc: usize,
    a: Slice[f64], a_row: usize, a_col: usize,
    b: Slice[f64], b_row: usize,
    c: SliceMut[f64], c_row: usize,
) {
    let a_row = if PACKED { 1usize } else { a_row }
    let a_col = if PACKED { __MM_MR } else { a_col }
    let b_row = if PACKED { __MM_NR } else { b_row }
    var c = c
    let zero = Simd[f64, __MM_LANES].splat(0.0)
    var acc: Array[Array[Simd[f64, __MM_LANES], __MM_VECS], M] = Array.filled(Array.filled(zero))
    var bp: Array[Simd[f64, __MM_LANES], __MM_VECS] = Array.filled(zero)
    let ap = a.as_ptr()
    // Every CPU with AVX2 has FMA. Without it, `mul_add` is a function call for each lane.
    let fused = __simd_has_avx2()
    for p in 0usize..kc {
        for v in 0usize..__MM_VECS {
            bp[v] = Simd[f64, __MM_LANES].load_unchecked(b, p * b_row + v * __MM_LANES)
        }
        for i in 0usize..M {
            let x = Simd[f64, __MM_LANES].splat(ap.offset((i * a_row + p * a_col).wrapping_to_isize()).read())
            for v in 0usize..__MM_VECS {
                acc[i][v] = if fused { x.mul_add(bp[v], acc[i][v]) } else { x * bp[v] + acc[i][v] }
            }
        }
    }
    for i in 0usize..M {
        for v in 0usize..__MM_VECS {
            let at = i * c_row + v * __MM_LANES
            (Simd[f64, __MM_LANES].load_unchecked(c, at) + acc[i][v]).store_unchecked(&c, at)
        }
    }
}

unsafe fn __mm_rows[comptime PACKED: bool](
    rows: usize, kc: usize,
    a: Slice[f64], a_row: usize, a_col: usize,
    b: Slice[f64], b_row: usize,
    c: SliceMut[f64], c_row: usize,
) {
    match rows {
        // One arm for each count below `MR`.
        1usize => __mm_kernel[1, PACKED](kc, a, a_row, a_col, b, b_row, c, c_row),
        2usize => __mm_kernel[2, PACKED](kc, a, a_row, a_col, b, b_row, c, c_row),
        3usize => __mm_kernel[3, PACKED](kc, a, a_row, a_col, b, b_row, c, c_row),
        4usize => __mm_kernel[4, PACKED](kc, a, a_row, a_col, b, b_row, c, c_row),
        5usize => __mm_kernel[5, PACKED](kc, a, a_row, a_col, b, b_row, c, c_row),
        _ => __mm_kernel[__MM_MR, PACKED](kc, a, a_row, a_col, b, b_row, c, c_row),
    }
}

fn __mm_min(a: usize, b: usize) -> usize {
    if a < b { a } else { b }
}

// Whether `rows` rows of `cols` elements, `stride` apart, are inside of `len` elements.
fn __mm_fits(len: usize, rows: usize, cols: usize, stride: usize) -> bool {
    if rows == 0usize || cols == 0usize {
        return true
    }
    if stride < cols || len < cols || stride == 0usize {
        return false
    }
    rows - 1usize <= (len - cols) / stride
}

// `cols` columns of `kc` rows of B, filled up with zeros to panels of `NR` columns.
unsafe fn __mm_pack_b(kc: usize, cols: usize, b: Slice[f64], b_stride: usize, to: *f64) {
    let from = b.as_ptr()
    var out = __slice_mut_from_raw[f64](to, (cols + __MM_NR) * kc)
    var j = 0usize
    while j < cols {
        let w = __mm_min(__MM_NR, cols - j)
        for p in 0usize..kc {
            let row = p * b_stride + j
            let at = j * kc + p * __MM_NR
            if w == __MM_NR {
                for v in 0usize..__MM_VECS {
                    Simd[f64, __MM_LANES].load_unchecked(b, row + v * __MM_LANES).store_unchecked(&out, at + v * __MM_LANES)
                }
            } else {
                for l in 0usize..__MM_NR {
                    let x = if l < w { __ptr_read[f64](from, row + l) } else { 0.0 }
                    __ptr_write[f64](to, at + l, x)
                }
            }
        }
        j += __MM_NR
    }
}

// `rows` rows of `kc` columns of A in panels of `MR` rows; the rest of the last panel is not read.
unsafe fn __mm_pack_a(rows: usize, kc: usize, a: Slice[f64], a_stride: usize, to: *f64) {
    let from = a.as_ptr()
    var i = 0usize
    while i < rows {
        let h = __mm_min(__MM_MR, rows - i)
        let at = i * kc
        if h == __MM_MR {
            for p in 0usize..kc {
                for r in 0usize..__MM_MR {
                    __ptr_write[f64](to, at + p * __MM_MR + r, __ptr_read[f64](from, (i + r) * a_stride + p))
                }
            }
        } else {
            for r in 0usize..h {
                for p in 0usize..kc {
                    __ptr_write[f64](to, at + p * __MM_MR + r, __ptr_read[f64](from, (i + r) * a_stride + p))
                }
            }
        }
        i += __MM_MR
    }
}

// The slice from `at` on.
unsafe fn __mm_at(s: Slice[f64], at: usize) -> Slice[f64] {
    __slice_from_raw[f64](s.as_ptr().offset(at.wrapping_to_isize()), s.len() - at)
}

// `c[i * c_stride + j]` for `i < m`, `j < n` gets the sum of `a[i * a_stride + p] *
// b[p * b_stride + j]` for `p < k` added. `work` holds the packed parts: it grows to at most
// 8.6 MB (NC x KC of B and MC x KC of A), is emptied first, and is not needed afterwards.
pub fn matmul_add(m: usize, k: usize, n: usize, a: Slice[f64], a_stride: usize, b: Slice[f64], b_stride: usize, c: SliceMut[f64], c_stride: usize, inout work: List[f64]) {
    assert(__mm_fits(a.len(), m, k, a_stride))
    assert(__mm_fits(b.len(), k, n, b_stride))
    assert(__mm_fits(c.len(), m, n, c_stride))
    if m == 0usize || k == 0usize || n == 0usize {
        return
    }
    // A B that is used for one panel of A only is not worth packing either.
    let packed = m > __MM_MR && n > __MM_SMALL / k
    let kc_max = __mm_min(k, __MM_KC)
    // Whole panels of B, or only its last one, and one cache line to align them.
    let b_len = kc_max * (if packed { __mm_min(n, __MM_NC) + __MM_NR } else { __MM_NR })
    let a_len = if packed { kc_max * (__mm_min(m, __MM_MC) + __MM_MR) } else { 0usize }
    work.clear()
    work.reserve(b_len + a_len + 16usize)
    let base = Ptr[f64].from_addr((work.as_ptr().addr() + 63usize) / 64usize * 64usize)
    let c_ptr = c.as_ptr()
    unsafe {
        let b_buf = __slice_from_raw[f64](base, b_len)
        let a_ptr = base.offset(((b_len + 7usize) / 8usize * 8usize).wrapping_to_isize())
        let a_buf = __slice_from_raw[f64](a_ptr, a_len)
        var jc = 0usize
        while jc < n {
            let nc = __mm_min(__MM_NC, n - jc)
            let full = nc / __MM_NR * __MM_NR
            var pc = 0usize
            while pc < k {
                let kc = __mm_min(__MM_KC, k - pc)
                let b_part = __mm_at(b, pc * b_stride + jc)
                if packed {
                    __mm_pack_b(kc, nc, b_part, b_stride, base)
                } else if full < nc {
                    __mm_pack_b(kc, nc - full, __mm_at(b_part, full), b_stride, base)
                }
                var ic = 0usize
                while ic < m {
                    let mc = __mm_min(__MM_MC, m - ic)
                    let a_part = __mm_at(a, ic * a_stride + pc)
                    if packed {
                        __mm_pack_a(mc, kc, a_part, a_stride, a_ptr)
                    }
                    var jr = 0usize
                    while jr < nc {
                        var ir = 0usize
                        while ir < mc {
                            let rows = __mm_min(__MM_MR, mc - ir)
                            let c_at = (ic + ir) * c_stride + jc + jr
                            let c_len = c.len() - c_at
                            let to = __slice_mut_from_raw[f64](c_ptr.offset(c_at.wrapping_to_isize()), c_len)
                            if jr < full {
                                if packed {
                                    __mm_rows[true](rows, kc, __mm_at(a_buf, ir * kc), 1, __MM_MR, __mm_at(b_buf, jr * kc), __MM_NR, to, c_stride)
                                } else {
                                    __mm_rows[false](rows, kc, __mm_at(a_part, ir * a_stride), a_stride, 1, __mm_at(b_part, jr), b_stride, to, c_stride)
                                }
                            } else {
                                // The last columns: a whole block beside C, then the part that is in C.
                                var block: Array[f64, __MM_BLOCK] = Array.filled(0.0)
                                let view = __slice_mut_from_raw[f64](ptr_of(&block).cast[f64](), __MM_BLOCK)
                                if packed {
                                    __mm_rows[true](rows, kc, __mm_at(a_buf, ir * kc), 1, __MM_MR, __mm_at(b_buf, jr * kc), __MM_NR, view, __MM_NR)
                                } else {
                                    __mm_rows[false](rows, kc, __mm_at(a_part, ir * a_stride), a_stride, 1, b_buf, __MM_NR, view, __MM_NR)
                                }
                                for i in 0usize..rows {
                                    for j in 0usize..nc - full {
                                        let at = c_at + i * c_stride + j
                                        __ptr_write[f64](c_ptr, at, __ptr_read[f64](c_ptr, at) + block[checked i * __MM_NR + j])
                                    }
                                }
                            }
                            ir += __MM_MR
                        }
                        jr += __MM_NR
                    }
                    ic += __MM_MC
                }
                pc += __MM_KC
            }
            jc += __MM_NC
        }
    }
}
