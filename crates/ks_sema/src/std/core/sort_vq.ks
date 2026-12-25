// Vectorized quicksort for numbers of 32 and 64 bits, after vqsort of Google Highway
// (hwy/contrib/sort/vqsort-inl.h, Copyright Google LLC, Apache-2.0 / BSD-3-Clause; Blacher,
// Giesen, Kuehne and Wassenberg, "Vectorized and performance-portable Quicksort", 2022).
// - Partition: one shuffle puts the keys below the pivot at the low end of a vector and the others
//   at the high end, and that vector is stored at both write ends.
// - Small sort: a sorting network over the columns of rows of vectors, and then merges of columns.
// Not from vqsort: the choice of the pivot and the heapsort fallback, which are those of ipnsort.
// All keys are sorted as the signed integers `E`, `i64` or `i32`, in vectors of `N` lanes. The bits
// of the other numbers are mapped at the start and back at the end (`__vq_map`).
// Only `__vq_partition_vector` and `__vq_sort2` depend on the CPU; the merges are written for 4 and
// 8 lanes.

/// Lanes of a vector: 4 for AVX2, 8 for AVX-512.
comptime let __VQ_LANES_64: usize = 4
comptime let __VQ_LANES_32: usize = 2 * __VQ_LANES_64
/// Vectors read in one turn of the partition.
comptime let __VQ_UNROLL: usize = 4
/// The largest network has 16 rows of vectors.
comptime let __VQ_ROWS: usize = 16

// Up to this many keys, insertion sort was as fast as a network of 4 rows, or faster.
fn __vq_insertion[E]() -> usize {
    if __mem_size_of[E]() == 8usize { 7usize } else { 5usize }
}

// For 4 lanes, row `m`: the lanes whose bit is set in `m`, then the others, both in order, as halves of 32 bits.
comptime let __VQ_PARTITION_64: Array[Array[u32, 8], 16] = [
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

// For 8 lanes, the same with 4 bits for each lane: 1 KB in place of 8.
comptime let __VQ_PARTITION_32: Array[u32, 256] = [
    0x76543210u32, 0x76543210u32, 0x76543201u32, 0x76543210u32, 0x76543102u32, 0x76543120u32, 0x76543021u32, 0x76543210u32,
    0x76542103u32, 0x76542130u32, 0x76542031u32, 0x76542310u32, 0x76541032u32, 0x76541320u32, 0x76540321u32, 0x76543210u32,
    0x76532104u32, 0x76532140u32, 0x76532041u32, 0x76532410u32, 0x76531042u32, 0x76531420u32, 0x76530421u32, 0x76534210u32,
    0x76521043u32, 0x76521430u32, 0x76520431u32, 0x76524310u32, 0x76510432u32, 0x76514320u32, 0x76504321u32, 0x76543210u32,
    0x76432105u32, 0x76432150u32, 0x76432051u32, 0x76432510u32, 0x76431052u32, 0x76431520u32, 0x76430521u32, 0x76435210u32,
    0x76421053u32, 0x76421530u32, 0x76420531u32, 0x76425310u32, 0x76410532u32, 0x76415320u32, 0x76405321u32, 0x76453210u32,
    0x76321054u32, 0x76321540u32, 0x76320541u32, 0x76325410u32, 0x76310542u32, 0x76315420u32, 0x76305421u32, 0x76354210u32,
    0x76210543u32, 0x76215430u32, 0x76205431u32, 0x76254310u32, 0x76105432u32, 0x76154320u32, 0x76054321u32, 0x76543210u32,
    0x75432106u32, 0x75432160u32, 0x75432061u32, 0x75432610u32, 0x75431062u32, 0x75431620u32, 0x75430621u32, 0x75436210u32,
    0x75421063u32, 0x75421630u32, 0x75420631u32, 0x75426310u32, 0x75410632u32, 0x75416320u32, 0x75406321u32, 0x75463210u32,
    0x75321064u32, 0x75321640u32, 0x75320641u32, 0x75326410u32, 0x75310642u32, 0x75316420u32, 0x75306421u32, 0x75364210u32,
    0x75210643u32, 0x75216430u32, 0x75206431u32, 0x75264310u32, 0x75106432u32, 0x75164320u32, 0x75064321u32, 0x75643210u32,
    0x74321065u32, 0x74321650u32, 0x74320651u32, 0x74326510u32, 0x74310652u32, 0x74316520u32, 0x74306521u32, 0x74365210u32,
    0x74210653u32, 0x74216530u32, 0x74206531u32, 0x74265310u32, 0x74106532u32, 0x74165320u32, 0x74065321u32, 0x74653210u32,
    0x73210654u32, 0x73216540u32, 0x73206541u32, 0x73265410u32, 0x73106542u32, 0x73165420u32, 0x73065421u32, 0x73654210u32,
    0x72106543u32, 0x72165430u32, 0x72065431u32, 0x72654310u32, 0x71065432u32, 0x71654320u32, 0x70654321u32, 0x76543210u32,
    0x65432107u32, 0x65432170u32, 0x65432071u32, 0x65432710u32, 0x65431072u32, 0x65431720u32, 0x65430721u32, 0x65437210u32,
    0x65421073u32, 0x65421730u32, 0x65420731u32, 0x65427310u32, 0x65410732u32, 0x65417320u32, 0x65407321u32, 0x65473210u32,
    0x65321074u32, 0x65321740u32, 0x65320741u32, 0x65327410u32, 0x65310742u32, 0x65317420u32, 0x65307421u32, 0x65374210u32,
    0x65210743u32, 0x65217430u32, 0x65207431u32, 0x65274310u32, 0x65107432u32, 0x65174320u32, 0x65074321u32, 0x65743210u32,
    0x64321075u32, 0x64321750u32, 0x64320751u32, 0x64327510u32, 0x64310752u32, 0x64317520u32, 0x64307521u32, 0x64375210u32,
    0x64210753u32, 0x64217530u32, 0x64207531u32, 0x64275310u32, 0x64107532u32, 0x64175320u32, 0x64075321u32, 0x64753210u32,
    0x63210754u32, 0x63217540u32, 0x63207541u32, 0x63275410u32, 0x63107542u32, 0x63175420u32, 0x63075421u32, 0x63754210u32,
    0x62107543u32, 0x62175430u32, 0x62075431u32, 0x62754310u32, 0x61075432u32, 0x61754320u32, 0x60754321u32, 0x67543210u32,
    0x54321076u32, 0x54321760u32, 0x54320761u32, 0x54327610u32, 0x54310762u32, 0x54317620u32, 0x54307621u32, 0x54376210u32,
    0x54210763u32, 0x54217630u32, 0x54207631u32, 0x54276310u32, 0x54107632u32, 0x54176320u32, 0x54076321u32, 0x54763210u32,
    0x53210764u32, 0x53217640u32, 0x53207641u32, 0x53276410u32, 0x53107642u32, 0x53176420u32, 0x53076421u32, 0x53764210u32,
    0x52107643u32, 0x52176430u32, 0x52076431u32, 0x52764310u32, 0x51076432u32, 0x51764320u32, 0x50764321u32, 0x57643210u32,
    0x43210765u32, 0x43217650u32, 0x43207651u32, 0x43276510u32, 0x43107652u32, 0x43176520u32, 0x43076521u32, 0x43765210u32,
    0x42107653u32, 0x42176530u32, 0x42076531u32, 0x42765310u32, 0x41076532u32, 0x41765320u32, 0x40765321u32, 0x47653210u32,
    0x32107654u32, 0x32176540u32, 0x32076541u32, 0x32765410u32, 0x31076542u32, 0x31765420u32, 0x30765421u32, 0x37654210u32,
    0x21076543u32, 0x21765430u32, 0x20765431u32, 0x27654310u32, 0x10765432u32, 0x17654320u32, 0x07654321u32, 0x76543210u32,
]

unsafe fn __vq_load[E: SimdElem, comptime N: usize](p: *E, at: usize) -> Simd[E, N] {
    Simd[E, N].load_unchecked(__slice_from_raw[E](p, at + N), at)
}

unsafe fn __vq_store[E: SimdElem, comptime N: usize](v: Simd[E, N], p: *E, at: usize) {
    var to = __slice_mut_from_raw[E](p, at + N)
    v.store_unchecked(&to, at)
}

// `x` as an `E`: the low bits.
fn __vq_key[E](x: i64) -> E {
    var bits = x
    __ptr_read[E](ptr_of(&bits).cast[E](), 0usize)
}

fn __vq_most[E]() -> E {
    __vq_key[E](if __mem_size_of[E]() == 8usize { 9223372036854775807i64 } else { 2147483647i64 })
}

fn __vq_least[E]() -> E {
    __vq_key[E](if __mem_size_of[E]() == 8usize { (-9223372036854775807i64) - 1i64 } else { 2147483648i64 })
}

// The next larger key. `x` is not the largest.
fn __vq_after[E: SimdElem](x: E) -> E {
    (Simd[E, 4].splat(x) + Simd[E, 4].splat(__vq_key[E](1i64))).get(0)
}

// The smaller keys to `a`. AVX2 has no minimum for 64 bits, and two `select`s on one comparison
// take 6 operations where this takes 4 (the whole sort was 7% to 12% slower).
fn __vq_sort2[E: SimdElem, comptime N: usize](inout a: Simd[E, N], inout b: Simd[E, N]) {
    if __mem_size_of[E]() == 8usize {
        let swap = b < a
        let change = swap.select(a ^ b, Simd[E, N].splat(__vq_key[E](0i64)))
        a = a ^ change
        b = b ^ change
    } else {
        let lo = a.min(b)
        b = a.max(b)
        a = lo
    }
}

// Reverses each block of `W` lanes.
fn __vq_reverse[E: SimdElem, comptime N: usize, comptime W: usize](v: Simd[E, N]) -> Simd[E, N] {
    if N == 4usize {
        if W == 2usize { v.shuffle(1, 0, 3, 2) } else { v.shuffle(3, 2, 1, 0) }
    } else if W == 2usize {
        v.shuffle(1, 0, 3, 2, 5, 4, 7, 6)
    } else if W == 4usize {
        v.shuffle(3, 2, 1, 0, 7, 6, 5, 4)
    } else {
        v.shuffle(7, 6, 5, 4, 3, 2, 1, 0)
    }
}

// Sorts each lane of the first half of a block of `W` lanes with one of the second half: with
// `REVERSED` the first with the last and so on, else the first (of 4) with the third.
fn __vq_sort_in_row[E: SimdElem, comptime N: usize, comptime W: usize, comptime REVERSED: bool](v: Simd[E, N]) -> Simd[E, N] {
    var lo = v
    var hi = if REVERSED { __vq_reverse[E, N, W](v) } else { v.shuffle(2, 3, 0, 1, 6, 7, 4, 5) }
    __vq_sort2[E, N](&lo, &hi)
    let lane = if N == 4usize { Simd[E, N].from(0, 1, 2, 3) } else { Simd[E, N].from(0, 1, 2, 3, 4, 5, 6, 7) }
    let zero = Simd[E, N].splat(__vq_key[E](0i64))
    ((lane & Simd[E, N].splat(__vq_key[E]((W / 2usize).wrapping_to_i64()))) == zero).select(lo, hi)
}

// The networks for columns are the smallest known ones (5, 19, 39 and 60 exchanges; list of Bert
// Dobbelaere). Merges reverse the second half of the rows, and exchange row `i` with the `i`th from
// the end, in ever smaller blocks. This code is generated; all inputs of 0 and 1 were tried.

// 4 rows.
unsafe fn __vq_sort_4_rows[E: SimdElem + Ord, comptime N: usize](p: *E) {
    var v0 = __vq_load[E, N](p, 0usize)
    var v1 = __vq_load[E, N](p, 1usize * N)
    var v2 = __vq_load[E, N](p, 2usize * N)
    var v3 = __vq_load[E, N](p, 3usize * N)
    // Each column by itself.
    __vq_sort2[E, N](&v0, &v2)
    __vq_sort2[E, N](&v1, &v3)
    __vq_sort2[E, N](&v0, &v1)
    __vq_sort2[E, N](&v2, &v3)
    __vq_sort2[E, N](&v1, &v2)
    // Pairs of columns to sorted sequences of two columns, row by row.
    v2 = __vq_reverse[E, N, 2](v2)
    v3 = __vq_reverse[E, N, 2](v3)
    __vq_sort2[E, N](&v0, &v3)
    __vq_sort2[E, N](&v1, &v2)
    v1 = __vq_reverse[E, N, 2](v1)
    __vq_sort2[E, N](&v0, &v1)
    v3 = __vq_reverse[E, N, 2](v3)
    __vq_sort2[E, N](&v2, &v3)
    v0 = __vq_sort_in_row[E, N, 2, true](v0)
    v1 = __vq_sort_in_row[E, N, 2, true](v1)
    v2 = __vq_sort_in_row[E, N, 2, true](v2)
    v3 = __vq_sort_in_row[E, N, 2, true](v3)
    // Pairs of these to sequences of four columns.
    v2 = __vq_reverse[E, N, 4](v2)
    v3 = __vq_reverse[E, N, 4](v3)
    __vq_sort2[E, N](&v0, &v3)
    __vq_sort2[E, N](&v1, &v2)
    v1 = __vq_reverse[E, N, 4](v1)
    __vq_sort2[E, N](&v0, &v1)
    v3 = __vq_reverse[E, N, 4](v3)
    __vq_sort2[E, N](&v2, &v3)
    v0 = __vq_sort_in_row[E, N, 4, true](v0)
    v1 = __vq_sort_in_row[E, N, 4, true](v1)
    v2 = __vq_sort_in_row[E, N, 4, true](v2)
    v3 = __vq_sort_in_row[E, N, 4, true](v3)
    v0 = __vq_sort_in_row[E, N, 2, true](v0)
    v1 = __vq_sort_in_row[E, N, 2, true](v1)
    v2 = __vq_sort_in_row[E, N, 2, true](v2)
    v3 = __vq_sort_in_row[E, N, 2, true](v3)
    if N == 8usize {
        v2 = __vq_reverse[E, N, 8](v2)
        v3 = __vq_reverse[E, N, 8](v3)
        __vq_sort2[E, N](&v0, &v3)
        __vq_sort2[E, N](&v1, &v2)
        v1 = __vq_reverse[E, N, 8](v1)
        __vq_sort2[E, N](&v0, &v1)
        v3 = __vq_reverse[E, N, 8](v3)
        __vq_sort2[E, N](&v2, &v3)
        v0 = __vq_sort_in_row[E, N, 8, true](v0)
        v1 = __vq_sort_in_row[E, N, 8, true](v1)
        v2 = __vq_sort_in_row[E, N, 8, true](v2)
        v3 = __vq_sort_in_row[E, N, 8, true](v3)
        v0 = __vq_sort_in_row[E, N, 4, false](v0)
        v1 = __vq_sort_in_row[E, N, 4, false](v1)
        v2 = __vq_sort_in_row[E, N, 4, false](v2)
        v3 = __vq_sort_in_row[E, N, 4, false](v3)
        v0 = __vq_sort_in_row[E, N, 2, true](v0)
        v1 = __vq_sort_in_row[E, N, 2, true](v1)
        v2 = __vq_sort_in_row[E, N, 2, true](v2)
        v3 = __vq_sort_in_row[E, N, 2, true](v3)
    }
    __vq_store[E, N](v0, p, 0usize * N)
    __vq_store[E, N](v1, p, 1usize * N)
    __vq_store[E, N](v2, p, 2usize * N)
    __vq_store[E, N](v3, p, 3usize * N)
}

// 8 rows.
unsafe fn __vq_sort_8_rows[E: SimdElem + Ord, comptime N: usize](p: *E) {
    var v0 = __vq_load[E, N](p, 0usize)
    var v1 = __vq_load[E, N](p, 1usize * N)
    var v2 = __vq_load[E, N](p, 2usize * N)
    var v3 = __vq_load[E, N](p, 3usize * N)
    var v4 = __vq_load[E, N](p, 4usize * N)
    var v5 = __vq_load[E, N](p, 5usize * N)
    var v6 = __vq_load[E, N](p, 6usize * N)
    var v7 = __vq_load[E, N](p, 7usize * N)
    // Each column by itself.
    __vq_sort2[E, N](&v0, &v2)
    __vq_sort2[E, N](&v1, &v3)
    __vq_sort2[E, N](&v4, &v6)
    __vq_sort2[E, N](&v5, &v7)
    __vq_sort2[E, N](&v0, &v4)
    __vq_sort2[E, N](&v1, &v5)
    __vq_sort2[E, N](&v2, &v6)
    __vq_sort2[E, N](&v3, &v7)
    __vq_sort2[E, N](&v0, &v1)
    __vq_sort2[E, N](&v2, &v3)
    __vq_sort2[E, N](&v4, &v5)
    __vq_sort2[E, N](&v6, &v7)
    __vq_sort2[E, N](&v2, &v4)
    __vq_sort2[E, N](&v3, &v5)
    __vq_sort2[E, N](&v1, &v4)
    __vq_sort2[E, N](&v3, &v6)
    __vq_sort2[E, N](&v1, &v2)
    __vq_sort2[E, N](&v3, &v4)
    __vq_sort2[E, N](&v5, &v6)
    // Pairs of columns to sorted sequences of two columns, row by row.
    v4 = __vq_reverse[E, N, 2](v4)
    v5 = __vq_reverse[E, N, 2](v5)
    v6 = __vq_reverse[E, N, 2](v6)
    v7 = __vq_reverse[E, N, 2](v7)
    __vq_sort2[E, N](&v0, &v7)
    __vq_sort2[E, N](&v1, &v6)
    __vq_sort2[E, N](&v2, &v5)
    __vq_sort2[E, N](&v3, &v4)
    v2 = __vq_reverse[E, N, 2](v2)
    v3 = __vq_reverse[E, N, 2](v3)
    __vq_sort2[E, N](&v0, &v3)
    __vq_sort2[E, N](&v1, &v2)
    v6 = __vq_reverse[E, N, 2](v6)
    v7 = __vq_reverse[E, N, 2](v7)
    __vq_sort2[E, N](&v4, &v7)
    __vq_sort2[E, N](&v5, &v6)
    v1 = __vq_reverse[E, N, 2](v1)
    __vq_sort2[E, N](&v0, &v1)
    v3 = __vq_reverse[E, N, 2](v3)
    __vq_sort2[E, N](&v2, &v3)
    v5 = __vq_reverse[E, N, 2](v5)
    __vq_sort2[E, N](&v4, &v5)
    v7 = __vq_reverse[E, N, 2](v7)
    __vq_sort2[E, N](&v6, &v7)
    v0 = __vq_sort_in_row[E, N, 2, true](v0)
    v1 = __vq_sort_in_row[E, N, 2, true](v1)
    v2 = __vq_sort_in_row[E, N, 2, true](v2)
    v3 = __vq_sort_in_row[E, N, 2, true](v3)
    v4 = __vq_sort_in_row[E, N, 2, true](v4)
    v5 = __vq_sort_in_row[E, N, 2, true](v5)
    v6 = __vq_sort_in_row[E, N, 2, true](v6)
    v7 = __vq_sort_in_row[E, N, 2, true](v7)
    // Pairs of these to sequences of four columns.
    v4 = __vq_reverse[E, N, 4](v4)
    v5 = __vq_reverse[E, N, 4](v5)
    v6 = __vq_reverse[E, N, 4](v6)
    v7 = __vq_reverse[E, N, 4](v7)
    __vq_sort2[E, N](&v0, &v7)
    __vq_sort2[E, N](&v1, &v6)
    __vq_sort2[E, N](&v2, &v5)
    __vq_sort2[E, N](&v3, &v4)
    v2 = __vq_reverse[E, N, 4](v2)
    v3 = __vq_reverse[E, N, 4](v3)
    __vq_sort2[E, N](&v0, &v3)
    __vq_sort2[E, N](&v1, &v2)
    v6 = __vq_reverse[E, N, 4](v6)
    v7 = __vq_reverse[E, N, 4](v7)
    __vq_sort2[E, N](&v4, &v7)
    __vq_sort2[E, N](&v5, &v6)
    v1 = __vq_reverse[E, N, 4](v1)
    __vq_sort2[E, N](&v0, &v1)
    v3 = __vq_reverse[E, N, 4](v3)
    __vq_sort2[E, N](&v2, &v3)
    v5 = __vq_reverse[E, N, 4](v5)
    __vq_sort2[E, N](&v4, &v5)
    v7 = __vq_reverse[E, N, 4](v7)
    __vq_sort2[E, N](&v6, &v7)
    v0 = __vq_sort_in_row[E, N, 4, true](v0)
    v1 = __vq_sort_in_row[E, N, 4, true](v1)
    v2 = __vq_sort_in_row[E, N, 4, true](v2)
    v3 = __vq_sort_in_row[E, N, 4, true](v3)
    v4 = __vq_sort_in_row[E, N, 4, true](v4)
    v5 = __vq_sort_in_row[E, N, 4, true](v5)
    v6 = __vq_sort_in_row[E, N, 4, true](v6)
    v7 = __vq_sort_in_row[E, N, 4, true](v7)
    v0 = __vq_sort_in_row[E, N, 2, true](v0)
    v1 = __vq_sort_in_row[E, N, 2, true](v1)
    v2 = __vq_sort_in_row[E, N, 2, true](v2)
    v3 = __vq_sort_in_row[E, N, 2, true](v3)
    v4 = __vq_sort_in_row[E, N, 2, true](v4)
    v5 = __vq_sort_in_row[E, N, 2, true](v5)
    v6 = __vq_sort_in_row[E, N, 2, true](v6)
    v7 = __vq_sort_in_row[E, N, 2, true](v7)
    if N == 8usize {
        v4 = __vq_reverse[E, N, 8](v4)
        v5 = __vq_reverse[E, N, 8](v5)
        v6 = __vq_reverse[E, N, 8](v6)
        v7 = __vq_reverse[E, N, 8](v7)
        __vq_sort2[E, N](&v0, &v7)
        __vq_sort2[E, N](&v1, &v6)
        __vq_sort2[E, N](&v2, &v5)
        __vq_sort2[E, N](&v3, &v4)
        v2 = __vq_reverse[E, N, 8](v2)
        v3 = __vq_reverse[E, N, 8](v3)
        __vq_sort2[E, N](&v0, &v3)
        __vq_sort2[E, N](&v1, &v2)
        v6 = __vq_reverse[E, N, 8](v6)
        v7 = __vq_reverse[E, N, 8](v7)
        __vq_sort2[E, N](&v4, &v7)
        __vq_sort2[E, N](&v5, &v6)
        v1 = __vq_reverse[E, N, 8](v1)
        __vq_sort2[E, N](&v0, &v1)
        v3 = __vq_reverse[E, N, 8](v3)
        __vq_sort2[E, N](&v2, &v3)
        v5 = __vq_reverse[E, N, 8](v5)
        __vq_sort2[E, N](&v4, &v5)
        v7 = __vq_reverse[E, N, 8](v7)
        __vq_sort2[E, N](&v6, &v7)
        v0 = __vq_sort_in_row[E, N, 8, true](v0)
        v1 = __vq_sort_in_row[E, N, 8, true](v1)
        v2 = __vq_sort_in_row[E, N, 8, true](v2)
        v3 = __vq_sort_in_row[E, N, 8, true](v3)
        v4 = __vq_sort_in_row[E, N, 8, true](v4)
        v5 = __vq_sort_in_row[E, N, 8, true](v5)
        v6 = __vq_sort_in_row[E, N, 8, true](v6)
        v7 = __vq_sort_in_row[E, N, 8, true](v7)
        v0 = __vq_sort_in_row[E, N, 4, false](v0)
        v1 = __vq_sort_in_row[E, N, 4, false](v1)
        v2 = __vq_sort_in_row[E, N, 4, false](v2)
        v3 = __vq_sort_in_row[E, N, 4, false](v3)
        v4 = __vq_sort_in_row[E, N, 4, false](v4)
        v5 = __vq_sort_in_row[E, N, 4, false](v5)
        v6 = __vq_sort_in_row[E, N, 4, false](v6)
        v7 = __vq_sort_in_row[E, N, 4, false](v7)
        v0 = __vq_sort_in_row[E, N, 2, true](v0)
        v1 = __vq_sort_in_row[E, N, 2, true](v1)
        v2 = __vq_sort_in_row[E, N, 2, true](v2)
        v3 = __vq_sort_in_row[E, N, 2, true](v3)
        v4 = __vq_sort_in_row[E, N, 2, true](v4)
        v5 = __vq_sort_in_row[E, N, 2, true](v5)
        v6 = __vq_sort_in_row[E, N, 2, true](v6)
        v7 = __vq_sort_in_row[E, N, 2, true](v7)
    }
    __vq_store[E, N](v0, p, 0usize * N)
    __vq_store[E, N](v1, p, 1usize * N)
    __vq_store[E, N](v2, p, 2usize * N)
    __vq_store[E, N](v3, p, 3usize * N)
    __vq_store[E, N](v4, p, 4usize * N)
    __vq_store[E, N](v5, p, 5usize * N)
    __vq_store[E, N](v6, p, 6usize * N)
    __vq_store[E, N](v7, p, 7usize * N)
}

// 12 rows.
unsafe fn __vq_sort_12_rows[E: SimdElem + Ord, comptime N: usize](p: *E) {
    var v0 = __vq_load[E, N](p, 0usize)
    var v1 = __vq_load[E, N](p, 1usize * N)
    var v2 = __vq_load[E, N](p, 2usize * N)
    var v3 = __vq_load[E, N](p, 3usize * N)
    var v4 = __vq_load[E, N](p, 4usize * N)
    var v5 = __vq_load[E, N](p, 5usize * N)
    var v6 = __vq_load[E, N](p, 6usize * N)
    var v7 = __vq_load[E, N](p, 7usize * N)
    var v8 = __vq_load[E, N](p, 8usize * N)
    var v9 = __vq_load[E, N](p, 9usize * N)
    var v10 = __vq_load[E, N](p, 10usize * N)
    var v11 = __vq_load[E, N](p, 11usize * N)
    // Each column by itself.
    __vq_sort2[E, N](&v0, &v8)
    __vq_sort2[E, N](&v1, &v7)
    __vq_sort2[E, N](&v2, &v6)
    __vq_sort2[E, N](&v3, &v11)
    __vq_sort2[E, N](&v4, &v10)
    __vq_sort2[E, N](&v5, &v9)
    __vq_sort2[E, N](&v0, &v1)
    __vq_sort2[E, N](&v2, &v5)
    __vq_sort2[E, N](&v3, &v4)
    __vq_sort2[E, N](&v6, &v9)
    __vq_sort2[E, N](&v7, &v8)
    __vq_sort2[E, N](&v10, &v11)
    __vq_sort2[E, N](&v0, &v2)
    __vq_sort2[E, N](&v1, &v6)
    __vq_sort2[E, N](&v5, &v10)
    __vq_sort2[E, N](&v9, &v11)
    __vq_sort2[E, N](&v0, &v3)
    __vq_sort2[E, N](&v1, &v2)
    __vq_sort2[E, N](&v4, &v6)
    __vq_sort2[E, N](&v5, &v7)
    __vq_sort2[E, N](&v8, &v11)
    __vq_sort2[E, N](&v9, &v10)
    __vq_sort2[E, N](&v1, &v4)
    __vq_sort2[E, N](&v3, &v5)
    __vq_sort2[E, N](&v6, &v8)
    __vq_sort2[E, N](&v7, &v10)
    __vq_sort2[E, N](&v1, &v3)
    __vq_sort2[E, N](&v2, &v5)
    __vq_sort2[E, N](&v6, &v9)
    __vq_sort2[E, N](&v8, &v10)
    __vq_sort2[E, N](&v2, &v3)
    __vq_sort2[E, N](&v4, &v5)
    __vq_sort2[E, N](&v6, &v7)
    __vq_sort2[E, N](&v8, &v9)
    __vq_sort2[E, N](&v4, &v6)
    __vq_sort2[E, N](&v5, &v7)
    __vq_sort2[E, N](&v3, &v4)
    __vq_sort2[E, N](&v5, &v6)
    __vq_sort2[E, N](&v7, &v8)
    // Pairs of columns to sorted sequences of two columns, row by row.
    v8 = __vq_reverse[E, N, 2](v8)
    v9 = __vq_reverse[E, N, 2](v9)
    v10 = __vq_reverse[E, N, 2](v10)
    v11 = __vq_reverse[E, N, 2](v11)
    __vq_sort2[E, N](&v4, &v11)
    __vq_sort2[E, N](&v5, &v10)
    __vq_sort2[E, N](&v6, &v9)
    __vq_sort2[E, N](&v7, &v8)
    v4 = __vq_reverse[E, N, 2](v4)
    v5 = __vq_reverse[E, N, 2](v5)
    v6 = __vq_reverse[E, N, 2](v6)
    v7 = __vq_reverse[E, N, 2](v7)
    __vq_sort2[E, N](&v0, &v7)
    __vq_sort2[E, N](&v1, &v6)
    __vq_sort2[E, N](&v2, &v5)
    __vq_sort2[E, N](&v3, &v4)
    v2 = __vq_reverse[E, N, 2](v2)
    v3 = __vq_reverse[E, N, 2](v3)
    __vq_sort2[E, N](&v0, &v3)
    __vq_sort2[E, N](&v1, &v2)
    v6 = __vq_reverse[E, N, 2](v6)
    v7 = __vq_reverse[E, N, 2](v7)
    __vq_sort2[E, N](&v4, &v7)
    __vq_sort2[E, N](&v5, &v6)
    v10 = __vq_reverse[E, N, 2](v10)
    v11 = __vq_reverse[E, N, 2](v11)
    __vq_sort2[E, N](&v8, &v11)
    __vq_sort2[E, N](&v9, &v10)
    v1 = __vq_reverse[E, N, 2](v1)
    __vq_sort2[E, N](&v0, &v1)
    v3 = __vq_reverse[E, N, 2](v3)
    __vq_sort2[E, N](&v2, &v3)
    v5 = __vq_reverse[E, N, 2](v5)
    __vq_sort2[E, N](&v4, &v5)
    v7 = __vq_reverse[E, N, 2](v7)
    __vq_sort2[E, N](&v6, &v7)
    v9 = __vq_reverse[E, N, 2](v9)
    __vq_sort2[E, N](&v8, &v9)
    v11 = __vq_reverse[E, N, 2](v11)
    __vq_sort2[E, N](&v10, &v11)
    v0 = __vq_sort_in_row[E, N, 2, true](v0)
    v1 = __vq_sort_in_row[E, N, 2, true](v1)
    v2 = __vq_sort_in_row[E, N, 2, true](v2)
    v3 = __vq_sort_in_row[E, N, 2, true](v3)
    v4 = __vq_sort_in_row[E, N, 2, true](v4)
    v5 = __vq_sort_in_row[E, N, 2, true](v5)
    v6 = __vq_sort_in_row[E, N, 2, true](v6)
    v7 = __vq_sort_in_row[E, N, 2, true](v7)
    v8 = __vq_sort_in_row[E, N, 2, true](v8)
    v9 = __vq_sort_in_row[E, N, 2, true](v9)
    v10 = __vq_sort_in_row[E, N, 2, true](v10)
    v11 = __vq_sort_in_row[E, N, 2, true](v11)
    // Pairs of these to sequences of four columns.
    v8 = __vq_reverse[E, N, 4](v8)
    v9 = __vq_reverse[E, N, 4](v9)
    v10 = __vq_reverse[E, N, 4](v10)
    v11 = __vq_reverse[E, N, 4](v11)
    __vq_sort2[E, N](&v4, &v11)
    __vq_sort2[E, N](&v5, &v10)
    __vq_sort2[E, N](&v6, &v9)
    __vq_sort2[E, N](&v7, &v8)
    v4 = __vq_reverse[E, N, 4](v4)
    v5 = __vq_reverse[E, N, 4](v5)
    v6 = __vq_reverse[E, N, 4](v6)
    v7 = __vq_reverse[E, N, 4](v7)
    __vq_sort2[E, N](&v0, &v7)
    __vq_sort2[E, N](&v1, &v6)
    __vq_sort2[E, N](&v2, &v5)
    __vq_sort2[E, N](&v3, &v4)
    v2 = __vq_reverse[E, N, 4](v2)
    v3 = __vq_reverse[E, N, 4](v3)
    __vq_sort2[E, N](&v0, &v3)
    __vq_sort2[E, N](&v1, &v2)
    v6 = __vq_reverse[E, N, 4](v6)
    v7 = __vq_reverse[E, N, 4](v7)
    __vq_sort2[E, N](&v4, &v7)
    __vq_sort2[E, N](&v5, &v6)
    v10 = __vq_reverse[E, N, 4](v10)
    v11 = __vq_reverse[E, N, 4](v11)
    __vq_sort2[E, N](&v8, &v11)
    __vq_sort2[E, N](&v9, &v10)
    v1 = __vq_reverse[E, N, 4](v1)
    __vq_sort2[E, N](&v0, &v1)
    v3 = __vq_reverse[E, N, 4](v3)
    __vq_sort2[E, N](&v2, &v3)
    v5 = __vq_reverse[E, N, 4](v5)
    __vq_sort2[E, N](&v4, &v5)
    v7 = __vq_reverse[E, N, 4](v7)
    __vq_sort2[E, N](&v6, &v7)
    v9 = __vq_reverse[E, N, 4](v9)
    __vq_sort2[E, N](&v8, &v9)
    v11 = __vq_reverse[E, N, 4](v11)
    __vq_sort2[E, N](&v10, &v11)
    v0 = __vq_sort_in_row[E, N, 4, true](v0)
    v1 = __vq_sort_in_row[E, N, 4, true](v1)
    v2 = __vq_sort_in_row[E, N, 4, true](v2)
    v3 = __vq_sort_in_row[E, N, 4, true](v3)
    v4 = __vq_sort_in_row[E, N, 4, true](v4)
    v5 = __vq_sort_in_row[E, N, 4, true](v5)
    v6 = __vq_sort_in_row[E, N, 4, true](v6)
    v7 = __vq_sort_in_row[E, N, 4, true](v7)
    v8 = __vq_sort_in_row[E, N, 4, true](v8)
    v9 = __vq_sort_in_row[E, N, 4, true](v9)
    v10 = __vq_sort_in_row[E, N, 4, true](v10)
    v11 = __vq_sort_in_row[E, N, 4, true](v11)
    v0 = __vq_sort_in_row[E, N, 2, true](v0)
    v1 = __vq_sort_in_row[E, N, 2, true](v1)
    v2 = __vq_sort_in_row[E, N, 2, true](v2)
    v3 = __vq_sort_in_row[E, N, 2, true](v3)
    v4 = __vq_sort_in_row[E, N, 2, true](v4)
    v5 = __vq_sort_in_row[E, N, 2, true](v5)
    v6 = __vq_sort_in_row[E, N, 2, true](v6)
    v7 = __vq_sort_in_row[E, N, 2, true](v7)
    v8 = __vq_sort_in_row[E, N, 2, true](v8)
    v9 = __vq_sort_in_row[E, N, 2, true](v9)
    v10 = __vq_sort_in_row[E, N, 2, true](v10)
    v11 = __vq_sort_in_row[E, N, 2, true](v11)
    if N == 8usize {
        v8 = __vq_reverse[E, N, 8](v8)
        v9 = __vq_reverse[E, N, 8](v9)
        v10 = __vq_reverse[E, N, 8](v10)
        v11 = __vq_reverse[E, N, 8](v11)
        __vq_sort2[E, N](&v4, &v11)
        __vq_sort2[E, N](&v5, &v10)
        __vq_sort2[E, N](&v6, &v9)
        __vq_sort2[E, N](&v7, &v8)
        v4 = __vq_reverse[E, N, 8](v4)
        v5 = __vq_reverse[E, N, 8](v5)
        v6 = __vq_reverse[E, N, 8](v6)
        v7 = __vq_reverse[E, N, 8](v7)
        __vq_sort2[E, N](&v0, &v7)
        __vq_sort2[E, N](&v1, &v6)
        __vq_sort2[E, N](&v2, &v5)
        __vq_sort2[E, N](&v3, &v4)
        v2 = __vq_reverse[E, N, 8](v2)
        v3 = __vq_reverse[E, N, 8](v3)
        __vq_sort2[E, N](&v0, &v3)
        __vq_sort2[E, N](&v1, &v2)
        v6 = __vq_reverse[E, N, 8](v6)
        v7 = __vq_reverse[E, N, 8](v7)
        __vq_sort2[E, N](&v4, &v7)
        __vq_sort2[E, N](&v5, &v6)
        v10 = __vq_reverse[E, N, 8](v10)
        v11 = __vq_reverse[E, N, 8](v11)
        __vq_sort2[E, N](&v8, &v11)
        __vq_sort2[E, N](&v9, &v10)
        v1 = __vq_reverse[E, N, 8](v1)
        __vq_sort2[E, N](&v0, &v1)
        v3 = __vq_reverse[E, N, 8](v3)
        __vq_sort2[E, N](&v2, &v3)
        v5 = __vq_reverse[E, N, 8](v5)
        __vq_sort2[E, N](&v4, &v5)
        v7 = __vq_reverse[E, N, 8](v7)
        __vq_sort2[E, N](&v6, &v7)
        v9 = __vq_reverse[E, N, 8](v9)
        __vq_sort2[E, N](&v8, &v9)
        v11 = __vq_reverse[E, N, 8](v11)
        __vq_sort2[E, N](&v10, &v11)
        v0 = __vq_sort_in_row[E, N, 8, true](v0)
        v1 = __vq_sort_in_row[E, N, 8, true](v1)
        v2 = __vq_sort_in_row[E, N, 8, true](v2)
        v3 = __vq_sort_in_row[E, N, 8, true](v3)
        v4 = __vq_sort_in_row[E, N, 8, true](v4)
        v5 = __vq_sort_in_row[E, N, 8, true](v5)
        v6 = __vq_sort_in_row[E, N, 8, true](v6)
        v7 = __vq_sort_in_row[E, N, 8, true](v7)
        v8 = __vq_sort_in_row[E, N, 8, true](v8)
        v9 = __vq_sort_in_row[E, N, 8, true](v9)
        v10 = __vq_sort_in_row[E, N, 8, true](v10)
        v11 = __vq_sort_in_row[E, N, 8, true](v11)
        v0 = __vq_sort_in_row[E, N, 4, false](v0)
        v1 = __vq_sort_in_row[E, N, 4, false](v1)
        v2 = __vq_sort_in_row[E, N, 4, false](v2)
        v3 = __vq_sort_in_row[E, N, 4, false](v3)
        v4 = __vq_sort_in_row[E, N, 4, false](v4)
        v5 = __vq_sort_in_row[E, N, 4, false](v5)
        v6 = __vq_sort_in_row[E, N, 4, false](v6)
        v7 = __vq_sort_in_row[E, N, 4, false](v7)
        v8 = __vq_sort_in_row[E, N, 4, false](v8)
        v9 = __vq_sort_in_row[E, N, 4, false](v9)
        v10 = __vq_sort_in_row[E, N, 4, false](v10)
        v11 = __vq_sort_in_row[E, N, 4, false](v11)
        v0 = __vq_sort_in_row[E, N, 2, true](v0)
        v1 = __vq_sort_in_row[E, N, 2, true](v1)
        v2 = __vq_sort_in_row[E, N, 2, true](v2)
        v3 = __vq_sort_in_row[E, N, 2, true](v3)
        v4 = __vq_sort_in_row[E, N, 2, true](v4)
        v5 = __vq_sort_in_row[E, N, 2, true](v5)
        v6 = __vq_sort_in_row[E, N, 2, true](v6)
        v7 = __vq_sort_in_row[E, N, 2, true](v7)
        v8 = __vq_sort_in_row[E, N, 2, true](v8)
        v9 = __vq_sort_in_row[E, N, 2, true](v9)
        v10 = __vq_sort_in_row[E, N, 2, true](v10)
        v11 = __vq_sort_in_row[E, N, 2, true](v11)
    }
    __vq_store[E, N](v0, p, 0usize * N)
    __vq_store[E, N](v1, p, 1usize * N)
    __vq_store[E, N](v2, p, 2usize * N)
    __vq_store[E, N](v3, p, 3usize * N)
    __vq_store[E, N](v4, p, 4usize * N)
    __vq_store[E, N](v5, p, 5usize * N)
    __vq_store[E, N](v6, p, 6usize * N)
    __vq_store[E, N](v7, p, 7usize * N)
    __vq_store[E, N](v8, p, 8usize * N)
    __vq_store[E, N](v9, p, 9usize * N)
    __vq_store[E, N](v10, p, 10usize * N)
    __vq_store[E, N](v11, p, 11usize * N)
}

// 16 rows.
unsafe fn __vq_sort_16_rows[E: SimdElem + Ord, comptime N: usize](p: *E) {
    var v0 = __vq_load[E, N](p, 0usize)
    var v1 = __vq_load[E, N](p, 1usize * N)
    var v2 = __vq_load[E, N](p, 2usize * N)
    var v3 = __vq_load[E, N](p, 3usize * N)
    var v4 = __vq_load[E, N](p, 4usize * N)
    var v5 = __vq_load[E, N](p, 5usize * N)
    var v6 = __vq_load[E, N](p, 6usize * N)
    var v7 = __vq_load[E, N](p, 7usize * N)
    var v8 = __vq_load[E, N](p, 8usize * N)
    var v9 = __vq_load[E, N](p, 9usize * N)
    var v10 = __vq_load[E, N](p, 10usize * N)
    var v11 = __vq_load[E, N](p, 11usize * N)
    var v12 = __vq_load[E, N](p, 12usize * N)
    var v13 = __vq_load[E, N](p, 13usize * N)
    var v14 = __vq_load[E, N](p, 14usize * N)
    var v15 = __vq_load[E, N](p, 15usize * N)
    // Each column by itself.
    __vq_sort2[E, N](&v0, &v13)
    __vq_sort2[E, N](&v1, &v12)
    __vq_sort2[E, N](&v2, &v15)
    __vq_sort2[E, N](&v3, &v14)
    __vq_sort2[E, N](&v4, &v8)
    __vq_sort2[E, N](&v5, &v6)
    __vq_sort2[E, N](&v7, &v11)
    __vq_sort2[E, N](&v9, &v10)
    __vq_sort2[E, N](&v0, &v5)
    __vq_sort2[E, N](&v1, &v7)
    __vq_sort2[E, N](&v2, &v9)
    __vq_sort2[E, N](&v3, &v4)
    __vq_sort2[E, N](&v6, &v13)
    __vq_sort2[E, N](&v8, &v14)
    __vq_sort2[E, N](&v10, &v15)
    __vq_sort2[E, N](&v11, &v12)
    __vq_sort2[E, N](&v0, &v1)
    __vq_sort2[E, N](&v2, &v3)
    __vq_sort2[E, N](&v4, &v5)
    __vq_sort2[E, N](&v6, &v8)
    __vq_sort2[E, N](&v7, &v9)
    __vq_sort2[E, N](&v10, &v11)
    __vq_sort2[E, N](&v12, &v13)
    __vq_sort2[E, N](&v14, &v15)
    __vq_sort2[E, N](&v0, &v2)
    __vq_sort2[E, N](&v1, &v3)
    __vq_sort2[E, N](&v4, &v10)
    __vq_sort2[E, N](&v5, &v11)
    __vq_sort2[E, N](&v6, &v7)
    __vq_sort2[E, N](&v8, &v9)
    __vq_sort2[E, N](&v12, &v14)
    __vq_sort2[E, N](&v13, &v15)
    __vq_sort2[E, N](&v1, &v2)
    __vq_sort2[E, N](&v3, &v12)
    __vq_sort2[E, N](&v4, &v6)
    __vq_sort2[E, N](&v5, &v7)
    __vq_sort2[E, N](&v8, &v10)
    __vq_sort2[E, N](&v9, &v11)
    __vq_sort2[E, N](&v13, &v14)
    __vq_sort2[E, N](&v1, &v4)
    __vq_sort2[E, N](&v2, &v6)
    __vq_sort2[E, N](&v5, &v8)
    __vq_sort2[E, N](&v7, &v10)
    __vq_sort2[E, N](&v9, &v13)
    __vq_sort2[E, N](&v11, &v14)
    __vq_sort2[E, N](&v2, &v4)
    __vq_sort2[E, N](&v3, &v6)
    __vq_sort2[E, N](&v9, &v12)
    __vq_sort2[E, N](&v11, &v13)
    __vq_sort2[E, N](&v3, &v5)
    __vq_sort2[E, N](&v6, &v8)
    __vq_sort2[E, N](&v7, &v9)
    __vq_sort2[E, N](&v10, &v12)
    __vq_sort2[E, N](&v3, &v4)
    __vq_sort2[E, N](&v5, &v6)
    __vq_sort2[E, N](&v7, &v8)
    __vq_sort2[E, N](&v9, &v10)
    __vq_sort2[E, N](&v11, &v12)
    __vq_sort2[E, N](&v6, &v7)
    __vq_sort2[E, N](&v8, &v9)
    // Pairs of columns to sorted sequences of two columns, row by row.
    v8 = __vq_reverse[E, N, 2](v8)
    v9 = __vq_reverse[E, N, 2](v9)
    v10 = __vq_reverse[E, N, 2](v10)
    v11 = __vq_reverse[E, N, 2](v11)
    v12 = __vq_reverse[E, N, 2](v12)
    v13 = __vq_reverse[E, N, 2](v13)
    v14 = __vq_reverse[E, N, 2](v14)
    v15 = __vq_reverse[E, N, 2](v15)
    __vq_sort2[E, N](&v0, &v15)
    __vq_sort2[E, N](&v1, &v14)
    __vq_sort2[E, N](&v2, &v13)
    __vq_sort2[E, N](&v3, &v12)
    __vq_sort2[E, N](&v4, &v11)
    __vq_sort2[E, N](&v5, &v10)
    __vq_sort2[E, N](&v6, &v9)
    __vq_sort2[E, N](&v7, &v8)
    v4 = __vq_reverse[E, N, 2](v4)
    v5 = __vq_reverse[E, N, 2](v5)
    v6 = __vq_reverse[E, N, 2](v6)
    v7 = __vq_reverse[E, N, 2](v7)
    __vq_sort2[E, N](&v0, &v7)
    __vq_sort2[E, N](&v1, &v6)
    __vq_sort2[E, N](&v2, &v5)
    __vq_sort2[E, N](&v3, &v4)
    v12 = __vq_reverse[E, N, 2](v12)
    v13 = __vq_reverse[E, N, 2](v13)
    v14 = __vq_reverse[E, N, 2](v14)
    v15 = __vq_reverse[E, N, 2](v15)
    __vq_sort2[E, N](&v8, &v15)
    __vq_sort2[E, N](&v9, &v14)
    __vq_sort2[E, N](&v10, &v13)
    __vq_sort2[E, N](&v11, &v12)
    v2 = __vq_reverse[E, N, 2](v2)
    v3 = __vq_reverse[E, N, 2](v3)
    __vq_sort2[E, N](&v0, &v3)
    __vq_sort2[E, N](&v1, &v2)
    v6 = __vq_reverse[E, N, 2](v6)
    v7 = __vq_reverse[E, N, 2](v7)
    __vq_sort2[E, N](&v4, &v7)
    __vq_sort2[E, N](&v5, &v6)
    v10 = __vq_reverse[E, N, 2](v10)
    v11 = __vq_reverse[E, N, 2](v11)
    __vq_sort2[E, N](&v8, &v11)
    __vq_sort2[E, N](&v9, &v10)
    v14 = __vq_reverse[E, N, 2](v14)
    v15 = __vq_reverse[E, N, 2](v15)
    __vq_sort2[E, N](&v12, &v15)
    __vq_sort2[E, N](&v13, &v14)
    v1 = __vq_reverse[E, N, 2](v1)
    __vq_sort2[E, N](&v0, &v1)
    v3 = __vq_reverse[E, N, 2](v3)
    __vq_sort2[E, N](&v2, &v3)
    v5 = __vq_reverse[E, N, 2](v5)
    __vq_sort2[E, N](&v4, &v5)
    v7 = __vq_reverse[E, N, 2](v7)
    __vq_sort2[E, N](&v6, &v7)
    v9 = __vq_reverse[E, N, 2](v9)
    __vq_sort2[E, N](&v8, &v9)
    v11 = __vq_reverse[E, N, 2](v11)
    __vq_sort2[E, N](&v10, &v11)
    v13 = __vq_reverse[E, N, 2](v13)
    __vq_sort2[E, N](&v12, &v13)
    v15 = __vq_reverse[E, N, 2](v15)
    __vq_sort2[E, N](&v14, &v15)
    v0 = __vq_sort_in_row[E, N, 2, true](v0)
    v1 = __vq_sort_in_row[E, N, 2, true](v1)
    v2 = __vq_sort_in_row[E, N, 2, true](v2)
    v3 = __vq_sort_in_row[E, N, 2, true](v3)
    v4 = __vq_sort_in_row[E, N, 2, true](v4)
    v5 = __vq_sort_in_row[E, N, 2, true](v5)
    v6 = __vq_sort_in_row[E, N, 2, true](v6)
    v7 = __vq_sort_in_row[E, N, 2, true](v7)
    v8 = __vq_sort_in_row[E, N, 2, true](v8)
    v9 = __vq_sort_in_row[E, N, 2, true](v9)
    v10 = __vq_sort_in_row[E, N, 2, true](v10)
    v11 = __vq_sort_in_row[E, N, 2, true](v11)
    v12 = __vq_sort_in_row[E, N, 2, true](v12)
    v13 = __vq_sort_in_row[E, N, 2, true](v13)
    v14 = __vq_sort_in_row[E, N, 2, true](v14)
    v15 = __vq_sort_in_row[E, N, 2, true](v15)
    // Pairs of these to sequences of four columns.
    v8 = __vq_reverse[E, N, 4](v8)
    v9 = __vq_reverse[E, N, 4](v9)
    v10 = __vq_reverse[E, N, 4](v10)
    v11 = __vq_reverse[E, N, 4](v11)
    v12 = __vq_reverse[E, N, 4](v12)
    v13 = __vq_reverse[E, N, 4](v13)
    v14 = __vq_reverse[E, N, 4](v14)
    v15 = __vq_reverse[E, N, 4](v15)
    __vq_sort2[E, N](&v0, &v15)
    __vq_sort2[E, N](&v1, &v14)
    __vq_sort2[E, N](&v2, &v13)
    __vq_sort2[E, N](&v3, &v12)
    __vq_sort2[E, N](&v4, &v11)
    __vq_sort2[E, N](&v5, &v10)
    __vq_sort2[E, N](&v6, &v9)
    __vq_sort2[E, N](&v7, &v8)
    v4 = __vq_reverse[E, N, 4](v4)
    v5 = __vq_reverse[E, N, 4](v5)
    v6 = __vq_reverse[E, N, 4](v6)
    v7 = __vq_reverse[E, N, 4](v7)
    __vq_sort2[E, N](&v0, &v7)
    __vq_sort2[E, N](&v1, &v6)
    __vq_sort2[E, N](&v2, &v5)
    __vq_sort2[E, N](&v3, &v4)
    v12 = __vq_reverse[E, N, 4](v12)
    v13 = __vq_reverse[E, N, 4](v13)
    v14 = __vq_reverse[E, N, 4](v14)
    v15 = __vq_reverse[E, N, 4](v15)
    __vq_sort2[E, N](&v8, &v15)
    __vq_sort2[E, N](&v9, &v14)
    __vq_sort2[E, N](&v10, &v13)
    __vq_sort2[E, N](&v11, &v12)
    v2 = __vq_reverse[E, N, 4](v2)
    v3 = __vq_reverse[E, N, 4](v3)
    __vq_sort2[E, N](&v0, &v3)
    __vq_sort2[E, N](&v1, &v2)
    v6 = __vq_reverse[E, N, 4](v6)
    v7 = __vq_reverse[E, N, 4](v7)
    __vq_sort2[E, N](&v4, &v7)
    __vq_sort2[E, N](&v5, &v6)
    v10 = __vq_reverse[E, N, 4](v10)
    v11 = __vq_reverse[E, N, 4](v11)
    __vq_sort2[E, N](&v8, &v11)
    __vq_sort2[E, N](&v9, &v10)
    v14 = __vq_reverse[E, N, 4](v14)
    v15 = __vq_reverse[E, N, 4](v15)
    __vq_sort2[E, N](&v12, &v15)
    __vq_sort2[E, N](&v13, &v14)
    v1 = __vq_reverse[E, N, 4](v1)
    __vq_sort2[E, N](&v0, &v1)
    v3 = __vq_reverse[E, N, 4](v3)
    __vq_sort2[E, N](&v2, &v3)
    v5 = __vq_reverse[E, N, 4](v5)
    __vq_sort2[E, N](&v4, &v5)
    v7 = __vq_reverse[E, N, 4](v7)
    __vq_sort2[E, N](&v6, &v7)
    v9 = __vq_reverse[E, N, 4](v9)
    __vq_sort2[E, N](&v8, &v9)
    v11 = __vq_reverse[E, N, 4](v11)
    __vq_sort2[E, N](&v10, &v11)
    v13 = __vq_reverse[E, N, 4](v13)
    __vq_sort2[E, N](&v12, &v13)
    v15 = __vq_reverse[E, N, 4](v15)
    __vq_sort2[E, N](&v14, &v15)
    v0 = __vq_sort_in_row[E, N, 4, true](v0)
    v1 = __vq_sort_in_row[E, N, 4, true](v1)
    v2 = __vq_sort_in_row[E, N, 4, true](v2)
    v3 = __vq_sort_in_row[E, N, 4, true](v3)
    v4 = __vq_sort_in_row[E, N, 4, true](v4)
    v5 = __vq_sort_in_row[E, N, 4, true](v5)
    v6 = __vq_sort_in_row[E, N, 4, true](v6)
    v7 = __vq_sort_in_row[E, N, 4, true](v7)
    v8 = __vq_sort_in_row[E, N, 4, true](v8)
    v9 = __vq_sort_in_row[E, N, 4, true](v9)
    v10 = __vq_sort_in_row[E, N, 4, true](v10)
    v11 = __vq_sort_in_row[E, N, 4, true](v11)
    v12 = __vq_sort_in_row[E, N, 4, true](v12)
    v13 = __vq_sort_in_row[E, N, 4, true](v13)
    v14 = __vq_sort_in_row[E, N, 4, true](v14)
    v15 = __vq_sort_in_row[E, N, 4, true](v15)
    v0 = __vq_sort_in_row[E, N, 2, true](v0)
    v1 = __vq_sort_in_row[E, N, 2, true](v1)
    v2 = __vq_sort_in_row[E, N, 2, true](v2)
    v3 = __vq_sort_in_row[E, N, 2, true](v3)
    v4 = __vq_sort_in_row[E, N, 2, true](v4)
    v5 = __vq_sort_in_row[E, N, 2, true](v5)
    v6 = __vq_sort_in_row[E, N, 2, true](v6)
    v7 = __vq_sort_in_row[E, N, 2, true](v7)
    v8 = __vq_sort_in_row[E, N, 2, true](v8)
    v9 = __vq_sort_in_row[E, N, 2, true](v9)
    v10 = __vq_sort_in_row[E, N, 2, true](v10)
    v11 = __vq_sort_in_row[E, N, 2, true](v11)
    v12 = __vq_sort_in_row[E, N, 2, true](v12)
    v13 = __vq_sort_in_row[E, N, 2, true](v13)
    v14 = __vq_sort_in_row[E, N, 2, true](v14)
    v15 = __vq_sort_in_row[E, N, 2, true](v15)
    if N == 8usize {
        v8 = __vq_reverse[E, N, 8](v8)
        v9 = __vq_reverse[E, N, 8](v9)
        v10 = __vq_reverse[E, N, 8](v10)
        v11 = __vq_reverse[E, N, 8](v11)
        v12 = __vq_reverse[E, N, 8](v12)
        v13 = __vq_reverse[E, N, 8](v13)
        v14 = __vq_reverse[E, N, 8](v14)
        v15 = __vq_reverse[E, N, 8](v15)
        __vq_sort2[E, N](&v0, &v15)
        __vq_sort2[E, N](&v1, &v14)
        __vq_sort2[E, N](&v2, &v13)
        __vq_sort2[E, N](&v3, &v12)
        __vq_sort2[E, N](&v4, &v11)
        __vq_sort2[E, N](&v5, &v10)
        __vq_sort2[E, N](&v6, &v9)
        __vq_sort2[E, N](&v7, &v8)
        v4 = __vq_reverse[E, N, 8](v4)
        v5 = __vq_reverse[E, N, 8](v5)
        v6 = __vq_reverse[E, N, 8](v6)
        v7 = __vq_reverse[E, N, 8](v7)
        __vq_sort2[E, N](&v0, &v7)
        __vq_sort2[E, N](&v1, &v6)
        __vq_sort2[E, N](&v2, &v5)
        __vq_sort2[E, N](&v3, &v4)
        v12 = __vq_reverse[E, N, 8](v12)
        v13 = __vq_reverse[E, N, 8](v13)
        v14 = __vq_reverse[E, N, 8](v14)
        v15 = __vq_reverse[E, N, 8](v15)
        __vq_sort2[E, N](&v8, &v15)
        __vq_sort2[E, N](&v9, &v14)
        __vq_sort2[E, N](&v10, &v13)
        __vq_sort2[E, N](&v11, &v12)
        v2 = __vq_reverse[E, N, 8](v2)
        v3 = __vq_reverse[E, N, 8](v3)
        __vq_sort2[E, N](&v0, &v3)
        __vq_sort2[E, N](&v1, &v2)
        v6 = __vq_reverse[E, N, 8](v6)
        v7 = __vq_reverse[E, N, 8](v7)
        __vq_sort2[E, N](&v4, &v7)
        __vq_sort2[E, N](&v5, &v6)
        v10 = __vq_reverse[E, N, 8](v10)
        v11 = __vq_reverse[E, N, 8](v11)
        __vq_sort2[E, N](&v8, &v11)
        __vq_sort2[E, N](&v9, &v10)
        v14 = __vq_reverse[E, N, 8](v14)
        v15 = __vq_reverse[E, N, 8](v15)
        __vq_sort2[E, N](&v12, &v15)
        __vq_sort2[E, N](&v13, &v14)
        v1 = __vq_reverse[E, N, 8](v1)
        __vq_sort2[E, N](&v0, &v1)
        v3 = __vq_reverse[E, N, 8](v3)
        __vq_sort2[E, N](&v2, &v3)
        v5 = __vq_reverse[E, N, 8](v5)
        __vq_sort2[E, N](&v4, &v5)
        v7 = __vq_reverse[E, N, 8](v7)
        __vq_sort2[E, N](&v6, &v7)
        v9 = __vq_reverse[E, N, 8](v9)
        __vq_sort2[E, N](&v8, &v9)
        v11 = __vq_reverse[E, N, 8](v11)
        __vq_sort2[E, N](&v10, &v11)
        v13 = __vq_reverse[E, N, 8](v13)
        __vq_sort2[E, N](&v12, &v13)
        v15 = __vq_reverse[E, N, 8](v15)
        __vq_sort2[E, N](&v14, &v15)
        v0 = __vq_sort_in_row[E, N, 8, true](v0)
        v1 = __vq_sort_in_row[E, N, 8, true](v1)
        v2 = __vq_sort_in_row[E, N, 8, true](v2)
        v3 = __vq_sort_in_row[E, N, 8, true](v3)
        v4 = __vq_sort_in_row[E, N, 8, true](v4)
        v5 = __vq_sort_in_row[E, N, 8, true](v5)
        v6 = __vq_sort_in_row[E, N, 8, true](v6)
        v7 = __vq_sort_in_row[E, N, 8, true](v7)
        v8 = __vq_sort_in_row[E, N, 8, true](v8)
        v9 = __vq_sort_in_row[E, N, 8, true](v9)
        v10 = __vq_sort_in_row[E, N, 8, true](v10)
        v11 = __vq_sort_in_row[E, N, 8, true](v11)
        v12 = __vq_sort_in_row[E, N, 8, true](v12)
        v13 = __vq_sort_in_row[E, N, 8, true](v13)
        v14 = __vq_sort_in_row[E, N, 8, true](v14)
        v15 = __vq_sort_in_row[E, N, 8, true](v15)
        v0 = __vq_sort_in_row[E, N, 4, false](v0)
        v1 = __vq_sort_in_row[E, N, 4, false](v1)
        v2 = __vq_sort_in_row[E, N, 4, false](v2)
        v3 = __vq_sort_in_row[E, N, 4, false](v3)
        v4 = __vq_sort_in_row[E, N, 4, false](v4)
        v5 = __vq_sort_in_row[E, N, 4, false](v5)
        v6 = __vq_sort_in_row[E, N, 4, false](v6)
        v7 = __vq_sort_in_row[E, N, 4, false](v7)
        v8 = __vq_sort_in_row[E, N, 4, false](v8)
        v9 = __vq_sort_in_row[E, N, 4, false](v9)
        v10 = __vq_sort_in_row[E, N, 4, false](v10)
        v11 = __vq_sort_in_row[E, N, 4, false](v11)
        v12 = __vq_sort_in_row[E, N, 4, false](v12)
        v13 = __vq_sort_in_row[E, N, 4, false](v13)
        v14 = __vq_sort_in_row[E, N, 4, false](v14)
        v15 = __vq_sort_in_row[E, N, 4, false](v15)
        v0 = __vq_sort_in_row[E, N, 2, true](v0)
        v1 = __vq_sort_in_row[E, N, 2, true](v1)
        v2 = __vq_sort_in_row[E, N, 2, true](v2)
        v3 = __vq_sort_in_row[E, N, 2, true](v3)
        v4 = __vq_sort_in_row[E, N, 2, true](v4)
        v5 = __vq_sort_in_row[E, N, 2, true](v5)
        v6 = __vq_sort_in_row[E, N, 2, true](v6)
        v7 = __vq_sort_in_row[E, N, 2, true](v7)
        v8 = __vq_sort_in_row[E, N, 2, true](v8)
        v9 = __vq_sort_in_row[E, N, 2, true](v9)
        v10 = __vq_sort_in_row[E, N, 2, true](v10)
        v11 = __vq_sort_in_row[E, N, 2, true](v11)
        v12 = __vq_sort_in_row[E, N, 2, true](v12)
        v13 = __vq_sort_in_row[E, N, 2, true](v13)
        v14 = __vq_sort_in_row[E, N, 2, true](v14)
        v15 = __vq_sort_in_row[E, N, 2, true](v15)
    }
    __vq_store[E, N](v0, p, 0usize * N)
    __vq_store[E, N](v1, p, 1usize * N)
    __vq_store[E, N](v2, p, 2usize * N)
    __vq_store[E, N](v3, p, 3usize * N)
    __vq_store[E, N](v4, p, 4usize * N)
    __vq_store[E, N](v5, p, 5usize * N)
    __vq_store[E, N](v6, p, 6usize * N)
    __vq_store[E, N](v7, p, 7usize * N)
    __vq_store[E, N](v8, p, 8usize * N)
    __vq_store[E, N](v9, p, 9usize * N)
    __vq_store[E, N](v10, p, 10usize * N)
    __vq_store[E, N](v11, p, 11usize * N)
    __vq_store[E, N](v12, p, 12usize * N)
    __vq_store[E, N](v13, p, 13usize * N)
    __vq_store[E, N](v14, p, 14usize * N)
    __vq_store[E, N](v15, p, 15usize * N)
}

// The kinds of keys: how their bits map to signed integers in the same order.
comptime let __VQ_KEY_SIGNED: usize = 0
comptime let __VQ_KEY_UNSIGNED: usize = 1
/// In the order of `total_cmp`.
comptime let __VQ_KEY_FLOAT: usize = 2

// Each of these maps is its own inverse.
fn __vq_map[E: SimdElem, comptime N: usize, comptime KEY: usize](v: Simd[E, N]) -> Simd[E, N] {
    if KEY == __VQ_KEY_UNSIGNED {
        v ^ Simd[E, N].splat(__vq_least[E]())
    } else if KEY == __VQ_KEY_FLOAT {
        // A negative number with more in the other bits is smaller.
        let zero = Simd[E, N].splat(__vq_key[E](0i64))
        v ^ (v < zero).select(Simd[E, N].splat(__vq_most[E]()), zero)
    } else {
        v
    }
}

fn __vq_map_one[E: SimdElem, comptime KEY: usize](x: E) -> E {
    __vq_map[E, 4, KEY](Simd[E, 4].splat(x)).get(0)
}

fn __vq_map_all[E: SimdElem, comptime N: usize, comptime KEY: usize](p: *E, len: usize) {
    if KEY == __VQ_KEY_SIGNED {
        return
    }
    unsafe {
        var i = 0usize
        while i + N <= len {
            __vq_store[E, N](__vq_map[E, N, KEY](__vq_load[E, N](p, i)), p, i)
            i += N
        }
        while i < len {
            __ptr_write[E](p, i, __vq_map_one[E, KEY](__ptr_read[E](p, i)))
            i += 1usize
        }
    }
}

// Sorts the first `len` keys of a buffer that is filled up with the largest key to full rows.
@noinline unsafe fn __vq_sort_rows[E: SimdElem + Ord, comptime N: usize](buf: *E, len: usize) {
    if len <= 4usize * N {
        __vq_sort_4_rows[E, N](buf)
    } else if len <= 8usize * N {
        __vq_sort_8_rows[E, N](buf)
    } else if len <= 12usize * N {
        __vq_sort_12_rows[E, N](buf)
    } else {
        __vq_sort_16_rows[E, N](buf)
    }
}

// Whether `len > N` keys are sorted, without a branch for each.
unsafe fn __vq_is_sorted[E: SimdElem, comptime N: usize, comptime KEY: usize](p: *E, len: usize) -> bool {
    let last = len - N
    var falls = __vq_map[E, N, KEY](__vq_load[E, N](p, last)) < __vq_map[E, N, KEY](__vq_load[E, N](p, last - 1usize))
    var i = 0usize
    while i < last {
        falls = falls | (__vq_map[E, N, KEY](__vq_load[E, N](p, i + 1usize)) < __vq_map[E, N, KEY](__vq_load[E, N](p, i)))
        i += N
    }
    !falls.any()
}

// Sorts `len` keys, `N <= len <= M`, in a copy of `M`, a full number of rows.
unsafe fn __vq_sort_copy[E: SimdElem + Ord, comptime N: usize, comptime KEY: usize, comptime M: usize](p: *E, len: usize) {
    var mem: Array[E, M] = Array.filled(__vq_most[E]())
    let buf = ptr_of(&mem).cast[E]()
    let last = len - N
    var i = 0usize
    while i < last {
        __vq_store[E, N](__vq_map[E, N, KEY](__vq_load[E, N](p, i)), buf, i)
        i += N
    }
    __vq_store[E, N](__vq_map[E, N, KEY](__vq_load[E, N](p, last)), buf, last)
    if M == 16usize && __mem_size_of[E]() == 4usize {
        // The one network for `N`; `__vq_sort_rows` would bring the larger ones.
        __vq_sort_4_rows[E, N](buf)
    } else {
        __vq_sort_rows[E, N](buf, len)
    }
    i = 0usize
    while i < last {
        __vq_store[E, N](__vq_map[E, N, KEY](__vq_load[E, N](buf, i)), p, i)
        i += N
    }
    __vq_store[E, N](__vq_map[E, N, KEY](__vq_load[E, N](buf, last)), p, last)
}

// Sorts up to `16 * N` keys, but if `KEY` is not `__VQ_KEY_SIGNED`, more than `__vq_insertion`.
@noinline fn __vq_sort_short[E: SimdElem + Ord, comptime N: usize, comptime KEY: usize](p: *E, len: usize) {
    if len <= __vq_insertion[E]() {
        if KEY == __VQ_KEY_SIGNED && len >= 2usize {
            __ipn_insertion_sort_shift_left[E](p.addr(), 0usize, len, 1usize, fn(a: E, b: E) => a < b)
        }
        return
    }
    unsafe {
        // Half vectors for few keys, unless a full one has just 4 lanes.
        if N > 4usize && len <= 2usize * N {
            if !__vq_is_sorted[E, 4, KEY](p, len) {
                __vq_sort_copy[E, 4, KEY, 16](p, len)
            }
            return
        }
        if __vq_is_sorted[E, N, KEY](p, len) {
            return
        }
        if len <= 4usize * N {
            __vq_sort_copy[E, N, KEY, 4usize * N](p, len)
        } else {
            __vq_sort_copy[E, N, KEY, 16usize * N](p, len)
        }
    }
}

// Stores the keys of `v` below the pivot at `write`, and the others so that they end at
// `write + room`. Both stores may write a whole vector. Returns the number of keys below.
unsafe fn __vq_partition_vector[E: SimdElem, comptime N: usize](v: Simd[E, N], pivot: Simd[E, N], p: *E, write: usize, room: usize) -> usize {
    var bits = v
    let below = (v < pivot).to_bitmask()
    let order = if N == 4usize {
        __VQ_PARTITION_64[(below & 15u64).to_usize()]
    } else {
        // The shuffle reads the low 3 bits of a lane.
        let row = Simd[u32, 8].splat(__VQ_PARTITION_32[(below & 255u64).to_usize()])
        var lanes = row >> Simd[u32, 8].from(0u32, 4u32, 8u32, 12u32, 16u32, 20u32, 24u32, 28u32)
        __simd_load_u32x8(ptr_of(&lanes).addr())
    }
    let both = __simd_permute_u32x8(__simd_load_u32x8(ptr_of(&bits).addr()), order)
    let at = p.addr() + write * __mem_size_of[E]()
    __simd_store_u32x8(at, both)
    __simd_store_u32x8(at + (room - N) * __mem_size_of[E](), both)
    __popcnt_u32(below.wrapping_to_u32()).to_usize()
}

// Keys below the pivot to the front; returns their number. `len >= 2 * TURN` and `TURN == 4 * N`.
@noinline fn __vq_partition[E: SimdElem + Ord, comptime N: usize, comptime TURN: usize](p: *E, len: usize, pivot: E) -> usize {
    unsafe {
        let piv = Simd[E, N].splat(pivot)
        // The first and the last turn are kept here, so there is always room at both ends.
        var kept: Array[Simd[E, N], 8] = Array.filled(piv)
        for v in 0usize..__VQ_UNROLL {
            kept[v] = __vq_load[E, N](p, v * N)
            kept[v + __VQ_UNROLL] = __vq_load[E, N](p, len - TURN + v * N)
        }
        var read_l = TURN
        var read_r = len - TURN
        var write = 0usize
        // Free or unread places from `write` on.
        var room = len
        while read_r - read_l >= TURN {
            var from = read_l
            if read_l - write <= TURN {
                read_l += TURN
            } else {
                read_r -= TURN
                from = read_r
            }
            let v0 = __vq_load[E, N](p, from)
            let v1 = __vq_load[E, N](p, from + N)
            let v2 = __vq_load[E, N](p, from + 2usize * N)
            let v3 = __vq_load[E, N](p, from + 3usize * N)
            write += __vq_partition_vector[E, N](v0, piv, p, write, room)
            write += __vq_partition_vector[E, N](v1, piv, p, write, room - N)
            write += __vq_partition_vector[E, N](v2, piv, p, write, room - 2usize * N)
            write += __vq_partition_vector[E, N](v3, piv, p, write, room - 3usize * N)
            room -= TURN
        }
        // Less than one turn is unread. The loads may go into the free places behind it.
        var mem: Array[E, TURN] = Array.filled(pivot)
        let rest = ptr_of(&mem).cast[E]()
        let count = read_r - read_l
        for v in 0usize..__VQ_UNROLL {
            __vq_store[E, N](__vq_load[E, N](p, read_l + v * N), rest, v * N)
        }
        var i = 0usize
        while i + N <= count {
            write += __vq_partition_vector[E, N](__vq_load[E, N](rest, i), piv, p, write, room)
            room -= N
            i += N
        }
        while i < count {
            let x = __ptr_read[E](rest, i)
            __ptr_write[E](p, write, x)
            __ptr_write[E](p, write + room - 1usize, x)
            write += if x < pivot { 1usize } else { 0usize }
            room -= 1usize
            i += 1usize
        }
        for v in 0usize..8 {
            write += __vq_partition_vector[E, N](kept[v], piv, p, write, room)
            room -= N
        }
        write
    }
}

// `least`: no key is smaller. It is the pivot of an earlier partition, or the smallest key.
@noinline fn __vq_quicksort[E: SimdElem + Ord, comptime N: usize](p_in: *E, len_in: usize, limit_in: usize, least_in: E) {
    var p = p_in
    var len = len_in
    var limit = limit_in
    var least = least_in
    while len > __VQ_ROWS * N {
        if limit == 0usize {
            __ipn_heapsort[E](p.addr(), 0usize, len, fn(a: E, b: E) => a < b)
            return
        }
        limit -= 1usize
        let pivot = __ptr_read[E](p, __ipn_choose_pivot[E](p.addr(), 0usize, len, fn(a: E, b: E) => a < b))
        if pivot == least {
            // Nothing is below the pivot: split off the keys equal to it, which are then done.
            if pivot == __vq_most[E]() {
                return
            }
            let same = __vq_partition[E, N, 4usize * N](p, len, __vq_after[E](pivot))
            p = __ptr_offset[E](p, same)
            len -= same
            least = __vq_after[E](pivot)
        } else {
            let below = __vq_partition[E, N, 4usize * N](p, len, pivot)
            __vq_quicksort[E, N](p, below, limit, least)
            p = __ptr_offset[E](p, below)
            len -= below
            least = pivot
        }
    }
    __vq_sort_short[E, N, __VQ_KEY_SIGNED](p, len)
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
    __vq_sort_short[i64, __VQ_LANES_64, __VQ_KEY_SIGNED](ptr_of(&sample).cast[i64](), 64usize)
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

// Sorts keys of the kind `KEY`. Needs AVX2. Returns false, with nothing done, if `may_merge`
// and a merge sort is faster.
fn __vq_sort[E: SimdElem + Ord, comptime N: usize, comptime KEY: usize](ptr: usize, len: usize, may_merge: bool) -> bool {
    let p = Ptr[E].from_addr(ptr)
    if len <= __VQ_ROWS * N {
        __vq_sort_short[E, N, KEY](p, len)
        return true
    }
    if may_merge {
        let runs = __vq_few_runs[E, KEY](p, len)
        if runs != 0usize {
            return runs == 2usize
        }
    }
    if __vq_one_run[E, KEY](p, len) {
        return true
    }
    if __mem_size_of[E]() == 8usize && KEY != __VQ_KEY_FLOAT && __vq_radix_wins(p.cast[i64](), len) {
        __radix_sort_low22(ptr, len)
        return true
    }
    __vq_map_all[E, N, KEY](p, len)
    __vq_quicksort[E, N](p, len, 2usize * __floor_log2(len), __vq_least[E]())
    __vq_map_all[E, N, KEY](p, len)
    true
}

fn __vq_falls[E: SimdElem + Ord, comptime KEY: usize](p: *E, i: usize) -> bool {
    __vq_map_one[E, KEY](__ptr_read[E](p, i)) < __vq_map_one[E, KEY](__ptr_read[E](p, i - 1usize))
}

// Whether the keys were sorted, or falling and are now reversed. `len >= 2`.
fn __vq_one_run[E: SimdElem + Ord, comptime KEY: usize](p: *E, len: usize) -> bool {
    var i = 2usize
    if __vq_falls[E, KEY](p, 1usize) {
        while i < len && __vq_falls[E, KEY](p, i) {
            i += 1usize
        }
        if i == len {
            __sort_reverse[E](p.addr(), 0usize, len)
        }
    } else {
        while i < len && !__vq_falls[E, KEY](p, i) {
            i += 1usize
        }
    }
    i == len
}

// Whether the keys are a few sorted runs, as after `push` or `extend` on a sorted list, but for a
// short end: then a merge sort is up to 7 times faster than a quicksort. Random keys stop this
// after a few.
// Returns 0 if not, 1 if so, and 2 if the keys are sorted.
fn __vq_few_runs[E: SimdElem + Ord, comptime KEY: usize](p: *E, len: usize) -> usize {
    let wide = __mem_size_of[E]() == 8usize
    // As a quicksort of 32-bit keys is faster, a merge pays off for fewer and longer runs.
    if len < (if wide { 200usize } else { 10000usize }) {
        return 0usize
    }
    let most = if wide {
        if len < 20000usize { 2usize } else if len < 1000000usize { 4usize } else { 8usize }
    } else if len < 1000000usize {
        2usize
    } else {
        3usize
    }
    var falls = 0usize
    var i = 1usize
    while i < len {
        if __vq_falls[E, KEY](p, i) {
            falls += 1usize
            if falls == most {
                return if i >= len / 8usize * 7usize { 1usize } else { 0usize }
            }
        }
        i += 1usize
    }
    if falls == 0usize { 2usize } else { 1usize }
}

// Internal entrypoints used by tests: `len` keys from `from` on, with heapsort after `limit`
// partitions in a row.
fn __vq_sort_part[E: SimdElem + Ord, comptime N: usize](inout s: SliceMut[E], from: usize, len: usize, limit: usize) {
    assert(from <= s.len() && len <= s.len() - from)
    let p = __ptr_offset[E](Ptr[E].from_addr(__slice_mut_ptr[E](s)), from)
    if __simd_has_avx2() {
        __vq_quicksort[E, N](p, len, limit, __vq_least[E]())
    } else {
        __ipnsort_by[E](p.addr(), len, fn(a: E, b: E) => a < b)
    }
}

pub fn __vq_sort_part_i64(inout s: SliceMut[i64], from: usize, len: usize, limit: usize) {
    __vq_sort_part[i64, __VQ_LANES_64](&s, from, len, limit)
}

pub fn __vq_sort_part_i32(inout s: SliceMut[i32], from: usize, len: usize, limit: usize) {
    __vq_sort_part[i32, __VQ_LANES_32](&s, from, len, limit)
}
