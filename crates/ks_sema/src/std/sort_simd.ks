// Optional AVX2 SIMD Quicksort for u64, i64, u32, i32.
// Ported from Intel `x86-simd-sort` (BSD-3-Clause); gated on `__simd_has_avx2()`.
// Off by default (`sort_unstable` uses `ipnsort` in `std/sort.ks`); reachable via
// the internal `__avx2_sort_*` entrypoints below so tests keep checking correctness
// without linking unused SIMD sort code into user binaries.

// --- 64-bit unsigned (`u64`) ---
fn __avx2_sort4_u64(v_in: Array[u64, 4]) -> Array[u64, 4] {
    let m_pair: Array[u64, 4] = [0u64, 0xFFFFFFFFFFFFFFFFu64, 0u64, 0xFFFFFFFFFFFFFFFFu64];
    let m_half: Array[u64, 4] = [0u64, 0u64, 0xFFFFFFFFFFFFFFFFu64, 0xFFFFFFFFFFFFFFFFu64];
    let p_pair: Array[u32, 4] = [1u32, 0u32, 3u32, 2u32];
    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32];
    let mut v = v_in;
    let mut t = __simd_permute_u64x4(v, p_pair);
    v = __simd_blend_u64x4(m_pair, __simd_min_u64x4(v, t), __simd_max_u64x4(v, t));
    t = __simd_permute_u64x4(v, p_rev);
    v = __simd_blend_u64x4(m_half, __simd_min_u64x4(v, t), __simd_max_u64x4(v, t));
    t = __simd_permute_u64x4(v, p_pair);
    __simd_blend_u64x4(m_pair, __simd_min_u64x4(v, t), __simd_max_u64x4(v, t))
}

fn __avx2_bm4_u64(v_in: Array[u64, 4]) -> Array[u64, 4] {
    let m_pair: Array[u64, 4] = [0u64, 0xFFFFFFFFFFFFFFFFu64, 0u64, 0xFFFFFFFFFFFFFFFFu64];
    let m_half: Array[u64, 4] = [0u64, 0u64, 0xFFFFFFFFFFFFFFFFu64, 0xFFFFFFFFFFFFFFFFu64];
    let p_half: Array[u32, 4] = [2u32, 3u32, 0u32, 1u32];
    let p_pair: Array[u32, 4] = [1u32, 0u32, 3u32, 2u32];
    let mut v = v_in;
    let mut t = __simd_permute_u64x4(v, p_half);
    v = __simd_blend_u64x4(m_half, __simd_min_u64x4(v, t), __simd_max_u64x4(v, t));
    t = __simd_permute_u64x4(v, p_pair);
    __simd_blend_u64x4(m_pair, __simd_min_u64x4(v, t), __simd_max_u64x4(v, t))
}

fn __avx2_load_vec_u64(base: usize, idx: usize, len: usize) -> Array[u64, 4] {
    let start = idx * 4usize;
    if start + 4usize <= len {
        return __simd_load_u64x4(base + idx * 32usize)
    }
    let max_v = 0xFFFFFFFFFFFFFFFFu64;
    let mut v = __simd_splat_u64x4(max_v);
    if start >= len {
        return v
    }
    let addr = base + idx * 32usize;
    let rem = len - start;
    v[0usize] = __mem_read[u64](addr, 0usize);
    if rem >= 2usize {
        v[1usize] = __mem_read[u64](addr, 1usize);
    }
    if rem >= 3usize {
        v[2usize] = __mem_read[u64](addr, 2usize);
    }
    v
}

fn __avx2_store_vec_u64(base: usize, idx: usize, len: usize, v: Array[u64, 4]) {
    let start = idx * 4usize;
    if start + 4usize <= len {
        __simd_store_u64x4(base + idx * 32usize, v);
        return
    }
    if start >= len {
        return
    }
    let addr = base + idx * 32usize;
    let rem = len - start;
    __mem_write[u64](addr, 0usize, v[0usize]);
    if rem >= 2usize {
        __mem_write[u64](addr, 1usize, v[1usize])
    }
    if rem >= 3usize {
        __mem_write[u64](addr, 2usize, v[2usize])
    }
}

fn __avx2_bm32_inplace_u64(base: usize, len: usize) {
    let mut v0 = __avx2_load_vec_u64(base, 0usize, len);
    let mut v1 = __avx2_load_vec_u64(base, 1usize, len);
    let mut v2 = __avx2_load_vec_u64(base, 2usize, len);
    let mut v3 = __avx2_load_vec_u64(base, 3usize, len);
    let mut v4 = __avx2_load_vec_u64(base, 4usize, len);
    let mut v5 = __avx2_load_vec_u64(base, 5usize, len);
    let mut v6 = __avx2_load_vec_u64(base, 6usize, len);
    let mut v7 = __avx2_load_vec_u64(base, 7usize, len);

    let a0 = __simd_min_u64x4(v0, v4);
    let a4 = __simd_max_u64x4(v0, v4);
    let a1 = __simd_min_u64x4(v1, v5);
    let a5 = __simd_max_u64x4(v1, v5);
    let a2 = __simd_min_u64x4(v2, v6);
    let a6 = __simd_max_u64x4(v2, v6);
    let a3 = __simd_min_u64x4(v3, v7);
    let a7 = __simd_max_u64x4(v3, v7);

    let b0 = __simd_min_u64x4(a0, a2);
    let b2 = __simd_max_u64x4(a0, a2);
    let b1 = __simd_min_u64x4(a1, a3);
    let b3 = __simd_max_u64x4(a1, a3);
    let b4 = __simd_min_u64x4(a4, a6);
    let b6 = __simd_max_u64x4(a4, a6);
    let b5 = __simd_min_u64x4(a5, a7);
    let b7 = __simd_max_u64x4(a5, a7);

    v0 = __avx2_bm4_u64(__simd_min_u64x4(b0, b1));
    v1 = __avx2_bm4_u64(__simd_max_u64x4(b0, b1));
    v2 = __avx2_bm4_u64(__simd_min_u64x4(b2, b3));
    v3 = __avx2_bm4_u64(__simd_max_u64x4(b2, b3));
    v4 = __avx2_bm4_u64(__simd_min_u64x4(b4, b5));
    v5 = __avx2_bm4_u64(__simd_max_u64x4(b4, b5));
    v6 = __avx2_bm4_u64(__simd_min_u64x4(b6, b7));
    v7 = __avx2_bm4_u64(__simd_max_u64x4(b6, b7));

    __avx2_store_vec_u64(base, 0usize, len, v0);
    __avx2_store_vec_u64(base, 1usize, len, v1);
    __avx2_store_vec_u64(base, 2usize, len, v2);
    __avx2_store_vec_u64(base, 3usize, len, v3);
    __avx2_store_vec_u64(base, 4usize, len, v4);
    __avx2_store_vec_u64(base, 5usize, len, v5);
    __avx2_store_vec_u64(base, 6usize, len, v6);
    __avx2_store_vec_u64(base, 7usize, len, v7)
}

fn __avx2_sort32_u64(base: usize, len: usize) {
    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32];
    let mut v0 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 0usize, len));
    if len <= 4usize {
        __avx2_store_vec_u64(base, 0usize, len, v0);
        return
    }
    let mut v1 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 1usize, len));
    let r1 = __simd_permute_u64x4(v1, p_rev);
    v1 = __avx2_bm4_u64(__simd_max_u64x4(v0, r1));
    v0 = __avx2_bm4_u64(__simd_min_u64x4(v0, r1));
    if len <= 8usize {
        __avx2_store_vec_u64(base, 0usize, len, v0);
        __avx2_store_vec_u64(base, 1usize, len, v1);
        return
    }
    let mut v2 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 2usize, len));
    let mut v3 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 3usize, len));
    let r3 = __simd_permute_u64x4(v3, p_rev);
    v3 = __avx2_bm4_u64(__simd_max_u64x4(v2, r3));
    v2 = __avx2_bm4_u64(__simd_min_u64x4(v2, r3));

    let rv3 = __simd_permute_u64x4(v3, p_rev);
    let rv2 = __simd_permute_u64x4(v2, p_rev);
    let a0 = __simd_min_u64x4(v0, rv3);
    let a2 = __simd_max_u64x4(v0, rv3);
    let a1 = __simd_min_u64x4(v1, rv2);
    let a3 = __simd_max_u64x4(v1, rv2);
    v0 = __avx2_bm4_u64(__simd_min_u64x4(a0, a1));
    v1 = __avx2_bm4_u64(__simd_max_u64x4(a0, a1));
    v2 = __avx2_bm4_u64(__simd_min_u64x4(a2, a3));
    v3 = __avx2_bm4_u64(__simd_max_u64x4(a2, a3));
    if len <= 16usize {
        __avx2_store_vec_u64(base, 0usize, len, v0);
        __avx2_store_vec_u64(base, 1usize, len, v1);
        __avx2_store_vec_u64(base, 2usize, len, v2);
        __avx2_store_vec_u64(base, 3usize, len, v3);
        return
    }
    let mut v4 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 4usize, len));
    let mut v5 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 5usize, len));
    let r5 = __simd_permute_u64x4(v5, p_rev);
    v5 = __avx2_bm4_u64(__simd_max_u64x4(v4, r5));
    v4 = __avx2_bm4_u64(__simd_min_u64x4(v4, r5));

    let mut v6 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 6usize, len));
    let mut v7 = __avx2_sort4_u64(__avx2_load_vec_u64(base, 7usize, len));
    let r7 = __simd_permute_u64x4(v7, p_rev);
    v7 = __avx2_bm4_u64(__simd_max_u64x4(v6, r7));
    v6 = __avx2_bm4_u64(__simd_min_u64x4(v6, r7));

    let rv7 = __simd_permute_u64x4(v7, p_rev);
    let rv6 = __simd_permute_u64x4(v6, p_rev);
    let c0 = __simd_min_u64x4(v4, rv7);
    let c2 = __simd_max_u64x4(v4, rv7);
    let c1 = __simd_min_u64x4(v5, rv6);
    let c3 = __simd_max_u64x4(v5, rv6);
    v4 = __avx2_bm4_u64(__simd_min_u64x4(c0, c1));
    v5 = __avx2_bm4_u64(__simd_max_u64x4(c0, c1));
    v6 = __avx2_bm4_u64(__simd_min_u64x4(c2, c3));
    v7 = __avx2_bm4_u64(__simd_max_u64x4(c2, c3));

    let m4 = __simd_permute_u64x4(v7, p_rev);
    let m5 = __simd_permute_u64x4(v6, p_rev);
    let m6 = __simd_permute_u64x4(v5, p_rev);
    let m7 = __simd_permute_u64x4(v4, p_rev);
    let d0 = __simd_min_u64x4(v0, m4);
    let d4 = __simd_max_u64x4(v0, m4);
    let d1 = __simd_min_u64x4(v1, m5);
    let d5 = __simd_max_u64x4(v1, m5);
    let d2 = __simd_min_u64x4(v2, m6);
    let d6 = __simd_max_u64x4(v2, m6);
    let d3 = __simd_min_u64x4(v3, m7);
    let d7 = __simd_max_u64x4(v3, m7);

    let e0 = __simd_min_u64x4(d0, d2);
    let e2 = __simd_max_u64x4(d0, d2);
    let e1 = __simd_min_u64x4(d1, d3);
    let e3 = __simd_max_u64x4(d1, d3);
    let e4 = __simd_min_u64x4(d4, d6);
    let e6 = __simd_max_u64x4(d4, d6);
    let e5 = __simd_min_u64x4(d5, d7);
    let e7 = __simd_max_u64x4(d5, d7);

    v0 = __avx2_bm4_u64(__simd_min_u64x4(e0, e1));
    v1 = __avx2_bm4_u64(__simd_max_u64x4(e0, e1));
    v2 = __avx2_bm4_u64(__simd_min_u64x4(e2, e3));
    v3 = __avx2_bm4_u64(__simd_max_u64x4(e2, e3));
    v4 = __avx2_bm4_u64(__simd_min_u64x4(e4, e5));
    v5 = __avx2_bm4_u64(__simd_max_u64x4(e4, e5));
    v6 = __avx2_bm4_u64(__simd_min_u64x4(e6, e7));
    v7 = __avx2_bm4_u64(__simd_max_u64x4(e6, e7));

    __avx2_store_vec_u64(base, 0usize, len, v0);
    __avx2_store_vec_u64(base, 1usize, len, v1);
    __avx2_store_vec_u64(base, 2usize, len, v2);
    __avx2_store_vec_u64(base, 3usize, len, v3);
    __avx2_store_vec_u64(base, 4usize, len, v4);
    __avx2_store_vec_u64(base, 5usize, len, v5);
    __avx2_store_vec_u64(base, 6usize, len, v6);
    __avx2_store_vec_u64(base, 7usize, len, v7)
}

fn __avx2_small_sort_u64(ptr: usize, lo: usize, hi: usize) {
    let len = hi - lo;
    if len <= 1usize {
        return
    }
    if len < 4usize {
        __ipn_small_sort_network[u64](ptr, lo, hi, fn(a: u64, b: u64) => a < b);
        return
    }
    let base = ptr + lo * 8usize;
    if len <= 32usize {
        __avx2_sort32_u64(base, len);
        return
    }
    __avx2_sort32_u64(base, 32usize);
    let rem = len - 32usize;
    let hi_base = base + 256usize;
    __avx2_sort32_u64(hi_base, rem);

    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32];
    let u0 = __avx2_load_vec_u64(hi_base, 0usize, rem);
    let u1 = __avx2_load_vec_u64(hi_base, 1usize, rem);
    let u2 = __avx2_load_vec_u64(hi_base, 2usize, rem);
    let u3 = __avx2_load_vec_u64(hi_base, 3usize, rem);
    let u4 = __avx2_load_vec_u64(hi_base, 4usize, rem);
    let u5 = __avx2_load_vec_u64(hi_base, 5usize, rem);
    let u6 = __avx2_load_vec_u64(hi_base, 6usize, rem);
    let u7 = __avx2_load_vec_u64(hi_base, 7usize, rem);

    let l0 = __simd_load_u64x4(base);
    let r0 = __simd_permute_u64x4(u7, p_rev);
    __simd_store_u64x4(base, __simd_min_u64x4(l0, r0));
    let h0 = __simd_max_u64x4(l0, r0);

    let l1 = __simd_load_u64x4(base + 32usize);
    let r1 = __simd_permute_u64x4(u6, p_rev);
    __simd_store_u64x4(base + 32usize, __simd_min_u64x4(l1, r1));
    let h1 = __simd_max_u64x4(l1, r1);

    let l2 = __simd_load_u64x4(base + 64usize);
    let r2 = __simd_permute_u64x4(u5, p_rev);
    __simd_store_u64x4(base + 64usize, __simd_min_u64x4(l2, r2));
    let h2 = __simd_max_u64x4(l2, r2);

    let l3 = __simd_load_u64x4(base + 96usize);
    let r3 = __simd_permute_u64x4(u4, p_rev);
    __simd_store_u64x4(base + 96usize, __simd_min_u64x4(l3, r3));
    let h3 = __simd_max_u64x4(l3, r3);

    let l4 = __simd_load_u64x4(base + 128usize);
    let r4 = __simd_permute_u64x4(u3, p_rev);
    __simd_store_u64x4(base + 128usize, __simd_min_u64x4(l4, r4));
    let h4 = __simd_max_u64x4(l4, r4);

    let l5 = __simd_load_u64x4(base + 160usize);
    let r5 = __simd_permute_u64x4(u2, p_rev);
    __simd_store_u64x4(base + 160usize, __simd_min_u64x4(l5, r5));
    let h5 = __simd_max_u64x4(l5, r5);

    let l6 = __simd_load_u64x4(base + 192usize);
    let r6 = __simd_permute_u64x4(u1, p_rev);
    __simd_store_u64x4(base + 192usize, __simd_min_u64x4(l6, r6));
    let h6 = __simd_max_u64x4(l6, r6);

    let l7 = __simd_load_u64x4(base + 224usize);
    let r7 = __simd_permute_u64x4(u0, p_rev);
    __simd_store_u64x4(base + 224usize, __simd_min_u64x4(l7, r7));
    let h7 = __simd_max_u64x4(l7, r7);

    let ha0 = __simd_min_u64x4(h0, h4);
    let ha4 = __simd_max_u64x4(h0, h4);
    let ha1 = __simd_min_u64x4(h1, h5);
    let ha5 = __simd_max_u64x4(h1, h5);
    let ha2 = __simd_min_u64x4(h2, h6);
    let ha6 = __simd_max_u64x4(h2, h6);
    let ha3 = __simd_min_u64x4(h3, h7);
    let ha7 = __simd_max_u64x4(h3, h7);

    let hb0 = __simd_min_u64x4(ha0, ha2);
    let hb2 = __simd_max_u64x4(ha0, ha2);
    let hb1 = __simd_min_u64x4(ha1, ha3);
    let hb3 = __simd_max_u64x4(ha1, ha3);
    let hb4 = __simd_min_u64x4(ha4, ha6);
    let hb6 = __simd_max_u64x4(ha4, ha6);
    let hb5 = __simd_min_u64x4(ha5, ha7);
    let hb7 = __simd_max_u64x4(ha5, ha7);

    __avx2_store_vec_u64(hi_base, 0usize, rem, __avx2_bm4_u64(__simd_min_u64x4(hb0, hb1)));
    __avx2_store_vec_u64(hi_base, 1usize, rem, __avx2_bm4_u64(__simd_max_u64x4(hb0, hb1)));
    __avx2_store_vec_u64(hi_base, 2usize, rem, __avx2_bm4_u64(__simd_min_u64x4(hb2, hb3)));
    __avx2_store_vec_u64(hi_base, 3usize, rem, __avx2_bm4_u64(__simd_max_u64x4(hb2, hb3)));
    __avx2_store_vec_u64(hi_base, 4usize, rem, __avx2_bm4_u64(__simd_min_u64x4(hb4, hb5)));
    __avx2_store_vec_u64(hi_base, 5usize, rem, __avx2_bm4_u64(__simd_max_u64x4(hb4, hb5)));
    __avx2_store_vec_u64(hi_base, 6usize, rem, __avx2_bm4_u64(__simd_min_u64x4(hb6, hb7)));
    __avx2_store_vec_u64(hi_base, 7usize, rem, __avx2_bm4_u64(__simd_max_u64x4(hb6, hb7)));

    __avx2_bm32_inplace_u64(base, 32usize)
}

fn __avx2_partition_lt_u64(ptr: usize, lo: usize, hi: usize, pivot: u64) -> usize {
    let lo_addr = ptr + lo * 8usize;
    let hi_addr = ptr + hi * 8usize;
    let piv_v = __simd_splat_u64x4(pivot);

    let sl0 = __simd_load_u64x4(lo_addr);
    let sl1 = __simd_load_u64x4(lo_addr + 32usize);
    let sl2 = __simd_load_u64x4(lo_addr + 64usize);
    let sl3 = __simd_load_u64x4(lo_addr + 96usize);
    let sr0 = __simd_load_u64x4(hi_addr - 128usize);
    let sr1 = __simd_load_u64x4(hi_addr - 96usize);
    let sr2 = __simd_load_u64x4(hi_addr - 64usize);
    let sr3 = __simd_load_u64x4(hi_addr - 32usize);

    let mut read_l = lo_addr + 128usize;
    let mut read_r = hi_addr - 128usize;
    let mut write_l = lo_addr;
    let mut write_r = hi_addr;

    while read_r - read_l >= 128usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l;
            read_l += 128usize;
            a
        } else {
            read_r -= 128usize;
            read_r
        };
        let v0 = __simd_load_u64x4(src_addr);
        let v1 = __simd_load_u64x4(src_addr + 32usize);
        let v2 = __simd_load_u64x4(src_addr + 64usize);
        let v3 = __simd_load_u64x4(src_addr + 96usize);

        let lt0 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(v0, piv_v));
        let n0 = __simd_compress_store_u64x4(write_l, v0, lt0);
        let _ = __simd_compress_store_right_u64x4(write_r, v0, 15u32 - lt0);
        write_l += n0 * 8usize;
        write_r -= (4usize - n0) * 8usize;

        let lt1 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(v1, piv_v));
        let n1 = __simd_compress_store_u64x4(write_l, v1, lt1);
        let _ = __simd_compress_store_right_u64x4(write_r, v1, 15u32 - lt1);
        write_l += n1 * 8usize;
        write_r -= (4usize - n1) * 8usize;

        let lt2 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(v2, piv_v));
        let n2 = __simd_compress_store_u64x4(write_l, v2, lt2);
        let _ = __simd_compress_store_right_u64x4(write_r, v2, 15u32 - lt2);
        write_l += n2 * 8usize;
        write_r -= (4usize - n2) * 8usize;

        let lt3 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(v3, piv_v));
        let n3 = __simd_compress_store_u64x4(write_l, v3, lt3);
        let _ = __simd_compress_store_right_u64x4(write_r, v3, 15u32 - lt3);
        write_l += n3 * 8usize;
        write_r -= (4usize - n3) * 8usize;
    }

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l;
            read_l += 32usize;
            a
        } else {
            read_r -= 32usize;
            read_r
        };
        let curr = __simd_load_u64x4(src_addr);
        let lt = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(curr, piv_v));
        let n_lt = __simd_compress_store_u64x4(write_l, curr, lt);
        let _ = __simd_compress_store_right_u64x4(write_r, curr, 15u32 - lt);
        write_l += n_lt * 8usize;
        write_r -= (4usize - n_lt) * 8usize;
    }

    let rem_bytes = read_r - read_l;
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[u64](read_l, 0usize);
            read_l += 8usize;
            if v < pivot {
                __mem_write[u64](write_l, 0usize, v);
                write_l += 8usize;
            } else {
                write_r -= 8usize;
                __mem_write[u64](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 8usize;
            let v = __mem_read[u64](read_r, 0usize);
            if v < pivot {
                __mem_write[u64](write_l, 0usize, v);
                write_l += 8usize;
            } else {
                write_r -= 8usize;
                __mem_write[u64](write_r, 0usize, v)
            }
        }
    }

    let ltl0 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sl0, piv_v));
    let nl0 = __simd_compress_store_u64x4(write_l, sl0, ltl0);
    let _ = __simd_compress_store_right_u64x4(write_r, sl0, 15u32 - ltl0);
    write_l += nl0 * 8usize;
    write_r -= (4usize - nl0) * 8usize;

    let ltl1 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sl1, piv_v));
    let nl1 = __simd_compress_store_u64x4(write_l, sl1, ltl1);
    let _ = __simd_compress_store_right_u64x4(write_r, sl1, 15u32 - ltl1);
    write_l += nl1 * 8usize;
    write_r -= (4usize - nl1) * 8usize;

    let ltl2 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sl2, piv_v));
    let nl2 = __simd_compress_store_u64x4(write_l, sl2, ltl2);
    let _ = __simd_compress_store_right_u64x4(write_r, sl2, 15u32 - ltl2);
    write_l += nl2 * 8usize;
    write_r -= (4usize - nl2) * 8usize;

    let ltl3 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sl3, piv_v));
    let nl3 = __simd_compress_store_u64x4(write_l, sl3, ltl3);
    let _ = __simd_compress_store_right_u64x4(write_r, sl3, 15u32 - ltl3);
    write_l += nl3 * 8usize;
    write_r -= (4usize - nl3) * 8usize;

    let ltr0 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sr0, piv_v));
    let nr0 = __simd_compress_store_u64x4(write_l, sr0, ltr0);
    let _ = __simd_compress_store_right_u64x4(write_r, sr0, 15u32 - ltr0);
    write_l += nr0 * 8usize;
    write_r -= (4usize - nr0) * 8usize;

    let ltr1 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sr1, piv_v));
    let nr1 = __simd_compress_store_u64x4(write_l, sr1, ltr1);
    let _ = __simd_compress_store_right_u64x4(write_r, sr1, 15u32 - ltr1);
    write_l += nr1 * 8usize;
    write_r -= (4usize - nr1) * 8usize;

    let ltr2 = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(sr2, piv_v));
    let nr2 = __simd_compress_store_u64x4(write_l, sr2, ltr2);
    let _ = __simd_compress_store_right_u64x4(write_r, sr2, 15u32 - ltr2);
    write_l += nr2 * 8usize;
    write_r -= (4usize - nr2) * 8usize;

    let f0 = sr3[0usize];
    if f0 < pivot {
        __mem_write[u64](write_l, 0usize, f0);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[u64](write_r, 0usize, f0)
    }
    let f1 = sr3[1usize];
    if f1 < pivot {
        __mem_write[u64](write_l, 0usize, f1);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[u64](write_r, 0usize, f1)
    }
    let f2 = sr3[2usize];
    if f2 < pivot {
        __mem_write[u64](write_l, 0usize, f2);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[u64](write_r, 0usize, f2)
    }
    let f3 = sr3[3usize];
    if f3 < pivot {
        __mem_write[u64](write_l, 0usize, f3);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[u64](write_r, 0usize, f3)
    }

    (write_l - lo_addr) / 8usize
}

fn __avx2_partition_le_u64(ptr: usize, lo: usize, hi: usize, pivot: u64) -> usize {
    let lo_addr = ptr + lo * 8usize;
    let hi_addr = ptr + hi * 8usize;
    let piv_v = __simd_splat_u64x4(pivot);

    let saved_l = __simd_load_u64x4(lo_addr);
    let saved_r = __simd_load_u64x4(hi_addr - 32usize);
    let mut read_l = lo_addr + 32usize;
    let mut read_r = hi_addr - 32usize;
    let mut write_l = lo_addr;
    let mut write_r = hi_addr;

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l;
            read_l += 32usize;
            a
        } else {
            read_r -= 32usize;
            read_r
        };
        let curr = __simd_load_u64x4(src_addr);
        let gt_mm = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(piv_v, curr));
        let n_le = __simd_compress_store_u64x4(write_l, curr, 15u32 - gt_mm);
        let _ = __simd_compress_store_right_u64x4(write_r, curr, gt_mm);
        write_l += n_le * 8usize;
        write_r -= (4usize - n_le) * 8usize;
    }

    let rem_bytes = read_r - read_l;
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[u64](read_l, 0usize);
            read_l += 8usize;
            if v <= pivot {
                __mem_write[u64](write_l, 0usize, v);
                write_l += 8usize;
            } else {
                write_r -= 8usize;
                __mem_write[u64](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 8usize;
            let v = __mem_read[u64](read_r, 0usize);
            if v <= pivot {
                __mem_write[u64](write_l, 0usize, v);
                write_l += 8usize;
            } else {
                write_r -= 8usize;
                __mem_write[u64](write_r, 0usize, v)
            }
        }
    }

    let gt_l = __simd_movemask_u64x4(__simd_cmp_lt_u64x4(piv_v, saved_l));
    let nl = __simd_compress_store_u64x4(write_l, saved_l, 15u32 - gt_l);
    let _ = __simd_compress_store_right_u64x4(write_r, saved_l, gt_l);
    write_l += nl * 8usize;
    write_r -= (4usize - nl) * 8usize;

    let f0 = saved_r[0usize];
    if f0 <= pivot {
        __mem_write[u64](write_l, 0usize, f0);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[u64](write_r, 0usize, f0)
    }
    let f1 = saved_r[1usize];
    if f1 <= pivot {
        __mem_write[u64](write_l, 0usize, f1);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[u64](write_r, 0usize, f1)
    }
    let f2 = saved_r[2usize];
    if f2 <= pivot {
        __mem_write[u64](write_l, 0usize, f2);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[u64](write_r, 0usize, f2)
    }
    let f3 = saved_r[3usize];
    if f3 <= pivot {
        __mem_write[u64](write_l, 0usize, f3);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[u64](write_r, 0usize, f3)
    }

    (write_l - lo_addr) / 8usize
}

fn __avx2_qsort_u64(ptr: usize, lo_in: usize, hi_in: usize, limit_in: usize) {
    let mut lo = lo_in;
    let mut hi = hi_in;
    let mut limit = limit_in;
    while true {
        let len = hi - lo;
        if len <= 64usize {
            __avx2_small_sort_u64(ptr, lo, hi);
            return
        }
        if limit == 0usize {
            __ipn_heapsort[u64](ptr, lo, hi, fn(a: u64, b: u64) => a < b);
            return
        }
        limit -= 1usize;
        let piv_idx = __ipn_choose_pivot[u64](ptr, lo, hi, fn(a: u64, b: u64) => a < b);
        let pivot = __mem_read[u64](ptr, piv_idx);
        let num_lt = __avx2_partition_lt_u64(ptr, lo, hi, pivot);
        if num_lt == 0usize {
            let num_le = __avx2_partition_le_u64(ptr, lo, hi, pivot);
            lo += num_le;
            continue
        }
        __avx2_qsort_u64(ptr, lo, lo + num_lt, limit);
        lo += num_lt;
    }
}

fn __avx2_sort_u64(ptr: usize, len: usize) {
    if !__simd_has_avx2() {
        __ipnsort_by[u64](ptr, len, fn(a: u64, b: u64) => a < b);
        return
    }
    if len < 2usize {
        return
    }
    if len <= 64usize {
        __avx2_small_sort_u64(ptr, 0usize, len);
        return
    }
    let mut run_len: usize = 2usize;
    let mut was_reversed = false;
    if __mem_read[u64](ptr, 1usize) < __mem_read[u64](ptr, 0usize) {
        was_reversed = true;
        while run_len < len && __mem_read[u64](ptr, run_len) < __mem_read[u64](ptr, run_len - 1usize) {
            run_len += 1usize;
        }
    } else {
        while run_len < len && !(__mem_read[u64](ptr, run_len) < __mem_read[u64](ptr, run_len - 1usize)) {
            run_len += 1usize;
        }
    }
    if run_len == len {
        if was_reversed {
            __sort_reverse[u64](ptr, 0usize, len)
        }
        return
    }
    let limit = 2usize * __floor_log2(len);
    __avx2_qsort_u64(ptr, 0usize, len, limit)
}

// --- 64-bit signed (`i64`) ---
fn __avx2_sort4_i64(v_in: Array[i64, 4]) -> Array[i64, 4] {
    let m_pair: Array[i64, 4] = [0i64, -1i64, 0i64, -1i64];
    let m_half: Array[i64, 4] = [0i64, 0i64, -1i64, -1i64];
    let p_pair: Array[u32, 4] = [1u32, 0u32, 3u32, 2u32];
    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32];
    let mut v = v_in;
    let mut t = __simd_permute_i64x4(v, p_pair);
    v = __simd_blend_i64x4(m_pair, __simd_min_i64x4(v, t), __simd_max_i64x4(v, t));
    t = __simd_permute_i64x4(v, p_rev);
    v = __simd_blend_i64x4(m_half, __simd_min_i64x4(v, t), __simd_max_i64x4(v, t));
    t = __simd_permute_i64x4(v, p_pair);
    __simd_blend_i64x4(m_pair, __simd_min_i64x4(v, t), __simd_max_i64x4(v, t))
}

fn __avx2_bm4_i64(v_in: Array[i64, 4]) -> Array[i64, 4] {
    let m_pair: Array[i64, 4] = [0i64, -1i64, 0i64, -1i64];
    let m_half: Array[i64, 4] = [0i64, 0i64, -1i64, -1i64];
    let p_half: Array[u32, 4] = [2u32, 3u32, 0u32, 1u32];
    let p_pair: Array[u32, 4] = [1u32, 0u32, 3u32, 2u32];
    let mut v = v_in;
    let mut t = __simd_permute_i64x4(v, p_half);
    v = __simd_blend_i64x4(m_half, __simd_min_i64x4(v, t), __simd_max_i64x4(v, t));
    t = __simd_permute_i64x4(v, p_pair);
    __simd_blend_i64x4(m_pair, __simd_min_i64x4(v, t), __simd_max_i64x4(v, t))
}

fn __avx2_load_vec_i64(base: usize, idx: usize, len: usize) -> Array[i64, 4] {
    let start = idx * 4usize;
    if start + 4usize <= len {
        return __simd_load_i64x4(base + idx * 32usize)
    }
    let max_v = 9223372036854775807i64;
    let mut v = __simd_splat_i64x4(max_v);
    if start >= len {
        return v
    }
    let addr = base + idx * 32usize;
    let rem = len - start;
    v[0usize] = __mem_read[i64](addr, 0usize);
    if rem >= 2usize {
        v[1usize] = __mem_read[i64](addr, 1usize);
    }
    if rem >= 3usize {
        v[2usize] = __mem_read[i64](addr, 2usize);
    }
    v
}

fn __avx2_store_vec_i64(base: usize, idx: usize, len: usize, v: Array[i64, 4]) {
    let start = idx * 4usize;
    if start + 4usize <= len {
        __simd_store_i64x4(base + idx * 32usize, v);
        return
    }
    if start >= len {
        return
    }
    let addr = base + idx * 32usize;
    let rem = len - start;
    __mem_write[i64](addr, 0usize, v[0usize]);
    if rem >= 2usize {
        __mem_write[i64](addr, 1usize, v[1usize])
    }
    if rem >= 3usize {
        __mem_write[i64](addr, 2usize, v[2usize])
    }
}

fn __avx2_bm32_inplace_i64(base: usize, len: usize) {
    let mut v0 = __avx2_load_vec_i64(base, 0usize, len);
    let mut v1 = __avx2_load_vec_i64(base, 1usize, len);
    let mut v2 = __avx2_load_vec_i64(base, 2usize, len);
    let mut v3 = __avx2_load_vec_i64(base, 3usize, len);
    let mut v4 = __avx2_load_vec_i64(base, 4usize, len);
    let mut v5 = __avx2_load_vec_i64(base, 5usize, len);
    let mut v6 = __avx2_load_vec_i64(base, 6usize, len);
    let mut v7 = __avx2_load_vec_i64(base, 7usize, len);

    let a0 = __simd_min_i64x4(v0, v4);
    let a4 = __simd_max_i64x4(v0, v4);
    let a1 = __simd_min_i64x4(v1, v5);
    let a5 = __simd_max_i64x4(v1, v5);
    let a2 = __simd_min_i64x4(v2, v6);
    let a6 = __simd_max_i64x4(v2, v6);
    let a3 = __simd_min_i64x4(v3, v7);
    let a7 = __simd_max_i64x4(v3, v7);

    let b0 = __simd_min_i64x4(a0, a2);
    let b2 = __simd_max_i64x4(a0, a2);
    let b1 = __simd_min_i64x4(a1, a3);
    let b3 = __simd_max_i64x4(a1, a3);
    let b4 = __simd_min_i64x4(a4, a6);
    let b6 = __simd_max_i64x4(a4, a6);
    let b5 = __simd_min_i64x4(a5, a7);
    let b7 = __simd_max_i64x4(a5, a7);

    v0 = __avx2_bm4_i64(__simd_min_i64x4(b0, b1));
    v1 = __avx2_bm4_i64(__simd_max_i64x4(b0, b1));
    v2 = __avx2_bm4_i64(__simd_min_i64x4(b2, b3));
    v3 = __avx2_bm4_i64(__simd_max_i64x4(b2, b3));
    v4 = __avx2_bm4_i64(__simd_min_i64x4(b4, b5));
    v5 = __avx2_bm4_i64(__simd_max_i64x4(b4, b5));
    v6 = __avx2_bm4_i64(__simd_min_i64x4(b6, b7));
    v7 = __avx2_bm4_i64(__simd_max_i64x4(b6, b7));

    __avx2_store_vec_i64(base, 0usize, len, v0);
    __avx2_store_vec_i64(base, 1usize, len, v1);
    __avx2_store_vec_i64(base, 2usize, len, v2);
    __avx2_store_vec_i64(base, 3usize, len, v3);
    __avx2_store_vec_i64(base, 4usize, len, v4);
    __avx2_store_vec_i64(base, 5usize, len, v5);
    __avx2_store_vec_i64(base, 6usize, len, v6);
    __avx2_store_vec_i64(base, 7usize, len, v7)
}

fn __avx2_sort32_i64(base: usize, len: usize) {
    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32];
    let mut v0 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 0usize, len));
    if len <= 4usize {
        __avx2_store_vec_i64(base, 0usize, len, v0);
        return
    }
    let mut v1 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 1usize, len));
    let r1 = __simd_permute_i64x4(v1, p_rev);
    v1 = __avx2_bm4_i64(__simd_max_i64x4(v0, r1));
    v0 = __avx2_bm4_i64(__simd_min_i64x4(v0, r1));
    if len <= 8usize {
        __avx2_store_vec_i64(base, 0usize, len, v0);
        __avx2_store_vec_i64(base, 1usize, len, v1);
        return
    }
    let mut v2 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 2usize, len));
    let mut v3 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 3usize, len));
    let r3 = __simd_permute_i64x4(v3, p_rev);
    v3 = __avx2_bm4_i64(__simd_max_i64x4(v2, r3));
    v2 = __avx2_bm4_i64(__simd_min_i64x4(v2, r3));

    let rv3 = __simd_permute_i64x4(v3, p_rev);
    let rv2 = __simd_permute_i64x4(v2, p_rev);
    let a0 = __simd_min_i64x4(v0, rv3);
    let a2 = __simd_max_i64x4(v0, rv3);
    let a1 = __simd_min_i64x4(v1, rv2);
    let a3 = __simd_max_i64x4(v1, rv2);
    v0 = __avx2_bm4_i64(__simd_min_i64x4(a0, a1));
    v1 = __avx2_bm4_i64(__simd_max_i64x4(a0, a1));
    v2 = __avx2_bm4_i64(__simd_min_i64x4(a2, a3));
    v3 = __avx2_bm4_i64(__simd_max_i64x4(a2, a3));
    if len <= 16usize {
        __avx2_store_vec_i64(base, 0usize, len, v0);
        __avx2_store_vec_i64(base, 1usize, len, v1);
        __avx2_store_vec_i64(base, 2usize, len, v2);
        __avx2_store_vec_i64(base, 3usize, len, v3);
        return
    }
    let mut v4 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 4usize, len));
    let mut v5 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 5usize, len));
    let r5 = __simd_permute_i64x4(v5, p_rev);
    v5 = __avx2_bm4_i64(__simd_max_i64x4(v4, r5));
    v4 = __avx2_bm4_i64(__simd_min_i64x4(v4, r5));

    let mut v6 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 6usize, len));
    let mut v7 = __avx2_sort4_i64(__avx2_load_vec_i64(base, 7usize, len));
    let r7 = __simd_permute_i64x4(v7, p_rev);
    v7 = __avx2_bm4_i64(__simd_max_i64x4(v6, r7));
    v6 = __avx2_bm4_i64(__simd_min_i64x4(v6, r7));

    let rv7 = __simd_permute_i64x4(v7, p_rev);
    let rv6 = __simd_permute_i64x4(v6, p_rev);
    let c0 = __simd_min_i64x4(v4, rv7);
    let c2 = __simd_max_i64x4(v4, rv7);
    let c1 = __simd_min_i64x4(v5, rv6);
    let c3 = __simd_max_i64x4(v5, rv6);
    v4 = __avx2_bm4_i64(__simd_min_i64x4(c0, c1));
    v5 = __avx2_bm4_i64(__simd_max_i64x4(c0, c1));
    v6 = __avx2_bm4_i64(__simd_min_i64x4(c2, c3));
    v7 = __avx2_bm4_i64(__simd_max_i64x4(c2, c3));

    let m4 = __simd_permute_i64x4(v7, p_rev);
    let m5 = __simd_permute_i64x4(v6, p_rev);
    let m6 = __simd_permute_i64x4(v5, p_rev);
    let m7 = __simd_permute_i64x4(v4, p_rev);
    let d0 = __simd_min_i64x4(v0, m4);
    let d4 = __simd_max_i64x4(v0, m4);
    let d1 = __simd_min_i64x4(v1, m5);
    let d5 = __simd_max_i64x4(v1, m5);
    let d2 = __simd_min_i64x4(v2, m6);
    let d6 = __simd_max_i64x4(v2, m6);
    let d3 = __simd_min_i64x4(v3, m7);
    let d7 = __simd_max_i64x4(v3, m7);

    let e0 = __simd_min_i64x4(d0, d2);
    let e2 = __simd_max_i64x4(d0, d2);
    let e1 = __simd_min_i64x4(d1, d3);
    let e3 = __simd_max_i64x4(d1, d3);
    let e4 = __simd_min_i64x4(d4, d6);
    let e6 = __simd_max_i64x4(d4, d6);
    let e5 = __simd_min_i64x4(d5, d7);
    let e7 = __simd_max_i64x4(d5, d7);

    v0 = __avx2_bm4_i64(__simd_min_i64x4(e0, e1));
    v1 = __avx2_bm4_i64(__simd_max_i64x4(e0, e1));
    v2 = __avx2_bm4_i64(__simd_min_i64x4(e2, e3));
    v3 = __avx2_bm4_i64(__simd_max_i64x4(e2, e3));
    v4 = __avx2_bm4_i64(__simd_min_i64x4(e4, e5));
    v5 = __avx2_bm4_i64(__simd_max_i64x4(e4, e5));
    v6 = __avx2_bm4_i64(__simd_min_i64x4(e6, e7));
    v7 = __avx2_bm4_i64(__simd_max_i64x4(e6, e7));

    __avx2_store_vec_i64(base, 0usize, len, v0);
    __avx2_store_vec_i64(base, 1usize, len, v1);
    __avx2_store_vec_i64(base, 2usize, len, v2);
    __avx2_store_vec_i64(base, 3usize, len, v3);
    __avx2_store_vec_i64(base, 4usize, len, v4);
    __avx2_store_vec_i64(base, 5usize, len, v5);
    __avx2_store_vec_i64(base, 6usize, len, v6);
    __avx2_store_vec_i64(base, 7usize, len, v7)
}

fn __avx2_small_sort_i64(ptr: usize, lo: usize, hi: usize) {
    let len = hi - lo;
    if len <= 1usize {
        return
    }
    if len < 4usize {
        __ipn_small_sort_network[i64](ptr, lo, hi, fn(a: i64, b: i64) => a < b);
        return
    }
    let base = ptr + lo * 8usize;
    if len <= 32usize {
        __avx2_sort32_i64(base, len);
        return
    }
    __avx2_sort32_i64(base, 32usize);
    let rem = len - 32usize;
    let hi_base = base + 256usize;
    __avx2_sort32_i64(hi_base, rem);

    let p_rev: Array[u32, 4] = [3u32, 2u32, 1u32, 0u32];
    let u0 = __avx2_load_vec_i64(hi_base, 0usize, rem);
    let u1 = __avx2_load_vec_i64(hi_base, 1usize, rem);
    let u2 = __avx2_load_vec_i64(hi_base, 2usize, rem);
    let u3 = __avx2_load_vec_i64(hi_base, 3usize, rem);
    let u4 = __avx2_load_vec_i64(hi_base, 4usize, rem);
    let u5 = __avx2_load_vec_i64(hi_base, 5usize, rem);
    let u6 = __avx2_load_vec_i64(hi_base, 6usize, rem);
    let u7 = __avx2_load_vec_i64(hi_base, 7usize, rem);

    let l0 = __simd_load_i64x4(base);
    let r0 = __simd_permute_i64x4(u7, p_rev);
    __simd_store_i64x4(base, __simd_min_i64x4(l0, r0));
    let h0 = __simd_max_i64x4(l0, r0);

    let l1 = __simd_load_i64x4(base + 32usize);
    let r1 = __simd_permute_i64x4(u6, p_rev);
    __simd_store_i64x4(base + 32usize, __simd_min_i64x4(l1, r1));
    let h1 = __simd_max_i64x4(l1, r1);

    let l2 = __simd_load_i64x4(base + 64usize);
    let r2 = __simd_permute_i64x4(u5, p_rev);
    __simd_store_i64x4(base + 64usize, __simd_min_i64x4(l2, r2));
    let h2 = __simd_max_i64x4(l2, r2);

    let l3 = __simd_load_i64x4(base + 96usize);
    let r3 = __simd_permute_i64x4(u4, p_rev);
    __simd_store_i64x4(base + 96usize, __simd_min_i64x4(l3, r3));
    let h3 = __simd_max_i64x4(l3, r3);

    let l4 = __simd_load_i64x4(base + 128usize);
    let r4 = __simd_permute_i64x4(u3, p_rev);
    __simd_store_i64x4(base + 128usize, __simd_min_i64x4(l4, r4));
    let h4 = __simd_max_i64x4(l4, r4);

    let l5 = __simd_load_i64x4(base + 160usize);
    let r5 = __simd_permute_i64x4(u2, p_rev);
    __simd_store_i64x4(base + 160usize, __simd_min_i64x4(l5, r5));
    let h5 = __simd_max_i64x4(l5, r5);

    let l6 = __simd_load_i64x4(base + 192usize);
    let r6 = __simd_permute_i64x4(u1, p_rev);
    __simd_store_i64x4(base + 192usize, __simd_min_i64x4(l6, r6));
    let h6 = __simd_max_i64x4(l6, r6);

    let l7 = __simd_load_i64x4(base + 224usize);
    let r7 = __simd_permute_i64x4(u0, p_rev);
    __simd_store_i64x4(base + 224usize, __simd_min_i64x4(l7, r7));
    let h7 = __simd_max_i64x4(l7, r7);

    let ha0 = __simd_min_i64x4(h0, h4);
    let ha4 = __simd_max_i64x4(h0, h4);
    let ha1 = __simd_min_i64x4(h1, h5);
    let ha5 = __simd_max_i64x4(h1, h5);
    let ha2 = __simd_min_i64x4(h2, h6);
    let ha6 = __simd_max_i64x4(h2, h6);
    let ha3 = __simd_min_i64x4(h3, h7);
    let ha7 = __simd_max_i64x4(h3, h7);

    let hb0 = __simd_min_i64x4(ha0, ha2);
    let hb2 = __simd_max_i64x4(ha0, ha2);
    let hb1 = __simd_min_i64x4(ha1, ha3);
    let hb3 = __simd_max_i64x4(ha1, ha3);
    let hb4 = __simd_min_i64x4(ha4, ha6);
    let hb6 = __simd_max_i64x4(ha4, ha6);
    let hb5 = __simd_min_i64x4(ha5, ha7);
    let hb7 = __simd_max_i64x4(ha5, ha7);

    __avx2_store_vec_i64(hi_base, 0usize, rem, __avx2_bm4_i64(__simd_min_i64x4(hb0, hb1)));
    __avx2_store_vec_i64(hi_base, 1usize, rem, __avx2_bm4_i64(__simd_max_i64x4(hb0, hb1)));
    __avx2_store_vec_i64(hi_base, 2usize, rem, __avx2_bm4_i64(__simd_min_i64x4(hb2, hb3)));
    __avx2_store_vec_i64(hi_base, 3usize, rem, __avx2_bm4_i64(__simd_max_i64x4(hb2, hb3)));
    __avx2_store_vec_i64(hi_base, 4usize, rem, __avx2_bm4_i64(__simd_min_i64x4(hb4, hb5)));
    __avx2_store_vec_i64(hi_base, 5usize, rem, __avx2_bm4_i64(__simd_max_i64x4(hb4, hb5)));
    __avx2_store_vec_i64(hi_base, 6usize, rem, __avx2_bm4_i64(__simd_min_i64x4(hb6, hb7)));
    __avx2_store_vec_i64(hi_base, 7usize, rem, __avx2_bm4_i64(__simd_max_i64x4(hb6, hb7)));

    __avx2_bm32_inplace_i64(base, 32usize)
}

fn __avx2_partition_lt_i64(ptr: usize, lo: usize, hi: usize, pivot: i64) -> usize {
    let lo_addr = ptr + lo * 8usize;
    let hi_addr = ptr + hi * 8usize;
    let piv_v = __simd_splat_i64x4(pivot);

    let sl0 = __simd_load_i64x4(lo_addr);
    let sl1 = __simd_load_i64x4(lo_addr + 32usize);
    let sl2 = __simd_load_i64x4(lo_addr + 64usize);
    let sl3 = __simd_load_i64x4(lo_addr + 96usize);
    let sr0 = __simd_load_i64x4(hi_addr - 128usize);
    let sr1 = __simd_load_i64x4(hi_addr - 96usize);
    let sr2 = __simd_load_i64x4(hi_addr - 64usize);
    let sr3 = __simd_load_i64x4(hi_addr - 32usize);

    let mut read_l = lo_addr + 128usize;
    let mut read_r = hi_addr - 128usize;
    let mut write_l = lo_addr;
    let mut write_r = hi_addr;

    while read_r - read_l >= 128usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l;
            read_l += 128usize;
            a
        } else {
            read_r -= 128usize;
            read_r
        };
        let v0 = __simd_load_i64x4(src_addr);
        let v1 = __simd_load_i64x4(src_addr + 32usize);
        let v2 = __simd_load_i64x4(src_addr + 64usize);
        let v3 = __simd_load_i64x4(src_addr + 96usize);

        let lt0 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(v0, piv_v));
        let n0 = __simd_compress_store_i64x4(write_l, v0, lt0);
        let _ = __simd_compress_store_right_i64x4(write_r, v0, 15u32 - lt0);
        write_l += n0 * 8usize;
        write_r -= (4usize - n0) * 8usize;

        let lt1 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(v1, piv_v));
        let n1 = __simd_compress_store_i64x4(write_l, v1, lt1);
        let _ = __simd_compress_store_right_i64x4(write_r, v1, 15u32 - lt1);
        write_l += n1 * 8usize;
        write_r -= (4usize - n1) * 8usize;

        let lt2 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(v2, piv_v));
        let n2 = __simd_compress_store_i64x4(write_l, v2, lt2);
        let _ = __simd_compress_store_right_i64x4(write_r, v2, 15u32 - lt2);
        write_l += n2 * 8usize;
        write_r -= (4usize - n2) * 8usize;

        let lt3 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(v3, piv_v));
        let n3 = __simd_compress_store_i64x4(write_l, v3, lt3);
        let _ = __simd_compress_store_right_i64x4(write_r, v3, 15u32 - lt3);
        write_l += n3 * 8usize;
        write_r -= (4usize - n3) * 8usize;
    }

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l;
            read_l += 32usize;
            a
        } else {
            read_r -= 32usize;
            read_r
        };
        let curr = __simd_load_i64x4(src_addr);
        let lt = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(curr, piv_v));
        let n_lt = __simd_compress_store_i64x4(write_l, curr, lt);
        let _ = __simd_compress_store_right_i64x4(write_r, curr, 15u32 - lt);
        write_l += n_lt * 8usize;
        write_r -= (4usize - n_lt) * 8usize;
    }

    let rem_bytes = read_r - read_l;
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[i64](read_l, 0usize);
            read_l += 8usize;
            if v < pivot {
                __mem_write[i64](write_l, 0usize, v);
                write_l += 8usize;
            } else {
                write_r -= 8usize;
                __mem_write[i64](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 8usize;
            let v = __mem_read[i64](read_r, 0usize);
            if v < pivot {
                __mem_write[i64](write_l, 0usize, v);
                write_l += 8usize;
            } else {
                write_r -= 8usize;
                __mem_write[i64](write_r, 0usize, v)
            }
        }
    }

    let ltl0 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sl0, piv_v));
    let nl0 = __simd_compress_store_i64x4(write_l, sl0, ltl0);
    let _ = __simd_compress_store_right_i64x4(write_r, sl0, 15u32 - ltl0);
    write_l += nl0 * 8usize;
    write_r -= (4usize - nl0) * 8usize;

    let ltl1 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sl1, piv_v));
    let nl1 = __simd_compress_store_i64x4(write_l, sl1, ltl1);
    let _ = __simd_compress_store_right_i64x4(write_r, sl1, 15u32 - ltl1);
    write_l += nl1 * 8usize;
    write_r -= (4usize - nl1) * 8usize;

    let ltl2 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sl2, piv_v));
    let nl2 = __simd_compress_store_i64x4(write_l, sl2, ltl2);
    let _ = __simd_compress_store_right_i64x4(write_r, sl2, 15u32 - ltl2);
    write_l += nl2 * 8usize;
    write_r -= (4usize - nl2) * 8usize;

    let ltl3 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sl3, piv_v));
    let nl3 = __simd_compress_store_i64x4(write_l, sl3, ltl3);
    let _ = __simd_compress_store_right_i64x4(write_r, sl3, 15u32 - ltl3);
    write_l += nl3 * 8usize;
    write_r -= (4usize - nl3) * 8usize;

    let ltr0 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sr0, piv_v));
    let nr0 = __simd_compress_store_i64x4(write_l, sr0, ltr0);
    let _ = __simd_compress_store_right_i64x4(write_r, sr0, 15u32 - ltr0);
    write_l += nr0 * 8usize;
    write_r -= (4usize - nr0) * 8usize;

    let ltr1 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sr1, piv_v));
    let nr1 = __simd_compress_store_i64x4(write_l, sr1, ltr1);
    let _ = __simd_compress_store_right_i64x4(write_r, sr1, 15u32 - ltr1);
    write_l += nr1 * 8usize;
    write_r -= (4usize - nr1) * 8usize;

    let ltr2 = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(sr2, piv_v));
    let nr2 = __simd_compress_store_i64x4(write_l, sr2, ltr2);
    let _ = __simd_compress_store_right_i64x4(write_r, sr2, 15u32 - ltr2);
    write_l += nr2 * 8usize;
    write_r -= (4usize - nr2) * 8usize;

    let f0 = sr3[0usize];
    if f0 < pivot {
        __mem_write[i64](write_l, 0usize, f0);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[i64](write_r, 0usize, f0)
    }
    let f1 = sr3[1usize];
    if f1 < pivot {
        __mem_write[i64](write_l, 0usize, f1);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[i64](write_r, 0usize, f1)
    }
    let f2 = sr3[2usize];
    if f2 < pivot {
        __mem_write[i64](write_l, 0usize, f2);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[i64](write_r, 0usize, f2)
    }
    let f3 = sr3[3usize];
    if f3 < pivot {
        __mem_write[i64](write_l, 0usize, f3);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[i64](write_r, 0usize, f3)
    }

    (write_l - lo_addr) / 8usize
}

fn __avx2_partition_le_i64(ptr: usize, lo: usize, hi: usize, pivot: i64) -> usize {
    let lo_addr = ptr + lo * 8usize;
    let hi_addr = ptr + hi * 8usize;
    let piv_v = __simd_splat_i64x4(pivot);

    let saved_l = __simd_load_i64x4(lo_addr);
    let saved_r = __simd_load_i64x4(hi_addr - 32usize);
    let mut read_l = lo_addr + 32usize;
    let mut read_r = hi_addr - 32usize;
    let mut write_l = lo_addr;
    let mut write_r = hi_addr;

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l;
            read_l += 32usize;
            a
        } else {
            read_r -= 32usize;
            read_r
        };
        let curr = __simd_load_i64x4(src_addr);
        let gt_mm = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(piv_v, curr));
        let n_le = __simd_compress_store_i64x4(write_l, curr, 15u32 - gt_mm);
        let _ = __simd_compress_store_right_i64x4(write_r, curr, gt_mm);
        write_l += n_le * 8usize;
        write_r -= (4usize - n_le) * 8usize;
    }

    let rem_bytes = read_r - read_l;
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[i64](read_l, 0usize);
            read_l += 8usize;
            if v <= pivot {
                __mem_write[i64](write_l, 0usize, v);
                write_l += 8usize;
            } else {
                write_r -= 8usize;
                __mem_write[i64](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 8usize;
            let v = __mem_read[i64](read_r, 0usize);
            if v <= pivot {
                __mem_write[i64](write_l, 0usize, v);
                write_l += 8usize;
            } else {
                write_r -= 8usize;
                __mem_write[i64](write_r, 0usize, v)
            }
        }
    }

    let gt_l = __simd_movemask_i64x4(__simd_cmp_lt_i64x4(piv_v, saved_l));
    let nl = __simd_compress_store_i64x4(write_l, saved_l, 15u32 - gt_l);
    let _ = __simd_compress_store_right_i64x4(write_r, saved_l, gt_l);
    write_l += nl * 8usize;
    write_r -= (4usize - nl) * 8usize;

    let f0 = saved_r[0usize];
    if f0 <= pivot {
        __mem_write[i64](write_l, 0usize, f0);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[i64](write_r, 0usize, f0)
    }
    let f1 = saved_r[1usize];
    if f1 <= pivot {
        __mem_write[i64](write_l, 0usize, f1);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[i64](write_r, 0usize, f1)
    }
    let f2 = saved_r[2usize];
    if f2 <= pivot {
        __mem_write[i64](write_l, 0usize, f2);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[i64](write_r, 0usize, f2)
    }
    let f3 = saved_r[3usize];
    if f3 <= pivot {
        __mem_write[i64](write_l, 0usize, f3);
        write_l += 8usize;
    } else {
        write_r -= 8usize;
        __mem_write[i64](write_r, 0usize, f3)
    }

    (write_l - lo_addr) / 8usize
}

fn __avx2_qsort_i64(ptr: usize, lo_in: usize, hi_in: usize, limit_in: usize) {
    let mut lo = lo_in;
    let mut hi = hi_in;
    let mut limit = limit_in;
    while true {
        let len = hi - lo;
        if len <= 64usize {
            __avx2_small_sort_i64(ptr, lo, hi);
            return
        }
        if limit == 0usize {
            __ipn_heapsort[i64](ptr, lo, hi, fn(a: i64, b: i64) => a < b);
            return
        }
        limit -= 1usize;
        let piv_idx = __ipn_choose_pivot[i64](ptr, lo, hi, fn(a: i64, b: i64) => a < b);
        let pivot = __mem_read[i64](ptr, piv_idx);
        let num_lt = __avx2_partition_lt_i64(ptr, lo, hi, pivot);
        if num_lt == 0usize {
            let num_le = __avx2_partition_le_i64(ptr, lo, hi, pivot);
            lo += num_le;
            continue
        }
        __avx2_qsort_i64(ptr, lo, lo + num_lt, limit);
        lo += num_lt;
    }
}

fn __avx2_sort_i64(ptr: usize, len: usize) {
    if !__simd_has_avx2() {
        __ipnsort_by[i64](ptr, len, fn(a: i64, b: i64) => a < b);
        return
    }
    if len < 2usize {
        return
    }
    if len <= 64usize {
        __avx2_small_sort_i64(ptr, 0usize, len);
        return
    }
    let mut run_len: usize = 2usize;
    let mut was_reversed = false;
    if __mem_read[i64](ptr, 1usize) < __mem_read[i64](ptr, 0usize) {
        was_reversed = true;
        while run_len < len && __mem_read[i64](ptr, run_len) < __mem_read[i64](ptr, run_len - 1usize) {
            run_len += 1usize;
        }
    } else {
        while run_len < len && !(__mem_read[i64](ptr, run_len) < __mem_read[i64](ptr, run_len - 1usize)) {
            run_len += 1usize;
        }
    }
    if run_len == len {
        if was_reversed {
            __sort_reverse[i64](ptr, 0usize, len)
        }
        return
    }
    let limit = 2usize * __floor_log2(len);
    __avx2_qsort_i64(ptr, 0usize, len, limit)
}

// --- 32-bit unsigned (`u32`) ---
fn __avx2_partition_lt_u32(ptr: usize, lo: usize, hi: usize, pivot: u32) -> usize {
    let lo_addr = ptr + lo * 4usize;
    let hi_addr = ptr + hi * 4usize;
    let piv_v = __simd_splat_u32x8(pivot);
    let mut write_l = lo_addr;
    let mut write_r = hi_addr;

    if hi - lo >= 64usize {
        let sl0 = __simd_load_u32x8(lo_addr);
        let sl1 = __simd_load_u32x8(lo_addr + 32usize);
        let sl2 = __simd_load_u32x8(lo_addr + 64usize);
        let sl3 = __simd_load_u32x8(lo_addr + 96usize);
        let sr0 = __simd_load_u32x8(hi_addr - 128usize);
        let sr1 = __simd_load_u32x8(hi_addr - 96usize);
        let sr2 = __simd_load_u32x8(hi_addr - 64usize);
        let sr3 = __simd_load_u32x8(hi_addr - 32usize);

        let mut read_l = lo_addr + 128usize;
        let mut read_r = hi_addr - 128usize;

        while read_r - read_l >= 128usize {
            let src_addr = if read_l - write_l <= write_r - read_r {
                let a = read_l;
                read_l += 128usize;
                a
            } else {
                read_r -= 128usize;
                read_r
            };
            let v0 = __simd_load_u32x8(src_addr);
            let v1 = __simd_load_u32x8(src_addr + 32usize);
            let v2 = __simd_load_u32x8(src_addr + 64usize);
            let v3 = __simd_load_u32x8(src_addr + 96usize);

            let lt0 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(v0, piv_v));
            let n0 = __simd_compress_store_u32x8(write_l, v0, lt0);
            let _ = __simd_compress_store_right_u32x8(write_r, v0, 255u32 - lt0);
            write_l += n0 * 4usize;
            write_r -= (8usize - n0) * 4usize;

            let lt1 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(v1, piv_v));
            let n1 = __simd_compress_store_u32x8(write_l, v1, lt1);
            let _ = __simd_compress_store_right_u32x8(write_r, v1, 255u32 - lt1);
            write_l += n1 * 4usize;
            write_r -= (8usize - n1) * 4usize;

            let lt2 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(v2, piv_v));
            let n2 = __simd_compress_store_u32x8(write_l, v2, lt2);
            let _ = __simd_compress_store_right_u32x8(write_r, v2, 255u32 - lt2);
            write_l += n2 * 4usize;
            write_r -= (8usize - n2) * 4usize;

            let lt3 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(v3, piv_v));
            let n3 = __simd_compress_store_u32x8(write_l, v3, lt3);
            let _ = __simd_compress_store_right_u32x8(write_r, v3, 255u32 - lt3);
            write_l += n3 * 4usize;
            write_r -= (8usize - n3) * 4usize;
        }

        while read_r - read_l >= 32usize {
            let src_addr = if read_l - write_l <= write_r - read_r {
                let a = read_l;
                read_l += 32usize;
                a
            } else {
                read_r -= 32usize;
                read_r
            };
            let curr = __simd_load_u32x8(src_addr);
            let lt = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(curr, piv_v));
            let n_lt = __simd_compress_store_u32x8(write_l, curr, lt);
            let _ = __simd_compress_store_right_u32x8(write_r, curr, 255u32 - lt);
            write_l += n_lt * 4usize;
            write_r -= (8usize - n_lt) * 4usize;
        }

        let rem_bytes = read_r - read_l;
        if write_r - read_r >= rem_bytes {
            while read_l < read_r {
                let v = __mem_read[u32](read_l, 0usize);
                read_l += 4usize;
                if v < pivot {
                    __mem_write[u32](write_l, 0usize, v);
                    write_l += 4usize;
                } else {
                    write_r -= 4usize;
                    __mem_write[u32](write_r, 0usize, v)
                }
            }
        } else {
            while read_r > read_l {
                read_r -= 4usize;
                let v = __mem_read[u32](read_r, 0usize);
                if v < pivot {
                    __mem_write[u32](write_l, 0usize, v);
                    write_l += 4usize;
                } else {
                    write_r -= 4usize;
                    __mem_write[u32](write_r, 0usize, v)
                }
            }
        }

        let ltl0 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(sl0, piv_v));
        let nl0 = __simd_compress_store_u32x8(write_l, sl0, ltl0);
        let _ = __simd_compress_store_right_u32x8(write_r, sl0, 255u32 - ltl0);
        write_l += nl0 * 4usize;
        write_r -= (8usize - nl0) * 4usize;

        let ltl1 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(sl1, piv_v));
        let nl1 = __simd_compress_store_u32x8(write_l, sl1, ltl1);
        let _ = __simd_compress_store_right_u32x8(write_r, sl1, 255u32 - ltl1);
        write_l += nl1 * 4usize;
        write_r -= (8usize - nl1) * 4usize;

        let ltl2 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(sl2, piv_v));
        let nl2 = __simd_compress_store_u32x8(write_l, sl2, ltl2);
        let _ = __simd_compress_store_right_u32x8(write_r, sl2, 255u32 - ltl2);
        write_l += nl2 * 4usize;
        write_r -= (8usize - nl2) * 4usize;

        let ltl3 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(sl3, piv_v));
        let nl3 = __simd_compress_store_u32x8(write_l, sl3, ltl3);
        let _ = __simd_compress_store_right_u32x8(write_r, sl3, 255u32 - ltl3);
        write_l += nl3 * 4usize;
        write_r -= (8usize - nl3) * 4usize;

        let ltr0 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(sr0, piv_v));
        let nr0 = __simd_compress_store_u32x8(write_l, sr0, ltr0);
        let _ = __simd_compress_store_right_u32x8(write_r, sr0, 255u32 - ltr0);
        write_l += nr0 * 4usize;
        write_r -= (8usize - nr0) * 4usize;

        let ltr1 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(sr1, piv_v));
        let nr1 = __simd_compress_store_u32x8(write_l, sr1, ltr1);
        let _ = __simd_compress_store_right_u32x8(write_r, sr1, 255u32 - ltr1);
        write_l += nr1 * 4usize;
        write_r -= (8usize - nr1) * 4usize;

        let ltr2 = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(sr2, piv_v));
        let nr2 = __simd_compress_store_u32x8(write_l, sr2, ltr2);
        let _ = __simd_compress_store_right_u32x8(write_r, sr2, 255u32 - ltr2);
        write_l += nr2 * 4usize;
        write_r -= (8usize - nr2) * 4usize;

        let mut fi: usize = 0usize;
        while fi < 8usize {
            let fv = sr3[fi];
            if fv < pivot {
                __mem_write[u32](write_l, 0usize, fv);
                write_l += 4usize;
            } else {
                write_r -= 4usize;
                __mem_write[u32](write_r, 0usize, fv)
            }
            fi += 1usize;
        }
        return (write_l - lo_addr) / 4usize
    }

    let saved_l = __simd_load_u32x8(lo_addr);
    let saved_r = __simd_load_u32x8(hi_addr - 32usize);
    let mut read_l = lo_addr + 32usize;
    let mut read_r = hi_addr - 32usize;

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l;
            read_l += 32usize;
            a
        } else {
            read_r -= 32usize;
            read_r
        };
        let curr = __simd_load_u32x8(src_addr);
        let lt_mm = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(curr, piv_v));
        let n_lt = __simd_compress_store_u32x8(write_l, curr, lt_mm);
        let _ = __simd_compress_store_right_u32x8(write_r, curr, 255u32 - lt_mm);
        write_l += n_lt * 4usize;
        write_r -= (8usize - n_lt) * 4usize;
    }

    let rem_bytes = read_r - read_l;
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[u32](read_l, 0usize);
            read_l += 4usize;
            if v < pivot {
                __mem_write[u32](write_l, 0usize, v);
                write_l += 4usize;
            } else {
                write_r -= 4usize;
                __mem_write[u32](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 4usize;
            let v = __mem_read[u32](read_r, 0usize);
            if v < pivot {
                __mem_write[u32](write_l, 0usize, v);
                write_l += 4usize;
            } else {
                write_r -= 4usize;
                __mem_write[u32](write_r, 0usize, v)
            }
        }
    }

    let lt_l = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(saved_l, piv_v));
    let nl = __simd_compress_store_u32x8(write_l, saved_l, lt_l);
    let _ = __simd_compress_store_right_u32x8(write_r, saved_l, 255u32 - lt_l);
    write_l += nl * 4usize;
    write_r -= (8usize - nl) * 4usize;

    let mut fi: usize = 0usize;
    while fi < 8usize {
        let fv = saved_r[fi];
        if fv < pivot {
            __mem_write[u32](write_l, 0usize, fv);
            write_l += 4usize;
        } else {
            write_r -= 4usize;
            __mem_write[u32](write_r, 0usize, fv)
        }
        fi += 1usize;
    }

    (write_l - lo_addr) / 4usize
}

fn __avx2_partition_le_u32(ptr: usize, lo: usize, hi: usize, pivot: u32) -> usize {
    let lo_addr = ptr + lo * 4usize;
    let hi_addr = ptr + hi * 4usize;
    let piv_v = __simd_splat_u32x8(pivot);

    let saved_l = __simd_load_u32x8(lo_addr);
    let saved_r = __simd_load_u32x8(hi_addr - 32usize);
    let mut read_l = lo_addr + 32usize;
    let mut read_r = hi_addr - 32usize;
    let mut write_l = lo_addr;
    let mut write_r = hi_addr;

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l;
            read_l += 32usize;
            a
        } else {
            read_r -= 32usize;
            read_r
        };
        let curr = __simd_load_u32x8(src_addr);
        let gt_mm = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(piv_v, curr));
        let n_le = __simd_compress_store_u32x8(write_l, curr, 255u32 - gt_mm);
        let _ = __simd_compress_store_right_u32x8(write_r, curr, gt_mm);
        write_l += n_le * 4usize;
        write_r -= (8usize - n_le) * 4usize;
    }

    let rem_bytes = read_r - read_l;
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[u32](read_l, 0usize);
            read_l += 4usize;
            if v <= pivot {
                __mem_write[u32](write_l, 0usize, v);
                write_l += 4usize;
            } else {
                write_r -= 4usize;
                __mem_write[u32](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 4usize;
            let v = __mem_read[u32](read_r, 0usize);
            if v <= pivot {
                __mem_write[u32](write_l, 0usize, v);
                write_l += 4usize;
            } else {
                write_r -= 4usize;
                __mem_write[u32](write_r, 0usize, v)
            }
        }
    }

    let gt_l = __simd_movemask_u32x8(__simd_cmp_lt_u32x8(piv_v, saved_l));
    let nl = __simd_compress_store_u32x8(write_l, saved_l, 255u32 - gt_l);
    let _ = __simd_compress_store_right_u32x8(write_r, saved_l, gt_l);
    write_l += nl * 4usize;
    write_r -= (8usize - nl) * 4usize;

    let mut fi: usize = 0usize;
    while fi < 8usize {
        let fv = saved_r[fi];
        if fv <= pivot {
            __mem_write[u32](write_l, 0usize, fv);
            write_l += 4usize;
        } else {
            write_r -= 4usize;
            __mem_write[u32](write_r, 0usize, fv)
        }
        fi += 1usize;
    }

    (write_l - lo_addr) / 4usize
}

fn __avx2_sort8_u32(v_in: Array[u32, 8]) -> Array[u32, 8] {
    let m_pair: Array[u32, 8] = [0u32, 0xFFFFFFFFu32, 0u32, 0xFFFFFFFFu32, 0u32, 0xFFFFFFFFu32, 0u32, 0xFFFFFFFFu32];
    let m_q2: Array[u32, 8] = [0u32, 0u32, 0xFFFFFFFFu32, 0xFFFFFFFFu32, 0u32, 0u32, 0xFFFFFFFFu32, 0xFFFFFFFFu32];
    let m_half: Array[u32, 8] = [0u32, 0u32, 0u32, 0u32, 0xFFFFFFFFu32, 0xFFFFFFFFu32, 0xFFFFFFFFu32, 0xFFFFFFFFu32];
    let p_pair: Array[u32, 8] = [1u32, 0u32, 3u32, 2u32, 5u32, 4u32, 7u32, 6u32];
    let p_rev4: Array[u32, 8] = [3u32, 2u32, 1u32, 0u32, 7u32, 6u32, 5u32, 4u32];
    let p_rev8: Array[u32, 8] = [7u32, 6u32, 5u32, 4u32, 3u32, 2u32, 1u32, 0u32];
    let p_d2: Array[u32, 8] = [2u32, 3u32, 0u32, 1u32, 6u32, 7u32, 4u32, 5u32];
    let mut v = v_in;
    let mut t = __simd_permute_u32x8(v, p_pair);
    v = __simd_blend_u32x8(m_pair, __simd_min_u32x8(v, t), __simd_max_u32x8(v, t));
    t = __simd_permute_u32x8(v, p_rev4);
    v = __simd_blend_u32x8(m_q2, __simd_min_u32x8(v, t), __simd_max_u32x8(v, t));
    t = __simd_permute_u32x8(v, p_pair);
    v = __simd_blend_u32x8(m_pair, __simd_min_u32x8(v, t), __simd_max_u32x8(v, t));
    t = __simd_permute_u32x8(v, p_rev8);
    v = __simd_blend_u32x8(m_half, __simd_min_u32x8(v, t), __simd_max_u32x8(v, t));
    t = __simd_permute_u32x8(v, p_d2);
    v = __simd_blend_u32x8(m_q2, __simd_min_u32x8(v, t), __simd_max_u32x8(v, t));
    t = __simd_permute_u32x8(v, p_pair);
    __simd_blend_u32x8(m_pair, __simd_min_u32x8(v, t), __simd_max_u32x8(v, t))
}

fn __avx2_bm8_u32(v_in: Array[u32, 8]) -> Array[u32, 8] {
    let m_pair: Array[u32, 8] = [0u32, 0xFFFFFFFFu32, 0u32, 0xFFFFFFFFu32, 0u32, 0xFFFFFFFFu32, 0u32, 0xFFFFFFFFu32];
    let m_q2: Array[u32, 8] = [0u32, 0u32, 0xFFFFFFFFu32, 0xFFFFFFFFu32, 0u32, 0u32, 0xFFFFFFFFu32, 0xFFFFFFFFu32];
    let m_half: Array[u32, 8] = [0u32, 0u32, 0u32, 0u32, 0xFFFFFFFFu32, 0xFFFFFFFFu32, 0xFFFFFFFFu32, 0xFFFFFFFFu32];
    let p_d4: Array[u32, 8] = [4u32, 5u32, 6u32, 7u32, 0u32, 1u32, 2u32, 3u32];
    let p_d2: Array[u32, 8] = [2u32, 3u32, 0u32, 1u32, 6u32, 7u32, 4u32, 5u32];
    let p_pair: Array[u32, 8] = [1u32, 0u32, 3u32, 2u32, 5u32, 4u32, 7u32, 6u32];
    let mut v = v_in;
    let mut t = __simd_permute_u32x8(v, p_d4);
    v = __simd_blend_u32x8(m_half, __simd_min_u32x8(v, t), __simd_max_u32x8(v, t));
    t = __simd_permute_u32x8(v, p_d2);
    v = __simd_blend_u32x8(m_q2, __simd_min_u32x8(v, t), __simd_max_u32x8(v, t));
    t = __simd_permute_u32x8(v, p_pair);
    __simd_blend_u32x8(m_pair, __simd_min_u32x8(v, t), __simd_max_u32x8(v, t))
}

fn __avx2_load_vec_u32(base: usize, idx: usize, len: usize) -> Array[u32, 8] {
    let start = idx * 8usize;
    if start + 8usize <= len {
        return __simd_load_u32x8(base + idx * 32usize)
    }
    let max_v = 4294967295u32;
    let mut v = __simd_splat_u32x8(max_v);
    if start >= len {
        return v
    }
    let addr = base + idx * 32usize;
    let rem = len - start;
    let mut k: usize = 0usize;
    while k < rem {
        v[k] = __mem_read[u32](addr, k);
        k += 1usize;
    }
    v
}

fn __avx2_store_vec_u32(base: usize, idx: usize, len: usize, v: Array[u32, 8]) {
    let start = idx * 8usize;
    if start + 8usize <= len {
        __simd_store_u32x8(base + idx * 32usize, v);
        return
    }
    if start >= len {
        return
    }
    let addr = base + idx * 32usize;
    let rem = len - start;
    let mut k: usize = 0usize;
    while k < rem {
        __mem_write[u32](addr, k, v[k]);
        k += 1usize;
    }
}

fn __avx2_bm64_inplace_u32(base: usize, len: usize) {
    let mut v0 = __avx2_load_vec_u32(base, 0usize, len);
    let mut v1 = __avx2_load_vec_u32(base, 1usize, len);
    let mut v2 = __avx2_load_vec_u32(base, 2usize, len);
    let mut v3 = __avx2_load_vec_u32(base, 3usize, len);
    let mut v4 = __avx2_load_vec_u32(base, 4usize, len);
    let mut v5 = __avx2_load_vec_u32(base, 5usize, len);
    let mut v6 = __avx2_load_vec_u32(base, 6usize, len);
    let mut v7 = __avx2_load_vec_u32(base, 7usize, len);

    let a0 = __simd_min_u32x8(v0, v4);
    let a4 = __simd_max_u32x8(v0, v4);
    let a1 = __simd_min_u32x8(v1, v5);
    let a5 = __simd_max_u32x8(v1, v5);
    let a2 = __simd_min_u32x8(v2, v6);
    let a6 = __simd_max_u32x8(v2, v6);
    let a3 = __simd_min_u32x8(v3, v7);
    let a7 = __simd_max_u32x8(v3, v7);

    let b0 = __simd_min_u32x8(a0, a2);
    let b2 = __simd_max_u32x8(a0, a2);
    let b1 = __simd_min_u32x8(a1, a3);
    let b3 = __simd_max_u32x8(a1, a3);
    let b4 = __simd_min_u32x8(a4, a6);
    let b6 = __simd_max_u32x8(a4, a6);
    let b5 = __simd_min_u32x8(a5, a7);
    let b7 = __simd_max_u32x8(a5, a7);

    v0 = __avx2_bm8_u32(__simd_min_u32x8(b0, b1));
    v1 = __avx2_bm8_u32(__simd_max_u32x8(b0, b1));
    v2 = __avx2_bm8_u32(__simd_min_u32x8(b2, b3));
    v3 = __avx2_bm8_u32(__simd_max_u32x8(b2, b3));
    v4 = __avx2_bm8_u32(__simd_min_u32x8(b4, b5));
    v5 = __avx2_bm8_u32(__simd_max_u32x8(b4, b5));
    v6 = __avx2_bm8_u32(__simd_min_u32x8(b6, b7));
    v7 = __avx2_bm8_u32(__simd_max_u32x8(b6, b7));

    __avx2_store_vec_u32(base, 0usize, len, v0);
    __avx2_store_vec_u32(base, 1usize, len, v1);
    __avx2_store_vec_u32(base, 2usize, len, v2);
    __avx2_store_vec_u32(base, 3usize, len, v3);
    __avx2_store_vec_u32(base, 4usize, len, v4);
    __avx2_store_vec_u32(base, 5usize, len, v5);
    __avx2_store_vec_u32(base, 6usize, len, v6);
    __avx2_store_vec_u32(base, 7usize, len, v7)
}

fn __avx2_sort64_u32(base: usize, len: usize) {
    let p_rev8: Array[u32, 8] = [7u32, 6u32, 5u32, 4u32, 3u32, 2u32, 1u32, 0u32];
    let mut v0 = __avx2_sort8_u32(__avx2_load_vec_u32(base, 0usize, len));
    if len <= 8usize {
        __avx2_store_vec_u32(base, 0usize, len, v0);
        return
    }
    let mut v1 = __avx2_sort8_u32(__avx2_load_vec_u32(base, 1usize, len));
    let r1 = __simd_permute_u32x8(v1, p_rev8);
    v1 = __avx2_bm8_u32(__simd_max_u32x8(v0, r1));
    v0 = __avx2_bm8_u32(__simd_min_u32x8(v0, r1));
    if len <= 16usize {
        __avx2_store_vec_u32(base, 0usize, len, v0);
        __avx2_store_vec_u32(base, 1usize, len, v1);
        return
    }
    let mut v2 = __avx2_sort8_u32(__avx2_load_vec_u32(base, 2usize, len));
    let mut v3 = __avx2_sort8_u32(__avx2_load_vec_u32(base, 3usize, len));
    let r3 = __simd_permute_u32x8(v3, p_rev8);
    v3 = __avx2_bm8_u32(__simd_max_u32x8(v2, r3));
    v2 = __avx2_bm8_u32(__simd_min_u32x8(v2, r3));

    let rv3 = __simd_permute_u32x8(v3, p_rev8);
    let rv2 = __simd_permute_u32x8(v2, p_rev8);
    let a0 = __simd_min_u32x8(v0, rv3);
    let a2 = __simd_max_u32x8(v0, rv3);
    let a1 = __simd_min_u32x8(v1, rv2);
    let a3 = __simd_max_u32x8(v1, rv2);
    v0 = __avx2_bm8_u32(__simd_min_u32x8(a0, a1));
    v1 = __avx2_bm8_u32(__simd_max_u32x8(a0, a1));
    v2 = __avx2_bm8_u32(__simd_min_u32x8(a2, a3));
    v3 = __avx2_bm8_u32(__simd_max_u32x8(a2, a3));
    if len <= 32usize {
        __avx2_store_vec_u32(base, 0usize, len, v0);
        __avx2_store_vec_u32(base, 1usize, len, v1);
        __avx2_store_vec_u32(base, 2usize, len, v2);
        __avx2_store_vec_u32(base, 3usize, len, v3);
        return
    }
    let mut v4 = __avx2_sort8_u32(__avx2_load_vec_u32(base, 4usize, len));
    let mut v5 = __avx2_sort8_u32(__avx2_load_vec_u32(base, 5usize, len));
    let r5 = __simd_permute_u32x8(v5, p_rev8);
    v5 = __avx2_bm8_u32(__simd_max_u32x8(v4, r5));
    v4 = __avx2_bm8_u32(__simd_min_u32x8(v4, r5));

    let mut v6 = __avx2_sort8_u32(__avx2_load_vec_u32(base, 6usize, len));
    let mut v7 = __avx2_sort8_u32(__avx2_load_vec_u32(base, 7usize, len));
    let r7 = __simd_permute_u32x8(v7, p_rev8);
    v7 = __avx2_bm8_u32(__simd_max_u32x8(v6, r7));
    v6 = __avx2_bm8_u32(__simd_min_u32x8(v6, r7));

    let rv7 = __simd_permute_u32x8(v7, p_rev8);
    let rv6 = __simd_permute_u32x8(v6, p_rev8);
    let c0 = __simd_min_u32x8(v4, rv7);
    let c2 = __simd_max_u32x8(v4, rv7);
    let c1 = __simd_min_u32x8(v5, rv6);
    let c3 = __simd_max_u32x8(v5, rv6);
    v4 = __avx2_bm8_u32(__simd_min_u32x8(c0, c1));
    v5 = __avx2_bm8_u32(__simd_max_u32x8(c0, c1));
    v6 = __avx2_bm8_u32(__simd_min_u32x8(c2, c3));
    v7 = __avx2_bm8_u32(__simd_max_u32x8(c2, c3));

    let m4 = __simd_permute_u32x8(v7, p_rev8);
    let m5 = __simd_permute_u32x8(v6, p_rev8);
    let m6 = __simd_permute_u32x8(v5, p_rev8);
    let m7 = __simd_permute_u32x8(v4, p_rev8);
    let d0 = __simd_min_u32x8(v0, m4);
    let d4 = __simd_max_u32x8(v0, m4);
    let d1 = __simd_min_u32x8(v1, m5);
    let d5 = __simd_max_u32x8(v1, m5);
    let d2 = __simd_min_u32x8(v2, m6);
    let d6 = __simd_max_u32x8(v2, m6);
    let d3 = __simd_min_u32x8(v3, m7);
    let d7 = __simd_max_u32x8(v3, m7);

    let e0 = __simd_min_u32x8(d0, d2);
    let e2 = __simd_max_u32x8(d0, d2);
    let e1 = __simd_min_u32x8(d1, d3);
    let e3 = __simd_max_u32x8(d1, d3);
    let e4 = __simd_min_u32x8(d4, d6);
    let e6 = __simd_max_u32x8(d4, d6);
    let e5 = __simd_min_u32x8(d5, d7);
    let e7 = __simd_max_u32x8(d5, d7);

    v0 = __avx2_bm8_u32(__simd_min_u32x8(e0, e1));
    v1 = __avx2_bm8_u32(__simd_max_u32x8(e0, e1));
    v2 = __avx2_bm8_u32(__simd_min_u32x8(e2, e3));
    v3 = __avx2_bm8_u32(__simd_max_u32x8(e2, e3));
    v4 = __avx2_bm8_u32(__simd_min_u32x8(e4, e5));
    v5 = __avx2_bm8_u32(__simd_max_u32x8(e4, e5));
    v6 = __avx2_bm8_u32(__simd_min_u32x8(e6, e7));
    v7 = __avx2_bm8_u32(__simd_max_u32x8(e6, e7));

    __avx2_store_vec_u32(base, 0usize, len, v0);
    __avx2_store_vec_u32(base, 1usize, len, v1);
    __avx2_store_vec_u32(base, 2usize, len, v2);
    __avx2_store_vec_u32(base, 3usize, len, v3);
    __avx2_store_vec_u32(base, 4usize, len, v4);
    __avx2_store_vec_u32(base, 5usize, len, v5);
    __avx2_store_vec_u32(base, 6usize, len, v6);
    __avx2_store_vec_u32(base, 7usize, len, v7)
}

fn __avx2_small_sort_u32(ptr: usize, lo: usize, hi: usize) {
    let len = hi - lo;
    if len <= 1usize {
        return
    }
    if len < 8usize {
        __ipn_small_sort_network[u32](ptr, lo, hi, fn(a: u32, b: u32) => a < b);
        return
    }
    let base = ptr + lo * 4usize;
    if len <= 64usize {
        __avx2_sort64_u32(base, len);
        return
    }
    __avx2_sort64_u32(base, 64usize);
    let rem = len - 64usize;
    let hi_base = base + 256usize;
    __avx2_sort64_u32(hi_base, rem);

    let p_rev8: Array[u32, 8] = [7u32, 6u32, 5u32, 4u32, 3u32, 2u32, 1u32, 0u32];
    let u0 = __avx2_load_vec_u32(hi_base, 0usize, rem);
    let u1 = __avx2_load_vec_u32(hi_base, 1usize, rem);
    let u2 = __avx2_load_vec_u32(hi_base, 2usize, rem);
    let u3 = __avx2_load_vec_u32(hi_base, 3usize, rem);
    let u4 = __avx2_load_vec_u32(hi_base, 4usize, rem);
    let u5 = __avx2_load_vec_u32(hi_base, 5usize, rem);
    let u6 = __avx2_load_vec_u32(hi_base, 6usize, rem);
    let u7 = __avx2_load_vec_u32(hi_base, 7usize, rem);

    let l0 = __simd_load_u32x8(base);
    let r0 = __simd_permute_u32x8(u7, p_rev8);
    __simd_store_u32x8(base, __simd_min_u32x8(l0, r0));
    let h0 = __simd_max_u32x8(l0, r0);

    let l1 = __simd_load_u32x8(base + 32usize);
    let r1 = __simd_permute_u32x8(u6, p_rev8);
    __simd_store_u32x8(base + 32usize, __simd_min_u32x8(l1, r1));
    let h1 = __simd_max_u32x8(l1, r1);

    let l2 = __simd_load_u32x8(base + 64usize);
    let r2 = __simd_permute_u32x8(u5, p_rev8);
    __simd_store_u32x8(base + 64usize, __simd_min_u32x8(l2, r2));
    let h2 = __simd_max_u32x8(l2, r2);

    let l3 = __simd_load_u32x8(base + 96usize);
    let r3 = __simd_permute_u32x8(u4, p_rev8);
    __simd_store_u32x8(base + 96usize, __simd_min_u32x8(l3, r3));
    let h3 = __simd_max_u32x8(l3, r3);

    let l4 = __simd_load_u32x8(base + 128usize);
    let r4 = __simd_permute_u32x8(u3, p_rev8);
    __simd_store_u32x8(base + 128usize, __simd_min_u32x8(l4, r4));
    let h4 = __simd_max_u32x8(l4, r4);

    let l5 = __simd_load_u32x8(base + 160usize);
    let r5 = __simd_permute_u32x8(u2, p_rev8);
    __simd_store_u32x8(base + 160usize, __simd_min_u32x8(l5, r5));
    let h5 = __simd_max_u32x8(l5, r5);

    let l6 = __simd_load_u32x8(base + 192usize);
    let r6 = __simd_permute_u32x8(u1, p_rev8);
    __simd_store_u32x8(base + 192usize, __simd_min_u32x8(l6, r6));
    let h6 = __simd_max_u32x8(l6, r6);

    let l7 = __simd_load_u32x8(base + 224usize);
    let r7 = __simd_permute_u32x8(u0, p_rev8);
    __simd_store_u32x8(base + 224usize, __simd_min_u32x8(l7, r7));
    let h7 = __simd_max_u32x8(l7, r7);

    let ha0 = __simd_min_u32x8(h0, h4);
    let ha4 = __simd_max_u32x8(h0, h4);
    let ha1 = __simd_min_u32x8(h1, h5);
    let ha5 = __simd_max_u32x8(h1, h5);
    let ha2 = __simd_min_u32x8(h2, h6);
    let ha6 = __simd_max_u32x8(h2, h6);
    let ha3 = __simd_min_u32x8(h3, h7);
    let ha7 = __simd_max_u32x8(h3, h7);

    let hb0 = __simd_min_u32x8(ha0, ha2);
    let hb2 = __simd_max_u32x8(ha0, ha2);
    let hb1 = __simd_min_u32x8(ha1, ha3);
    let hb3 = __simd_max_u32x8(ha1, ha3);
    let hb4 = __simd_min_u32x8(ha4, ha6);
    let hb6 = __simd_max_u32x8(ha4, ha6);
    let hb5 = __simd_min_u32x8(ha5, ha7);
    let hb7 = __simd_max_u32x8(ha5, ha7);

    __avx2_store_vec_u32(hi_base, 0usize, rem, __avx2_bm8_u32(__simd_min_u32x8(hb0, hb1)));
    __avx2_store_vec_u32(hi_base, 1usize, rem, __avx2_bm8_u32(__simd_max_u32x8(hb0, hb1)));
    __avx2_store_vec_u32(hi_base, 2usize, rem, __avx2_bm8_u32(__simd_min_u32x8(hb2, hb3)));
    __avx2_store_vec_u32(hi_base, 3usize, rem, __avx2_bm8_u32(__simd_max_u32x8(hb2, hb3)));
    __avx2_store_vec_u32(hi_base, 4usize, rem, __avx2_bm8_u32(__simd_min_u32x8(hb4, hb5)));
    __avx2_store_vec_u32(hi_base, 5usize, rem, __avx2_bm8_u32(__simd_max_u32x8(hb4, hb5)));
    __avx2_store_vec_u32(hi_base, 6usize, rem, __avx2_bm8_u32(__simd_min_u32x8(hb6, hb7)));
    __avx2_store_vec_u32(hi_base, 7usize, rem, __avx2_bm8_u32(__simd_max_u32x8(hb6, hb7)));

    __avx2_bm64_inplace_u32(base, 64usize)
}

fn __avx2_qsort_u32(ptr: usize, lo_in: usize, hi_in: usize, limit_in: usize) {
    let mut lo = lo_in;
    let mut hi = hi_in;
    let mut limit = limit_in;
    while true {
        let len = hi - lo;
        if len <= 128usize {
            __avx2_small_sort_u32(ptr, lo, hi);
            return
        }
        if limit == 0usize {
            __ipn_heapsort[u32](ptr, lo, hi, fn(a: u32, b: u32) => a < b);
            return
        }
        limit -= 1usize;
        let piv_idx = __ipn_choose_pivot[u32](ptr, lo, hi, fn(a: u32, b: u32) => a < b);
        let pivot = __mem_read[u32](ptr, piv_idx);
        let num_lt = __avx2_partition_lt_u32(ptr, lo, hi, pivot);
        if num_lt == 0usize {
            let num_le = __avx2_partition_le_u32(ptr, lo, hi, pivot);
            lo += num_le;
            continue
        }
        __avx2_qsort_u32(ptr, lo, lo + num_lt, limit);
        lo += num_lt;
    }
}

fn __avx2_sort_u32(ptr: usize, len: usize) {
    if !__simd_has_avx2() {
        __ipnsort_by[u32](ptr, len, fn(a: u32, b: u32) => a < b);
        return
    }
    if len < 2usize {
        return
    }
    if len <= 128usize {
        __avx2_small_sort_u32(ptr, 0usize, len);
        return
    }
    let mut run_len: usize = 2usize;
    let mut was_reversed = false;
    if __mem_read[u32](ptr, 1usize) < __mem_read[u32](ptr, 0usize) {
        was_reversed = true;
        while run_len < len && __mem_read[u32](ptr, run_len) < __mem_read[u32](ptr, run_len - 1usize) {
            run_len += 1usize;
        }
    } else {
        while run_len < len && !(__mem_read[u32](ptr, run_len) < __mem_read[u32](ptr, run_len - 1usize)) {
            run_len += 1usize;
        }
    }
    if run_len == len {
        if was_reversed {
            __sort_reverse[u32](ptr, 0usize, len)
        }
        return
    }
    let limit = 2usize * __floor_log2(len);
    __avx2_qsort_u32(ptr, 0usize, len, limit)
}

// --- 32-bit signed (`i32`) ---
fn __avx2_partition_lt_i32(ptr: usize, lo: usize, hi: usize, pivot: i32) -> usize {
    let lo_addr = ptr + lo * 4usize;
    let hi_addr = ptr + hi * 4usize;
    let piv_v = __simd_splat_i32x8(pivot);
    let mut write_l = lo_addr;
    let mut write_r = hi_addr;

    if hi - lo >= 64usize {
        let sl0 = __simd_load_i32x8(lo_addr);
        let sl1 = __simd_load_i32x8(lo_addr + 32usize);
        let sl2 = __simd_load_i32x8(lo_addr + 64usize);
        let sl3 = __simd_load_i32x8(lo_addr + 96usize);
        let sr0 = __simd_load_i32x8(hi_addr - 128usize);
        let sr1 = __simd_load_i32x8(hi_addr - 96usize);
        let sr2 = __simd_load_i32x8(hi_addr - 64usize);
        let sr3 = __simd_load_i32x8(hi_addr - 32usize);

        let mut read_l = lo_addr + 128usize;
        let mut read_r = hi_addr - 128usize;

        while read_r - read_l >= 128usize {
            let src_addr = if read_l - write_l <= write_r - read_r {
                let a = read_l;
                read_l += 128usize;
                a
            } else {
                read_r -= 128usize;
                read_r
            };
            let v0 = __simd_load_i32x8(src_addr);
            let v1 = __simd_load_i32x8(src_addr + 32usize);
            let v2 = __simd_load_i32x8(src_addr + 64usize);
            let v3 = __simd_load_i32x8(src_addr + 96usize);

            let lt0 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(v0, piv_v));
            let n0 = __simd_compress_store_i32x8(write_l, v0, lt0);
            let _ = __simd_compress_store_right_i32x8(write_r, v0, 255u32 - lt0);
            write_l += n0 * 4usize;
            write_r -= (8usize - n0) * 4usize;

            let lt1 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(v1, piv_v));
            let n1 = __simd_compress_store_i32x8(write_l, v1, lt1);
            let _ = __simd_compress_store_right_i32x8(write_r, v1, 255u32 - lt1);
            write_l += n1 * 4usize;
            write_r -= (8usize - n1) * 4usize;

            let lt2 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(v2, piv_v));
            let n2 = __simd_compress_store_i32x8(write_l, v2, lt2);
            let _ = __simd_compress_store_right_i32x8(write_r, v2, 255u32 - lt2);
            write_l += n2 * 4usize;
            write_r -= (8usize - n2) * 4usize;

            let lt3 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(v3, piv_v));
            let n3 = __simd_compress_store_i32x8(write_l, v3, lt3);
            let _ = __simd_compress_store_right_i32x8(write_r, v3, 255u32 - lt3);
            write_l += n3 * 4usize;
            write_r -= (8usize - n3) * 4usize;
        }

        while read_r - read_l >= 32usize {
            let src_addr = if read_l - write_l <= write_r - read_r {
                let a = read_l;
                read_l += 32usize;
                a
            } else {
                read_r -= 32usize;
                read_r
            };
            let curr = __simd_load_i32x8(src_addr);
            let lt = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(curr, piv_v));
            let n_lt = __simd_compress_store_i32x8(write_l, curr, lt);
            let _ = __simd_compress_store_right_i32x8(write_r, curr, 255u32 - lt);
            write_l += n_lt * 4usize;
            write_r -= (8usize - n_lt) * 4usize;
        }

        let rem_bytes = read_r - read_l;
        if write_r - read_r >= rem_bytes {
            while read_l < read_r {
                let v = __mem_read[i32](read_l, 0usize);
                read_l += 4usize;
                if v < pivot {
                    __mem_write[i32](write_l, 0usize, v);
                    write_l += 4usize;
                } else {
                    write_r -= 4usize;
                    __mem_write[i32](write_r, 0usize, v)
                }
            }
        } else {
            while read_r > read_l {
                read_r -= 4usize;
                let v = __mem_read[i32](read_r, 0usize);
                if v < pivot {
                    __mem_write[i32](write_l, 0usize, v);
                    write_l += 4usize;
                } else {
                    write_r -= 4usize;
                    __mem_write[i32](write_r, 0usize, v)
                }
            }
        }

        let ltl0 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(sl0, piv_v));
        let nl0 = __simd_compress_store_i32x8(write_l, sl0, ltl0);
        let _ = __simd_compress_store_right_i32x8(write_r, sl0, 255u32 - ltl0);
        write_l += nl0 * 4usize;
        write_r -= (8usize - nl0) * 4usize;

        let ltl1 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(sl1, piv_v));
        let nl1 = __simd_compress_store_i32x8(write_l, sl1, ltl1);
        let _ = __simd_compress_store_right_i32x8(write_r, sl1, 255u32 - ltl1);
        write_l += nl1 * 4usize;
        write_r -= (8usize - nl1) * 4usize;

        let ltl2 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(sl2, piv_v));
        let nl2 = __simd_compress_store_i32x8(write_l, sl2, ltl2);
        let _ = __simd_compress_store_right_i32x8(write_r, sl2, 255u32 - ltl2);
        write_l += nl2 * 4usize;
        write_r -= (8usize - nl2) * 4usize;

        let ltl3 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(sl3, piv_v));
        let nl3 = __simd_compress_store_i32x8(write_l, sl3, ltl3);
        let _ = __simd_compress_store_right_i32x8(write_r, sl3, 255u32 - ltl3);
        write_l += nl3 * 4usize;
        write_r -= (8usize - nl3) * 4usize;

        let ltr0 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(sr0, piv_v));
        let nr0 = __simd_compress_store_i32x8(write_l, sr0, ltr0);
        let _ = __simd_compress_store_right_i32x8(write_r, sr0, 255u32 - ltr0);
        write_l += nr0 * 4usize;
        write_r -= (8usize - nr0) * 4usize;

        let ltr1 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(sr1, piv_v));
        let nr1 = __simd_compress_store_i32x8(write_l, sr1, ltr1);
        let _ = __simd_compress_store_right_i32x8(write_r, sr1, 255u32 - ltr1);
        write_l += nr1 * 4usize;
        write_r -= (8usize - nr1) * 4usize;

        let ltr2 = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(sr2, piv_v));
        let nr2 = __simd_compress_store_i32x8(write_l, sr2, ltr2);
        let _ = __simd_compress_store_right_i32x8(write_r, sr2, 255u32 - ltr2);
        write_l += nr2 * 4usize;
        write_r -= (8usize - nr2) * 4usize;

        let mut fi: usize = 0usize;
        while fi < 8usize {
            let fv = sr3[fi];
            if fv < pivot {
                __mem_write[i32](write_l, 0usize, fv);
                write_l += 4usize;
            } else {
                write_r -= 4usize;
                __mem_write[i32](write_r, 0usize, fv)
            }
            fi += 1usize;
        }
        return (write_l - lo_addr) / 4usize
    }

    let saved_l = __simd_load_i32x8(lo_addr);
    let saved_r = __simd_load_i32x8(hi_addr - 32usize);
    let mut read_l = lo_addr + 32usize;
    let mut read_r = hi_addr - 32usize;

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l;
            read_l += 32usize;
            a
        } else {
            read_r -= 32usize;
            read_r
        };
        let curr = __simd_load_i32x8(src_addr);
        let lt_mm = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(curr, piv_v));
        let n_lt = __simd_compress_store_i32x8(write_l, curr, lt_mm);
        let _ = __simd_compress_store_right_i32x8(write_r, curr, 255u32 - lt_mm);
        write_l += n_lt * 4usize;
        write_r -= (8usize - n_lt) * 4usize;
    }

    let rem_bytes = read_r - read_l;
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[i32](read_l, 0usize);
            read_l += 4usize;
            if v < pivot {
                __mem_write[i32](write_l, 0usize, v);
                write_l += 4usize;
            } else {
                write_r -= 4usize;
                __mem_write[i32](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 4usize;
            let v = __mem_read[i32](read_r, 0usize);
            if v < pivot {
                __mem_write[i32](write_l, 0usize, v);
                write_l += 4usize;
            } else {
                write_r -= 4usize;
                __mem_write[i32](write_r, 0usize, v)
            }
        }
    }

    let lt_l = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(saved_l, piv_v));
    let nl = __simd_compress_store_i32x8(write_l, saved_l, lt_l);
    let _ = __simd_compress_store_right_i32x8(write_r, saved_l, 255u32 - lt_l);
    write_l += nl * 4usize;
    write_r -= (8usize - nl) * 4usize;

    let mut fi: usize = 0usize;
    while fi < 8usize {
        let fv = saved_r[fi];
        if fv < pivot {
            __mem_write[i32](write_l, 0usize, fv);
            write_l += 4usize;
        } else {
            write_r -= 4usize;
            __mem_write[i32](write_r, 0usize, fv)
        }
        fi += 1usize;
    }

    (write_l - lo_addr) / 4usize
}

fn __avx2_partition_le_i32(ptr: usize, lo: usize, hi: usize, pivot: i32) -> usize {
    let lo_addr = ptr + lo * 4usize;
    let hi_addr = ptr + hi * 4usize;
    let piv_v = __simd_splat_i32x8(pivot);

    let saved_l = __simd_load_i32x8(lo_addr);
    let saved_r = __simd_load_i32x8(hi_addr - 32usize);
    let mut read_l = lo_addr + 32usize;
    let mut read_r = hi_addr - 32usize;
    let mut write_l = lo_addr;
    let mut write_r = hi_addr;

    while read_r - read_l >= 32usize {
        let src_addr = if read_l - write_l <= write_r - read_r {
            let a = read_l;
            read_l += 32usize;
            a
        } else {
            read_r -= 32usize;
            read_r
        };
        let curr = __simd_load_i32x8(src_addr);
        let gt_mm = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(piv_v, curr));
        let n_le = __simd_compress_store_i32x8(write_l, curr, 255u32 - gt_mm);
        let _ = __simd_compress_store_right_i32x8(write_r, curr, gt_mm);
        write_l += n_le * 4usize;
        write_r -= (8usize - n_le) * 4usize;
    }

    let rem_bytes = read_r - read_l;
    if write_r - read_r >= rem_bytes {
        while read_l < read_r {
            let v = __mem_read[i32](read_l, 0usize);
            read_l += 4usize;
            if v <= pivot {
                __mem_write[i32](write_l, 0usize, v);
                write_l += 4usize;
            } else {
                write_r -= 4usize;
                __mem_write[i32](write_r, 0usize, v)
            }
        }
    } else {
        while read_r > read_l {
            read_r -= 4usize;
            let v = __mem_read[i32](read_r, 0usize);
            if v <= pivot {
                __mem_write[i32](write_l, 0usize, v);
                write_l += 4usize;
            } else {
                write_r -= 4usize;
                __mem_write[i32](write_r, 0usize, v)
            }
        }
    }

    let gt_l = __simd_movemask_i32x8(__simd_cmp_lt_i32x8(piv_v, saved_l));
    let nl = __simd_compress_store_i32x8(write_l, saved_l, 255u32 - gt_l);
    let _ = __simd_compress_store_right_i32x8(write_r, saved_l, gt_l);
    write_l += nl * 4usize;
    write_r -= (8usize - nl) * 4usize;

    let mut fi: usize = 0usize;
    while fi < 8usize {
        let fv = saved_r[fi];
        if fv <= pivot {
            __mem_write[i32](write_l, 0usize, fv);
            write_l += 4usize;
        } else {
            write_r -= 4usize;
            __mem_write[i32](write_r, 0usize, fv)
        }
        fi += 1usize;
    }

    (write_l - lo_addr) / 4usize
}

fn __avx2_sort8_i32(v_in: Array[i32, 8]) -> Array[i32, 8] {
    let m_pair: Array[i32, 8] = [0i32, -1i32, 0i32, -1i32, 0i32, -1i32, 0i32, -1i32];
    let m_q2: Array[i32, 8] = [0i32, 0i32, -1i32, -1i32, 0i32, 0i32, -1i32, -1i32];
    let m_half: Array[i32, 8] = [0i32, 0i32, 0i32, 0i32, -1i32, -1i32, -1i32, -1i32];
    let p_pair: Array[u32, 8] = [1u32, 0u32, 3u32, 2u32, 5u32, 4u32, 7u32, 6u32];
    let p_rev4: Array[u32, 8] = [3u32, 2u32, 1u32, 0u32, 7u32, 6u32, 5u32, 4u32];
    let p_rev8: Array[u32, 8] = [7u32, 6u32, 5u32, 4u32, 3u32, 2u32, 1u32, 0u32];
    let p_d2: Array[u32, 8] = [2u32, 3u32, 0u32, 1u32, 6u32, 7u32, 4u32, 5u32];
    let mut v = v_in;
    let mut t = __simd_permute_i32x8(v, p_pair);
    v = __simd_blend_i32x8(m_pair, __simd_min_i32x8(v, t), __simd_max_i32x8(v, t));
    t = __simd_permute_i32x8(v, p_rev4);
    v = __simd_blend_i32x8(m_q2, __simd_min_i32x8(v, t), __simd_max_i32x8(v, t));
    t = __simd_permute_i32x8(v, p_pair);
    v = __simd_blend_i32x8(m_pair, __simd_min_i32x8(v, t), __simd_max_i32x8(v, t));
    t = __simd_permute_i32x8(v, p_rev8);
    v = __simd_blend_i32x8(m_half, __simd_min_i32x8(v, t), __simd_max_i32x8(v, t));
    t = __simd_permute_i32x8(v, p_d2);
    v = __simd_blend_i32x8(m_q2, __simd_min_i32x8(v, t), __simd_max_i32x8(v, t));
    t = __simd_permute_i32x8(v, p_pair);
    __simd_blend_i32x8(m_pair, __simd_min_i32x8(v, t), __simd_max_i32x8(v, t))
}

fn __avx2_bm8_i32(v_in: Array[i32, 8]) -> Array[i32, 8] {
    let m_pair: Array[i32, 8] = [0i32, -1i32, 0i32, -1i32, 0i32, -1i32, 0i32, -1i32];
    let m_q2: Array[i32, 8] = [0i32, 0i32, -1i32, -1i32, 0i32, 0i32, -1i32, -1i32];
    let m_half: Array[i32, 8] = [0i32, 0i32, 0i32, 0i32, -1i32, -1i32, -1i32, -1i32];
    let p_d4: Array[u32, 8] = [4u32, 5u32, 6u32, 7u32, 0u32, 1u32, 2u32, 3u32];
    let p_d2: Array[u32, 8] = [2u32, 3u32, 0u32, 1u32, 6u32, 7u32, 4u32, 5u32];
    let p_pair: Array[u32, 8] = [1u32, 0u32, 3u32, 2u32, 5u32, 4u32, 7u32, 6u32];
    let mut v = v_in;
    let mut t = __simd_permute_i32x8(v, p_d4);
    v = __simd_blend_i32x8(m_half, __simd_min_i32x8(v, t), __simd_max_i32x8(v, t));
    t = __simd_permute_i32x8(v, p_d2);
    v = __simd_blend_i32x8(m_q2, __simd_min_i32x8(v, t), __simd_max_i32x8(v, t));
    t = __simd_permute_i32x8(v, p_pair);
    __simd_blend_i32x8(m_pair, __simd_min_i32x8(v, t), __simd_max_i32x8(v, t))
}

fn __avx2_load_vec_i32(base: usize, idx: usize, len: usize) -> Array[i32, 8] {
    let start = idx * 8usize;
    if start + 8usize <= len {
        return __simd_load_i32x8(base + idx * 32usize)
    }
    let max_v = 2147483647i32;
    let mut v = __simd_splat_i32x8(max_v);
    if start >= len {
        return v
    }
    let addr = base + idx * 32usize;
    let rem = len - start;
    let mut k: usize = 0usize;
    while k < rem {
        v[k] = __mem_read[i32](addr, k);
        k += 1usize;
    }
    v
}

fn __avx2_store_vec_i32(base: usize, idx: usize, len: usize, v: Array[i32, 8]) {
    let start = idx * 8usize;
    if start + 8usize <= len {
        __simd_store_i32x8(base + idx * 32usize, v);
        return
    }
    if start >= len {
        return
    }
    let addr = base + idx * 32usize;
    let rem = len - start;
    let mut k: usize = 0usize;
    while k < rem {
        __mem_write[i32](addr, k, v[k]);
        k += 1usize;
    }
}

fn __avx2_bm64_inplace_i32(base: usize, len: usize) {
    let mut v0 = __avx2_load_vec_i32(base, 0usize, len);
    let mut v1 = __avx2_load_vec_i32(base, 1usize, len);
    let mut v2 = __avx2_load_vec_i32(base, 2usize, len);
    let mut v3 = __avx2_load_vec_i32(base, 3usize, len);
    let mut v4 = __avx2_load_vec_i32(base, 4usize, len);
    let mut v5 = __avx2_load_vec_i32(base, 5usize, len);
    let mut v6 = __avx2_load_vec_i32(base, 6usize, len);
    let mut v7 = __avx2_load_vec_i32(base, 7usize, len);

    let a0 = __simd_min_i32x8(v0, v4);
    let a4 = __simd_max_i32x8(v0, v4);
    let a1 = __simd_min_i32x8(v1, v5);
    let a5 = __simd_max_i32x8(v1, v5);
    let a2 = __simd_min_i32x8(v2, v6);
    let a6 = __simd_max_i32x8(v2, v6);
    let a3 = __simd_min_i32x8(v3, v7);
    let a7 = __simd_max_i32x8(v3, v7);

    let b0 = __simd_min_i32x8(a0, a2);
    let b2 = __simd_max_i32x8(a0, a2);
    let b1 = __simd_min_i32x8(a1, a3);
    let b3 = __simd_max_i32x8(a1, a3);
    let b4 = __simd_min_i32x8(a4, a6);
    let b6 = __simd_max_i32x8(a4, a6);
    let b5 = __simd_min_i32x8(a5, a7);
    let b7 = __simd_max_i32x8(a5, a7);

    v0 = __avx2_bm8_i32(__simd_min_i32x8(b0, b1));
    v1 = __avx2_bm8_i32(__simd_max_i32x8(b0, b1));
    v2 = __avx2_bm8_i32(__simd_min_i32x8(b2, b3));
    v3 = __avx2_bm8_i32(__simd_max_i32x8(b2, b3));
    v4 = __avx2_bm8_i32(__simd_min_i32x8(b4, b5));
    v5 = __avx2_bm8_i32(__simd_max_i32x8(b4, b5));
    v6 = __avx2_bm8_i32(__simd_min_i32x8(b6, b7));
    v7 = __avx2_bm8_i32(__simd_max_i32x8(b6, b7));

    __avx2_store_vec_i32(base, 0usize, len, v0);
    __avx2_store_vec_i32(base, 1usize, len, v1);
    __avx2_store_vec_i32(base, 2usize, len, v2);
    __avx2_store_vec_i32(base, 3usize, len, v3);
    __avx2_store_vec_i32(base, 4usize, len, v4);
    __avx2_store_vec_i32(base, 5usize, len, v5);
    __avx2_store_vec_i32(base, 6usize, len, v6);
    __avx2_store_vec_i32(base, 7usize, len, v7)
}

fn __avx2_sort64_i32(base: usize, len: usize) {
    let p_rev8: Array[u32, 8] = [7u32, 6u32, 5u32, 4u32, 3u32, 2u32, 1u32, 0u32];
    let mut v0 = __avx2_sort8_i32(__avx2_load_vec_i32(base, 0usize, len));
    if len <= 8usize {
        __avx2_store_vec_i32(base, 0usize, len, v0);
        return
    }
    let mut v1 = __avx2_sort8_i32(__avx2_load_vec_i32(base, 1usize, len));
    let r1 = __simd_permute_i32x8(v1, p_rev8);
    v1 = __avx2_bm8_i32(__simd_max_i32x8(v0, r1));
    v0 = __avx2_bm8_i32(__simd_min_i32x8(v0, r1));
    if len <= 16usize {
        __avx2_store_vec_i32(base, 0usize, len, v0);
        __avx2_store_vec_i32(base, 1usize, len, v1);
        return
    }
    let mut v2 = __avx2_sort8_i32(__avx2_load_vec_i32(base, 2usize, len));
    let mut v3 = __avx2_sort8_i32(__avx2_load_vec_i32(base, 3usize, len));
    let r3 = __simd_permute_i32x8(v3, p_rev8);
    v3 = __avx2_bm8_i32(__simd_max_i32x8(v2, r3));
    v2 = __avx2_bm8_i32(__simd_min_i32x8(v2, r3));

    let rv3 = __simd_permute_i32x8(v3, p_rev8);
    let rv2 = __simd_permute_i32x8(v2, p_rev8);
    let a0 = __simd_min_i32x8(v0, rv3);
    let a2 = __simd_max_i32x8(v0, rv3);
    let a1 = __simd_min_i32x8(v1, rv2);
    let a3 = __simd_max_i32x8(v1, rv2);
    v0 = __avx2_bm8_i32(__simd_min_i32x8(a0, a1));
    v1 = __avx2_bm8_i32(__simd_max_i32x8(a0, a1));
    v2 = __avx2_bm8_i32(__simd_min_i32x8(a2, a3));
    v3 = __avx2_bm8_i32(__simd_max_i32x8(a2, a3));
    if len <= 32usize {
        __avx2_store_vec_i32(base, 0usize, len, v0);
        __avx2_store_vec_i32(base, 1usize, len, v1);
        __avx2_store_vec_i32(base, 2usize, len, v2);
        __avx2_store_vec_i32(base, 3usize, len, v3);
        return
    }
    let mut v4 = __avx2_sort8_i32(__avx2_load_vec_i32(base, 4usize, len));
    let mut v5 = __avx2_sort8_i32(__avx2_load_vec_i32(base, 5usize, len));
    let r5 = __simd_permute_i32x8(v5, p_rev8);
    v5 = __avx2_bm8_i32(__simd_max_i32x8(v4, r5));
    v4 = __avx2_bm8_i32(__simd_min_i32x8(v4, r5));

    let mut v6 = __avx2_sort8_i32(__avx2_load_vec_i32(base, 6usize, len));
    let mut v7 = __avx2_sort8_i32(__avx2_load_vec_i32(base, 7usize, len));
    let r7 = __simd_permute_i32x8(v7, p_rev8);
    v7 = __avx2_bm8_i32(__simd_max_i32x8(v6, r7));
    v6 = __avx2_bm8_i32(__simd_min_i32x8(v6, r7));

    let rv7 = __simd_permute_i32x8(v7, p_rev8);
    let rv6 = __simd_permute_i32x8(v6, p_rev8);
    let c0 = __simd_min_i32x8(v4, rv7);
    let c2 = __simd_max_i32x8(v4, rv7);
    let c1 = __simd_min_i32x8(v5, rv6);
    let c3 = __simd_max_i32x8(v5, rv6);
    v4 = __avx2_bm8_i32(__simd_min_i32x8(c0, c1));
    v5 = __avx2_bm8_i32(__simd_max_i32x8(c0, c1));
    v6 = __avx2_bm8_i32(__simd_min_i32x8(c2, c3));
    v7 = __avx2_bm8_i32(__simd_max_i32x8(c2, c3));

    let m4 = __simd_permute_i32x8(v7, p_rev8);
    let m5 = __simd_permute_i32x8(v6, p_rev8);
    let m6 = __simd_permute_i32x8(v5, p_rev8);
    let m7 = __simd_permute_i32x8(v4, p_rev8);
    let d0 = __simd_min_i32x8(v0, m4);
    let d4 = __simd_max_i32x8(v0, m4);
    let d1 = __simd_min_i32x8(v1, m5);
    let d5 = __simd_max_i32x8(v1, m5);
    let d2 = __simd_min_i32x8(v2, m6);
    let d6 = __simd_max_i32x8(v2, m6);
    let d3 = __simd_min_i32x8(v3, m7);
    let d7 = __simd_max_i32x8(v3, m7);

    let e0 = __simd_min_i32x8(d0, d2);
    let e2 = __simd_max_i32x8(d0, d2);
    let e1 = __simd_min_i32x8(d1, d3);
    let e3 = __simd_max_i32x8(d1, d3);
    let e4 = __simd_min_i32x8(d4, d6);
    let e6 = __simd_max_i32x8(d4, d6);
    let e5 = __simd_min_i32x8(d5, d7);
    let e7 = __simd_max_i32x8(d5, d7);

    v0 = __avx2_bm8_i32(__simd_min_i32x8(e0, e1));
    v1 = __avx2_bm8_i32(__simd_max_i32x8(e0, e1));
    v2 = __avx2_bm8_i32(__simd_min_i32x8(e2, e3));
    v3 = __avx2_bm8_i32(__simd_max_i32x8(e2, e3));
    v4 = __avx2_bm8_i32(__simd_min_i32x8(e4, e5));
    v5 = __avx2_bm8_i32(__simd_max_i32x8(e4, e5));
    v6 = __avx2_bm8_i32(__simd_min_i32x8(e6, e7));
    v7 = __avx2_bm8_i32(__simd_max_i32x8(e6, e7));

    __avx2_store_vec_i32(base, 0usize, len, v0);
    __avx2_store_vec_i32(base, 1usize, len, v1);
    __avx2_store_vec_i32(base, 2usize, len, v2);
    __avx2_store_vec_i32(base, 3usize, len, v3);
    __avx2_store_vec_i32(base, 4usize, len, v4);
    __avx2_store_vec_i32(base, 5usize, len, v5);
    __avx2_store_vec_i32(base, 6usize, len, v6);
    __avx2_store_vec_i32(base, 7usize, len, v7)
}

fn __avx2_small_sort_i32(ptr: usize, lo: usize, hi: usize) {
    let len = hi - lo;
    if len <= 1usize {
        return
    }
    if len < 8usize {
        __ipn_small_sort_network[i32](ptr, lo, hi, fn(a: i32, b: i32) => a < b);
        return
    }
    let base = ptr + lo * 4usize;
    if len <= 64usize {
        __avx2_sort64_i32(base, len);
        return
    }
    __avx2_sort64_i32(base, 64usize);
    let rem = len - 64usize;
    let hi_base = base + 256usize;
    __avx2_sort64_i32(hi_base, rem);

    let p_rev8: Array[u32, 8] = [7u32, 6u32, 5u32, 4u32, 3u32, 2u32, 1u32, 0u32];
    let u0 = __avx2_load_vec_i32(hi_base, 0usize, rem);
    let u1 = __avx2_load_vec_i32(hi_base, 1usize, rem);
    let u2 = __avx2_load_vec_i32(hi_base, 2usize, rem);
    let u3 = __avx2_load_vec_i32(hi_base, 3usize, rem);
    let u4 = __avx2_load_vec_i32(hi_base, 4usize, rem);
    let u5 = __avx2_load_vec_i32(hi_base, 5usize, rem);
    let u6 = __avx2_load_vec_i32(hi_base, 6usize, rem);
    let u7 = __avx2_load_vec_i32(hi_base, 7usize, rem);

    let l0 = __simd_load_i32x8(base);
    let r0 = __simd_permute_i32x8(u7, p_rev8);
    __simd_store_i32x8(base, __simd_min_i32x8(l0, r0));
    let h0 = __simd_max_i32x8(l0, r0);

    let l1 = __simd_load_i32x8(base + 32usize);
    let r1 = __simd_permute_i32x8(u6, p_rev8);
    __simd_store_i32x8(base + 32usize, __simd_min_i32x8(l1, r1));
    let h1 = __simd_max_i32x8(l1, r1);

    let l2 = __simd_load_i32x8(base + 64usize);
    let r2 = __simd_permute_i32x8(u5, p_rev8);
    __simd_store_i32x8(base + 64usize, __simd_min_i32x8(l2, r2));
    let h2 = __simd_max_i32x8(l2, r2);

    let l3 = __simd_load_i32x8(base + 96usize);
    let r3 = __simd_permute_i32x8(u4, p_rev8);
    __simd_store_i32x8(base + 96usize, __simd_min_i32x8(l3, r3));
    let h3 = __simd_max_i32x8(l3, r3);

    let l4 = __simd_load_i32x8(base + 128usize);
    let r4 = __simd_permute_i32x8(u3, p_rev8);
    __simd_store_i32x8(base + 128usize, __simd_min_i32x8(l4, r4));
    let h4 = __simd_max_i32x8(l4, r4);

    let l5 = __simd_load_i32x8(base + 160usize);
    let r5 = __simd_permute_i32x8(u2, p_rev8);
    __simd_store_i32x8(base + 160usize, __simd_min_i32x8(l5, r5));
    let h5 = __simd_max_i32x8(l5, r5);

    let l6 = __simd_load_i32x8(base + 192usize);
    let r6 = __simd_permute_i32x8(u1, p_rev8);
    __simd_store_i32x8(base + 192usize, __simd_min_i32x8(l6, r6));
    let h6 = __simd_max_i32x8(l6, r6);

    let l7 = __simd_load_i32x8(base + 224usize);
    let r7 = __simd_permute_i32x8(u0, p_rev8);
    __simd_store_i32x8(base + 224usize, __simd_min_i32x8(l7, r7));
    let h7 = __simd_max_i32x8(l7, r7);

    let ha0 = __simd_min_i32x8(h0, h4);
    let ha4 = __simd_max_i32x8(h0, h4);
    let ha1 = __simd_min_i32x8(h1, h5);
    let ha5 = __simd_max_i32x8(h1, h5);
    let ha2 = __simd_min_i32x8(h2, h6);
    let ha6 = __simd_max_i32x8(h2, h6);
    let ha3 = __simd_min_i32x8(h3, h7);
    let ha7 = __simd_max_i32x8(h3, h7);

    let hb0 = __simd_min_i32x8(ha0, ha2);
    let hb2 = __simd_max_i32x8(ha0, ha2);
    let hb1 = __simd_min_i32x8(ha1, ha3);
    let hb3 = __simd_max_i32x8(ha1, ha3);
    let hb4 = __simd_min_i32x8(ha4, ha6);
    let hb6 = __simd_max_i32x8(ha4, ha6);
    let hb5 = __simd_min_i32x8(ha5, ha7);
    let hb7 = __simd_max_i32x8(ha5, ha7);

    __avx2_store_vec_i32(hi_base, 0usize, rem, __avx2_bm8_i32(__simd_min_i32x8(hb0, hb1)));
    __avx2_store_vec_i32(hi_base, 1usize, rem, __avx2_bm8_i32(__simd_max_i32x8(hb0, hb1)));
    __avx2_store_vec_i32(hi_base, 2usize, rem, __avx2_bm8_i32(__simd_min_i32x8(hb2, hb3)));
    __avx2_store_vec_i32(hi_base, 3usize, rem, __avx2_bm8_i32(__simd_max_i32x8(hb2, hb3)));
    __avx2_store_vec_i32(hi_base, 4usize, rem, __avx2_bm8_i32(__simd_min_i32x8(hb4, hb5)));
    __avx2_store_vec_i32(hi_base, 5usize, rem, __avx2_bm8_i32(__simd_max_i32x8(hb4, hb5)));
    __avx2_store_vec_i32(hi_base, 6usize, rem, __avx2_bm8_i32(__simd_min_i32x8(hb6, hb7)));
    __avx2_store_vec_i32(hi_base, 7usize, rem, __avx2_bm8_i32(__simd_max_i32x8(hb6, hb7)));

    __avx2_bm64_inplace_i32(base, 64usize)
}

fn __avx2_qsort_i32(ptr: usize, lo_in: usize, hi_in: usize, limit_in: usize) {
    let mut lo = lo_in;
    let mut hi = hi_in;
    let mut limit = limit_in;
    while true {
        let len = hi - lo;
        if len <= 128usize {
            __avx2_small_sort_i32(ptr, lo, hi);
            return
        }
        if limit == 0usize {
            __ipn_heapsort[i32](ptr, lo, hi, fn(a: i32, b: i32) => a < b);
            return
        }
        limit -= 1usize;
        let piv_idx = __ipn_choose_pivot[i32](ptr, lo, hi, fn(a: i32, b: i32) => a < b);
        let pivot = __mem_read[i32](ptr, piv_idx);
        let num_lt = __avx2_partition_lt_i32(ptr, lo, hi, pivot);
        if num_lt == 0usize {
            let num_le = __avx2_partition_le_i32(ptr, lo, hi, pivot);
            lo += num_le;
            continue
        }
        __avx2_qsort_i32(ptr, lo, lo + num_lt, limit);
        lo += num_lt;
    }
}

fn __avx2_sort_i32(ptr: usize, len: usize) {
    if !__simd_has_avx2() {
        __ipnsort_by[i32](ptr, len, fn(a: i32, b: i32) => a < b);
        return
    }
    if len < 2usize {
        return
    }
    if len <= 128usize {
        __avx2_small_sort_i32(ptr, 0usize, len);
        return
    }
    let mut run_len: usize = 2usize;
    let mut was_reversed = false;
    if __mem_read[i32](ptr, 1usize) < __mem_read[i32](ptr, 0usize) {
        was_reversed = true;
        while run_len < len && __mem_read[i32](ptr, run_len) < __mem_read[i32](ptr, run_len - 1usize) {
            run_len += 1usize;
        }
    } else {
        while run_len < len && !(__mem_read[i32](ptr, run_len) < __mem_read[i32](ptr, run_len - 1usize)) {
            run_len += 1usize;
        }
    }
    if run_len == len {
        if was_reversed {
            __sort_reverse[i32](ptr, 0usize, len)
        }
        return
    }
    let limit = 2usize * __floor_log2(len);
    __avx2_qsort_i32(ptr, 0usize, len, limit)
}

// Internal entrypoints used by tests (not dispatched by default from `sort_unstable`).
pub fn __avx2_sort_slicemut_u64(inout s: SliceMut[u64]) {
    __avx2_sort_u64(__slice_mut_ptr[u64](s), __slice_mut_len[u64](s))
}

pub fn __avx2_sort_slicemut_i64(inout s: SliceMut[i64]) {
    __avx2_sort_i64(__slice_mut_ptr[i64](s), __slice_mut_len[i64](s))
}

pub fn __avx2_sort_slicemut_u32(inout s: SliceMut[u32]) {
    __avx2_sort_u32(__slice_mut_ptr[u32](s), __slice_mut_len[u32](s))
}

pub fn __avx2_sort_slicemut_i32(inout s: SliceMut[i32]) {
    __avx2_sort_i32(__slice_mut_ptr[i32](s), __slice_mut_len[i32](s))
}

pub fn __avx2_sort_list_u64(inout s: List[u64]) {
    __avx2_sort_u64(s.ptr.addr(), s.len)
}

pub fn __avx2_sort_list_i64(inout s: List[i64]) {
    __avx2_sort_i64(s.ptr.addr(), s.len)
}

pub fn __avx2_sort_list_u32(inout s: List[u32]) {
    __avx2_sort_u32(s.ptr.addr(), s.len)
}

pub fn __avx2_sort_list_i32(inout s: List[i32]) {
    __avx2_sort_i32(s.ptr.addr(), s.len)
}
