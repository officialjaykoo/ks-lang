// Vectorized quicksort for 64-bit integer keys, after vqsort of Google Highway
// (hwy/contrib/sort/vqsort-inl.h, Copyright Google LLC, Apache-2.0 / BSD-3-Clause; Blacher,
// Giesen, Kuehne and Wassenberg, "Vectorized and performance-portable Quicksort", 2022).
// - Partition: one shuffle puts the keys below the pivot at the low end of a vector and the others
//   at the high end, and that vector is stored at both write ends.
// - Small sort: a sorting network over the columns of rows of vectors, and then merges of columns.
// Not from vqsort: the choice of the pivot and the heapsort fallback, which are those of ipnsort.
// All keys are sorted as `i64`: the bits of `u64` and `f64` are mapped at the start and back at the
// end (`__vq_map`).
// Only `__vq_partition_vector` depends on the CPU; the networks are written for 4 lanes.

comptime let __VQ_LANES: usize = 4
/// Vectors read in one turn of the partition.
comptime let __VQ_UNROLL: usize = 4
comptime let __VQ_TURN: usize = __VQ_LANES * __VQ_UNROLL
comptime let __VQ_KEPT: usize = 2 * __VQ_UNROLL
/// Up to this many keys, insertion sort was faster than a network of 4 rows.
comptime let __VQ_INSERTION: usize = 7
/// Keys that the largest network sorts.
comptime let __VQ_BASE: usize = 16 * __VQ_LANES

// Row `m`: the lanes whose bit is set in `m`, then the others, both in order, as halves of 32 bits.
comptime let __VQ_PARTITION_TABLE: Array[Array[u32, 8], 16] = [
    [0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32, 7u32],
    [0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32, 7u32],
    [2u32, 3u32, 0u32, 1u32, 4u32, 5u32, 6u32, 7u32],
    [0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32, 7u32],
    [4u32, 5u32, 0u32, 1u32, 2u32, 3u32, 6u32, 7u32],
    [0u32, 1u32, 4u32, 5u32, 2u32, 3u32, 6u32, 7u32],
    [2u32, 3u32, 4u32, 5u32, 0u32, 1u32, 6u32, 7u32],
    [0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32, 7u32],
    [6u32, 7u32, 0u32, 1u32, 2u32, 3u32, 4u32, 5u32],
    [0u32, 1u32, 6u32, 7u32, 2u32, 3u32, 4u32, 5u32],
    [2u32, 3u32, 6u32, 7u32, 0u32, 1u32, 4u32, 5u32],
    [0u32, 1u32, 2u32, 3u32, 6u32, 7u32, 4u32, 5u32],
    [4u32, 5u32, 6u32, 7u32, 0u32, 1u32, 2u32, 3u32],
    [0u32, 1u32, 4u32, 5u32, 6u32, 7u32, 2u32, 3u32],
    [2u32, 3u32, 4u32, 5u32, 6u32, 7u32, 0u32, 1u32],
    [0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32, 7u32],
]

unsafe fn __vq_load(p: *i64, at: usize) -> Simd[i64, __VQ_LANES] {
    Simd[i64, __VQ_LANES].load_unchecked(__slice_from_raw[i64](p, at + __VQ_LANES), at)
}

unsafe fn __vq_store(v: Simd[i64, __VQ_LANES], p: *i64, at: usize) {
    var to = __slice_mut_from_raw[i64](p, at + __VQ_LANES)
    v.store_unchecked(&to, at)
}

// The smaller keys to `a`. AVX2 has no minimum for these keys, and two `select`s on one comparison
// take 6 operations where this takes 4 (the whole sort was 7% to 12% slower).
fn __vq_sort2(inout a: Simd[i64, __VQ_LANES], inout b: Simd[i64, __VQ_LANES]) {
    let swap = b < a
    let change = swap.select(a ^ b, Simd[i64, __VQ_LANES].splat(0i64))
    a = a ^ change
    b = b ^ change
}

// Sorts lanes 0 and 3, and 1 and 2.
fn __vq_sort_in_row_reverse4(v: Simd[i64, __VQ_LANES]) -> Simd[i64, __VQ_LANES] {
    var lo = v
    var hi = v.shuffle(3, 2, 1, 0)
    __vq_sort2(&lo, &hi)
    let low_lanes = Simd[i64, __VQ_LANES].from(0i64, 0i64, 1i64, 1i64) == Simd[i64, __VQ_LANES].splat(0i64)
    low_lanes.select(lo, hi)
}

// Sorts lanes 0 and 1, and 2 and 3.
fn __vq_sort_in_row_pairs(v: Simd[i64, __VQ_LANES]) -> Simd[i64, __VQ_LANES] {
    var lo = v
    var hi = v.shuffle(1, 0, 3, 2)
    __vq_sort2(&lo, &hi)
    let low_lanes = Simd[i64, __VQ_LANES].from(0i64, 1i64, 0i64, 1i64) == Simd[i64, __VQ_LANES].splat(0i64)
    low_lanes.select(lo, hi)
}

// The networks for columns are the smallest known ones (5, 19, 39 and 60 exchanges; list of Bert
// Dobbelaere). Merges reverse the second half of the rows, and exchange row `i` with the `i`th from
// the end, in ever smaller blocks. This code is generated; all inputs of 0 and 1 were tried.

// 4 rows: 16 keys.
unsafe fn __vq_sort_4_rows(p: *i64) {
    var v0 = __vq_load(p, 0usize)
    var v1 = __vq_load(p, 4usize)
    var v2 = __vq_load(p, 8usize)
    var v3 = __vq_load(p, 12usize)
    // Each column by itself.
    __vq_sort2(&v0, &v2)
    __vq_sort2(&v1, &v3)
    __vq_sort2(&v0, &v1)
    __vq_sort2(&v2, &v3)
    __vq_sort2(&v1, &v2)
    // Columns 0 and 1, and 2 and 3, to two sorted halves.
    v2 = v2.shuffle(1, 0, 3, 2)
    v3 = v3.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v3)
    __vq_sort2(&v1, &v2)
    v1 = v1.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v1)
    v3 = v3.shuffle(1, 0, 3, 2)
    __vq_sort2(&v2, &v3)
    v0 = __vq_sort_in_row_pairs(v0)
    v1 = __vq_sort_in_row_pairs(v1)
    v2 = __vq_sort_in_row_pairs(v2)
    v3 = __vq_sort_in_row_pairs(v3)
    // The halves to one sequence, row by row.
    v2 = v2.shuffle(3, 2, 1, 0)
    v3 = v3.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v3)
    __vq_sort2(&v1, &v2)
    v1 = v1.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v1)
    v3 = v3.shuffle(3, 2, 1, 0)
    __vq_sort2(&v2, &v3)
    v0 = __vq_sort_in_row_reverse4(v0)
    v1 = __vq_sort_in_row_reverse4(v1)
    v2 = __vq_sort_in_row_reverse4(v2)
    v3 = __vq_sort_in_row_reverse4(v3)
    v0 = __vq_sort_in_row_pairs(v0)
    v1 = __vq_sort_in_row_pairs(v1)
    v2 = __vq_sort_in_row_pairs(v2)
    v3 = __vq_sort_in_row_pairs(v3)
    __vq_store(v0, p, 0usize)
    __vq_store(v1, p, 4usize)
    __vq_store(v2, p, 8usize)
    __vq_store(v3, p, 12usize)
}

// 8 rows: 32 keys.
unsafe fn __vq_sort_8_rows(p: *i64) {
    var v0 = __vq_load(p, 0usize)
    var v1 = __vq_load(p, 4usize)
    var v2 = __vq_load(p, 8usize)
    var v3 = __vq_load(p, 12usize)
    var v4 = __vq_load(p, 16usize)
    var v5 = __vq_load(p, 20usize)
    var v6 = __vq_load(p, 24usize)
    var v7 = __vq_load(p, 28usize)
    // Each column by itself.
    __vq_sort2(&v0, &v2)
    __vq_sort2(&v1, &v3)
    __vq_sort2(&v4, &v6)
    __vq_sort2(&v5, &v7)
    __vq_sort2(&v0, &v4)
    __vq_sort2(&v1, &v5)
    __vq_sort2(&v2, &v6)
    __vq_sort2(&v3, &v7)
    __vq_sort2(&v0, &v1)
    __vq_sort2(&v2, &v3)
    __vq_sort2(&v4, &v5)
    __vq_sort2(&v6, &v7)
    __vq_sort2(&v2, &v4)
    __vq_sort2(&v3, &v5)
    __vq_sort2(&v1, &v4)
    __vq_sort2(&v3, &v6)
    __vq_sort2(&v1, &v2)
    __vq_sort2(&v3, &v4)
    __vq_sort2(&v5, &v6)
    // Columns 0 and 1, and 2 and 3, to two sorted halves.
    v4 = v4.shuffle(1, 0, 3, 2)
    v5 = v5.shuffle(1, 0, 3, 2)
    v6 = v6.shuffle(1, 0, 3, 2)
    v7 = v7.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v7)
    __vq_sort2(&v1, &v6)
    __vq_sort2(&v2, &v5)
    __vq_sort2(&v3, &v4)
    v2 = v2.shuffle(1, 0, 3, 2)
    v3 = v3.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v3)
    __vq_sort2(&v1, &v2)
    v6 = v6.shuffle(1, 0, 3, 2)
    v7 = v7.shuffle(1, 0, 3, 2)
    __vq_sort2(&v4, &v7)
    __vq_sort2(&v5, &v6)
    v1 = v1.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v1)
    v3 = v3.shuffle(1, 0, 3, 2)
    __vq_sort2(&v2, &v3)
    v5 = v5.shuffle(1, 0, 3, 2)
    __vq_sort2(&v4, &v5)
    v7 = v7.shuffle(1, 0, 3, 2)
    __vq_sort2(&v6, &v7)
    v0 = __vq_sort_in_row_pairs(v0)
    v1 = __vq_sort_in_row_pairs(v1)
    v2 = __vq_sort_in_row_pairs(v2)
    v3 = __vq_sort_in_row_pairs(v3)
    v4 = __vq_sort_in_row_pairs(v4)
    v5 = __vq_sort_in_row_pairs(v5)
    v6 = __vq_sort_in_row_pairs(v6)
    v7 = __vq_sort_in_row_pairs(v7)
    // The halves to one sequence, row by row.
    v4 = v4.shuffle(3, 2, 1, 0)
    v5 = v5.shuffle(3, 2, 1, 0)
    v6 = v6.shuffle(3, 2, 1, 0)
    v7 = v7.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v7)
    __vq_sort2(&v1, &v6)
    __vq_sort2(&v2, &v5)
    __vq_sort2(&v3, &v4)
    v2 = v2.shuffle(3, 2, 1, 0)
    v3 = v3.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v3)
    __vq_sort2(&v1, &v2)
    v6 = v6.shuffle(3, 2, 1, 0)
    v7 = v7.shuffle(3, 2, 1, 0)
    __vq_sort2(&v4, &v7)
    __vq_sort2(&v5, &v6)
    v1 = v1.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v1)
    v3 = v3.shuffle(3, 2, 1, 0)
    __vq_sort2(&v2, &v3)
    v5 = v5.shuffle(3, 2, 1, 0)
    __vq_sort2(&v4, &v5)
    v7 = v7.shuffle(3, 2, 1, 0)
    __vq_sort2(&v6, &v7)
    v0 = __vq_sort_in_row_reverse4(v0)
    v1 = __vq_sort_in_row_reverse4(v1)
    v2 = __vq_sort_in_row_reverse4(v2)
    v3 = __vq_sort_in_row_reverse4(v3)
    v4 = __vq_sort_in_row_reverse4(v4)
    v5 = __vq_sort_in_row_reverse4(v5)
    v6 = __vq_sort_in_row_reverse4(v6)
    v7 = __vq_sort_in_row_reverse4(v7)
    v0 = __vq_sort_in_row_pairs(v0)
    v1 = __vq_sort_in_row_pairs(v1)
    v2 = __vq_sort_in_row_pairs(v2)
    v3 = __vq_sort_in_row_pairs(v3)
    v4 = __vq_sort_in_row_pairs(v4)
    v5 = __vq_sort_in_row_pairs(v5)
    v6 = __vq_sort_in_row_pairs(v6)
    v7 = __vq_sort_in_row_pairs(v7)
    __vq_store(v0, p, 0usize)
    __vq_store(v1, p, 4usize)
    __vq_store(v2, p, 8usize)
    __vq_store(v3, p, 12usize)
    __vq_store(v4, p, 16usize)
    __vq_store(v5, p, 20usize)
    __vq_store(v6, p, 24usize)
    __vq_store(v7, p, 28usize)
}

// 12 rows: 48 keys.
unsafe fn __vq_sort_12_rows(p: *i64) {
    var v0 = __vq_load(p, 0usize)
    var v1 = __vq_load(p, 4usize)
    var v2 = __vq_load(p, 8usize)
    var v3 = __vq_load(p, 12usize)
    var v4 = __vq_load(p, 16usize)
    var v5 = __vq_load(p, 20usize)
    var v6 = __vq_load(p, 24usize)
    var v7 = __vq_load(p, 28usize)
    var v8 = __vq_load(p, 32usize)
    var v9 = __vq_load(p, 36usize)
    var v10 = __vq_load(p, 40usize)
    var v11 = __vq_load(p, 44usize)
    // Each column by itself.
    __vq_sort2(&v0, &v8)
    __vq_sort2(&v1, &v7)
    __vq_sort2(&v2, &v6)
    __vq_sort2(&v3, &v11)
    __vq_sort2(&v4, &v10)
    __vq_sort2(&v5, &v9)
    __vq_sort2(&v0, &v1)
    __vq_sort2(&v2, &v5)
    __vq_sort2(&v3, &v4)
    __vq_sort2(&v6, &v9)
    __vq_sort2(&v7, &v8)
    __vq_sort2(&v10, &v11)
    __vq_sort2(&v0, &v2)
    __vq_sort2(&v1, &v6)
    __vq_sort2(&v5, &v10)
    __vq_sort2(&v9, &v11)
    __vq_sort2(&v0, &v3)
    __vq_sort2(&v1, &v2)
    __vq_sort2(&v4, &v6)
    __vq_sort2(&v5, &v7)
    __vq_sort2(&v8, &v11)
    __vq_sort2(&v9, &v10)
    __vq_sort2(&v1, &v4)
    __vq_sort2(&v3, &v5)
    __vq_sort2(&v6, &v8)
    __vq_sort2(&v7, &v10)
    __vq_sort2(&v1, &v3)
    __vq_sort2(&v2, &v5)
    __vq_sort2(&v6, &v9)
    __vq_sort2(&v8, &v10)
    __vq_sort2(&v2, &v3)
    __vq_sort2(&v4, &v5)
    __vq_sort2(&v6, &v7)
    __vq_sort2(&v8, &v9)
    __vq_sort2(&v4, &v6)
    __vq_sort2(&v5, &v7)
    __vq_sort2(&v3, &v4)
    __vq_sort2(&v5, &v6)
    __vq_sort2(&v7, &v8)
    // Columns 0 and 1, and 2 and 3, to two sorted halves.
    v8 = v8.shuffle(1, 0, 3, 2)
    v9 = v9.shuffle(1, 0, 3, 2)
    v10 = v10.shuffle(1, 0, 3, 2)
    v11 = v11.shuffle(1, 0, 3, 2)
    __vq_sort2(&v4, &v11)
    __vq_sort2(&v5, &v10)
    __vq_sort2(&v6, &v9)
    __vq_sort2(&v7, &v8)
    v4 = v4.shuffle(1, 0, 3, 2)
    v5 = v5.shuffle(1, 0, 3, 2)
    v6 = v6.shuffle(1, 0, 3, 2)
    v7 = v7.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v7)
    __vq_sort2(&v1, &v6)
    __vq_sort2(&v2, &v5)
    __vq_sort2(&v3, &v4)
    v2 = v2.shuffle(1, 0, 3, 2)
    v3 = v3.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v3)
    __vq_sort2(&v1, &v2)
    v6 = v6.shuffle(1, 0, 3, 2)
    v7 = v7.shuffle(1, 0, 3, 2)
    __vq_sort2(&v4, &v7)
    __vq_sort2(&v5, &v6)
    v10 = v10.shuffle(1, 0, 3, 2)
    v11 = v11.shuffle(1, 0, 3, 2)
    __vq_sort2(&v8, &v11)
    __vq_sort2(&v9, &v10)
    v1 = v1.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v1)
    v3 = v3.shuffle(1, 0, 3, 2)
    __vq_sort2(&v2, &v3)
    v5 = v5.shuffle(1, 0, 3, 2)
    __vq_sort2(&v4, &v5)
    v7 = v7.shuffle(1, 0, 3, 2)
    __vq_sort2(&v6, &v7)
    v9 = v9.shuffle(1, 0, 3, 2)
    __vq_sort2(&v8, &v9)
    v11 = v11.shuffle(1, 0, 3, 2)
    __vq_sort2(&v10, &v11)
    v0 = __vq_sort_in_row_pairs(v0)
    v1 = __vq_sort_in_row_pairs(v1)
    v2 = __vq_sort_in_row_pairs(v2)
    v3 = __vq_sort_in_row_pairs(v3)
    v4 = __vq_sort_in_row_pairs(v4)
    v5 = __vq_sort_in_row_pairs(v5)
    v6 = __vq_sort_in_row_pairs(v6)
    v7 = __vq_sort_in_row_pairs(v7)
    v8 = __vq_sort_in_row_pairs(v8)
    v9 = __vq_sort_in_row_pairs(v9)
    v10 = __vq_sort_in_row_pairs(v10)
    v11 = __vq_sort_in_row_pairs(v11)
    // The halves to one sequence, row by row.
    v8 = v8.shuffle(3, 2, 1, 0)
    v9 = v9.shuffle(3, 2, 1, 0)
    v10 = v10.shuffle(3, 2, 1, 0)
    v11 = v11.shuffle(3, 2, 1, 0)
    __vq_sort2(&v4, &v11)
    __vq_sort2(&v5, &v10)
    __vq_sort2(&v6, &v9)
    __vq_sort2(&v7, &v8)
    v4 = v4.shuffle(3, 2, 1, 0)
    v5 = v5.shuffle(3, 2, 1, 0)
    v6 = v6.shuffle(3, 2, 1, 0)
    v7 = v7.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v7)
    __vq_sort2(&v1, &v6)
    __vq_sort2(&v2, &v5)
    __vq_sort2(&v3, &v4)
    v2 = v2.shuffle(3, 2, 1, 0)
    v3 = v3.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v3)
    __vq_sort2(&v1, &v2)
    v6 = v6.shuffle(3, 2, 1, 0)
    v7 = v7.shuffle(3, 2, 1, 0)
    __vq_sort2(&v4, &v7)
    __vq_sort2(&v5, &v6)
    v10 = v10.shuffle(3, 2, 1, 0)
    v11 = v11.shuffle(3, 2, 1, 0)
    __vq_sort2(&v8, &v11)
    __vq_sort2(&v9, &v10)
    v1 = v1.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v1)
    v3 = v3.shuffle(3, 2, 1, 0)
    __vq_sort2(&v2, &v3)
    v5 = v5.shuffle(3, 2, 1, 0)
    __vq_sort2(&v4, &v5)
    v7 = v7.shuffle(3, 2, 1, 0)
    __vq_sort2(&v6, &v7)
    v9 = v9.shuffle(3, 2, 1, 0)
    __vq_sort2(&v8, &v9)
    v11 = v11.shuffle(3, 2, 1, 0)
    __vq_sort2(&v10, &v11)
    v0 = __vq_sort_in_row_reverse4(v0)
    v1 = __vq_sort_in_row_reverse4(v1)
    v2 = __vq_sort_in_row_reverse4(v2)
    v3 = __vq_sort_in_row_reverse4(v3)
    v4 = __vq_sort_in_row_reverse4(v4)
    v5 = __vq_sort_in_row_reverse4(v5)
    v6 = __vq_sort_in_row_reverse4(v6)
    v7 = __vq_sort_in_row_reverse4(v7)
    v8 = __vq_sort_in_row_reverse4(v8)
    v9 = __vq_sort_in_row_reverse4(v9)
    v10 = __vq_sort_in_row_reverse4(v10)
    v11 = __vq_sort_in_row_reverse4(v11)
    v0 = __vq_sort_in_row_pairs(v0)
    v1 = __vq_sort_in_row_pairs(v1)
    v2 = __vq_sort_in_row_pairs(v2)
    v3 = __vq_sort_in_row_pairs(v3)
    v4 = __vq_sort_in_row_pairs(v4)
    v5 = __vq_sort_in_row_pairs(v5)
    v6 = __vq_sort_in_row_pairs(v6)
    v7 = __vq_sort_in_row_pairs(v7)
    v8 = __vq_sort_in_row_pairs(v8)
    v9 = __vq_sort_in_row_pairs(v9)
    v10 = __vq_sort_in_row_pairs(v10)
    v11 = __vq_sort_in_row_pairs(v11)
    __vq_store(v0, p, 0usize)
    __vq_store(v1, p, 4usize)
    __vq_store(v2, p, 8usize)
    __vq_store(v3, p, 12usize)
    __vq_store(v4, p, 16usize)
    __vq_store(v5, p, 20usize)
    __vq_store(v6, p, 24usize)
    __vq_store(v7, p, 28usize)
    __vq_store(v8, p, 32usize)
    __vq_store(v9, p, 36usize)
    __vq_store(v10, p, 40usize)
    __vq_store(v11, p, 44usize)
}

// 16 rows: 64 keys.
unsafe fn __vq_sort_16_rows(p: *i64) {
    var v0 = __vq_load(p, 0usize)
    var v1 = __vq_load(p, 4usize)
    var v2 = __vq_load(p, 8usize)
    var v3 = __vq_load(p, 12usize)
    var v4 = __vq_load(p, 16usize)
    var v5 = __vq_load(p, 20usize)
    var v6 = __vq_load(p, 24usize)
    var v7 = __vq_load(p, 28usize)
    var v8 = __vq_load(p, 32usize)
    var v9 = __vq_load(p, 36usize)
    var v10 = __vq_load(p, 40usize)
    var v11 = __vq_load(p, 44usize)
    var v12 = __vq_load(p, 48usize)
    var v13 = __vq_load(p, 52usize)
    var v14 = __vq_load(p, 56usize)
    var v15 = __vq_load(p, 60usize)
    // Each column by itself.
    __vq_sort2(&v0, &v13)
    __vq_sort2(&v1, &v12)
    __vq_sort2(&v2, &v15)
    __vq_sort2(&v3, &v14)
    __vq_sort2(&v4, &v8)
    __vq_sort2(&v5, &v6)
    __vq_sort2(&v7, &v11)
    __vq_sort2(&v9, &v10)
    __vq_sort2(&v0, &v5)
    __vq_sort2(&v1, &v7)
    __vq_sort2(&v2, &v9)
    __vq_sort2(&v3, &v4)
    __vq_sort2(&v6, &v13)
    __vq_sort2(&v8, &v14)
    __vq_sort2(&v10, &v15)
    __vq_sort2(&v11, &v12)
    __vq_sort2(&v0, &v1)
    __vq_sort2(&v2, &v3)
    __vq_sort2(&v4, &v5)
    __vq_sort2(&v6, &v8)
    __vq_sort2(&v7, &v9)
    __vq_sort2(&v10, &v11)
    __vq_sort2(&v12, &v13)
    __vq_sort2(&v14, &v15)
    __vq_sort2(&v0, &v2)
    __vq_sort2(&v1, &v3)
    __vq_sort2(&v4, &v10)
    __vq_sort2(&v5, &v11)
    __vq_sort2(&v6, &v7)
    __vq_sort2(&v8, &v9)
    __vq_sort2(&v12, &v14)
    __vq_sort2(&v13, &v15)
    __vq_sort2(&v1, &v2)
    __vq_sort2(&v3, &v12)
    __vq_sort2(&v4, &v6)
    __vq_sort2(&v5, &v7)
    __vq_sort2(&v8, &v10)
    __vq_sort2(&v9, &v11)
    __vq_sort2(&v13, &v14)
    __vq_sort2(&v1, &v4)
    __vq_sort2(&v2, &v6)
    __vq_sort2(&v5, &v8)
    __vq_sort2(&v7, &v10)
    __vq_sort2(&v9, &v13)
    __vq_sort2(&v11, &v14)
    __vq_sort2(&v2, &v4)
    __vq_sort2(&v3, &v6)
    __vq_sort2(&v9, &v12)
    __vq_sort2(&v11, &v13)
    __vq_sort2(&v3, &v5)
    __vq_sort2(&v6, &v8)
    __vq_sort2(&v7, &v9)
    __vq_sort2(&v10, &v12)
    __vq_sort2(&v3, &v4)
    __vq_sort2(&v5, &v6)
    __vq_sort2(&v7, &v8)
    __vq_sort2(&v9, &v10)
    __vq_sort2(&v11, &v12)
    __vq_sort2(&v6, &v7)
    __vq_sort2(&v8, &v9)
    // Columns 0 and 1, and 2 and 3, to two sorted halves.
    v8 = v8.shuffle(1, 0, 3, 2)
    v9 = v9.shuffle(1, 0, 3, 2)
    v10 = v10.shuffle(1, 0, 3, 2)
    v11 = v11.shuffle(1, 0, 3, 2)
    v12 = v12.shuffle(1, 0, 3, 2)
    v13 = v13.shuffle(1, 0, 3, 2)
    v14 = v14.shuffle(1, 0, 3, 2)
    v15 = v15.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v15)
    __vq_sort2(&v1, &v14)
    __vq_sort2(&v2, &v13)
    __vq_sort2(&v3, &v12)
    __vq_sort2(&v4, &v11)
    __vq_sort2(&v5, &v10)
    __vq_sort2(&v6, &v9)
    __vq_sort2(&v7, &v8)
    v4 = v4.shuffle(1, 0, 3, 2)
    v5 = v5.shuffle(1, 0, 3, 2)
    v6 = v6.shuffle(1, 0, 3, 2)
    v7 = v7.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v7)
    __vq_sort2(&v1, &v6)
    __vq_sort2(&v2, &v5)
    __vq_sort2(&v3, &v4)
    v12 = v12.shuffle(1, 0, 3, 2)
    v13 = v13.shuffle(1, 0, 3, 2)
    v14 = v14.shuffle(1, 0, 3, 2)
    v15 = v15.shuffle(1, 0, 3, 2)
    __vq_sort2(&v8, &v15)
    __vq_sort2(&v9, &v14)
    __vq_sort2(&v10, &v13)
    __vq_sort2(&v11, &v12)
    v2 = v2.shuffle(1, 0, 3, 2)
    v3 = v3.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v3)
    __vq_sort2(&v1, &v2)
    v6 = v6.shuffle(1, 0, 3, 2)
    v7 = v7.shuffle(1, 0, 3, 2)
    __vq_sort2(&v4, &v7)
    __vq_sort2(&v5, &v6)
    v10 = v10.shuffle(1, 0, 3, 2)
    v11 = v11.shuffle(1, 0, 3, 2)
    __vq_sort2(&v8, &v11)
    __vq_sort2(&v9, &v10)
    v14 = v14.shuffle(1, 0, 3, 2)
    v15 = v15.shuffle(1, 0, 3, 2)
    __vq_sort2(&v12, &v15)
    __vq_sort2(&v13, &v14)
    v1 = v1.shuffle(1, 0, 3, 2)
    __vq_sort2(&v0, &v1)
    v3 = v3.shuffle(1, 0, 3, 2)
    __vq_sort2(&v2, &v3)
    v5 = v5.shuffle(1, 0, 3, 2)
    __vq_sort2(&v4, &v5)
    v7 = v7.shuffle(1, 0, 3, 2)
    __vq_sort2(&v6, &v7)
    v9 = v9.shuffle(1, 0, 3, 2)
    __vq_sort2(&v8, &v9)
    v11 = v11.shuffle(1, 0, 3, 2)
    __vq_sort2(&v10, &v11)
    v13 = v13.shuffle(1, 0, 3, 2)
    __vq_sort2(&v12, &v13)
    v15 = v15.shuffle(1, 0, 3, 2)
    __vq_sort2(&v14, &v15)
    v0 = __vq_sort_in_row_pairs(v0)
    v1 = __vq_sort_in_row_pairs(v1)
    v2 = __vq_sort_in_row_pairs(v2)
    v3 = __vq_sort_in_row_pairs(v3)
    v4 = __vq_sort_in_row_pairs(v4)
    v5 = __vq_sort_in_row_pairs(v5)
    v6 = __vq_sort_in_row_pairs(v6)
    v7 = __vq_sort_in_row_pairs(v7)
    v8 = __vq_sort_in_row_pairs(v8)
    v9 = __vq_sort_in_row_pairs(v9)
    v10 = __vq_sort_in_row_pairs(v10)
    v11 = __vq_sort_in_row_pairs(v11)
    v12 = __vq_sort_in_row_pairs(v12)
    v13 = __vq_sort_in_row_pairs(v13)
    v14 = __vq_sort_in_row_pairs(v14)
    v15 = __vq_sort_in_row_pairs(v15)
    // The halves to one sequence, row by row.
    v8 = v8.shuffle(3, 2, 1, 0)
    v9 = v9.shuffle(3, 2, 1, 0)
    v10 = v10.shuffle(3, 2, 1, 0)
    v11 = v11.shuffle(3, 2, 1, 0)
    v12 = v12.shuffle(3, 2, 1, 0)
    v13 = v13.shuffle(3, 2, 1, 0)
    v14 = v14.shuffle(3, 2, 1, 0)
    v15 = v15.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v15)
    __vq_sort2(&v1, &v14)
    __vq_sort2(&v2, &v13)
    __vq_sort2(&v3, &v12)
    __vq_sort2(&v4, &v11)
    __vq_sort2(&v5, &v10)
    __vq_sort2(&v6, &v9)
    __vq_sort2(&v7, &v8)
    v4 = v4.shuffle(3, 2, 1, 0)
    v5 = v5.shuffle(3, 2, 1, 0)
    v6 = v6.shuffle(3, 2, 1, 0)
    v7 = v7.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v7)
    __vq_sort2(&v1, &v6)
    __vq_sort2(&v2, &v5)
    __vq_sort2(&v3, &v4)
    v12 = v12.shuffle(3, 2, 1, 0)
    v13 = v13.shuffle(3, 2, 1, 0)
    v14 = v14.shuffle(3, 2, 1, 0)
    v15 = v15.shuffle(3, 2, 1, 0)
    __vq_sort2(&v8, &v15)
    __vq_sort2(&v9, &v14)
    __vq_sort2(&v10, &v13)
    __vq_sort2(&v11, &v12)
    v2 = v2.shuffle(3, 2, 1, 0)
    v3 = v3.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v3)
    __vq_sort2(&v1, &v2)
    v6 = v6.shuffle(3, 2, 1, 0)
    v7 = v7.shuffle(3, 2, 1, 0)
    __vq_sort2(&v4, &v7)
    __vq_sort2(&v5, &v6)
    v10 = v10.shuffle(3, 2, 1, 0)
    v11 = v11.shuffle(3, 2, 1, 0)
    __vq_sort2(&v8, &v11)
    __vq_sort2(&v9, &v10)
    v14 = v14.shuffle(3, 2, 1, 0)
    v15 = v15.shuffle(3, 2, 1, 0)
    __vq_sort2(&v12, &v15)
    __vq_sort2(&v13, &v14)
    v1 = v1.shuffle(3, 2, 1, 0)
    __vq_sort2(&v0, &v1)
    v3 = v3.shuffle(3, 2, 1, 0)
    __vq_sort2(&v2, &v3)
    v5 = v5.shuffle(3, 2, 1, 0)
    __vq_sort2(&v4, &v5)
    v7 = v7.shuffle(3, 2, 1, 0)
    __vq_sort2(&v6, &v7)
    v9 = v9.shuffle(3, 2, 1, 0)
    __vq_sort2(&v8, &v9)
    v11 = v11.shuffle(3, 2, 1, 0)
    __vq_sort2(&v10, &v11)
    v13 = v13.shuffle(3, 2, 1, 0)
    __vq_sort2(&v12, &v13)
    v15 = v15.shuffle(3, 2, 1, 0)
    __vq_sort2(&v14, &v15)
    v0 = __vq_sort_in_row_reverse4(v0)
    v1 = __vq_sort_in_row_reverse4(v1)
    v2 = __vq_sort_in_row_reverse4(v2)
    v3 = __vq_sort_in_row_reverse4(v3)
    v4 = __vq_sort_in_row_reverse4(v4)
    v5 = __vq_sort_in_row_reverse4(v5)
    v6 = __vq_sort_in_row_reverse4(v6)
    v7 = __vq_sort_in_row_reverse4(v7)
    v8 = __vq_sort_in_row_reverse4(v8)
    v9 = __vq_sort_in_row_reverse4(v9)
    v10 = __vq_sort_in_row_reverse4(v10)
    v11 = __vq_sort_in_row_reverse4(v11)
    v12 = __vq_sort_in_row_reverse4(v12)
    v13 = __vq_sort_in_row_reverse4(v13)
    v14 = __vq_sort_in_row_reverse4(v14)
    v15 = __vq_sort_in_row_reverse4(v15)
    v0 = __vq_sort_in_row_pairs(v0)
    v1 = __vq_sort_in_row_pairs(v1)
    v2 = __vq_sort_in_row_pairs(v2)
    v3 = __vq_sort_in_row_pairs(v3)
    v4 = __vq_sort_in_row_pairs(v4)
    v5 = __vq_sort_in_row_pairs(v5)
    v6 = __vq_sort_in_row_pairs(v6)
    v7 = __vq_sort_in_row_pairs(v7)
    v8 = __vq_sort_in_row_pairs(v8)
    v9 = __vq_sort_in_row_pairs(v9)
    v10 = __vq_sort_in_row_pairs(v10)
    v11 = __vq_sort_in_row_pairs(v11)
    v12 = __vq_sort_in_row_pairs(v12)
    v13 = __vq_sort_in_row_pairs(v13)
    v14 = __vq_sort_in_row_pairs(v14)
    v15 = __vq_sort_in_row_pairs(v15)
    __vq_store(v0, p, 0usize)
    __vq_store(v1, p, 4usize)
    __vq_store(v2, p, 8usize)
    __vq_store(v3, p, 12usize)
    __vq_store(v4, p, 16usize)
    __vq_store(v5, p, 20usize)
    __vq_store(v6, p, 24usize)
    __vq_store(v7, p, 28usize)
    __vq_store(v8, p, 32usize)
    __vq_store(v9, p, 36usize)
    __vq_store(v10, p, 40usize)
    __vq_store(v11, p, 44usize)
    __vq_store(v12, p, 48usize)
    __vq_store(v13, p, 52usize)
    __vq_store(v14, p, 56usize)
    __vq_store(v15, p, 60usize)
}

// The kinds of keys.
comptime let __VQ_KEY_I64: usize = 0
comptime let __VQ_KEY_U64: usize = 1
/// `f64` in the order of `total_cmp`.
comptime let __VQ_KEY_F64: usize = 2

// The bits of a key as an `i64` in the same order. Each of these is its own inverse.
fn __vq_map[comptime KEY: usize](v: Simd[i64, __VQ_LANES]) -> Simd[i64, __VQ_LANES] {
    if KEY == __VQ_KEY_U64 {
        v ^ Simd[i64, __VQ_LANES].splat((-9223372036854775807i64) - 1i64)
    } else if KEY == __VQ_KEY_F64 {
        // A negative number with more in the other bits is smaller.
        let others = Simd[i64, __VQ_LANES].splat(9223372036854775807i64)
        let zero = Simd[i64, __VQ_LANES].splat(0i64)
        v ^ (v < zero).select(others, zero)
    } else {
        v
    }
}

fn __vq_map_one[comptime KEY: usize](x: i64) -> i64 {
    if KEY == __VQ_KEY_U64 {
        x ^ ((-9223372036854775807i64) - 1i64)
    } else if KEY == __VQ_KEY_F64 {
        if x < 0i64 { x ^ 9223372036854775807i64 } else { x }
    } else {
        x
    }
}

fn __vq_map_all[comptime KEY: usize](p: *i64, len: usize) {
    if KEY == __VQ_KEY_I64 {
        return
    }
    unsafe {
        var i = 0usize
        while i + __VQ_LANES <= len {
            __vq_store(__vq_map[KEY](__vq_load(p, i)), p, i)
            i += __VQ_LANES
        }
        while i < len {
            __ptr_write[i64](p, i, __vq_map_one[KEY](__ptr_read[i64](p, i)))
            i += 1usize
        }
    }
}

// Sorts the first `len` keys of a buffer that is filled up with the largest key to full rows.
@noinline unsafe fn __vq_sort_rows(buf: *i64, len: usize) {
    if len <= 4usize * __VQ_LANES {
        __vq_sort_4_rows(buf)
    } else if len <= 8usize * __VQ_LANES {
        __vq_sort_8_rows(buf)
    } else if len <= 12usize * __VQ_LANES {
        __vq_sort_12_rows(buf)
    } else {
        __vq_sort_16_rows(buf)
    }
}

// Whether `len > __VQ_LANES` keys are sorted, without a branch for each.
unsafe fn __vq_is_sorted[comptime KEY: usize](p: *i64, len: usize) -> bool {
    let last = len - __VQ_LANES
    var falls = __vq_map[KEY](__vq_load(p, last)) < __vq_map[KEY](__vq_load(p, last - 1usize))
    var i = 0usize
    while i < last {
        falls = falls | (__vq_map[KEY](__vq_load(p, i + 1usize)) < __vq_map[KEY](__vq_load(p, i)))
        i += __VQ_LANES
    }
    !falls.any()
}

// Sorts `len <= N` keys in a copy of `N`, a full number of rows.
unsafe fn __vq_sort_copy[comptime KEY: usize, comptime N: usize](p: *i64, len: usize) {
    var mem: Array[i64, N] = Array.filled(9223372036854775807i64)
    let buf = ptr_of(&mem).cast[i64]()
    let last = len - __VQ_LANES
    var i = 0usize
    while i < last {
        __vq_store(__vq_map[KEY](__vq_load(p, i)), buf, i)
        i += __VQ_LANES
    }
    __vq_store(__vq_map[KEY](__vq_load(p, last)), buf, last)
    __vq_sort_rows(buf, len)
    i = 0usize
    while i < last {
        __vq_store(__vq_map[KEY](__vq_load(buf, i)), p, i)
        i += __VQ_LANES
    }
    __vq_store(__vq_map[KEY](__vq_load(buf, last)), p, last)
}

// Sorts up to `__VQ_BASE` keys.
@noinline fn __vq_sort_short[comptime KEY: usize](p: *i64, len: usize) {
    if len <= __VQ_INSERTION {
        if len >= 2usize {
            __ipn_insertion_sort_shift_left[i64](p.addr(), 0usize, len, 1usize, fn(a: i64, b: i64) => __vq_map_one[KEY](a) < __vq_map_one[KEY](b))
        }
        return
    }
    unsafe {
        if __vq_is_sorted[KEY](p, len) {
            return
        }
        if len <= __VQ_TURN {
            __vq_sort_copy[KEY, __VQ_TURN](p, len)
        } else {
            __vq_sort_copy[KEY, __VQ_BASE](p, len)
        }
    }
}

// Stores the keys of `v` below the pivot at `write`, and the others so that they end at
// `write + room`. Both stores may write a whole vector. Returns the number of keys below.
unsafe fn __vq_partition_vector(v: Simd[i64, __VQ_LANES], pivot: Simd[i64, __VQ_LANES], p: *i64, write: usize, room: usize) -> usize {
    var halves = v
    let below = (v < pivot).to_bitmask()
    let both = __simd_permute_u32x8(__simd_load_u32x8(ptr_of(&halves).addr()), __VQ_PARTITION_TABLE[(below & 15u64).to_usize()])
    let at = p.addr() + write * 8usize
    __simd_store_u32x8(at, both)
    __simd_store_u32x8(at + (room - __VQ_LANES) * 8usize, both)
    __popcnt_u32(below.wrapping_to_u32()).to_usize()
}

// Keys below the pivot to the front; returns their number. `len >= 2 * __VQ_TURN`.
@noinline fn __vq_partition(p: *i64, len: usize, pivot: i64) -> usize {
    unsafe {
        let piv = Simd[i64, __VQ_LANES].splat(pivot)
        // The first and the last turn are kept here, so there is always room at both ends.
        var kept: Array[Simd[i64, __VQ_LANES], __VQ_KEPT] = Array.filled(piv)
        for v in 0usize..__VQ_UNROLL {
            kept[v] = __vq_load(p, v * __VQ_LANES)
            kept[v + __VQ_UNROLL] = __vq_load(p, len - __VQ_TURN + v * __VQ_LANES)
        }
        var read_l = __VQ_TURN
        var read_r = len - __VQ_TURN
        var write = 0usize
        // Free or unread places from `write` on.
        var room = len
        while read_r - read_l >= __VQ_TURN {
            var from = read_l
            if read_l - write <= __VQ_TURN {
                read_l += __VQ_TURN
            } else {
                read_r -= __VQ_TURN
                from = read_r
            }
            let v0 = __vq_load(p, from)
            let v1 = __vq_load(p, from + __VQ_LANES)
            let v2 = __vq_load(p, from + 2usize * __VQ_LANES)
            let v3 = __vq_load(p, from + 3usize * __VQ_LANES)
            write += __vq_partition_vector(v0, piv, p, write, room)
            write += __vq_partition_vector(v1, piv, p, write, room - __VQ_LANES)
            write += __vq_partition_vector(v2, piv, p, write, room - 2usize * __VQ_LANES)
            write += __vq_partition_vector(v3, piv, p, write, room - 3usize * __VQ_LANES)
            room -= __VQ_TURN
        }
        // Less than one turn is unread. The loads may go into the free places behind it.
        var mem: Array[i64, __VQ_TURN] = Array.filled(0i64)
        let rest = ptr_of(&mem).cast[i64]()
        let count = read_r - read_l
        for v in 0usize..__VQ_UNROLL {
            __vq_store(__vq_load(p, read_l + v * __VQ_LANES), rest, v * __VQ_LANES)
        }
        var i = 0usize
        while i + __VQ_LANES <= count {
            write += __vq_partition_vector(__vq_load(rest, i), piv, p, write, room)
            room -= __VQ_LANES
            i += __VQ_LANES
        }
        while i < count {
            let x = __ptr_read[i64](rest, i)
            __ptr_write[i64](p, write, x)
            __ptr_write[i64](p, write + room - 1usize, x)
            write += if x < pivot { 1usize } else { 0usize }
            room -= 1usize
            i += 1usize
        }
        for v in 0usize..__VQ_KEPT {
            write += __vq_partition_vector(kept[v], piv, p, write, room)
            room -= __VQ_LANES
        }
        write
    }
}

// `least`: no key is smaller. It is the pivot of an earlier partition, or the smallest `i64`.
@noinline fn __vq_quicksort(p_in: *i64, len_in: usize, limit_in: usize, least_in: i64) {
    var p = p_in
    var len = len_in
    var limit = limit_in
    var least = least_in
    while len > __VQ_BASE {
        if limit == 0usize {
            __ipn_heapsort[i64](p.addr(), 0usize, len, fn(a: i64, b: i64) => a < b)
            return
        }
        limit -= 1usize
        let pivot = __ptr_read[i64](p, __ipn_choose_pivot[i64](p.addr(), 0usize, len, fn(a: i64, b: i64) => a < b))
        if pivot == least {
            // Nothing is below the pivot: split off the keys equal to it, which are then done.
            if pivot == 9223372036854775807i64 {
                return
            }
            let same = __vq_partition(p, len, pivot + 1i64)
            p = __ptr_offset[i64](p, same)
            len -= same
            least = pivot + 1i64
        } else {
            let below = __vq_partition(p, len, pivot)
            __vq_quicksort(p, below, limit, least)
            p = __ptr_offset[i64](p, below)
            len -= below
            least = pivot
        }
    }
    __vq_sort_short[__VQ_KEY_I64](p, len)
}

// Whether two passes of radix sort are faster: for many keys that differ in their low 22 bits only,
// and are not mostly equal to others. Measured on random keys
// below 2^20: 1.3x faster at 3M keys, 1.5x at 10M and 1.6x at 30M; it needs memory for a copy.
fn __vq_radix_wins(p: *i64, len: usize) -> bool {
    if len < 3000000usize {
        return false
    }
    // 64 keys from everywhere show many equal ones, at little cost.
    var sample: Array[i64, 64] = Array.filled(0i64)
    let first = __ptr_read[i64](p, 0usize)
    for i in 0usize..64usize {
        sample[i] = __ptr_read[i64](p, len / 64usize * i)
        if ((sample[i] ^ first) >> 22) != 0i64 {
            return false
        }
    }
    __vq_sort_short[__VQ_KEY_I64](ptr_of(&sample).cast[i64](), 64usize)
    var equal = 0usize
    for i in 1usize..64usize {
        if sample[i] == sample[i - 1usize] {
            equal += 1usize
        }
    }
    if equal > 8usize {
        return false
    }
    for i in 0usize..len {
        if ((__ptr_read[i64](p, i) ^ first) >> 22) != 0i64 {
            return false
        }
    }
    true
}

// Sorts 64-bit keys of the kind `KEY`. Needs AVX2. Returns false, with nothing done, if `may_merge`
// and a merge sort is faster.
fn __vq_sort[comptime KEY: usize](ptr: usize, len: usize, may_merge: bool) -> bool {
    let p = Ptr[i64].from_addr(ptr)
    if len <= __VQ_BASE {
        __vq_sort_short[KEY](p, len)
        return true
    }
    if may_merge {
        let runs = __vq_few_runs[KEY](p, len)
        if runs != 0usize {
            return runs == 2usize
        }
    }
    if __vq_one_run[KEY](p, len) {
        return true
    }
    if KEY != __VQ_KEY_F64 && __vq_radix_wins(p, len) {
        __radix_sort_low22(ptr, len)
        return true
    }
    __vq_map_all[KEY](p, len)
    __vq_quicksort(p, len, 2usize * __floor_log2(len), (-9223372036854775807i64) - 1i64)
    __vq_map_all[KEY](p, len)
    true
}

fn __vq_falls[comptime KEY: usize](p: *i64, i: usize) -> bool {
    __vq_map_one[KEY](__ptr_read[i64](p, i)) < __vq_map_one[KEY](__ptr_read[i64](p, i - 1usize))
}

// Whether the keys were sorted, or falling and are now reversed. `len >= 2`.
fn __vq_one_run[comptime KEY: usize](p: *i64, len: usize) -> bool {
    var i = 2usize
    if __vq_falls[KEY](p, 1usize) {
        while i < len && __vq_falls[KEY](p, i) {
            i += 1usize
        }
        if i == len {
            __sort_reverse[i64](p.addr(), 0usize, len)
        }
    } else {
        while i < len && !__vq_falls[KEY](p, i) {
            i += 1usize
        }
    }
    i == len
}

// Whether the keys are a few sorted runs, as after `push` or `extend` on a sorted list, but for a
// short end: then a merge sort is up to 7 times faster than a quicksort. Random keys stop this
// after a few.
// Returns 0 if not, 1 if so, and 2 if the keys are sorted.
fn __vq_few_runs[comptime KEY: usize](p: *i64, len: usize) -> usize {
    if len < 200usize {
        return 0usize
    }
    let most = if len < 20000usize { 2usize } else if len < 1000000usize { 4usize } else { 8usize }
    var falls = 0usize
    var i = 1usize
    while i < len {
        if __vq_falls[KEY](p, i) {
            falls += 1usize
            if falls == most {
                return if i >= len / 8usize * 7usize { 1usize } else { 0usize }
            }
        }
        i += 1usize
    }
    if falls == 0usize { 2usize } else { 1usize }
}

// Internal entrypoint used by tests: `len` keys from `from` on, with heapsort after `limit`
// partitions in a row.
pub fn __vq_sort_part_i64(inout s: SliceMut[i64], from: usize, len: usize, limit: usize) {
    assert(from <= s.len() && len <= s.len() - from)
    if __simd_has_avx2() {
        let p = __ptr_offset[i64](Ptr[i64].from_addr(__slice_mut_ptr[i64](s)), from)
        __vq_quicksort(p, len, limit, (-9223372036854775807i64) - 1i64)
    } else {
        __ipnsort_by[i64](__slice_mut_ptr[i64](s) + from * 8usize, len, fn(a: i64, b: i64) => a < b)
    }
}
