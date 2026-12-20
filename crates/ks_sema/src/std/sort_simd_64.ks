// Optional AVX2 SIMD Quicksort for u64 and i64.
// Ported from Intel `x86-simd-sort` (BSD-3-Clause); gated on `__simd_has_avx2()`.
// Off by default (`sort_unstable` uses `ipnsort` in `std/sort_unstable.ks`); reachable via
// the internal `__avx2_sort_*` entrypoints below so tests keep checking correctness
// without linking unused SIMD sort code into user binaries.

// --- 64-bit unsigned (`u64`) ---
fn __avx2_sort4_u64(v_in: Array[u64, 4]) -> Array[u64, 4] {
    let m_pair: Array[u64, 4] = [0u64, 0xFFFFFFFFFFFFFFFFu64, 0u64, 0xFFFFFFFFFFFFFFFFu64]
    let m_half: Array[u64, 4] = [0u64, 0u64, 0xFFFFFFFFFFFFFFFFu64, 0xFFFFFFFFFFFFFFFFu64]
    let p_pair: Array[u32, 4] = [1u32, 0u32, 3u32, 2u32]
    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32]
    var v = v_in
    var t = __simd_permute_u64x4(v, p_pair)
    v = __simd_blend_u64x4(m_pair, __simd_min_u64x4(v, t), __simd_max_u64x4(v, t))
    t = __simd_permute_u64x4(v, p_rev)
    v = __simd_blend_u64x4(m_half, __simd_min_u64x4(v, t), __simd_max_u64x4(v, t))
    t = __simd_permute_u64x4(v, p_pair)
    __simd_blend_u64x4(m_pair, __simd_min_u64x4(v, t), __simd_max_u64x4(v, t))
}

fn __avx2_bm4_u64(v_in: Array[u64, 4]) -> Array[u64, 4] {
    let m_pair: Array[u64, 4] = [0u64, 0xFFFFFFFFFFFFFFFFu64, 0u64, 0xFFFFFFFFFFFFFFFFu64]
    let m_half: Array[u64, 4] = [0u64, 0u64, 0xFFFFFFFFFFFFFFFFu64, 0xFFFFFFFFFFFFFFFFu64]
    let p_half: Array[u32, 4] = [2u32, 3u32, 0u32, 1u32]
    let p_pair: Array[u32, 4] = [1u32, 0u32, 3u32, 2u32]
    var v = v_in
    var t = __simd_permute_u64x4(v, p_half)
    v = __simd_blend_u64x4(m_half, __simd_min_u64x4(v, t), __simd_max_u64x4(v, t))
    t = __simd_permute_u64x4(v, p_pair)
    __simd_blend_u64x4(m_pair, __simd_min_u64x4(v, t), __simd_max_u64x4(v, t))
}

fn __avx2_load_vec_u64(base: usize, idx: usize, len: usize) -> Array[u64, 4] {
    let start = idx * 4usize
    if start + 4usize <= len {
        return __simd_load_u64x4(base + idx * 32usize)
    }
    let max_v = 0xFFFFFFFFFFFFFFFFu64
    var v = __simd_splat_u64x4(max_v)
    if start >= len {
        return v
    }
    let addr = base + idx * 32usize
    let rem = len - start
    v[0usize] = __mem_read[u64](addr, 0usize)
    if rem >= 2usize {
        v[1usize] = __mem_read[u64](addr, 1usize)
    }
    if rem >= 3usize {
        v[2usize] = __mem_read[u64](addr, 2usize)
    }
    v
}

fn __avx2_store_vec_u64(base: usize, idx: usize, len: usize, v: Array[u64, 4]) {
    let start = idx * 4usize
    if start + 4usize <= len {
        __simd_store_u64x4(base + idx * 32usize, v)
        return
    }
    if start >= len {
        return
    }
    let addr = base + idx * 32usize
    let rem = len - start
    __mem_write[u64](addr, 0usize, v[0usize])
    if rem >= 2usize {
        __mem_write[u64](addr, 1usize, v[1usize])
    }
    if rem >= 3usize {
        __mem_write[u64](addr, 2usize, v[2usize])
    }
}

fn __avx2_bm32_inplace_u64(base: usize, len: usize) {
    var v0 = __avx2_load_vec_u64(base, 0usize, len)
    var v1 = __avx2_load_vec_u64(base, 1usize, len)
    var v2 = __avx2_load_vec_u64(base, 2usize, len)
    var v3 = __avx2_load_vec_u64(base, 3usize, len)
    var v4 = __avx2_load_vec_u64(base, 4usize, len)
    var v5 = __avx2_load_vec_u64(base, 5usize, len)
    var v6 = __avx2_load_vec_u64(base, 6usize, len)
    var v7 = __avx2_load_vec_u64(base, 7usize, len)

    let a0 = __simd_min_u64x4(v0, v4)
    let a4 = __simd_max_u64x4(v0, v4)
    let a1 = __simd_min_u64x4(v1, v5)
    let a5 = __simd_max_u64x4(v1, v5)
    let a2 = __simd_min_u64x4(v2, v6)
    let a6 = __simd_max_u64x4(v2, v6)
    let a3 = __simd_min_u64x4(v3, v7)
    let a7 = __simd_max_u64x4(v3, v7)

    let b0 = __simd_min_u64x4(a0, a2)
    let b2 = __simd_max_u64x4(a0, a2)
    let b1 = __simd_min_u64x4(a1, a3)
    let b3 = __simd_max_u64x4(a1, a3)
    let b4 = __simd_min_u64x4(a4, a6)
    let b6 = __simd_max_u64x4(a4, a6)
    let b5 = __simd_min_u64x4(a5, a7)
    let b7 = __simd_max_u64x4(a5, a7)

    v0 = __avx2_bm4_u64(__simd_min_u64x4(b0, b1))
    v1 = __avx2_bm4_u64(__simd_max_u64x4(b0, b1))
    v2 = __avx2_bm4_u64(__simd_min_u64x4(b2, b3))
    v3 = __avx2_bm4_u64(__simd_max_u64x4(b2, b3))
    v4 = __avx2_bm4_u64(__simd_min_u64x4(b4, b5))
    v5 = __avx2_bm4_u64(__simd_max_u64x4(b4, b5))
    v6 = __avx2_bm4_u64(__simd_min_u64x4(b6, b7))
    v7 = __avx2_bm4_u64(__simd_max_u64x4(b6, b7))

    __avx2_store_vec_u64(base, 0usize, len, v0)
    __avx2_store_vec_u64(base, 1usize, len, v1)
    __avx2_store_vec_u64(base, 2usize, len, v2)
    __avx2_store_vec_u64(base, 3usize, len, v3)
    __avx2_store_vec_u64(base, 4usize, len, v4)
    __avx2_store_vec_u64(base, 5usize, len, v5)
    __avx2_store_vec_u64(base, 6usize, len, v6)
    __avx2_store_vec_u64(base, 7usize, len, v7)
}

fn __avx2_sort32_u64(base: usize, len: usize) {
    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32]
    var v0 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 0usize, len))
    if len <= 4usize {
        __avx2_store_vec_u64(base, 0usize, len, v0)
        return
    }
    var v1 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 1usize, len))
    let r1 = __simd_permute_u64x4(v1, p_rev)
    v1 = __avx2_bm4_u64(__simd_max_u64x4(v0, r1))
    v0 = __avx2_bm4_u64(__simd_min_u64x4(v0, r1))
    if len <= 8usize {
        __avx2_store_vec_u64(base, 0usize, len, v0)
        __avx2_store_vec_u64(base, 1usize, len, v1)
        return
    }
    var v2 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 2usize, len))
    var v3 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 3usize, len))
    let r3 = __simd_permute_u64x4(v3, p_rev)
    v3 = __avx2_bm4_u64(__simd_max_u64x4(v2, r3))
    v2 = __avx2_bm4_u64(__simd_min_u64x4(v2, r3))

    let rv3 = __simd_permute_u64x4(v3, p_rev)
    let rv2 = __simd_permute_u64x4(v2, p_rev)
    let a0 = __simd_min_u64x4(v0, rv3)
    let a2 = __simd_max_u64x4(v0, rv3)
    let a1 = __simd_min_u64x4(v1, rv2)
    let a3 = __simd_max_u64x4(v1, rv2)
    v0 = __avx2_bm4_u64(__simd_min_u64x4(a0, a1))
    v1 = __avx2_bm4_u64(__simd_max_u64x4(a0, a1))
    v2 = __avx2_bm4_u64(__simd_min_u64x4(a2, a3))
    v3 = __avx2_bm4_u64(__simd_max_u64x4(a2, a3))
    if len <= 16usize {
        __avx2_store_vec_u64(base, 0usize, len, v0)
        __avx2_store_vec_u64(base, 1usize, len, v1)
        __avx2_store_vec_u64(base, 2usize, len, v2)
        __avx2_store_vec_u64(base, 3usize, len, v3)
        return
    }
    var v4 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 4usize, len))
    var v5 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 5usize, len))
    let r5 = __simd_permute_u64x4(v5, p_rev)
    v5 = __avx2_bm4_u64(__simd_max_u64x4(v4, r5))
    v4 = __avx2_bm4_u64(__simd_min_u64x4(v4, r5))

    var v6 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 6usize, len))
    var v7 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 7usize, len))
    let r7 = __simd_permute_u64x4(v7, p_rev)
    v7 = __avx2_bm4_u64(__simd_max_u64x4(v6, r7))
    v6 = __avx2_bm4_u64(__simd_min_u64x4(v6, r7))

    let rv7 = __simd_permute_u64x4(v7, p_rev)
    let rv6 = __simd_permute_u64x4(v6, p_rev)
    let c0 = __simd_min_u64x4(v4, rv7)
    let c2 = __simd_max_u64x4(v4, rv7)
    let c1 = __simd_min_u64x4(v5, rv6)
    let c3 = __simd_max_u64x4(v5, rv6)
    v4 = __avx2_bm4_u64(__simd_min_u64x4(c0, c1))
    v5 = __avx2_bm4_u64(__simd_max_u64x4(c0, c1))
    v6 = __avx2_bm4_u64(__simd_min_u64x4(c2, c3))
    v7 = __avx2_bm4_u64(__simd_max_u64x4(c2, c3))

    let m4 = __simd_permute_u64x4(v7, p_rev)
    let m5 = __simd_permute_u64x4(v6, p_rev)
    let m6 = __simd_permute_u64x4(v5, p_rev)
    let m7 = __simd_permute_u64x4(v4, p_rev)
    let d0 = __simd_min_u64x4(v0, m4)
    let d4 = __simd_max_u64x4(v0, m4)
    let d1 = __simd_min_u64x4(v1, m5)
    let d5 = __simd_max_u64x4(v1, m5)
    let d2 = __simd_min_u64x4(v2, m6)
    let d6 = __simd_max_u64x4(v2, m6)
    let d3 = __simd_min_u64x4(v3, m7)
    let d7 = __simd_max_u64x4(v3, m7)

    let e0 = __simd_min_u64x4(d0, d2)
    let e2 = __simd_max_u64x4(d0, d2)
    let e1 = __simd_min_u64x4(d1, d3)
    let e3 = __simd_max_u64x4(d1, d3)
    let e4 = __simd_min_u64x4(d4, d6)
    let e6 = __simd_max_u64x4(d4, d6)
    let e5 = __simd_min_u64x4(d5, d7)
    let e7 = __simd_max_u64x4(d5, d7)

    v0 = __avx2_bm4_u64(__simd_min_u64x4(e0, e1))
    v1 = __avx2_bm4_u64(__simd_max_u64x4(e0, e1))
    v2 = __avx2_bm4_u64(__simd_min_u64x4(e2, e3))
    v3 = __avx2_bm4_u64(__simd_max_u64x4(e2, e3))
    v4 = __avx2_bm4_u64(__simd_min_u64x4(e4, e5))
    v5 = __avx2_bm4_u64(__simd_max_u64x4(e4, e5))
    v6 = __avx2_bm4_u64(__simd_min_u64x4(e6, e7))
    v7 = __avx2_bm4_u64(__simd_max_u64x4(e6, e7))

    __avx2_store_vec_u64(base, 0usize, len, v0)
    __avx2_store_vec_u64(base, 1usize, len, v1)
    __avx2_store_vec_u64(base, 2usize, len, v2)
    __avx2_store_vec_u64(base, 3usize, len, v3)
    __avx2_store_vec_u64(base, 4usize, len, v4)
    __avx2_store_vec_u64(base, 5usize, len, v5)
    __avx2_store_vec_u64(base, 6usize, len, v6)
    __avx2_store_vec_u64(base, 7usize, len, v7)
}

fn __avx2_small_sort_u64(ptr: usize, lo: usize, hi: usize) {
    let len = hi - lo
    if len <= 1usize {
        return
    }
    if len < 4usize {
        __ipn_small_sort_network[u64](ptr, lo, hi, fn(a: u64, b: u64) => a < b)
        return
    }
    let base = ptr + lo * 8usize
    if len <= 32usize {
        __avx2_sort32_u64(base, len)
        return
    }
    __avx2_sort32_u64(base, 32usize)
    let rem = len - 32usize
    let hi_base = base + 256usize
    __avx2_sort32_u64(hi_base, rem)

    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32]
    let u0 = __avx2_load_vec_u64(hi_base, 0usize, rem)
    let u1 = __avx2_load_vec_u64(hi_base, 1usize, rem)
    let u2 = __avx2_load_vec_u64(hi_base, 2usize, rem)
    let u3 = __avx2_load_vec_u64(hi_base, 3usize, rem)
    let u4 = __avx2_load_vec_u64(hi_base, 4usize, rem)
    let u5 = __avx2_load_vec_u64(hi_base, 5usize, rem)
    let u6 = __avx2_load_vec_u64(hi_base, 6usize, rem)
    let u7 = __avx2_load_vec_u64(hi_base, 7usize, rem)

    let l0 = __simd_load_u64x4(base)
    let r0 = __simd_permute_u64x4(u7, p_rev)
    __simd_store_u64x4(base, __simd_min_u64x4(l0, r0))
    let h0 = __simd_max_u64x4(l0, r0)

    let l1 = __simd_load_u64x4(base + 32usize)
    let r1 = __simd_permute_u64x4(u6, p_rev)
    __simd_store_u64x4(base + 32usize, __simd_min_u64x4(l1, r1))
    let h1 = __simd_max_u64x4(l1, r1)

    let l2 = __simd_load_u64x4(base + 64usize)
    let r2 = __simd_permute_u64x4(u5, p_rev)
    __simd_store_u64x4(base + 64usize, __simd_min_u64x4(l2, r2))
    let h2 = __simd_max_u64x4(l2, r2)

    let l3 = __simd_load_u64x4(base + 96usize)
    let r3 = __simd_permute_u64x4(u4, p_rev)
    __simd_store_u64x4(base + 96usize, __simd_min_u64x4(l3, r3))
    let h3 = __simd_max_u64x4(l3, r3)

    let l4 = __simd_load_u64x4(base + 128usize)
    let r4 = __simd_permute_u64x4(u3, p_rev)
    __simd_store_u64x4(base + 128usize, __simd_min_u64x4(l4, r4))
    let h4 = __simd_max_u64x4(l4, r4)

    let l5 = __simd_load_u64x4(base + 160usize)
    let r5 = __simd_permute_u64x4(u2, p_rev)
    __simd_store_u64x4(base + 160usize, __simd_min_u64x4(l5, r5))
    let h5 = __simd_max_u64x4(l5, r5)

    let l6 = __simd_load_u64x4(base + 192usize)
    let r6 = __simd_permute_u64x4(u1, p_rev)
    __simd_store_u64x4(base + 192usize, __simd_min_u64x4(l6, r6))
    let h6 = __simd_max_u64x4(l6, r6)

    let l7 = __simd_load_u64x4(base + 224usize)
    let r7 = __simd_permute_u64x4(u0, p_rev)
    __simd_store_u64x4(base + 224usize, __simd_min_u64x4(l7, r7))
    let h7 = __simd_max_u64x4(l7, r7)

    let ha0 = __simd_min_u64x4(h0, h4)
    let ha4 = __simd_max_u64x4(h0, h4)
    let ha1 = __simd_min_u64x4(h1, h5)
    let ha5 = __simd_max_u64x4(h1, h5)
    let ha2 = __simd_min_u64x4(h2, h6)
    let ha6 = __simd_max_u64x4(h2, h6)
    let ha3 = __simd_min_u64x4(h3, h7)
    let ha7 = __simd_max_u64x4(h3, h7)

    let hb0 = __simd_min_u64x4(ha0, ha2)
    let hb2 = __simd_max_u64x4(ha0, ha2)
    let hb1 = __simd_min_u64x4(ha1, ha3)
    let hb3 = __simd_max_u64x4(ha1, ha3)
    let hb4 = __simd_min_u64x4(ha4, ha6)
    let hb6 = __simd_max_u64x4(ha4, ha6)
    let hb5 = __simd_min_u64x4(ha5, ha7)
    let hb7 = __simd_max_u64x4(ha5, ha7)

    __avx2_store_vec_u64(hi_base, 0usize, rem, __avx2_bm4_u64(__simd_min_u64x4(hb0, hb1)))
    __avx2_store_vec_u64(hi_base, 1usize, rem, __avx2_bm4_u64(__simd_max_u64x4(hb0, hb1)))
    __avx2_store_vec_u64(hi_base, 2usize, rem, __avx2_bm4_u64(__simd_min_u64x4(hb2, hb3)))
    __avx2_store_vec_u64(hi_base, 3usize, rem, __avx2_bm4_u64(__simd_max_u64x4(hb2, hb3)))
    __avx2_store_vec_u64(hi_base, 4usize, rem, __avx2_bm4_u64(__simd_min_u64x4(hb4, hb5)))
    __avx2_store_vec_u64(hi_base, 5usize, rem, __avx2_bm4_u64(__simd_max_u64x4(hb4, hb5)))
    __avx2_store_vec_u64(hi_base, 6usize, rem, __avx2_bm4_u64(__simd_min_u64x4(hb6, hb7)))
    __avx2_store_vec_u64(hi_base, 7usize, rem, __avx2_bm4_u64(__simd_max_u64x4(hb6, hb7)))

    __avx2_bm32_inplace_u64(base, 32usize)
}

fn __avx2_partition_lt_u64(ptr: usize, lo: usize, hi: usize, pivot: u64) -> usize {
    let lo_addr = ptr + lo * 8usize
    let hi_addr = ptr + hi * 8usize
    let piv_v = __simd_splat_u64x4(pivot)

    let sl0 = __simd_load_u64x4(lo_addr)
    let sl1 = __simd_load_u64x4(lo_addr + 32usize)
    let sl2 = __simd_load_u64x4(lo_addr + 64usize)
    let sl3 = __simd_load_u64x4(lo_addr + 96usize)
    let sr0 = __simd_load_u64x4(hi_addr - 128usize)
    let sr1 = __simd_load_u64x4(hi_addr - 96usize)
    let sr2 = __simd_load_u64x4(hi_addr - 64usize)
    let sr3 = __simd_load_u64x4(hi_addr - 32usize)

    var read_l = lo_addr + 128usize
    var read_r = hi_addr - 128usize
    var write_l = lo_addr
    var write_r = hi_addr

    while read_r - read_l >= 128usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l
            read_l += 128usize
            a
        } else {
            read_r -= 128usize
            read_r
        }
        let v0 = __simd_load_u64x4(src_addr)
        let v1 = __simd_load_u64x4(src_addr + 32usize)
        let v2 = __simd_load_u64x4(src_addr + 64usize)
        let v3 = __simd_load_u64x4(src_addr + 96usize)

        let lt0 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(v0, piv_v))
        let n0 = __simd_compress_store_u64x4(write_l, v0, lt0)
        let _ = __simd_compress_store_right_u64x4(write_r, v0, 15u32 - lt0)
        write_l += n0 * 8usize
        write_r -= (4usize - n0) * 8usize

        let lt1 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(v1, piv_v))
        let n1 = __simd_compress_store_u64x4(write_l, v1, lt1)
        let _ = __simd_compress_store_right_u64x4(write_r, v1, 15u32 - lt1)
        write_l += n1 * 8usize
        write_r -= (4usize - n1) * 8usize

        let lt2 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(v2, piv_v))
        let n2 = __simd_compress_store_u64x4(write_l, v2, lt2)
        let _ = __simd_compress_store_right_u64x4(write_r, v2, 15u32 - lt2)
        write_l += n2 * 8usize
        write_r -= (4usize - n2) * 8usize

        let lt3 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(v3, piv_v))
        let n3 = __simd_compress_store_u64x4(write_l, v3, lt3)
        let _ = __simd_compress_store_right_u64x4(write_r, v3, 15u32 - lt3)
        write_l += n3 * 8usize
        write_r -= (4usize - n3) * 8usize
    }

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l
            read_l += 32usize
            a
        } else {
            read_r -= 32usize
            read_r
        }
        let curr = __simd_load_u64x4(src_addr)
        let lt = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(curr, piv_v))
        let n_lt = __simd_compress_store_u64x4(write_l, curr, lt)
        let _ = __simd_compress_store_right_u64x4(write_r, curr, 15u32 - lt)
        write_l += n_lt * 8usize
        write_r -= (4usize - n_lt) * 8usize
    }

    let rem_bytes = read_r - read_l
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[u64](read_l, 0usize)
            read_l += 8usize
            if v < pivot {
                __mem_write[u64](write_l, 0usize, v)
                write_l += 8usize
            } else {
                write_r -= 8usize
                __mem_write[u64](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 8usize
            let v = __mem_read[u64](read_r, 0usize)
            if v < pivot {
                __mem_write[u64](write_l, 0usize, v)
                write_l += 8usize
            } else {
                write_r -= 8usize
                __mem_write[u64](write_r, 0usize, v)
            }
        }
    }

    let ltl0 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sl0, piv_v))
    let nl0 = __simd_compress_store_u64x4(write_l, sl0, ltl0)
    let _ = __simd_compress_store_right_u64x4(write_r, sl0, 15u32 - ltl0)
    write_l += nl0 * 8usize
    write_r -= (4usize - nl0) * 8usize

    let ltl1 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sl1, piv_v))
    let nl1 = __simd_compress_store_u64x4(write_l, sl1, ltl1)
    let _ = __simd_compress_store_right_u64x4(write_r, sl1, 15u32 - ltl1)
    write_l += nl1 * 8usize
    write_r -= (4usize - nl1) * 8usize

    let ltl2 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sl2, piv_v))
    let nl2 = __simd_compress_store_u64x4(write_l, sl2, ltl2)
    let _ = __simd_compress_store_right_u64x4(write_r, sl2, 15u32 - ltl2)
    write_l += nl2 * 8usize
    write_r -= (4usize - nl2) * 8usize

    let ltl3 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sl3, piv_v))
    let nl3 = __simd_compress_store_u64x4(write_l, sl3, ltl3)
    let _ = __simd_compress_store_right_u64x4(write_r, sl3, 15u32 - ltl3)
    write_l += nl3 * 8usize
    write_r -= (4usize - nl3) * 8usize

    let ltr0 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sr0, piv_v))
    let nr0 = __simd_compress_store_u64x4(write_l, sr0, ltr0)
    let _ = __simd_compress_store_right_u64x4(write_r, sr0, 15u32 - ltr0)
    write_l += nr0 * 8usize
    write_r -= (4usize - nr0) * 8usize

    let ltr1 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sr1, piv_v))
    let nr1 = __simd_compress_store_u64x4(write_l, sr1, ltr1)
    let _ = __simd_compress_store_right_u64x4(write_r, sr1, 15u32 - ltr1)
    write_l += nr1 * 8usize
    write_r -= (4usize - nr1) * 8usize

    let ltr2 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sr2, piv_v))
    let nr2 = __simd_compress_store_u64x4(write_l, sr2, ltr2)
    let _ = __simd_compress_store_right_u64x4(write_r, sr2, 15u32 - ltr2)
    write_l += nr2 * 8usize
    write_r -= (4usize - nr2) * 8usize

    let f0 = sr3[0usize]
    if f0 < pivot {
        __mem_write[u64](write_l, 0usize, f0)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[u64](write_r, 0usize, f0)
    }
    let f1 = sr3[1usize]
    if f1 < pivot {
        __mem_write[u64](write_l, 0usize, f1)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[u64](write_r, 0usize, f1)
    }
    let f2 = sr3[2usize]
    if f2 < pivot {
        __mem_write[u64](write_l, 0usize, f2)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[u64](write_r, 0usize, f2)
    }
    let f3 = sr3[3usize]
    if f3 < pivot {
        __mem_write[u64](write_l, 0usize, f3)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[u64](write_r, 0usize, f3)
    }

    (write_l - lo_addr) / 8usize
}

@cold
fn __avx2_partition_le_u64(ptr: usize, lo: usize, hi: usize, pivot: u64) -> usize {
    let lo_addr = ptr + lo * 8usize
    let hi_addr = ptr + hi * 8usize
    let piv_v = __simd_splat_u64x4(pivot)

    let saved_l = __simd_load_u64x4(lo_addr)
    let saved_r = __simd_load_u64x4(hi_addr - 32usize)
    var read_l = lo_addr + 32usize
    var read_r = hi_addr - 32usize
    var write_l = lo_addr
    var write_r = hi_addr

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l
            read_l += 32usize
            a
        } else {
            read_r -= 32usize
            read_r
        }
        let curr = __simd_load_u64x4(src_addr)
        let gt_mm = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(piv_v, curr))
        let n_le = __simd_compress_store_u64x4(write_l, curr, 15u32 - gt_mm)
        let _ = __simd_compress_store_right_u64x4(write_r, curr, gt_mm)
        write_l += n_le * 8usize
        write_r -= (4usize - n_le) * 8usize
    }

    let rem_bytes = read_r - read_l
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[u64](read_l, 0usize)
            read_l += 8usize
            if v <= pivot {
                __mem_write[u64](write_l, 0usize, v)
                write_l += 8usize
            } else {
                write_r -= 8usize
                __mem_write[u64](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 8usize
            let v = __mem_read[u64](read_r, 0usize)
            if v <= pivot {
                __mem_write[u64](write_l, 0usize, v)
                write_l += 8usize
            } else {
                write_r -= 8usize
                __mem_write[u64](write_r, 0usize, v)
            }
        }
    }

    let gt_l = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(piv_v, saved_l))
    let nl = __simd_compress_store_u64x4(write_l, saved_l, 15u32 - gt_l)
    let _ = __simd_compress_store_right_u64x4(write_r, saved_l, gt_l)
    write_l += nl * 8usize
    write_r -= (4usize - nl) * 8usize

    let f0 = saved_r[0usize]
    if f0 <= pivot {
        __mem_write[u64](write_l, 0usize, f0)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[u64](write_r, 0usize, f0)
    }
    let f1 = saved_r[1usize]
    if f1 <= pivot {
        __mem_write[u64](write_l, 0usize, f1)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[u64](write_r, 0usize, f1)
    }
    let f2 = saved_r[2usize]
    if f2 <= pivot {
        __mem_write[u64](write_l, 0usize, f2)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[u64](write_r, 0usize, f2)
    }
    let f3 = saved_r[3usize]
    if f3 <= pivot {
        __mem_write[u64](write_l, 0usize, f3)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[u64](write_r, 0usize, f3)
    }

    (write_l - lo_addr) / 8usize
}

fn __avx2_qsort_u64(ptr: usize, lo_in: usize, hi_in: usize, limit_in: usize) {
    var lo = lo_in
    var hi = hi_in
    var limit = limit_in
    while true {
        let len = hi - lo
        if len <= 64usize {
            __avx2_small_sort_u64(ptr, lo, hi)
            return
        }
        if limit == 0usize {
            __ipn_heapsort[u64](ptr, lo, hi, fn(a: u64, b: u64) => a < b)
            return
        }
        limit -= 1usize
        let piv_idx = __ipn_choose_pivot[u64](ptr, lo, hi, fn(a: u64, b: u64) => a < b)
        let pivot = __mem_read[u64](ptr, piv_idx)
        let num_lt = __avx2_partition_lt_u64(ptr, lo, hi, pivot)
        if num_lt == 0usize {
            let num_le = __avx2_partition_le_u64(ptr, lo, hi, pivot)
            lo += num_le
            continue
        }
        __avx2_qsort_u64(ptr, lo, lo + num_lt, limit)
        lo += num_lt
    }
}

fn __avx2_sort_u64(ptr: usize, len: usize) {
    if !__simd_has_avx2() {
        __ipnsort_by[u64](ptr, len, fn(a: u64, b: u64) => a < b)
        return
    }
    if len < 2usize {
        return
    }
    if len <= 64usize {
        __avx2_small_sort_u64(ptr, 0usize, len)
        return
    }
    var run_len: usize = 2usize
    var was_reversed = false
    if __mem_read[u64](ptr, 1usize) < __mem_read[u64](ptr, 0usize) {
        was_reversed = true
        while run_len < len && __mem_read[u64](ptr, run_len) < __mem_read[u64](ptr, run_len - 1usize) {
            run_len += 1usize
        }
    } else {
        while run_len < len && !(__mem_read[u64](ptr, run_len) < __mem_read[u64](ptr, run_len - 1usize)) {
            run_len += 1usize
        }
    }
    if run_len == len {
        if was_reversed {
            __sort_reverse[u64](ptr, 0usize, len)
        }
        return
    }
    let limit = 2usize * __floor_log2(len)
    __avx2_qsort_u64(ptr, 0usize, len, limit)
}

// --- 64-bit signed (`i64`) ---
fn __avx2_sort4_i64(v_in: Array[i64, 4]) -> Array[i64, 4] {
    let m_pair: Array[i64, 4] = [0i64, -1i64, 0i64, -1i64]
    let m_half: Array[i64, 4] = [0i64, 0i64, -1i64, -1i64]
    let p_pair: Array[u32, 4] = [1u32, 0u32, 3u32, 2u32]
    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32]
    var v = v_in
    var t = __simd_permute_i64x4(v, p_pair)
    v = __simd_blend_i64x4(m_pair, __simd_min_i64x4(v, t), __simd_max_i64x4(v, t))
    t = __simd_permute_i64x4(v, p_rev)
    v = __simd_blend_i64x4(m_half, __simd_min_i64x4(v, t), __simd_max_i64x4(v, t))
    t = __simd_permute_i64x4(v, p_pair)
    __simd_blend_i64x4(m_pair, __simd_min_i64x4(v, t), __simd_max_i64x4(v, t))
}

fn __avx2_bm4_i64(v_in: Array[i64, 4]) -> Array[i64, 4] {
    let m_pair: Array[i64, 4] = [0i64, -1i64, 0i64, -1i64]
    let m_half: Array[i64, 4] = [0i64, 0i64, -1i64, -1i64]
    let p_half: Array[u32, 4] = [2u32, 3u32, 0u32, 1u32]
    let p_pair: Array[u32, 4] = [1u32, 0u32, 3u32, 2u32]
    var v = v_in
    var t = __simd_permute_i64x4(v, p_half)
    v = __simd_blend_i64x4(m_half, __simd_min_i64x4(v, t), __simd_max_i64x4(v, t))
    t = __simd_permute_i64x4(v, p_pair)
    __simd_blend_i64x4(m_pair, __simd_min_i64x4(v, t), __simd_max_i64x4(v, t))
}

fn __avx2_load_vec_i64(base: usize, idx: usize, len: usize) -> Array[i64, 4] {
    let start = idx * 4usize
    if start + 4usize <= len {
        return __simd_load_i64x4(base + idx * 32usize)
    }
    let max_v = 9223372036854775807i64
    var v = __simd_splat_i64x4(max_v)
    if start >= len {
        return v
    }
    let addr = base + idx * 32usize
    let rem = len - start
    v[0usize] = __mem_read[i64](addr, 0usize)
    if rem >= 2usize {
        v[1usize] = __mem_read[i64](addr, 1usize)
    }
    if rem >= 3usize {
        v[2usize] = __mem_read[i64](addr, 2usize)
    }
    v
}

fn __avx2_store_vec_i64(base: usize, idx: usize, len: usize, v: Array[i64, 4]) {
    let start = idx * 4usize
    if start + 4usize <= len {
        __simd_store_i64x4(base + idx * 32usize, v)
        return
    }
    if start >= len {
        return
    }
    let addr = base + idx * 32usize
    let rem = len - start
    __mem_write[i64](addr, 0usize, v[0usize])
    if rem >= 2usize {
        __mem_write[i64](addr, 1usize, v[1usize])
    }
    if rem >= 3usize {
        __mem_write[i64](addr, 2usize, v[2usize])
    }
}

fn __avx2_bm32_inplace_i64(base: usize, len: usize) {
    var v0 = __avx2_load_vec_i64(base, 0usize, len)
    var v1 = __avx2_load_vec_i64(base, 1usize, len)
    var v2 = __avx2_load_vec_i64(base, 2usize, len)
    var v3 = __avx2_load_vec_i64(base, 3usize, len)
    var v4 = __avx2_load_vec_i64(base, 4usize, len)
    var v5 = __avx2_load_vec_i64(base, 5usize, len)
    var v6 = __avx2_load_vec_i64(base, 6usize, len)
    var v7 = __avx2_load_vec_i64(base, 7usize, len)

    let a0 = __simd_min_i64x4(v0, v4)
    let a4 = __simd_max_i64x4(v0, v4)
    let a1 = __simd_min_i64x4(v1, v5)
    let a5 = __simd_max_i64x4(v1, v5)
    let a2 = __simd_min_i64x4(v2, v6)
    let a6 = __simd_max_i64x4(v2, v6)
    let a3 = __simd_min_i64x4(v3, v7)
    let a7 = __simd_max_i64x4(v3, v7)

    let b0 = __simd_min_i64x4(a0, a2)
    let b2 = __simd_max_i64x4(a0, a2)
    let b1 = __simd_min_i64x4(a1, a3)
    let b3 = __simd_max_i64x4(a1, a3)
    let b4 = __simd_min_i64x4(a4, a6)
    let b6 = __simd_max_i64x4(a4, a6)
    let b5 = __simd_min_i64x4(a5, a7)
    let b7 = __simd_max_i64x4(a5, a7)

    v0 = __avx2_bm4_i64(__simd_min_i64x4(b0, b1))
    v1 = __avx2_bm4_i64(__simd_max_i64x4(b0, b1))
    v2 = __avx2_bm4_i64(__simd_min_i64x4(b2, b3))
    v3 = __avx2_bm4_i64(__simd_max_i64x4(b2, b3))
    v4 = __avx2_bm4_i64(__simd_min_i64x4(b4, b5))
    v5 = __avx2_bm4_i64(__simd_max_i64x4(b4, b5))
    v6 = __avx2_bm4_i64(__simd_min_i64x4(b6, b7))
    v7 = __avx2_bm4_i64(__simd_max_i64x4(b6, b7))

    __avx2_store_vec_i64(base, 0usize, len, v0)
    __avx2_store_vec_i64(base, 1usize, len, v1)
    __avx2_store_vec_i64(base, 2usize, len, v2)
    __avx2_store_vec_i64(base, 3usize, len, v3)
    __avx2_store_vec_i64(base, 4usize, len, v4)
    __avx2_store_vec_i64(base, 5usize, len, v5)
    __avx2_store_vec_i64(base, 6usize, len, v6)
    __avx2_store_vec_i64(base, 7usize, len, v7)
}

fn __avx2_sort32_i64(base: usize, len: usize) {
    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32]
    var v0 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 0usize, len))
    if len <= 4usize {
        __avx2_store_vec_i64(base, 0usize, len, v0)
        return
    }
    var v1 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 1usize, len))
    let r1 = __simd_permute_i64x4(v1, p_rev)
    v1 = __avx2_bm4_i64(__simd_max_i64x4(v0, r1))
    v0 = __avx2_bm4_i64(__simd_min_i64x4(v0, r1))
    if len <= 8usize {
        __avx2_store_vec_i64(base, 0usize, len, v0)
        __avx2_store_vec_i64(base, 1usize, len, v1)
        return
    }
    var v2 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 2usize, len))
    var v3 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 3usize, len))
    let r3 = __simd_permute_i64x4(v3, p_rev)
    v3 = __avx2_bm4_i64(__simd_max_i64x4(v2, r3))
    v2 = __avx2_bm4_i64(__simd_min_i64x4(v2, r3))

    let rv3 = __simd_permute_i64x4(v3, p_rev)
    let rv2 = __simd_permute_i64x4(v2, p_rev)
    let a0 = __simd_min_i64x4(v0, rv3)
    let a2 = __simd_max_i64x4(v0, rv3)
    let a1 = __simd_min_i64x4(v1, rv2)
    let a3 = __simd_max_i64x4(v1, rv2)
    v0 = __avx2_bm4_i64(__simd_min_i64x4(a0, a1))
    v1 = __avx2_bm4_i64(__simd_max_i64x4(a0, a1))
    v2 = __avx2_bm4_i64(__simd_min_i64x4(a2, a3))
    v3 = __avx2_bm4_i64(__simd_max_i64x4(a2, a3))
    if len <= 16usize {
        __avx2_store_vec_i64(base, 0usize, len, v0)
        __avx2_store_vec_i64(base, 1usize, len, v1)
        __avx2_store_vec_i64(base, 2usize, len, v2)
        __avx2_store_vec_i64(base, 3usize, len, v3)
        return
    }
    var v4 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 4usize, len))
    var v5 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 5usize, len))
    let r5 = __simd_permute_i64x4(v5, p_rev)
    v5 = __avx2_bm4_i64(__simd_max_i64x4(v4, r5))
    v4 = __avx2_bm4_i64(__simd_min_i64x4(v4, r5))

    var v6 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 6usize, len))
    var v7 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 7usize, len))
    let r7 = __simd_permute_i64x4(v7, p_rev)
    v7 = __avx2_bm4_i64(__simd_max_i64x4(v6, r7))
    v6 = __avx2_bm4_i64(__simd_min_i64x4(v6, r7))

    let rv7 = __simd_permute_i64x4(v7, p_rev)
    let rv6 = __simd_permute_i64x4(v6, p_rev)
    let c0 = __simd_min_i64x4(v4, rv7)
    let c2 = __simd_max_i64x4(v4, rv7)
    let c1 = __simd_min_i64x4(v5, rv6)
    let c3 = __simd_max_i64x4(v5, rv6)
    v4 = __avx2_bm4_i64(__simd_min_i64x4(c0, c1))
    v5 = __avx2_bm4_i64(__simd_max_i64x4(c0, c1))
    v6 = __avx2_bm4_i64(__simd_min_i64x4(c2, c3))
    v7 = __avx2_bm4_i64(__simd_max_i64x4(c2, c3))

    let m4 = __simd_permute_i64x4(v7, p_rev)
    let m5 = __simd_permute_i64x4(v6, p_rev)
    let m6 = __simd_permute_i64x4(v5, p_rev)
    let m7 = __simd_permute_i64x4(v4, p_rev)
    let d0 = __simd_min_i64x4(v0, m4)
    let d4 = __simd_max_i64x4(v0, m4)
    let d1 = __simd_min_i64x4(v1, m5)
    let d5 = __simd_max_i64x4(v1, m5)
    let d2 = __simd_min_i64x4(v2, m6)
    let d6 = __simd_max_i64x4(v2, m6)
    let d3 = __simd_min_i64x4(v3, m7)
    let d7 = __simd_max_i64x4(v3, m7)

    let e0 = __simd_min_i64x4(d0, d2)
    let e2 = __simd_max_i64x4(d0, d2)
    let e1 = __simd_min_i64x4(d1, d3)
    let e3 = __simd_max_i64x4(d1, d3)
    let e4 = __simd_min_i64x4(d4, d6)
    let e6 = __simd_max_i64x4(d4, d6)
    let e5 = __simd_min_i64x4(d5, d7)
    let e7 = __simd_max_i64x4(d5, d7)

    v0 = __avx2_bm4_i64(__simd_min_i64x4(e0, e1))
    v1 = __avx2_bm4_i64(__simd_max_i64x4(e0, e1))
    v2 = __avx2_bm4_i64(__simd_min_i64x4(e2, e3))
    v3 = __avx2_bm4_i64(__simd_max_i64x4(e2, e3))
    v4 = __avx2_bm4_i64(__simd_min_i64x4(e4, e5))
    v5 = __avx2_bm4_i64(__simd_max_i64x4(e4, e5))
    v6 = __avx2_bm4_i64(__simd_min_i64x4(e6, e7))
    v7 = __avx2_bm4_i64(__simd_max_i64x4(e6, e7))

    __avx2_store_vec_i64(base, 0usize, len, v0)
    __avx2_store_vec_i64(base, 1usize, len, v1)
    __avx2_store_vec_i64(base, 2usize, len, v2)
    __avx2_store_vec_i64(base, 3usize, len, v3)
    __avx2_store_vec_i64(base, 4usize, len, v4)
    __avx2_store_vec_i64(base, 5usize, len, v5)
    __avx2_store_vec_i64(base, 6usize, len, v6)
    __avx2_store_vec_i64(base, 7usize, len, v7)
}

fn __avx2_small_sort_i64(ptr: usize, lo: usize, hi: usize) {
    let len = hi - lo
    if len <= 1usize {
        return
    }
    if len < 4usize {
        __ipn_small_sort_network[i64](ptr, lo, hi, fn(a: i64, b: i64) => a < b)
        return
    }
    let base = ptr + lo * 8usize
    if len <= 32usize {
        __avx2_sort32_i64(base, len)
        return
    }
    __avx2_sort32_i64(base, 32usize)
    let rem = len - 32usize
    let hi_base = base + 256usize
    __avx2_sort32_i64(hi_base, rem)

    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32]
    let u0 = __avx2_load_vec_i64(hi_base, 0usize, rem)
    let u1 = __avx2_load_vec_i64(hi_base, 1usize, rem)
    let u2 = __avx2_load_vec_i64(hi_base, 2usize, rem)
    let u3 = __avx2_load_vec_i64(hi_base, 3usize, rem)
    let u4 = __avx2_load_vec_i64(hi_base, 4usize, rem)
    let u5 = __avx2_load_vec_i64(hi_base, 5usize, rem)
    let u6 = __avx2_load_vec_i64(hi_base, 6usize, rem)
    let u7 = __avx2_load_vec_i64(hi_base, 7usize, rem)

    let l0 = __simd_load_i64x4(base)
    let r0 = __simd_permute_i64x4(u7, p_rev)
    __simd_store_i64x4(base, __simd_min_i64x4(l0, r0))
    let h0 = __simd_max_i64x4(l0, r0)

    let l1 = __simd_load_i64x4(base + 32usize)
    let r1 = __simd_permute_i64x4(u6, p_rev)
    __simd_store_i64x4(base + 32usize, __simd_min_i64x4(l1, r1))
    let h1 = __simd_max_i64x4(l1, r1)

    let l2 = __simd_load_i64x4(base + 64usize)
    let r2 = __simd_permute_i64x4(u5, p_rev)
    __simd_store_i64x4(base + 64usize, __simd_min_i64x4(l2, r2))
    let h2 = __simd_max_i64x4(l2, r2)

    let l3 = __simd_load_i64x4(base + 96usize)
    let r3 = __simd_permute_i64x4(u4, p_rev)
    __simd_store_i64x4(base + 96usize, __simd_min_i64x4(l3, r3))
    let h3 = __simd_max_i64x4(l3, r3)

    let l4 = __simd_load_i64x4(base + 128usize)
    let r4 = __simd_permute_i64x4(u3, p_rev)
    __simd_store_i64x4(base + 128usize, __simd_min_i64x4(l4, r4))
    let h4 = __simd_max_i64x4(l4, r4)

    let l5 = __simd_load_i64x4(base + 160usize)
    let r5 = __simd_permute_i64x4(u2, p_rev)
    __simd_store_i64x4(base + 160usize, __simd_min_i64x4(l5, r5))
    let h5 = __simd_max_i64x4(l5, r5)

    let l6 = __simd_load_i64x4(base + 192usize)
    let r6 = __simd_permute_i64x4(u1, p_rev)
    __simd_store_i64x4(base + 192usize, __simd_min_i64x4(l6, r6))
    let h6 = __simd_max_i64x4(l6, r6)

    let l7 = __simd_load_i64x4(base + 224usize)
    let r7 = __simd_permute_i64x4(u0, p_rev)
    __simd_store_i64x4(base + 224usize, __simd_min_i64x4(l7, r7))
    let h7 = __simd_max_i64x4(l7, r7)

    let ha0 = __simd_min_i64x4(h0, h4)
    let ha4 = __simd_max_i64x4(h0, h4)
    let ha1 = __simd_min_i64x4(h1, h5)
    let ha5 = __simd_max_i64x4(h1, h5)
    let ha2 = __simd_min_i64x4(h2, h6)
    let ha6 = __simd_max_i64x4(h2, h6)
    let ha3 = __simd_min_i64x4(h3, h7)
    let ha7 = __simd_max_i64x4(h3, h7)

    let hb0 = __simd_min_i64x4(ha0, ha2)
    let hb2 = __simd_max_i64x4(ha0, ha2)
    let hb1 = __simd_min_i64x4(ha1, ha3)
    let hb3 = __simd_max_i64x4(ha1, ha3)
    let hb4 = __simd_min_i64x4(ha4, ha6)
    let hb6 = __simd_max_i64x4(ha4, ha6)
    let hb5 = __simd_min_i64x4(ha5, ha7)
    let hb7 = __simd_max_i64x4(ha5, ha7)

    __avx2_store_vec_i64(hi_base, 0usize, rem, __avx2_bm4_i64(__simd_min_i64x4(hb0, hb1)))
    __avx2_store_vec_i64(hi_base, 1usize, rem, __avx2_bm4_i64(__simd_max_i64x4(hb0, hb1)))
    __avx2_store_vec_i64(hi_base, 2usize, rem, __avx2_bm4_i64(__simd_min_i64x4(hb2, hb3)))
    __avx2_store_vec_i64(hi_base, 3usize, rem, __avx2_bm4_i64(__simd_max_i64x4(hb2, hb3)))
    __avx2_store_vec_i64(hi_base, 4usize, rem, __avx2_bm4_i64(__simd_min_i64x4(hb4, hb5)))
    __avx2_store_vec_i64(hi_base, 5usize, rem, __avx2_bm4_i64(__simd_max_i64x4(hb4, hb5)))
    __avx2_store_vec_i64(hi_base, 6usize, rem, __avx2_bm4_i64(__simd_min_i64x4(hb6, hb7)))
    __avx2_store_vec_i64(hi_base, 7usize, rem, __avx2_bm4_i64(__simd_max_i64x4(hb6, hb7)))

    __avx2_bm32_inplace_i64(base, 32usize)
}

fn __avx2_partition_lt_i64(ptr: usize, lo: usize, hi: usize, pivot: i64) -> usize {
    let lo_addr = ptr + lo * 8usize
    let hi_addr = ptr + hi * 8usize
    let piv_v = __simd_splat_i64x4(pivot)

    let sl0 = __simd_load_i64x4(lo_addr)
    let sl1 = __simd_load_i64x4(lo_addr + 32usize)
    let sl2 = __simd_load_i64x4(lo_addr + 64usize)
    let sl3 = __simd_load_i64x4(lo_addr + 96usize)
    let sr0 = __simd_load_i64x4(hi_addr - 128usize)
    let sr1 = __simd_load_i64x4(hi_addr - 96usize)
    let sr2 = __simd_load_i64x4(hi_addr - 64usize)
    let sr3 = __simd_load_i64x4(hi_addr - 32usize)

    var read_l = lo_addr + 128usize
    var read_r = hi_addr - 128usize
    var write_l = lo_addr
    var write_r = hi_addr

    while read_r - read_l >= 128usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l
            read_l += 128usize
            a
        } else {
            read_r -= 128usize
            read_r
        }
        let v0 = __simd_load_i64x4(src_addr)
        let v1 = __simd_load_i64x4(src_addr + 32usize)
        let v2 = __simd_load_i64x4(src_addr + 64usize)
        let v3 = __simd_load_i64x4(src_addr + 96usize)

        let lt0 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(v0, piv_v))
        let n0 = __simd_compress_store_i64x4(write_l, v0, lt0)
        let _ = __simd_compress_store_right_i64x4(write_r, v0, 15u32 - lt0)
        write_l += n0 * 8usize
        write_r -= (4usize - n0) * 8usize

        let lt1 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(v1, piv_v))
        let n1 = __simd_compress_store_i64x4(write_l, v1, lt1)
        let _ = __simd_compress_store_right_i64x4(write_r, v1, 15u32 - lt1)
        write_l += n1 * 8usize
        write_r -= (4usize - n1) * 8usize

        let lt2 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(v2, piv_v))
        let n2 = __simd_compress_store_i64x4(write_l, v2, lt2)
        let _ = __simd_compress_store_right_i64x4(write_r, v2, 15u32 - lt2)
        write_l += n2 * 8usize
        write_r -= (4usize - n2) * 8usize

        let lt3 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(v3, piv_v))
        let n3 = __simd_compress_store_i64x4(write_l, v3, lt3)
        let _ = __simd_compress_store_right_i64x4(write_r, v3, 15u32 - lt3)
        write_l += n3 * 8usize
        write_r -= (4usize - n3) * 8usize
    }

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l
            read_l += 32usize
            a
        } else {
            read_r -= 32usize
            read_r
        }
        let curr = __simd_load_i64x4(src_addr)
        let lt = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(curr, piv_v))
        let n_lt = __simd_compress_store_i64x4(write_l, curr, lt)
        let _ = __simd_compress_store_right_i64x4(write_r, curr, 15u32 - lt)
        write_l += n_lt * 8usize
        write_r -= (4usize - n_lt) * 8usize
    }

    let rem_bytes = read_r - read_l
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[i64](read_l, 0usize)
            read_l += 8usize
            if v < pivot {
                __mem_write[i64](write_l, 0usize, v)
                write_l += 8usize
            } else {
                write_r -= 8usize
                __mem_write[i64](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 8usize
            let v = __mem_read[i64](read_r, 0usize)
            if v < pivot {
                __mem_write[i64](write_l, 0usize, v)
                write_l += 8usize
            } else {
                write_r -= 8usize
                __mem_write[i64](write_r, 0usize, v)
            }
        }
    }

    let ltl0 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sl0, piv_v))
    let nl0 = __simd_compress_store_i64x4(write_l, sl0, ltl0)
    let _ = __simd_compress_store_right_i64x4(write_r, sl0, 15u32 - ltl0)
    write_l += nl0 * 8usize
    write_r -= (4usize - nl0) * 8usize

    let ltl1 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sl1, piv_v))
    let nl1 = __simd_compress_store_i64x4(write_l, sl1, ltl1)
    let _ = __simd_compress_store_right_i64x4(write_r, sl1, 15u32 - ltl1)
    write_l += nl1 * 8usize
    write_r -= (4usize - nl1) * 8usize

    let ltl2 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sl2, piv_v))
    let nl2 = __simd_compress_store_i64x4(write_l, sl2, ltl2)
    let _ = __simd_compress_store_right_i64x4(write_r, sl2, 15u32 - ltl2)
    write_l += nl2 * 8usize
    write_r -= (4usize - nl2) * 8usize

    let ltl3 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sl3, piv_v))
    let nl3 = __simd_compress_store_i64x4(write_l, sl3, ltl3)
    let _ = __simd_compress_store_right_i64x4(write_r, sl3, 15u32 - ltl3)
    write_l += nl3 * 8usize
    write_r -= (4usize - nl3) * 8usize

    let ltr0 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sr0, piv_v))
    let nr0 = __simd_compress_store_i64x4(write_l, sr0, ltr0)
    let _ = __simd_compress_store_right_i64x4(write_r, sr0, 15u32 - ltr0)
    write_l += nr0 * 8usize
    write_r -= (4usize - nr0) * 8usize

    let ltr1 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sr1, piv_v))
    let nr1 = __simd_compress_store_i64x4(write_l, sr1, ltr1)
    let _ = __simd_compress_store_right_i64x4(write_r, sr1, 15u32 - ltr1)
    write_l += nr1 * 8usize
    write_r -= (4usize - nr1) * 8usize

    let ltr2 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sr2, piv_v))
    let nr2 = __simd_compress_store_i64x4(write_l, sr2, ltr2)
    let _ = __simd_compress_store_right_i64x4(write_r, sr2, 15u32 - ltr2)
    write_l += nr2 * 8usize
    write_r -= (4usize - nr2) * 8usize

    let f0 = sr3[0usize]
    if f0 < pivot {
        __mem_write[i64](write_l, 0usize, f0)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[i64](write_r, 0usize, f0)
    }
    let f1 = sr3[1usize]
    if f1 < pivot {
        __mem_write[i64](write_l, 0usize, f1)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[i64](write_r, 0usize, f1)
    }
    let f2 = sr3[2usize]
    if f2 < pivot {
        __mem_write[i64](write_l, 0usize, f2)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[i64](write_r, 0usize, f2)
    }
    let f3 = sr3[3usize]
    if f3 < pivot {
        __mem_write[i64](write_l, 0usize, f3)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[i64](write_r, 0usize, f3)
    }

    (write_l - lo_addr) / 8usize
}

@cold
fn __avx2_partition_le_i64(ptr: usize, lo: usize, hi: usize, pivot: i64) -> usize {
    let lo_addr = ptr + lo * 8usize
    let hi_addr = ptr + hi * 8usize
    let piv_v = __simd_splat_i64x4(pivot)

    let saved_l = __simd_load_i64x4(lo_addr)
    let saved_r = __simd_load_i64x4(hi_addr - 32usize)
    var read_l = lo_addr + 32usize
    var read_r = hi_addr - 32usize
    var write_l = lo_addr
    var write_r = hi_addr

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l
            read_l += 32usize
            a
        } else {
            read_r -= 32usize
            read_r
        }
        let curr = __simd_load_i64x4(src_addr)
        let gt_mm = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(piv_v, curr))
        let n_le = __simd_compress_store_i64x4(write_l, curr, 15u32 - gt_mm)
        let _ = __simd_compress_store_right_i64x4(write_r, curr, gt_mm)
        write_l += n_le * 8usize
        write_r -= (4usize - n_le) * 8usize
    }

    let rem_bytes = read_r - read_l
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[i64](read_l, 0usize)
            read_l += 8usize
            if v <= pivot {
                __mem_write[i64](write_l, 0usize, v)
                write_l += 8usize
            } else {
                write_r -= 8usize
                __mem_write[i64](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 8usize
            let v = __mem_read[i64](read_r, 0usize)
            if v <= pivot {
                __mem_write[i64](write_l, 0usize, v)
                write_l += 8usize
            } else {
                write_r -= 8usize
                __mem_write[i64](write_r, 0usize, v)
            }
        }
    }

    let gt_l = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(piv_v, saved_l))
    let nl = __simd_compress_store_i64x4(write_l, saved_l, 15u32 - gt_l)
    let _ = __simd_compress_store_right_i64x4(write_r, saved_l, gt_l)
    write_l += nl * 8usize
    write_r -= (4usize - nl) * 8usize

    let f0 = saved_r[0usize]
    if f0 <= pivot {
        __mem_write[i64](write_l, 0usize, f0)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[i64](write_r, 0usize, f0)
    }
    let f1 = saved_r[1usize]
    if f1 <= pivot {
        __mem_write[i64](write_l, 0usize, f1)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[i64](write_r, 0usize, f1)
    }
    let f2 = saved_r[2usize]
    if f2 <= pivot {
        __mem_write[i64](write_l, 0usize, f2)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[i64](write_r, 0usize, f2)
    }
    let f3 = saved_r[3usize]
    if f3 <= pivot {
        __mem_write[i64](write_l, 0usize, f3)
        write_l += 8usize
    } else {
        write_r -= 8usize
        __mem_write[i64](write_r, 0usize, f3)
    }

    (write_l - lo_addr) / 8usize
}

fn __avx2_qsort_i64(ptr: usize, lo_in: usize, hi_in: usize, limit_in: usize) {
    var lo = lo_in
    var hi = hi_in
    var limit = limit_in
    while true {
        let len = hi - lo
        if len <= 64usize {
            __avx2_small_sort_i64(ptr, lo, hi)
            return
        }
        if limit == 0usize {
            __ipn_heapsort[i64](ptr, lo, hi, fn(a: i64, b: i64) => a < b)
            return
        }
        limit -= 1usize
        let piv_idx = __ipn_choose_pivot[i64](ptr, lo, hi, fn(a: i64, b: i64) => a < b)
        let pivot = __mem_read[i64](ptr, piv_idx)
        let num_lt = __avx2_partition_lt_i64(ptr, lo, hi, pivot)
        if num_lt == 0usize {
            let num_le = __avx2_partition_le_i64(ptr, lo, hi, pivot)
            lo += num_le
            continue
        }
        __avx2_qsort_i64(ptr, lo, lo + num_lt, limit)
        lo += num_lt
    }
}

fn __avx2_sort_i64(ptr: usize, len: usize) {
    if !__simd_has_avx2() {
        __ipnsort_by[i64](ptr, len, fn(a: i64, b: i64) => a < b)
        return
    }
    if len < 2usize {
        return
    }
    if len <= 64usize {
        __avx2_small_sort_i64(ptr, 0usize, len)
        return
    }
    var run_len: usize = 2usize
    var was_reversed = false
    if __mem_read[i64](ptr, 1usize) < __mem_read[i64](ptr, 0usize) {
        was_reversed = true
        while run_len < len && __mem_read[i64](ptr, run_len) < __mem_read[i64](ptr, run_len - 1usize) {
            run_len += 1usize
        }
    } else {
        while run_len < len && !(__mem_read[i64](ptr, run_len) < __mem_read[i64](ptr, run_len - 1usize)) {
            run_len += 1usize
        }
    }
    if run_len == len {
        if was_reversed {
            __sort_reverse[i64](ptr, 0usize, len)
        }
        return
    }
    let limit = 2usize * __floor_log2(len)
    __avx2_qsort_i64(ptr, 0usize, len, limit)
}

// Internal entrypoints used by tests (not dispatched by default from `sort_unstable`).
pub fn __avx2_sort_slicemut_u64(inout s: SliceMut[u64]) {
    __avx2_sort_u64(__slice_mut_ptr[u64](s), __slice_mut_len[u64](s))
}

pub fn __avx2_sort_slicemut_i64(inout s: SliceMut[i64]) {
    __avx2_sort_i64(__slice_mut_ptr[i64](s), __slice_mut_len[i64](s))
}

pub fn __avx2_sort_list_u64(inout s: List[u64]) {
    __avx2_sort_u64(s.ptr.addr(), s.len)
}

pub fn __avx2_sort_list_i64(inout s: List[i64]) {
    __avx2_sort_i64(s.ptr.addr(), s.len)
}

// Internal prelude self-test hook for Stage 3.6 AVX2 SIMD builtins (monomorphized only when called).
pub fn __simd_selftest_avx2() -> bool {
    assert(__popcnt_u32(0u32) == 0u32)
    assert(__popcnt_u32(0b10110101u32) == 5u32)
    assert(__popcnt_u32(0xFFFFFFFFu32) == 32u32)

    if !__simd_has_avx2() {
        return false
    }

    // --- 64-bit unsigned (`u64x4`) ---
    var buf_u64: Array[u64, 6] = [99u64, 10u64, 0xFFFFFFFFFFFFFFFFu64, 5u64, 42u64, 77u64]
    let base_u64 = ptr_of(&buf_u64).cast[u8]().addr() + 8usize // unaligned/offset +8B -> [10, u64::MAX, 5, 42]
    let vu64 = __simd_load_u64x4(base_u64)
    assert(vu64[0] == 10u64 && vu64[1] == 0xFFFFFFFFFFFFFFFFu64 && vu64[2] == 5u64 && vu64[3] == 42u64)

    let piv_u64 = __simd_splat_u64x4(20u64)
    assert(piv_u64[0] == 20u64 && piv_u64[3] == 20u64)

    let m_u64 = __simd_cmp_lt_u64x4(vu64, piv_u64)
    let mm_u64 = __simd_movemask_u64x4(m_u64)
    assert(mm_u64 == 0b0101u32) // lanes 0 (10) and 2 (5) < 20; lane 1 (u64::MAX) is NOT < 20
    assert(__popcnt_u32(mm_u64) == 2u32)

    let bl_u64 = __simd_blend_u64x4(m_u64, __simd_splat_u64x4(100u64), __simd_splat_u64x4(200u64))
    assert(bl_u64[0] == 200u64 && bl_u64[1] == 100u64 && bl_u64[2] == 200u64 && bl_u64[3] == 100u64)

    let perm_u64 = __simd_permute_u64x4(vu64, [3u32, 0u32, 2u32, 1u32])
    assert(perm_u64[0] == 42u64 && perm_u64[1] == 10u64 && perm_u64[2] == 5u64 && perm_u64[3] == 0xFFFFFFFFFFFFFFFFu64)

    let mn_u64 = __simd_min_u64x4(vu64, piv_u64)
    let mx_u64 = __simd_max_u64x4(vu64, piv_u64)
    assert(mn_u64[0] == 10u64 && mn_u64[1] == 20u64 && mn_u64[2] == 5u64 && mn_u64[3] == 20u64)
    assert(mx_u64[0] == 20u64 && mx_u64[1] == 0xFFFFFFFFFFFFFFFFu64 && mx_u64[2] == 20u64 && mx_u64[3] == 42u64)

    var out_u64: Array[u64, 5] = Array.filled(0u64)
    let out_u64_addr = ptr_of(&out_u64).cast[u8]().addr() + 8usize
    __simd_store_u64x4(out_u64_addr, perm_u64)
    assert(out_u64[1] == 42u64 && out_u64[2] == 10u64 && out_u64[3] == 5u64 && out_u64[4] == 0xFFFFFFFFFFFFFFFFu64)

    var cs_u64: Array[u64, 4] = Array.filled(0u64)
    let cnt_u64 = __simd_compress_store_u64x4(ptr_of(&cs_u64).cast[u8]().addr(), vu64, mm_u64)
    assert(cnt_u64 == 2usize && cs_u64[0] == 10u64 && cs_u64[1] == 5u64)
    let cnt_u64_zero = __simd_compress_store_u64x4(ptr_of(&cs_u64).cast[u8]().addr(), vu64, 0u32)
    assert(cnt_u64_zero == 0usize)
    let cnt_u64_all = __simd_compress_store_u64x4(ptr_of(&cs_u64).cast[u8]().addr(), vu64, 0xFu32)
    assert(cnt_u64_all == 4usize && cs_u64[0] == 10u64 && cs_u64[1] == 0xFFFFFFFFFFFFFFFFu64 && cs_u64[2] == 5u64 && cs_u64[3] == 42u64)

    // --- 64-bit signed (`i64x4`) ---
    var buf_i64: Array[i64, 4] = [-100i64, 50i64, -1i64, 0i64]
    let vi64 = __simd_load_i64x4(ptr_of(&buf_i64).cast[u8]().addr())
    let piv_i64 = __simd_splat_i64x4(0i64)
    let m_i64 = __simd_cmp_lt_i64x4(vi64, piv_i64)
    let mm_i64 = __simd_movemask_i64x4(m_i64)
    assert(mm_i64 == 0b0101u32) // -100 and -1 are < 0
    let mn_i64 = __simd_min_i64x4(vi64, piv_i64)
    let mx_i64 = __simd_max_i64x4(vi64, piv_i64)
    assert(mn_i64[0] == -100i64 && mn_i64[1] == 0i64 && mn_i64[2] == -1i64 && mn_i64[3] == 0i64)
    assert(mx_i64[0] == 0i64 && mx_i64[1] == 50i64 && mx_i64[2] == 0i64 && mx_i64[3] == 0i64)
    let bl_i64 = __simd_blend_i64x4(m_i64, piv_i64, vi64)
    assert(bl_i64[0] == -100i64 && bl_i64[1] == 0i64 && bl_i64[2] == -1i64 && bl_i64[3] == 0i64)
    let perm_i64 = __simd_permute_i64x4(vi64, [2u32, 3u32, 0u32, 1u32])
    assert(perm_i64[0] == -1i64 && perm_i64[1] == 0i64 && perm_i64[2] == -100i64 && perm_i64[3] == 50i64)
    var cs_i64: Array[i64, 4] = Array.filled(0i64)
    __simd_store_i64x4(ptr_of(&cs_i64).cast[u8]().addr(), perm_i64)
    assert(cs_i64[0] == -1i64 && cs_i64[3] == 50i64)
    let cnt_i64 = __simd_compress_store_i64x4(ptr_of(&cs_i64).cast[u8]().addr(), vi64, mm_i64)
    assert(cnt_i64 == 2usize && cs_i64[0] == -100i64 && cs_i64[1] == -1i64)

    // --- 32-bit unsigned (`u32x8`) ---
    var buf_u32: Array[u32, 9] = [0u32, 5u32, 0xFFFFFFFFu32, 3u32, 100u32, 9u32, 10u32, 1u32, 50u32]
    let base_u32 = ptr_of(&buf_u32).cast[u8]().addr() + 4usize // unaligned +4B
    let vu32 = __simd_load_u32x8(base_u32)
    let piv_u32 = __simd_splat_u32x8(10u32)
    let m_u32 = __simd_cmp_lt_u32x8(vu32, piv_u32)
    let mm_u32 = __simd_movemask_u32x8(m_u32)
    // lanes < 10: 0(5), 2(3), 4(9), 6(1) -> bits 0,2,4,6 = 0b01010101 = 85
    assert(mm_u32 == 85u32)
    assert(__popcnt_u32(mm_u32) == 4u32)
    let mn_u32 = __simd_min_u32x8(vu32, piv_u32)
    let mx_u32 = __simd_max_u32x8(vu32, piv_u32)
    assert(mn_u32[0] == 5u32 && mn_u32[1] == 10u32 && mx_u32[1] == 0xFFFFFFFFu32 && mx_u32[6] == 10u32)
    let bl_u32 = __simd_blend_u32x8(m_u32, __simd_splat_u32x8(0u32), vu32)
    assert(bl_u32[0] == 5u32 && bl_u32[1] == 0u32 && bl_u32[2] == 3u32 && bl_u32[6] == 1u32)
    let perm_u32 = __simd_permute_u32x8(vu32, [7u32, 6u32, 5u32, 4u32, 3u32, 2u32, 1u32, 0u32])
    assert(perm_u32[0] == 50u32 && perm_u32[1] == 1u32 && perm_u32[7] == 5u32)
    var cs_u32: Array[u32, 8] = Array.filled(0u32)
    __simd_store_u32x8(ptr_of(&cs_u32).cast[u8]().addr(), perm_u32)
    assert(cs_u32[0] == 50u32 && cs_u32[7] == 5u32)
    let cnt_u32 = __simd_compress_store_u32x8(ptr_of(&cs_u32).cast[u8]().addr(), vu32, mm_u32)
    assert(cnt_u32 == 4usize && cs_u32[0] == 5u32 && cs_u32[1] == 3u32 && cs_u32[2] == 9u32 && cs_u32[3] == 1u32)

    // --- 32-bit signed (`i32x8`) ---
    var buf_i32: Array[i32, 8] = [-50i32, 10i32, -1i32, 0i32, 7i32, -200i32, 3i32, -4i32]
    let vi32 = __simd_load_i32x8(ptr_of(&buf_i32).cast[u8]().addr())
    let piv_i32 = __simd_splat_i32x8(0i32)
    let m_i32 = __simd_cmp_lt_i32x8(vi32, piv_i32)
    let mm_i32 = __simd_movemask_i32x8(m_i32)
    // lanes < 0: 0(-50), 2(-1), 5(-200), 7(-4) -> bits 0,2,5,7 = 1+4+32+128 = 165
    assert(mm_i32 == 165u32)
    let mn_i32 = __simd_min_i32x8(vi32, piv_i32)
    let mx_i32 = __simd_max_i32x8(vi32, piv_i32)
    assert(mn_i32[0] == -50i32 && mn_i32[1] == 0i32 && mx_i32[1] == 10i32 && mx_i32[5] == 0i32)
    let bl_i32 = __simd_blend_i32x8(m_i32, piv_i32, vi32)
    assert(bl_i32[0] == -50i32 && bl_i32[1] == 0i32 && bl_i32[5] == -200i32 && bl_i32[7] == -4i32)
    let perm_i32 = __simd_permute_i32x8(vi32, [5u32, 0u32, 7u32, 2u32, 3u32, 6u32, 4u32, 1u32])
    assert(perm_i32[0] == -200i32 && perm_i32[1] == -50i32 && perm_i32[7] == 10i32)
    var cs_i32: Array[i32, 8] = Array.filled(0i32)
    __simd_store_i32x8(ptr_of(&cs_i32).cast[u8]().addr(), perm_i32)
    assert(cs_i32[0] == -200i32 && cs_i32[7] == 10i32)
    let cnt_i32 = __simd_compress_store_i32x8(ptr_of(&cs_i32).cast[u8]().addr(), vi32, mm_i32)
    assert(cnt_i32 == 4usize && cs_i32[0] == -50i32 && cs_i32[1] == -1i32 && cs_i32[2] == -200i32 && cs_i32[3] == -4i32)

    true
}

// Runtime-input prelude hook for IR gating tests (prevents -O3 from constant-folding the ops away).
pub fn __simd_gate_ir_probe(inout a: List[u64], inout b: List[u32], mask: u32) -> usize {
    if !__simd_has_avx2() {
        return 0usize
    }
    let pa = a.as_ptr().addr()
    let pb = b.as_ptr().addr()
    let v64 = __simd_load_u64x4(pa)
    let c64 = __simd_compress_store_u64x4(pa, v64, mask)
    let v32 = __simd_load_u32x8(pb)
    let c32 = __simd_compress_store_u32x8(pb, v32, mask)
    c64 + c32
}
