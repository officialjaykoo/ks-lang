// Modern standard-library sorting for `SliceMut[T]` and `List[T]`:
// - Unstable (`sort_unstable`, `sort_unstable_by`): ipnsort ported from Rust's
//   `core::slice::sort::unstable` (dual-licensed MIT / Apache-2.0, Lukas Bergdoll &
//   Orson Peters). An optional AVX2 SIMD quicksort for `u64`/`i64`/`u32`/`i32`
//   (ported from Intel `x86-simd-sort`, BSD-3-Clause) lives in `std/sort_simd.ks`
//   and is off by default.
// - Stable (`sort`, `sort_by`): driftsort ported from Rust's
//   `core::slice::sort::stable` (`drift.rs`, `merge.rs`, `quicksort.rs`,
//   `smallsort.rs`, `mod.rs`; dual-licensed MIT / Apache-2.0, Lukas Bergdoll &
//   Orson Peters). Adaptive natural runs + branchless stable quicksort with
//   equal-element fast path + bidirectional merge + stable sorting networks.
// All inner loops use prelude memory intrinsics so there are zero bounds checks.

fn __sort_lt[T](ptr: usize, i: usize, j: usize, cmp: fn(T, T) -> bool) -> bool {
    let a = __mem_read[T](ptr, i)
    let b = __mem_read[T](ptr, j)
    let res = cmp(a, b)
    __mem_forget[T](move a)
    __mem_forget[T](move b)
    res
}

fn __sort_swap[T](ptr: usize, i: usize, j: usize) {
    let a = __mem_read[T](ptr, i)
    let b = __mem_read[T](ptr, j)
    __mem_write[T](ptr, i, move b)
    __mem_write[T](ptr, j, move a)
}

fn __sort_reverse[T](ptr: usize, lo: usize, hi: usize) {
    if hi <= lo + 1usize {
        return
    }
    var l = lo
    var r = hi - 1usize
    while l < r {
        __sort_swap[T](ptr, l, r)
        l += 1usize
        r -= 1usize
    }
}

// Strictly stable shift-based insertion sort on `[lo, hi)`.
fn __insertion_sort[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) {
    if hi <= lo + 1usize {
        return
    }
    var i = lo + 1usize
    while i < hi {
        if __sort_lt[T](ptr, i, i - 1usize, cmp) {
            let val = __mem_read[T](ptr, i)
            var hole = i
            while hole > lo {
                let prev = __mem_read[T](ptr, hole - 1usize)
                let less = cmp(val, prev)
                if less {
                    __mem_write[T](ptr, hole, move prev)
                    hole -= 1usize
                } else {
                    __mem_forget[T](move prev)
                    break
                }
            }
            __mem_write[T](ptr, hole, move val)
        }
        i += 1usize
    }
}

// ---------------------------------------------------------------------------
// Unstable ipnsort (ported from Rust's `core::slice::sort::unstable`, MIT/Apache-2.0)
// ---------------------------------------------------------------------------

// Heapsort fallback on `[lo, hi)` guaranteeing O(n log n) worst case (marked cold+noinline).
fn __ipn_sift_down[T](ptr: usize, lo: usize, start: usize, end: usize, cmp: fn(T, T) -> bool) {
    var root = start
    while root * 2usize + 1usize < end {
        var child = root * 2usize + 1usize
        if child + 1usize < end && __sort_lt[T](ptr, lo + child, lo + child + 1usize, cmp) {
            child += 1usize
        }
        if __sort_lt[T](ptr, lo + root, lo + child, cmp) {
            __sort_swap[T](ptr, lo + root, lo + child)
            root = child
        } else {
            return
        }
    }
}

fn __ipn_heapsort[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) {
    let n = hi - lo
    if n <= 1usize {
        return
    }
    var i = n / 2usize
    while i > 0usize {
        i -= 1usize
        __ipn_sift_down[T](ptr, lo, i, n, cmp)
    }
    var end = n
    while end > 1usize {
        end -= 1usize
        __sort_swap[T](ptr, lo, lo + end)
        __ipn_sift_down[T](ptr, lo, 0usize, end, cmp)
    }
}

// Pivot selection: recursive pseudomedian of 3 approximating sqrt(n) samples.
// PSEUDO_MEDIAN_REC_THRESHOLD = 64 (matches Rust `shared/pivot.rs`).
fn __ipn_median3[T](ptr: usize, a: usize, b: usize, c: usize, cmp: fn(T, T) -> bool) -> usize {
    let x = __sort_lt[T](ptr, a, b, cmp)
    let y = __sort_lt[T](ptr, a, c, cmp)
    if x == y {
        let z = __sort_lt[T](ptr, b, c, cmp)
        if z != x { c } else { b }
    } else {
        a
    }
}

fn __ipn_median3_rec[T](ptr: usize, a: usize, b: usize, c: usize, n: usize, cmp: fn(T, T) -> bool) -> usize {
    var ma = a
    var mb = b
    var mc = c
    if n * 8usize >= 64usize {
        let n8 = n / 8usize
        ma = __ipn_median3_rec[T](ptr, ma, ma + n8 * 4usize, ma + n8 * 7usize, n8, cmp)
        mb = __ipn_median3_rec[T](ptr, mb, mb + n8 * 4usize, mb + n8 * 7usize, n8, cmp)
        mc = __ipn_median3_rec[T](ptr, mc, mc + n8 * 4usize, mc + n8 * 7usize, n8, cmp)
    }
    __ipn_median3[T](ptr, ma, mb, mc, cmp)
}

fn __ipn_choose_pivot[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) -> usize {
    let len = hi - lo
    let len_div_8 = len / 8usize
    let a = lo
    let b = lo + len_div_8 * 4usize
    let c = lo + len_div_8 * 7usize
    if len < 64usize {
        __ipn_median3[T](ptr, a, b, c, cmp)
    } else {
        __ipn_median3_rec[T](ptr, a, b, c, len_div_8, cmp)
    }
}

// Small-sort primitives (matches Rust `shared/smallsort.rs`).
fn __ipn_insertion_sort_shift_left[T](ptr: usize, lo: usize, hi: usize, offset: usize, cmp: fn(T, T) -> bool) {
    var tail = lo + offset
    while tail < hi {
        if __sort_lt[T](ptr, tail, tail - 1usize, cmp) {
            let tmp = __mem_read[T](ptr, tail)
            var dst = tail
            var sift = tail - 1usize
            while true {
                let sv = __mem_read[T](ptr, sift)
                __mem_write[T](ptr, dst, move sv)
                dst = sift
                if sift == lo {
                    break
                }
                sift -= 1usize
                let pv = __mem_read[T](ptr, sift)
                let lt = cmp(tmp, pv)
                __mem_forget[T](move pv)
                if !lt {
                    break
                }
            }
            __mem_write[T](ptr, dst, move tmp)
        }
        tail += 1usize
    }
}

fn __ipn_swap_if_less[T](ptr: usize, base: usize, a_pos: usize, b_pos: usize, cmp: fn(T, T) -> bool) {
    let ia = base + a_pos
    let ib = base + b_pos
    let va = __mem_read[T](ptr, ia)
    let vb = __mem_read[T](ptr, ib)
    let should_swap = cmp(vb, va)
    __mem_forget[T](move va)
    __mem_forget[T](move vb)
    let a_src = if should_swap { ib } else { ia }
    let b_src = if should_swap { ia } else { ib }
    let new_a = __mem_read[T](ptr, a_src)
    let new_b = __mem_read[T](ptr, b_src)
    __mem_write[T](ptr, ia, move new_a)
    __mem_write[T](ptr, ib, move new_b)
}

// Optimal 9-element sorting network (25 compare-exchanges).
fn __ipn_sort9_optimal[T](ptr: usize, base: usize, cmp: fn(T, T) -> bool) {
    __ipn_swap_if_less[T](ptr, base, 0usize, 3usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 1usize, 7usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 2usize, 5usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 4usize, 8usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 0usize, 7usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 2usize, 4usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 3usize, 8usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 5usize, 6usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 0usize, 2usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 1usize, 3usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 4usize, 5usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 7usize, 8usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 1usize, 4usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 3usize, 6usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 5usize, 7usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 0usize, 1usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 2usize, 4usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 3usize, 5usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 6usize, 8usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 2usize, 3usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 4usize, 5usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 6usize, 7usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 1usize, 2usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 3usize, 4usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 5usize, 6usize, cmp)
}

// Optimal 13-element sorting network (45 compare-exchanges).
fn __ipn_sort13_optimal[T](ptr: usize, base: usize, cmp: fn(T, T) -> bool) {
    __ipn_swap_if_less[T](ptr, base, 0usize, 12usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 1usize, 10usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 2usize, 9usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 3usize, 7usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 5usize, 11usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 6usize, 8usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 1usize, 6usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 2usize, 3usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 4usize, 11usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 7usize, 9usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 8usize, 10usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 0usize, 4usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 1usize, 2usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 3usize, 6usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 7usize, 8usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 9usize, 10usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 11usize, 12usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 4usize, 6usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 5usize, 9usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 8usize, 11usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 10usize, 12usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 0usize, 5usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 3usize, 8usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 4usize, 7usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 6usize, 11usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 9usize, 10usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 0usize, 1usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 2usize, 5usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 6usize, 9usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 7usize, 8usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 10usize, 11usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 1usize, 3usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 2usize, 4usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 5usize, 6usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 9usize, 10usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 1usize, 2usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 3usize, 4usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 5usize, 7usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 6usize, 8usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 2usize, 3usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 4usize, 5usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 6usize, 7usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 8usize, 9usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 3usize, 4usize, cmp)
    __ipn_swap_if_less[T](ptr, base, 5usize, 6usize, cmp)
}

// Branchless bidirectional merge of `src[..len/2]` and `src[len/2..len]` into `dst`.
fn __ipn_bidirectional_merge[T](src: usize, len: usize, dst: usize, cmp: fn(T, T) -> bool) {
    let len_div_2 = len / 2usize
    var left: usize = 0usize
    var right = len_div_2
    var d: usize = 0usize
    var left_rev = len_div_2 - 1usize
    var right_rev = len - 1usize
    var d_rev = len - 1usize

    var k: usize = 0usize
    while k < len_div_2 {
        // merge_up
        let lv = __mem_read[T](src, left)
        let rv = __mem_read[T](src, right)
        let is_l = !cmp(rv, lv)
        __mem_forget[T](move lv)
        __mem_forget[T](move rv)
        let up_src = if is_l { left } else { right }
        let up_val = __mem_read[T](src, up_src)
        __mem_write[T](dst, d, move up_val)
        left += if is_l { 1usize } else { 0usize }
        right += if is_l { 0usize } else { 1usize }
        d += 1usize

        // merge_down
        let lvr = __mem_read[T](src, left_rev)
        let rvr = __mem_read[T](src, right_rev)
        let is_lr = !cmp(rvr, lvr)
        __mem_forget[T](move lvr)
        __mem_forget[T](move rvr)
        let dn_src = if is_lr { right_rev } else { left_rev }
        let dn_val = __mem_read[T](src, dn_src)
        __mem_write[T](dst, d_rev, move dn_val)
        right_rev -= if is_lr { 1usize } else { 0usize }
        left_rev -= if is_lr { 0usize } else { 1usize }
        d_rev -= 1usize

        k += 1usize
    }

    let left_end = left_rev + 1usize
    if __bit_and_u64(len.to_u64(), 1u64) != 0u64 {
        let left_nonempty = left < left_end
        let last_src = if left_nonempty { left } else { right }
        let last_val = __mem_read[T](src, last_src)
        __mem_write[T](dst, d, move last_val)
    }
}

// Network small-sort for small types (`size <= 8`, threshold 32).
fn __ipn_small_sort_network[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) {
    let len = hi - lo
    if len < 2usize {
        return
    }
    let len_div_2 = len / 2usize
    let no_merge = len < 18usize
    var r_lo = lo
    var r_hi = if no_merge { hi } else { lo + len_div_2 }

    while true {
        let r_len = r_hi - r_lo
        let presorted = if r_len >= 13usize {
            __ipn_sort13_optimal[T](ptr, r_lo, cmp)
            13usize
        } else if r_len >= 9usize {
            __ipn_sort9_optimal[T](ptr, r_lo, cmp)
            9usize
        } else {
            1usize
        }
        __ipn_insertion_sort_shift_left[T](ptr, r_lo, r_hi, presorted, cmp)
        if no_merge || r_lo != lo {
            break
        }
        r_lo = lo + len_div_2
        r_hi = hi
    }

    if !no_merge {
        var scratch_buf: Array[u64, 32] = Array.filled(0u64)
        let scratch = ptr_of(&scratch_buf).cast[u8]().addr()
        let base_addr = ptr + lo * __mem_size_of[T]()
        __ipn_bidirectional_merge[T](base_addr, len, scratch, cmp)
        __mem_copy_nonoverlapping[T](scratch, base_addr, len)
    }
}

// Branchless cyclic Lomuto partition (matches Rust `partition_lomuto_branchless_cyclic`).
fn __ipn_partition_lomuto[T](base_ptr: usize, len: usize, pivot_ptr: usize, cmp: fn(T, T) -> bool) -> usize {
    if len == 0usize {
        return 0usize
    }
    let gap_val = __mem_read[T](base_ptr, 0usize)
    var gap_pos: usize = 0usize
    var num_lt: usize = 0usize
    var right: usize = 1usize

    let unroll_len = if __mem_size_of[T]() <= 16usize { 2usize } else { 1usize }
    let unroll_end = len - (unroll_len - 1usize)
    while right < unroll_end {
        if unroll_len == 2usize {
            // Step 1
            let rv1 = __mem_read[T](base_ptr, right)
            let pv1 = __mem_read[T](pivot_ptr, 0usize)
            let lt1 = cmp(rv1, pv1)
            __mem_forget[T](move pv1)
            let lv1 = __mem_read[T](base_ptr, num_lt)
            __mem_write[T](base_ptr, gap_pos, move lv1)
            __mem_write[T](base_ptr, num_lt, move rv1)
            gap_pos = right
            num_lt += if lt1 { 1usize } else { 0usize }
            right += 1usize

            // Step 2
            let rv2 = __mem_read[T](base_ptr, right)
            let pv2 = __mem_read[T](pivot_ptr, 0usize)
            let lt2 = cmp(rv2, pv2)
            __mem_forget[T](move pv2)
            let lv2 = __mem_read[T](base_ptr, num_lt)
            __mem_write[T](base_ptr, gap_pos, move lv2)
            __mem_write[T](base_ptr, num_lt, move rv2)
            gap_pos = right
            num_lt += if lt2 { 1usize } else { 0usize }
            right += 1usize
        } else {
            let rv = __mem_read[T](base_ptr, right)
            let pv = __mem_read[T](pivot_ptr, 0usize)
            let lt = cmp(rv, pv)
            __mem_forget[T](move pv)
            let lv = __mem_read[T](base_ptr, num_lt)
            __mem_write[T](base_ptr, gap_pos, move lv)
            __mem_write[T](base_ptr, num_lt, move rv)
            gap_pos = right
            num_lt += if lt { 1usize } else { 0usize }
            right += 1usize
        }
    }
    if right < len {
        let rv = __mem_read[T](base_ptr, right)
        let pv = __mem_read[T](pivot_ptr, 0usize)
        let lt = cmp(rv, pv)
        __mem_forget[T](move pv)
        let lv = __mem_read[T](base_ptr, num_lt)
        __mem_write[T](base_ptr, gap_pos, move lv)
        __mem_write[T](base_ptr, num_lt, move rv)
        gap_pos = right
        num_lt += if lt { 1usize } else { 0usize }
    }
    // Finalize cyclic permutation with saved `gap_val`.
    let pv_end = __mem_read[T](pivot_ptr, 0usize)
    let lt_end = cmp(gap_val, pv_end)
    __mem_forget[T](move pv_end)
    let lv_end = __mem_read[T](base_ptr, num_lt)
    __mem_write[T](base_ptr, gap_pos, move lv_end)
    __mem_write[T](base_ptr, num_lt, move gap_val)
    num_lt += if lt_end { 1usize } else { 0usize }
    num_lt
}

// Flipped branchless cyclic Lomuto partition (`!cmp(pivot, elem)`) for equal-element filtering.
fn __ipn_partition_lomuto_eq[T](base_ptr: usize, len: usize, pivot_ptr: usize, cmp: fn(T, T) -> bool) -> usize {
    if len == 0usize {
        return 0usize
    }
    let gap_val = __mem_read[T](base_ptr, 0usize)
    var gap_pos: usize = 0usize
    var num_lt: usize = 0usize
    var right: usize = 1usize
    while right < len {
        let rv = __mem_read[T](base_ptr, right)
        let pv = __mem_read[T](pivot_ptr, 0usize)
        let le = !cmp(pv, rv)
        __mem_forget[T](move pv)
        let lv = __mem_read[T](base_ptr, num_lt)
        __mem_write[T](base_ptr, gap_pos, move lv)
        __mem_write[T](base_ptr, num_lt, move rv)
        gap_pos = right
        num_lt += if le { 1usize } else { 0usize }
        right += 1usize
    }
    let pv_end = __mem_read[T](pivot_ptr, 0usize)
    let le_end = !cmp(pv_end, gap_val)
    __mem_forget[T](move pv_end)
    let lv_end = __mem_read[T](base_ptr, num_lt)
    __mem_write[T](base_ptr, gap_pos, move lv_end)
    __mem_write[T](base_ptr, num_lt, move gap_val)
    num_lt += if le_end { 1usize } else { 0usize }
    num_lt
}

// Branchy Hoare partition for large types (`size > 96`, marked cold+noinline).
fn __ipn_partition_hoare_slow[T](base_ptr: usize, len: usize, pivot_ptr: usize, cmp: fn(T, T) -> bool) -> usize {
    if len == 0usize {
        return 0usize
    }
    var left: usize = 0usize
    var right = len
    while true {
        while left < right {
            let lv = __mem_read[T](base_ptr, left)
            let pv = __mem_read[T](pivot_ptr, 0usize)
            let lt = cmp(lv, pv)
            __mem_forget[T](move lv)
            __mem_forget[T](move pv)
            if !lt {
                break
            }
            left += 1usize
        }
        while left < right {
            right -= 1usize
            let rv = __mem_read[T](base_ptr, right)
            let pv = __mem_read[T](pivot_ptr, 0usize)
            let lt = cmp(rv, pv)
            __mem_forget[T](move rv)
            __mem_forget[T](move pv)
            if lt {
                break
            }
        }
        if left >= right {
            break
        }
        __sort_swap[T](base_ptr, left, right)
        left += 1usize
    }
    left
}

fn __ipn_partition[T](ptr: usize, lo: usize, hi: usize, pivot_pos: usize, cmp: fn(T, T) -> bool) -> usize {
    let len = hi - lo
    if len == 0usize {
        return 0usize
    }
    __sort_swap[T](ptr, lo, pivot_pos)
    let elem_sz = __mem_size_of[T]()
    let pivot_ptr = ptr + lo * elem_sz
    let rest_ptr = pivot_ptr + elem_sz
    let rest_len = len - 1usize
    let num_lt = if elem_sz <= 96usize {
        __ipn_partition_lomuto[T](rest_ptr, rest_len, pivot_ptr, cmp)
    } else {
        __ipn_partition_hoare_slow[T](rest_ptr, rest_len, pivot_ptr, cmp)
    }
    __sort_swap[T](ptr, lo, lo + num_lt)
    num_lt
}

fn __ipn_partition_eq[T](ptr: usize, lo: usize, hi: usize, pivot_pos: usize, cmp: fn(T, T) -> bool) -> usize {
    let len = hi - lo
    if len == 0usize {
        return 0usize
    }
    __sort_swap[T](ptr, lo, pivot_pos)
    let elem_sz = __mem_size_of[T]()
    let pivot_ptr = ptr + lo * elem_sz
    let rest_ptr = pivot_ptr + elem_sz
    let rest_len = len - 1usize
    let num_lt = __ipn_partition_lomuto_eq[T](rest_ptr, rest_len, pivot_ptr, cmp)
    __sort_swap[T](ptr, lo, lo + num_lt)
    num_lt
}

fn __floor_log2(n: usize) -> usize {
    var x = n
    var r: usize = 0usize
    while x > 1usize {
        x = x / 2usize
        r += 1usize
    }
    r
}

// Main recursive ipnsort quicksort loop (matches Rust `unstable/quicksort.rs`).
fn __ipn_quicksort[T](ptr: usize, lo_in: usize, hi_in: usize, has_anc_in: bool, limit_in: usize, cmp: fn(T, T) -> bool) {
    var lo = lo_in
    var hi = hi_in
    var has_anc = has_anc_in
    var limit = limit_in
    let small_thresh = if __mem_size_of[T]() <= 8usize { 32usize } else { 16usize }
    while true {
        let len = hi - lo
        if len <= small_thresh {
            if __mem_size_of[T]() <= 8usize {
                __ipn_small_sort_network[T](ptr, lo, hi, cmp)
            } else if len >= 2usize {
                __ipn_insertion_sort_shift_left[T](ptr, lo, hi, 1usize, cmp)
            }
            return
        }
        if limit == 0usize {
            __ipn_heapsort[T](ptr, lo, hi, cmp)
            return
        }
        limit -= 1usize

        let pivot_pos = __ipn_choose_pivot[T](ptr, lo, hi, cmp)
        if has_anc && !__sort_lt[T](ptr, lo - 1usize, pivot_pos, cmp) {
            let num_lt = __ipn_partition_eq[T](ptr, lo, hi, pivot_pos, cmp)
            lo = lo + num_lt + 1usize
            has_anc = false
            continue
        }

        let num_lt = __ipn_partition[T](ptr, lo, hi, pivot_pos, cmp)
        let pivot_final = lo + num_lt
        __ipn_quicksort[T](ptr, lo, pivot_final, has_anc, limit, cmp)
        lo = pivot_final + 1usize
        has_anc = true
    }
}

// Outlined ipnsort entrypoint (marked noinline, matches Rust `unstable/mod.rs::ipnsort`).
fn __ipn_sort_main[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    // Existing sorted/reversed run detection.
    var run_len: usize = 2usize
    var was_reversed = false
    if __sort_lt[T](ptr, 1usize, 0usize, cmp) {
        was_reversed = true
        while run_len < len && __sort_lt[T](ptr, run_len, run_len - 1usize, cmp) {
            run_len += 1usize
        }
    } else {
        while run_len < len && !__sort_lt[T](ptr, run_len, run_len - 1usize, cmp) {
            run_len += 1usize
        }
    }
    if run_len == len {
        if was_reversed {
            __sort_reverse[T](ptr, 0usize, len)
        }
        return
    }
    let limit = 2usize * __floor_log2(len)
    __ipn_quicksort[T](ptr, 0usize, len, false, limit, cmp)
}

fn __ipnsort_by[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    if len < 2usize {
        return
    }
    if len <= 20usize {
        __ipn_insertion_sort_shift_left[T](ptr, 0usize, len, 1usize, cmp)
        return
    }
    __ipn_sort_main[T](ptr, len, cmp)
}

// ---------------------------------------------------------------------------
// Stable driftsort (ported from Rust's `core::slice::sort::stable`, MIT/Apache-2.0,
// Lukas Bergdoll & Orson Peters: smallsort.rs, merge.rs, quicksort.rs, drift.rs, mod.rs)
// ---------------------------------------------------------------------------

// --- stable/smallsort.rs ---

// Strictly stable 4-element sorting network (5 comparisons, branchless) from `src` -> `dst`.
fn __drift_sort4_stable[T](src_ptr: usize, dst_ptr: usize, cmp: fn(T, T) -> bool) {
    let c1 = __sort_lt[T](src_ptr, 1usize, 0usize, cmp)
    let a0 = if c1 { 1usize } else { 0usize }
    let a1 = if c1 { 0usize } else { 1usize }
    let c2 = __sort_lt[T](src_ptr, 3usize, 2usize, cmp)
    let b0 = if c2 { 3usize } else { 2usize }
    let b1 = if c2 { 2usize } else { 3usize }

    let c3 = __sort_lt[T](src_ptr, b0, a0, cmp)
    let c4 = __sort_lt[T](src_ptr, b1, a1, cmp)
    let o0 = if c3 { b0 } else { a0 }
    let o3 = if c4 { a1 } else { b1 }
    // Preserve stability order on ties: `m0` is always earlier than `m1` in original order.
    let m0 = if c3 { a0 } else if c4 { b0 } else { a1 }
    let m1 = if c3 { if c4 { b1 } else { a1 } } else { if c4 { b1 } else { b0 } }
    let c5 = __sort_lt[T](src_ptr, m1, m0, cmp)
    let o1 = if c5 { m1 } else { m0 }
    let o2 = if c5 { m0 } else { m1 }

    let v0 = __mem_read[T](src_ptr, o0)
    let v1 = __mem_read[T](src_ptr, o1)
    let v2 = __mem_read[T](src_ptr, o2)
    let v3 = __mem_read[T](src_ptr, o3)
    __mem_write[T](dst_ptr, 0usize, move v0)
    __mem_write[T](dst_ptr, 1usize, move v1)
    __mem_write[T](dst_ptr, 2usize, move v2)
    __mem_write[T](dst_ptr, 3usize, move v3)
}

// --- stable/merge.rs ---

// Branchless bidirectional stable merge of sorted `src[0..mid]` and `src[mid..len]` into `dst[0..len]`.
fn __drift_bidirectional_merge[T](
    src_ptr: usize,
    len: usize,
    mid: usize,
    dst_ptr: usize,
    cmp: fn(T, T) -> bool,
) {
    let elem_sz = __mem_size_of[T]()
    var left: usize = 0usize
    var right = mid
    var left_rev = mid - 1usize
    var right_rev = len - 1usize
    var out: usize = 0usize
    var out_rev = len - 1usize

    // Main 2-way loop: each iteration merges 1 element from the front and 1 from the back
    // with independent branchless selections (2x ILP).
    while left < left_rev && right < right_rev {
        let take_l = !__sort_lt[T](src_ptr, right, left, cmp)
        let src_f = if take_l { left } else { right }
        let vf = __mem_read[T](src_ptr, src_f)
        __mem_write[T](dst_ptr, out, move vf)
        left += if take_l { 1usize } else { 0usize }
        right += if take_l { 0usize } else { 1usize }
        out += 1usize

        let take_l_rev = __sort_lt[T](src_ptr, right_rev, left_rev, cmp)
        let src_b = if take_l_rev { left_rev } else { right_rev }
        let vb = __mem_read[T](src_ptr, src_b)
        __mem_write[T](dst_ptr, out_rev, move vb)
        left_rev -= if take_l_rev { 1usize } else { 0usize }
        right_rev -= if take_l_rev { 0usize } else { 1usize }
        out_rev -= 1usize
    }

    // Finish remaining elements from the front.
    while left <= left_rev && right <= right_rev {
        let take_l = !__sort_lt[T](src_ptr, right, left, cmp)
        let src_f = if take_l { left } else { right }
        let vf = __mem_read[T](src_ptr, src_f)
        __mem_write[T](dst_ptr, out, move vf)
        left += if take_l { 1usize } else { 0usize }
        right += if take_l { 0usize } else { 1usize }
        out += 1usize
    }
    if left <= left_rev {
        __mem_copy_nonoverlapping[T](src_ptr + left * elem_sz, dst_ptr + out * elem_sz, left_rev - left + 1usize)
    } else if right <= right_rev {
        __mem_copy_nonoverlapping[T](src_ptr + right * elem_sz, dst_ptr + out * elem_sz, right_rev - right + 1usize)
    }
}

// Sorts `v[0..8]` stably using `scratch[0..8]` via two `sort4_stable` + `bidirectional_merge`.
fn __drift_sort8_stable[T](v_ptr: usize, scratch_ptr: usize, cmp: fn(T, T) -> bool) {
    let elem_sz = __mem_size_of[T]()
    __drift_sort4_stable[T](v_ptr, scratch_ptr, cmp)
    __drift_sort4_stable[T](v_ptr + 4usize * elem_sz, scratch_ptr + 4usize * elem_sz, cmp)
    __drift_bidirectional_merge[T](scratch_ptr, 8usize, 4usize, v_ptr, cmp)
}

// Stable small sort (matches Rust `stable/smallsort.rs::small_sort_network` / fallback).
fn __drift_small_sort[T](v_ptr: usize, scratch_ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    if len < 2usize {
        return
    }
    let elem_sz = __mem_size_of[T]()
    if elem_sz > 16usize || len < 4usize {
        __ipn_insertion_sort_shift_left[T](v_ptr, 0usize, len, 1usize, cmp)
        return
    }
    if len < 8usize {
        __drift_sort4_stable[T](v_ptr, scratch_ptr, cmp)
        __mem_copy_nonoverlapping[T](scratch_ptr, v_ptr, 4usize)
        __ipn_insertion_sort_shift_left[T](v_ptr, 0usize, len, 4usize, cmp)
        return
    }
    if len < 18usize {
        __drift_sort8_stable[T](v_ptr, scratch_ptr, cmp)
        __ipn_insertion_sort_shift_left[T](v_ptr, 0usize, len, 8usize, cmp)
        return
    }
    // 18 <= len <= 32: split into two halves, sort each into `scratch`, then bidirectional merge into `v`.
    let half = len / 2usize
    let v_right = v_ptr + half * elem_sz
    let s_right = scratch_ptr + half * elem_sz
    let r_len = len - half
    __drift_sort8_stable[T](v_ptr, scratch_ptr, cmp)
    __ipn_insertion_sort_shift_left[T](v_ptr, 0usize, half, 8usize, cmp)
    __mem_copy_nonoverlapping[T](v_ptr, scratch_ptr, half)
    __drift_sort8_stable[T](v_right, s_right, cmp)
    __ipn_insertion_sort_shift_left[T](v_right, 0usize, r_len, 8usize, cmp)
    __mem_copy_nonoverlapping[T](v_right, s_right, r_len)
    __drift_bidirectional_merge[T](scratch_ptr, len, half, v_ptr, cmp)
}

// Merges sorted adjacent runs `v[0..mid]` and `v[mid..len]` stably using `scratch[0..len]`.
fn __drift_merge[T](
    v_ptr: usize,
    len: usize,
    mid: usize,
    scratch_ptr: usize,
    cmp: fn(T, T) -> bool,
) {
    if mid == 0usize || mid == len {
        return
    }
    if !__sort_lt[T](v_ptr, mid, mid - 1usize, cmp) {
        return
    }
    let l_len = mid
    let r_len = len - mid
    let elem_sz = __mem_size_of[T]()
    // When one side is much smaller (< 25% of total), copy only the shorter side into scratch.
    if l_len * 4usize < len {
        __mem_copy_nonoverlapping[T](v_ptr, scratch_ptr, l_len)
        var li: usize = 0usize
        var ri = mid
        var dst: usize = 0usize
        while li < l_len && ri < len {
            let lv = __mem_read[T](scratch_ptr, li)
            let rv = __mem_read[T](v_ptr, ri)
            let right_smaller = cmp(rv, lv)
            if right_smaller {
                __mem_forget[T](move lv)
                __mem_write[T](v_ptr, dst, move rv)
                ri += 1usize
            } else {
                __mem_forget[T](move rv)
                __mem_write[T](v_ptr, dst, move lv)
                li += 1usize
            }
            dst += 1usize
        }
        if li < l_len {
            __mem_copy_nonoverlapping[T](scratch_ptr + li * elem_sz, v_ptr + dst * elem_sz, l_len - li)
        }
    } else if r_len * 4usize < len {
        __mem_copy_nonoverlapping[T](v_ptr + mid * elem_sz, scratch_ptr, r_len)
        var li = mid
        var ri = r_len
        var dst = len
        while li > 0usize && ri > 0usize {
            let lv = __mem_read[T](v_ptr, li - 1usize)
            let rv = __mem_read[T](scratch_ptr, ri - 1usize)
            let right_smaller = cmp(rv, lv)
            dst -= 1usize
            if right_smaller {
                __mem_forget[T](move rv)
                __mem_write[T](v_ptr, dst, move lv)
                li -= 1usize
            } else {
                __mem_forget[T](move lv)
                __mem_write[T](v_ptr, dst, move rv)
                ri -= 1usize
            }
        }
        if ri > 0usize {
            __mem_copy_nonoverlapping[T](scratch_ptr, v_ptr, ri)
        }
    } else {
        __drift_bidirectional_merge[T](v_ptr, len, mid, scratch_ptr, cmp)
        __mem_copy_nonoverlapping[T](scratch_ptr, v_ptr, len)
    }
}

// --- stable/quicksort.rs ---

// O(n log n) merge-sort fallback when quicksort recursion limit reaches 0 (marked cold+noinline).
fn __drift_mergesort_fallback[T](
    v_ptr: usize,
    scratch_ptr: usize,
    len: usize,
    cmp: fn(T, T) -> bool,
) {
    let elem_sz = __mem_size_of[T]()
    var width: usize = 32usize
    var pos: usize = 0usize
    while pos < len {
        let chunk = if len - pos < width { len - pos } else { width }
        __drift_small_sort[T](v_ptr + pos * elem_sz, scratch_ptr, chunk, cmp)
        pos += chunk
    }
    while width < len {
        pos = 0usize
        while pos + width < len {
            let rem = len - pos
            let total = if rem < width * 2usize { rem } else { width * 2usize }
            __drift_merge[T](v_ptr + pos * elem_sz, total, width, scratch_ptr, cmp)
            pos += total
        }
        width = width * 2usize
    }
}

// Branchless stable partition into `[< pivot | >= pivot]` using `scratch[0..len]`.
// Returns `(num_lt, pivot_final_idx)` where `v[pivot_final_idx]` holds the pivot element.
fn __drift_partition[T](
    v_ptr: usize,
    scratch_ptr: usize,
    len: usize,
    pivot_pos: usize,
    cmp: fn(T, T) -> bool,
) -> (usize, usize) {
    let elem_sz = __mem_size_of[T]()
    let pivot = __mem_read[T](v_ptr, pivot_pos)
    var left: usize = 0usize
    var right: usize = 0usize
    var i: usize = 0usize
    var pivot_out: usize = 0usize
    if __ty_is_copy[T]() && elem_sz <= 16usize {
        // Dual-store branchless partition (matches Rust `stable/quicksort.rs`): writes to both
        // `v[left]` and `scratch[right]` without a data-dependent address cmov.
        while i < pivot_pos {
            let e1 = __mem_read[T](v_ptr, i)
            let e2 = __mem_read[T](v_ptr, i)
            let is_lt = cmp(e1, pivot)
            __mem_write[T](v_ptr, left, move e1)
            __mem_write[T](scratch_ptr, right, move e2)
            left += if is_lt { 1usize } else { 0usize }
            right += if is_lt { 0usize } else { 1usize }
            i += 1usize
        }
        pivot_out = right
        let p_elem = __mem_read[T](v_ptr, pivot_pos)
        __mem_write[T](scratch_ptr, right, move p_elem)
        right += 1usize
        i = pivot_pos + 1usize
        while i < len {
            let e1 = __mem_read[T](v_ptr, i)
            let e2 = __mem_read[T](v_ptr, i)
            let is_lt = cmp(e1, pivot)
            __mem_write[T](v_ptr, left, move e1)
            __mem_write[T](scratch_ptr, right, move e2)
            left += if is_lt { 1usize } else { 0usize }
            right += if is_lt { 0usize } else { 1usize }
            i += 1usize
        }
    } else {
        while i < pivot_pos {
            let elem = __mem_read[T](v_ptr, i)
            let is_lt = cmp(elem, pivot)
            let dst_ptr = if is_lt { v_ptr + left * elem_sz } else { scratch_ptr + right * elem_sz }
            __mem_write[T](dst_ptr, 0usize, move elem)
            left += if is_lt { 1usize } else { 0usize }
            right += if is_lt { 0usize } else { 1usize }
            i += 1usize
        }
        pivot_out = right
        let p_elem = __mem_read[T](v_ptr, pivot_pos)
        __mem_write[T](scratch_ptr, right, move p_elem)
        right += 1usize
        i = pivot_pos + 1usize
        while i < len {
            let elem = __mem_read[T](v_ptr, i)
            let is_lt = cmp(elem, pivot)
            let dst_ptr = if is_lt { v_ptr + left * elem_sz } else { scratch_ptr + right * elem_sz }
            __mem_write[T](dst_ptr, 0usize, move elem)
            left += if is_lt { 1usize } else { 0usize }
            right += if is_lt { 0usize } else { 1usize }
            i += 1usize
        }
    }
    __mem_forget[T](move pivot)
    __mem_copy_nonoverlapping[T](scratch_ptr, v_ptr + left * elem_sz, right)
    (left, left + pivot_out)
}

// Branchless stable partition into `[== pivot | > pivot]` (when all elements are `>= pivot`).
// Returns `num_eq` (always >= 1 when `pivot` is present in `v`).
fn __drift_partition_eq[T](
    v_ptr: usize,
    scratch_ptr: usize,
    len: usize,
    pivot_ptr: usize,
    cmp: fn(T, T) -> bool,
) -> usize {
    let elem_sz = __mem_size_of[T]()
    let pivot = __mem_read[T](pivot_ptr, 0usize)
    var left: usize = 0usize
    var right: usize = 0usize
    var i: usize = 0usize
    if __ty_is_copy[T]() && elem_sz <= 16usize {
        while i < len {
            let e1 = __mem_read[T](v_ptr, i)
            let e2 = __mem_read[T](v_ptr, i)
            let is_eq = !cmp(pivot, e1)
            __mem_write[T](v_ptr, left, move e1)
            __mem_write[T](scratch_ptr, right, move e2)
            left += if is_eq { 1usize } else { 0usize }
            right += if is_eq { 0usize } else { 1usize }
            i += 1usize
        }
    } else {
        while i < len {
            let elem = __mem_read[T](v_ptr, i)
            let is_eq = !cmp(pivot, elem)
            let dst_ptr = if is_eq { v_ptr + left * elem_sz } else { scratch_ptr + right * elem_sz }
            __mem_write[T](dst_ptr, 0usize, move elem)
            left += if is_eq { 1usize } else { 0usize }
            right += if is_eq { 0usize } else { 1usize }
            i += 1usize
        }
    }
    __mem_forget[T](move pivot)
    if right > 0usize {
        __mem_copy_nonoverlapping[T](scratch_ptr, v_ptr + left * elem_sz, right)
    }
    left
}

// Stable quicksort (matches Rust `stable/quicksort.rs::quicksort`).
fn __drift_quicksort[T](
    v_ptr_in: usize,
    scratch_ptr: usize,
    len_in: usize,
    has_anc_in: bool,
    anc_ptr_in: usize,
    limit_in: usize,
    cmp: fn(T, T) -> bool,
) {
    let elem_sz = __mem_size_of[T]()
    let small_thresh = if elem_sz <= 16usize { 32usize } else { 20usize }
    var v_ptr = v_ptr_in
    var len = len_in
    var has_anc = has_anc_in
    var anc_ptr = anc_ptr_in
    var limit = limit_in

    while true {
        if len <= small_thresh {
            __drift_small_sort[T](v_ptr, scratch_ptr, len, cmp)
            return
        }
        if limit == 0usize {
            __drift_mergesort_fallback[T](v_ptr, scratch_ptr, len, cmp)
            return
        }
        limit -= 1usize

        let pivot_pos = __ipn_choose_pivot[T](v_ptr, 0usize, len, cmp)
        // Equal-elements fast path: if `ancestor_pivot >= pivot`, then `pivot == ancestor_pivot`
        // because every element in `v` is `>= ancestor_pivot`.
        if has_anc {
            let av = __mem_read[T](anc_ptr, 0usize)
            let pv = __mem_read[T](v_ptr, pivot_pos)
            let anc_lt_piv = cmp(av, pv)
            __mem_forget[T](move av)
            __mem_forget[T](move pv)
            if !anc_lt_piv {
                let num_eq = __drift_partition_eq[T](v_ptr, scratch_ptr, len, v_ptr + pivot_pos * elem_sz, cmp)
                v_ptr += num_eq * elem_sz
                len -= num_eq
                has_anc = false
                continue
            }
        }

        let (num_lt, piv_idx) = __drift_partition[T](v_ptr, scratch_ptr, len, pivot_pos, cmp)
        if num_lt == 0usize {
            // Pivot was the minimum in `v`: partition out all elements equal to pivot.
            let num_eq = __drift_partition_eq[T](v_ptr, scratch_ptr, len, v_ptr + piv_idx * elem_sz, cmp)
            v_ptr += num_eq * elem_sz
            len -= num_eq
            has_anc = false
            continue
        }

        // Save pivot on this stack frame (strictly outside `v` and `scratch`) so
        // `anc_ptr` is never overwritten when the right-hand call partitions its slice.
        // Recurse on right `[num_lt..len)`, then tail-loop on left `[0..num_lt)` keeping
        // the enclosing frame's `has_anc`/`anc_ptr` intact.
        var pivot_copy = __mem_read[T](v_ptr, piv_idx)
        let p_addr = ptr_of(&pivot_copy).cast[u8]().addr()
        __drift_quicksort[T](
            v_ptr + num_lt * elem_sz,
            scratch_ptr,
            len - num_lt,
            true,
            p_addr,
            limit,
            cmp,
        )
        __mem_forget[T](move pivot_copy)
        len = num_lt
    }
}

// --- stable/drift.rs & stable/mod.rs ---

// Outlined driftsort main loop (marked noinline, matches Rust `stable/drift.rs::sort`).
fn __drift_sort_main[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    // Fast O(n) check for already-sorted or strictly-reversed entire slice (zero allocation).
    var first_run: usize = 2usize
    var was_rev = false
    if __sort_lt[T](ptr, 1usize, 0usize, cmp) {
        was_rev = true
        while first_run < len && __sort_lt[T](ptr, first_run, first_run - 1usize, cmp) {
            first_run += 1usize
        }
    } else {
        while first_run < len && !__sort_lt[T](ptr, first_run, first_run - 1usize, cmp) {
            first_run += 1usize
        }
    }
    if first_run == len {
        if was_rev {
            __sort_reverse[T](ptr, 0usize, len)
        }
        return
    }

    let elem_sz = __mem_size_of[T]()
    let scratch = __mem_alloc[T](len)
    // Minimum natural run length to keep as a sorted run (matches Rust `drift.rs`).
    // If the prefix is short (random / low-cardinality), skip the eager full-array run scan
    // and go straight to `__drift_quicksort`, avoiding O(n) branch mispredictions.
    let min_good_run = if len / 8usize > 24usize { len / 8usize } else { 24usize }
    if first_run < min_good_run {
        let lim = 2usize * __floor_log2(len) + 2usize
        __drift_quicksort[T](ptr, scratch, len, false, 0usize, lim, cmp)
        __mem_dealloc[T](scratch, len)
        return
    }

    var run_start: Array[usize, 64] = Array.filled(0usize)
    var run_len: Array[usize, 64] = Array.filled(0usize)
    var run_sorted: Array[bool, 64] = Array.filled(false)
    let rs_p = ptr_of(&run_start).cast[usize]().addr()
    let rl_p = ptr_of(&run_len).cast[usize]().addr()
    let rso_p = ptr_of(&run_sorted).cast[usize]().addr()
    var nruns: usize = 0usize

    // Record the already-scanned first run.
    if first_run >= min_good_run {
        if was_rev {
            __sort_reverse[T](ptr, 0usize, first_run)
        }
        __mem_write[usize](rs_p, 0usize, 0usize)
        __mem_write[usize](rl_p, 0usize, first_run)
        __mem_write[bool](rso_p, 0usize, true)
        nruns = 1usize
    } else {
        __mem_write[usize](rs_p, 0usize, 0usize)
        __mem_write[usize](rl_p, 0usize, first_run)
        __mem_write[bool](rso_p, 0usize, false)
        nruns = 1usize
    }

    var i = first_run
    while i < len {
        let start = i
        var end = i + 1usize
        var rev = false
        if end < len {
            if __sort_lt[T](ptr, end, start, cmp) {
                rev = true
                end += 1usize
                while end < len && __sort_lt[T](ptr, end, end - 1usize, cmp) {
                    end += 1usize
                }
            } else {
                end += 1usize
                while end < len && !__sort_lt[T](ptr, end, end - 1usize, cmp) {
                    end += 1usize
                }
            }
        }
        let rlen = end - start
        if rlen >= min_good_run {
            if rev {
                __sort_reverse[T](ptr, start, end)
            }
            __mem_write[usize](rs_p, nruns, start)
            __mem_write[usize](rl_p, nruns, rlen)
            __mem_write[bool](rso_p, nruns, true)
            nruns += 1usize
        } else {
            // Coalesce short/unsorted runs into one contiguous unsorted run for stable quicksort.
            if nruns > 0usize && !__mem_read[bool](rso_p, nruns - 1usize) {
                let prev_len = __mem_read[usize](rl_p, nruns - 1usize)
                __mem_write[usize](rl_p, nruns - 1usize, prev_len + rlen)
            } else {
                __mem_write[usize](rs_p, nruns, start)
                __mem_write[usize](rl_p, nruns, rlen)
                __mem_write[bool](rso_p, nruns, false)
                nruns += 1usize
            }
        }
        i = end

        // Maintain balanced merge stack (ensure unsorted runs are sorted via quicksort before merging).
        while nruns > 1usize {
            var n = nruns - 2usize
            let ln = __mem_read[usize](rl_p, n)
            let ln1 = __mem_read[usize](rl_p, n + 1usize)
            let should_merge = if n > 0usize && __mem_read[usize](rl_p, n - 1usize) <= ln + ln1 {
                if __mem_read[usize](rl_p, n - 1usize) < ln1 {
                    n -= 1usize
                }
                true
            } else {
                ln <= ln1
            }
            if !should_merge {
                break
            }
            let s0 = __mem_read[usize](rs_p, n)
            let l0 = __mem_read[usize](rl_p, n)
            let l1 = __mem_read[usize](rl_p, n + 1usize)
            if !__mem_read[bool](rso_p, n) {
                let lim0 = 2usize * __floor_log2(l0) + 2usize
                __drift_quicksort[T](ptr + s0 * elem_sz, scratch, l0, false, 0usize, lim0, cmp)
                __mem_write[bool](rso_p, n, true)
            }
            if !__mem_read[bool](rso_p, n + 1usize) {
                let lim1 = 2usize * __floor_log2(l1) + 2usize
                __drift_quicksort[T](ptr + (s0 + l0) * elem_sz, scratch, l1, false, 0usize, lim1, cmp)
                __mem_write[bool](rso_p, n + 1usize, true)
            }
            __drift_merge[T](ptr + s0 * elem_sz, l0 + l1, l0, scratch, cmp)
            __mem_write[usize](rl_p, n, l0 + l1)
            __mem_write[bool](rso_p, n, true)
            if n + 2usize < nruns {
                __mem_write[usize](rs_p, n + 1usize, __mem_read[usize](rs_p, n + 2usize))
                __mem_write[usize](rl_p, n + 1usize, __mem_read[usize](rl_p, n + 2usize))
                __mem_write[bool](rso_p, n + 1usize, __mem_read[bool](rso_p, n + 2usize))
            }
            nruns -= 1usize
        }
    }

    // If the entire input coalesced into a single unsorted run (random / low-cardinality),
    // sort it directly with stable quicksort (zero merge passes).
    if nruns == 1usize {
        if !__mem_read[bool](rso_p, 0usize) {
            let lim = 2usize * __floor_log2(len) + 2usize
            __drift_quicksort[T](ptr, scratch, len, false, 0usize, lim, cmp)
        }
        __mem_dealloc[T](scratch, len)
        return
    }

    // Collapse remaining runs on the stack.
    while nruns > 1usize {
        var n = nruns - 2usize
        if n > 0usize && __mem_read[usize](rl_p, n - 1usize) < __mem_read[usize](rl_p, n + 1usize) {
            n -= 1usize
        }
        let s0 = __mem_read[usize](rs_p, n)
        let l0 = __mem_read[usize](rl_p, n)
        let l1 = __mem_read[usize](rl_p, n + 1usize)
        if !__mem_read[bool](rso_p, n) {
            let lim0 = 2usize * __floor_log2(l0) + 2usize
            __drift_quicksort[T](ptr + s0 * elem_sz, scratch, l0, false, 0usize, lim0, cmp)
            __mem_write[bool](rso_p, n, true)
        }
        if !__mem_read[bool](rso_p, n + 1usize) {
            let lim1 = 2usize * __floor_log2(l1) + 2usize
            __drift_quicksort[T](ptr + (s0 + l0) * elem_sz, scratch, l1, false, 0usize, lim1, cmp)
            __mem_write[bool](rso_p, n + 1usize, true)
        }
        __drift_merge[T](ptr + s0 * elem_sz, l0 + l1, l0, scratch, cmp)
        __mem_write[usize](rl_p, n, l0 + l1)
        __mem_write[bool](rso_p, n, true)
        if n + 2usize < nruns {
            __mem_write[usize](rs_p, n + 1usize, __mem_read[usize](rs_p, n + 2usize))
            __mem_write[usize](rl_p, n + 1usize, __mem_read[usize](rl_p, n + 2usize))
            __mem_write[bool](rso_p, n + 1usize, __mem_read[bool](rso_p, n + 2usize))
        }
        nruns -= 1usize
    }

    __mem_dealloc[T](scratch, len)
}

fn __driftsort_by[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    if len < 2usize {
        return
    }
    if len <= 20usize {
        __ipn_insertion_sort_shift_left[T](ptr, 0usize, len, 1usize, cmp)
        return
    }
    __drift_sort_main[T](ptr, len, cmp)
}

// ---------------------------------------------------------------------------
// Type-dispatched counting sort & 11-bit LSD radix sort (Stage 3.6 Part B)
// ---------------------------------------------------------------------------

// Stable counting sort for `bool` (0 = false, 1 = true).
fn __counting_sort_bool(ptr: usize, len: usize) {
    var zeros: usize = 0usize
    var i: usize = 0usize
    while i < len {
        let v = __mem_read[bool](ptr, i)
        zeros += if v { 0usize } else { 1usize }
        i += 1usize
    }
    i = 0usize
    while i < zeros {
        __mem_write[bool](ptr, i, false)
        i += 1usize
    }
    while i < len {
        __mem_write[bool](ptr, i, true)
        i += 1usize
    }
}

// Stable counting sort for `u8` (`signed = false`) and `i8` (`signed = true`).
fn __counting_sort_u8(ptr: usize, len: usize, signed: bool) {
    var counts: Array[usize, 256] = Array.filled(0usize)
    let cp = ptr_of(&counts).cast[usize]().addr()
    var i: usize = 0usize
    if signed {
        while i < len {
            let b = (__mem_read[u8](ptr, i) ^ 0x80u8).to_usize()
            __mem_write[usize](cp, b, __mem_read[usize](cp, b) + 1usize)
            i += 1usize
        }
        var dst: usize = 0usize
        var b: usize = 0usize
        while b < 256usize {
            let c = __mem_read[usize](cp, b)
            let out_val = (b.wrapping_to_u8()) ^ 0x80u8
            var k: usize = 0usize
            while k < c {
                __mem_write[u8](ptr, dst, out_val)
                dst += 1usize
                k += 1usize
            }
            b += 1usize
        }
    } else {
        while i < len {
            let b = __mem_read[u8](ptr, i).to_usize()
            __mem_write[usize](cp, b, __mem_read[usize](cp, b) + 1usize)
            i += 1usize
        }
        var dst: usize = 0usize
        var b: usize = 0usize
        while b < 256usize {
            let c = __mem_read[usize](cp, b)
            let out_val = b.wrapping_to_u8()
            var k: usize = 0usize
            while k < c {
                __mem_write[u8](ptr, dst, out_val)
                dst += 1usize
                k += 1usize
            }
            b += 1usize
        }
    }
}

// Stable counting sort for `u16` (`signed = false`) and `i16` (`signed = true`).
fn __counting_sort_u16(ptr: usize, len: usize, signed: bool) {
    let cp = __mem_alloc[usize](65536usize)
    __mem_zero[usize](cp, 65536usize)
    var i: usize = 0usize
    if signed {
        while i < len {
            let b = (__mem_read[u16](ptr, i) ^ 0x8000u16).to_usize()
            __mem_write[usize](cp, b, __mem_read[usize](cp, b) + 1usize)
            i += 1usize
        }
        var dst: usize = 0usize
        var b: usize = 0usize
        while b < 65536usize {
            let c = __mem_read[usize](cp, b)
            if c > 0usize {
                let out_val = (b.wrapping_to_u16()) ^ 0x8000u16
                var k: usize = 0usize
                while k < c {
                    __mem_write[u16](ptr, dst, out_val)
                    dst += 1usize
                    k += 1usize
                }
            }
            b += 1usize
        }
    } else {
        while i < len {
            let b = __mem_read[u16](ptr, i).to_usize()
            __mem_write[usize](cp, b, __mem_read[usize](cp, b) + 1usize)
            i += 1usize
        }
        var dst: usize = 0usize
        var b: usize = 0usize
        while b < 65536usize {
            let c = __mem_read[usize](cp, b)
            if c > 0usize {
                let out_val = b.wrapping_to_u16()
                var k: usize = 0usize
                while k < c {
                    __mem_write[u16](ptr, dst, out_val)
                    dst += 1usize
                    k += 1usize
                }
            }
            b += 1usize
        }
    }
    __mem_dealloc[usize](cp, 65536usize)
}

// Order-preserving bit encodings (`mode`: 0 = unsigned, 1 = signed, 2 = IEEE float `total_cmp`).
fn __enc32(bits: u32, mode: i32) -> u32 {
    if mode == 0i32 {
        bits
    } else if mode == 1i32 {
        bits ^ 0x80000000u32
    } else {
        bits ^ ((0u32 - (bits >> 31u32)) | 0x80000000u32)
    }
}

fn __dec32(ord: u32, mode: i32) -> u32 {
    if mode == 0i32 {
        ord
    } else if mode == 1i32 {
        ord ^ 0x80000000u32
    } else {
        ord ^ (((ord >> 31u32) - 1u32) | 0x80000000u32)
    }
}

fn __enc64(bits: u64, mode: i32) -> u64 {
    if mode == 0i32 {
        bits
    } else if mode == 1i32 {
        bits ^ 0x8000000000000000u64
    } else {
        bits ^ ((0u64 - (bits >> 63u64)) | 0x8000000000000000u64)
    }
}

fn __dec64(ord: u64, mode: i32) -> u64 {
    if mode == 0i32 {
        ord
    } else if mode == 1i32 {
        ord ^ 0x8000000000000000u64
    } else {
        ord ^ (((ord >> 63u64) - 1u64) | 0x8000000000000000u64)
    }
}

// Computes prefix sums in-place over `hist[base .. base + nbuckets]`.
// Returns `true` if every element shares the same digit (so this radix pass can be skipped).
fn __radix_prefix_sum(hist: usize, base: usize, nbuckets: usize, len: usize) -> bool {
    var sum: usize = 0usize
    var skip = false
    var b: usize = 0usize
    while b < nbuckets {
        let c = __mem_read[usize](hist, base + b)
        if c == len {
            skip = true
        }
        __mem_write[usize](hist, base + b, sum)
        sum += c
        b += 1usize
    }
    skip
}

// Stable 3-pass 11-bit LSD radix sort (11+11+10 = 32 bits) for `u32`, `i32`, `f32`.
// Single histogram pass; skips constant-digit passes; O(n) sorted/reversed pre-check.
fn __radix_sort_32(ptr: usize, len: usize, mode: i32) {
    // O(n) pre-check for already-sorted or strictly-reversed input (zero allocation).
    let k0 = __enc32(__mem_read[u32](ptr, 0usize), mode)
    let k1 = __enc32(__mem_read[u32](ptr, 1usize), mode)
    var run: usize = 2usize
    if k1 < k0 {
        var prev = k1
        while run < len {
            let cur = __enc32(__mem_read[u32](ptr, run), mode)
            if !(cur < prev) {
                break
            }
            prev = cur
            run += 1usize
        }
        if run == len {
            __sort_reverse[u32](ptr, 0usize, len)
            return
        }
    } else {
        var prev = k1
        while run < len {
            let cur = __enc32(__mem_read[u32](ptr, run), mode)
            if cur < prev {
                break
            }
            prev = cur
            run += 1usize
        }
        if run == len {
            return
        }
    }

    let hist = __mem_alloc[usize](6144usize)
    __mem_zero[usize](hist, 6144usize)
    var i: usize = 0usize
    if mode == 0i32 {
        while i < len {
            let v = __mem_read[u32](ptr, i)
            let b0 = (v & 2047u32).to_usize()
            let b1 = 2048usize + ((v >> 11u32) & 2047u32).to_usize()
            let b2 = 4096usize + ((v >> 22u32) & 1023u32).to_usize()
            __mem_write[usize](hist, b0, __mem_read[usize](hist, b0) + 1usize)
            __mem_write[usize](hist, b1, __mem_read[usize](hist, b1) + 1usize)
            __mem_write[usize](hist, b2, __mem_read[usize](hist, b2) + 1usize)
            i += 1usize
        }
    } else {
        while i < len {
            let v = __enc32(__mem_read[u32](ptr, i), mode)
            __mem_write[u32](ptr, i, v)
            let b0 = (v & 2047u32).to_usize()
            let b1 = 2048usize + ((v >> 11u32) & 2047u32).to_usize()
            let b2 = 4096usize + ((v >> 22u32) & 1023u32).to_usize()
            __mem_write[usize](hist, b0, __mem_read[usize](hist, b0) + 1usize)
            __mem_write[usize](hist, b1, __mem_read[usize](hist, b1) + 1usize)
            __mem_write[usize](hist, b2, __mem_read[usize](hist, b2) + 1usize)
            i += 1usize
        }
    }

    let scratch = __mem_alloc[u32](len)
    var src = ptr
    var dst = scratch
    var in_scratch = false

    // Pass 0: bits 0..11
    if !__radix_prefix_sum(hist, 0usize, 2048usize, len) {
        i = 0usize
        while i < len {
            let v = __mem_read[u32](src, i)
            let b = (v & 2047u32).to_usize()
            let pos = __mem_read[usize](hist, b)
            __mem_write[u32](dst, pos, v)
            __mem_write[usize](hist, b, pos + 1usize)
            i += 1usize
        }
        let tmp = src
        src = dst
        dst = tmp
        in_scratch = !in_scratch
    }
    // Pass 1: bits 11..22
    if !__radix_prefix_sum(hist, 2048usize, 2048usize, len) {
        i = 0usize
        while i < len {
            let v = __mem_read[u32](src, i)
            let b = 2048usize + ((v >> 11u32) & 2047u32).to_usize()
            let pos = __mem_read[usize](hist, b)
            __mem_write[u32](dst, pos, v)
            __mem_write[usize](hist, b, pos + 1usize)
            i += 1usize
        }
        let tmp = src
        src = dst
        dst = tmp
        in_scratch = !in_scratch
    }
    // Pass 2: bits 22..32
    if !__radix_prefix_sum(hist, 4096usize, 1024usize, len) {
        i = 0usize
        while i < len {
            let v = __mem_read[u32](src, i)
            let b = 4096usize + ((v >> 22u32) & 1023u32).to_usize()
            let pos = __mem_read[usize](hist, b)
            __mem_write[u32](dst, pos, v)
            __mem_write[usize](hist, b, pos + 1usize)
            i += 1usize
        }
        let tmp = src
        src = dst
        dst = tmp
        in_scratch = !in_scratch
    }

    if in_scratch {
        if mode == 0i32 {
            __mem_copy_nonoverlapping[u32](src, ptr, len)
        } else {
            i = 0usize
            while i < len {
                __mem_write[u32](ptr, i, __dec32(__mem_read[u32](src, i), mode))
                i += 1usize
            }
        }
    } else if mode != 0i32 {
        i = 0usize
        while i < len {
            __mem_write[u32](ptr, i, __dec32(__mem_read[u32](ptr, i), mode))
            i += 1usize
        }
    }

    __mem_dealloc[u32](scratch, len)
    __mem_dealloc[usize](hist, 6144usize)
}

// Stable 6-pass 11-bit LSD radix sort (11+11+11+11+11+9 = 64 bits) for `u64`, `i64`, `usize`, `isize`, `f64`.
// Single histogram pass; skips constant-digit passes; O(n) sorted/reversed pre-check.
fn __radix_sort_64(ptr: usize, len: usize, mode: i32) {
    // O(n) pre-check for already-sorted or strictly-reversed input (zero allocation).
    let k0 = __enc64(__mem_read[u64](ptr, 0usize), mode)
    let k1 = __enc64(__mem_read[u64](ptr, 1usize), mode)
    var run: usize = 2usize
    if k1 < k0 {
        var prev = k1
        while run < len {
            let cur = __enc64(__mem_read[u64](ptr, run), mode)
            if !(cur < prev) {
                break
            }
            prev = cur
            run += 1usize
        }
        if run == len {
            __sort_reverse[u64](ptr, 0usize, len)
            return
        }
    } else {
        var prev = k1
        while run < len {
            let cur = __enc64(__mem_read[u64](ptr, run), mode)
            if cur < prev {
                break
            }
            prev = cur
            run += 1usize
        }
        if run == len {
            return
        }
    }

    let hist = __mem_alloc[usize](12288usize)
    __mem_zero[usize](hist, 12288usize)
    var i: usize = 0usize
    if mode == 0i32 {
        while i < len {
            let v = __mem_read[u64](ptr, i)
            let b0 = (v & 2047u64).to_usize()
            let b1 = 2048usize + ((v >> 11u64) & 2047u64).to_usize()
            let b2 = 4096usize + ((v >> 22u64) & 2047u64).to_usize()
            let b3 = 6144usize + ((v >> 33u64) & 2047u64).to_usize()
            let b4 = 8192usize + ((v >> 44u64) & 2047u64).to_usize()
            let b5 = 10240usize + ((v >> 55u64) & 511u64).to_usize()
            __mem_write[usize](hist, b0, __mem_read[usize](hist, b0) + 1usize)
            __mem_write[usize](hist, b1, __mem_read[usize](hist, b1) + 1usize)
            __mem_write[usize](hist, b2, __mem_read[usize](hist, b2) + 1usize)
            __mem_write[usize](hist, b3, __mem_read[usize](hist, b3) + 1usize)
            __mem_write[usize](hist, b4, __mem_read[usize](hist, b4) + 1usize)
            __mem_write[usize](hist, b5, __mem_read[usize](hist, b5) + 1usize)
            i += 1usize
        }
    } else {
        while i < len {
            let v = __enc64(__mem_read[u64](ptr, i), mode)
            __mem_write[u64](ptr, i, v)
            let b0 = (v & 2047u64).to_usize()
            let b1 = 2048usize + ((v >> 11u64) & 2047u64).to_usize()
            let b2 = 4096usize + ((v >> 22u64) & 2047u64).to_usize()
            let b3 = 6144usize + ((v >> 33u64) & 2047u64).to_usize()
            let b4 = 8192usize + ((v >> 44u64) & 2047u64).to_usize()
            let b5 = 10240usize + ((v >> 55u64) & 511u64).to_usize()
            __mem_write[usize](hist, b0, __mem_read[usize](hist, b0) + 1usize)
            __mem_write[usize](hist, b1, __mem_read[usize](hist, b1) + 1usize)
            __mem_write[usize](hist, b2, __mem_read[usize](hist, b2) + 1usize)
            __mem_write[usize](hist, b3, __mem_read[usize](hist, b3) + 1usize)
            __mem_write[usize](hist, b4, __mem_read[usize](hist, b4) + 1usize)
            __mem_write[usize](hist, b5, __mem_read[usize](hist, b5) + 1usize)
            i += 1usize
        }
    }

    let scratch = __mem_alloc[u64](len)
    var src = ptr
    var dst = scratch
    var in_scratch = false

    // 6 passes: shifts 0, 11, 22, 33, 44, 55
    var pass: usize = 0usize
    while pass < 6usize {
        let base = pass * 2048usize
        let nb = if pass == 5usize { 512usize } else { 2048usize }
        let mask = if pass == 5usize { 511u64 } else { 2047u64 }
        let shift = (pass * 11usize).to_u64()
        if !__radix_prefix_sum(hist, base, nb, len) {
            i = 0usize
            while i < len {
                let v = __mem_read[u64](src, i)
                let b = base + ((v >> shift) & mask).to_usize()
                let pos = __mem_read[usize](hist, b)
                __mem_write[u64](dst, pos, v)
                __mem_write[usize](hist, b, pos + 1usize)
                i += 1usize
            }
            let tmp = src
            src = dst
            dst = tmp
            in_scratch = !in_scratch
        }
        pass += 1usize
    }

    if in_scratch {
        if mode == 0i32 {
            __mem_copy_nonoverlapping[u64](src, ptr, len)
        } else {
            i = 0usize
            while i < len {
                __mem_write[u64](ptr, i, __dec64(__mem_read[u64](src, i), mode))
                i += 1usize
            }
        }
    } else if mode != 0i32 {
        i = 0usize
        while i < len {
            __mem_write[u64](ptr, i, __dec64(__mem_read[u64](ptr, i), mode))
            i += 1usize
        }
    }

    __mem_dealloc[u64](scratch, len)
    __mem_dealloc[usize](hist, 12288usize)
}

// Type-dispatched `sort` / `sort_unstable` entrypoint.
// Float types (`f32`/`f64`) always use `total_cmp` order in both radix and comparison paths.
fn __sort_dispatch[T: Ord](ptr: usize, len: usize, stable: bool) {
    if len < 2usize {
        return
    }
    let kind = __ty_sort_kind[T]()
    if __sort_dispatch_enabled() {
        if kind == 1i32 && len >= 64usize {
            __counting_sort_bool(ptr, len)
            return
        }
        if kind == 2i32 && len >= 128usize {
            __counting_sort_u8(ptr, len, false)
            return
        }
        if kind == 3i32 && len >= 128usize {
            __counting_sort_u8(ptr, len, true)
            return
        }
        if kind == 4i32 && len >= 1000000usize {
            __counting_sort_u16(ptr, len, false)
            return
        }
        if kind == 5i32 && len >= 1000000usize {
            __counting_sort_u16(ptr, len, true)
            return
        }
        if kind == 6i32 && len >= 1000000usize {
            __radix_sort_32(ptr, len, 0i32)
            return
        }
        if kind == 7i32 && len >= 1000000usize {
            __radix_sort_32(ptr, len, 1i32)
            return
        }
        if kind == 8i32 && len >= 1000000usize {
            __radix_sort_64(ptr, len, 0i32)
            return
        }
        if kind == 9i32 && len >= 1000000usize {
            __radix_sort_64(ptr, len, 1i32)
            return
        }
        if kind == 10i32 && len >= 1000000usize {
            __radix_sort_32(ptr, len, 2i32)
            return
        }
        if kind == 11i32 && len >= 1000000usize {
            __radix_sort_64(ptr, len, 2i32)
            return
        }
    }

    if kind == 10i32 || kind == 11i32 {
        if stable {
            __driftsort_by[T](ptr, len, fn(a: T, b: T) => __sort_key_encode[T](a) < __sort_key_encode[T](b))
        } else {
            __ipnsort_by[T](ptr, len, fn(a: T, b: T) => __sort_key_encode[T](a) < __sort_key_encode[T](b))
        }
    } else if stable {
        __driftsort_by[T](ptr, len, fn(a: T, b: T) => a < b)
    } else {
        __ipnsort_by[T](ptr, len, fn(a: T, b: T) => a < b)
    }
}

// Stable `sort_by_key`:
// - Small `Copy` element types (`<= 16` bytes): sorts elements directly without a
//   `(key, index)` buffer or gather pass (direct 11-bit LSD radix sort for primitive
//   keys at `len >= 1_000_000`, direct driftsort otherwise, matching Rust `sort_by_key`).
// - Larger (`> 16` bytes) or non-`Copy` element types: computes `key(elem)` once per
//   element into `(key, orig_idx)` (radix for primitive keys at `len >= 1_000_000`,
//   driftsort otherwise) and permutes elements once (like Rust `sort_by_cached_key`).
fn __sort_by_key_impl[T, K: Ord](ptr: usize, len: usize, key: fn(T) -> K) {
    if len < 2usize {
        return
    }
    let kkind = __ty_sort_kind[K]()
    let direct_small_copy = __ty_is_copy[T]() && __mem_size_of[T]() <= 16usize

    if direct_small_copy {
        if __sort_dispatch_enabled() && kkind != 0i32 && len >= 1000000usize {
            // Direct 6-pass 11-bit LSD radix sort on `T` (zero pair buffer, zero gather pass).
            let hist = __mem_alloc[usize](12288usize)
            __mem_zero[usize](hist, 12288usize)

            var all_asc = true
            var all_desc = true
            var prev_ek: u64 = 0u64
            var i: usize = 0usize
            while i < len {
                let elem = __mem_read[T](ptr, i)
                let k = key(elem)
                __mem_forget[T](move elem)
                let ek = __sort_key_encode[K](k)
                if i > 0usize {
                    if ek < prev_ek {
                        all_asc = false
                    }
                    if !(ek < prev_ek) {
                        all_desc = false
                    }
                }
                prev_ek = ek
                let b0 = (ek & 2047u64).to_usize()
                let b1 = 2048usize + ((ek >> 11u64) & 2047u64).to_usize()
                let b2 = 4096usize + ((ek >> 22u64) & 2047u64).to_usize()
                let b3 = 6144usize + ((ek >> 33u64) & 2047u64).to_usize()
                let b4 = 8192usize + ((ek >> 44u64) & 2047u64).to_usize()
                let b5 = 10240usize + ((ek >> 55u64) & 511u64).to_usize()
                __mem_write[usize](hist, b0, __mem_read[usize](hist, b0) + 1usize)
                __mem_write[usize](hist, b1, __mem_read[usize](hist, b1) + 1usize)
                __mem_write[usize](hist, b2, __mem_read[usize](hist, b2) + 1usize)
                __mem_write[usize](hist, b3, __mem_read[usize](hist, b3) + 1usize)
                __mem_write[usize](hist, b4, __mem_read[usize](hist, b4) + 1usize)
                __mem_write[usize](hist, b5, __mem_read[usize](hist, b5) + 1usize)
                i += 1usize
            }
            if all_asc {
                __mem_dealloc[usize](hist, 12288usize)
                return
            }
            if all_desc {
                __sort_reverse[T](ptr, 0usize, len)
                __mem_dealloc[usize](hist, 12288usize)
                return
            }

            let scratch_v = __mem_alloc[T](len)
            var src = ptr
            var dst = scratch_v
            var in_scratch = false
            var pass: usize = 0usize
            while pass < 6usize {
                let base = pass * 2048usize
                let nb = if pass == 5usize { 512usize } else { 2048usize }
                let mask = if pass == 5usize { 511u64 } else { 2047u64 }
                let shift = (pass * 11usize).to_u64()
                if !__radix_prefix_sum(hist, base, nb, len) {
                    i = 0usize
                    while i < len {
                        let elem = __mem_read[T](src, i)
                        let k = key(elem)
                        let ek = __sort_key_encode[K](k)
                        let b = base + ((ek >> shift) & mask).to_usize()
                        let pos = __mem_read[usize](hist, b)
                        __mem_write[T](dst, pos, move elem)
                        __mem_write[usize](hist, b, pos + 1usize)
                        i += 1usize
                    }
                    let tmp = src
                    src = dst
                    dst = tmp
                    in_scratch = !in_scratch
                }
                pass += 1usize
            }
            if in_scratch {
                __mem_copy_nonoverlapping[T](src, ptr, len)
            }
            __mem_dealloc[T](scratch_v, len)
            __mem_dealloc[usize](hist, 12288usize)
            return
        }

        // Direct driftsort on small `Copy` `T` (matches Rust `slice::sort_by_key`).
        if kkind == 10i32 || kkind == 11i32 {
            __driftsort_by[T](ptr, len, fn(a: T, b: T) => __sort_key_encode[K](key(a)) < __sort_key_encode[K](key(b)))
        } else {
            __driftsort_by[T](ptr, len, fn(a: T, b: T) => key(a) < key(b))
        }
        return
    }

    // Larger (> 16 B) or non-`Copy` `T`: cache `key(elem)` once per element and permute once.
    if __sort_dispatch_enabled() && kkind != 0i32 && len >= 1000000usize {
        let pairs = __mem_alloc[(u64, usize)](len)
        let hist = __mem_alloc[usize](12288usize)
        __mem_zero[usize](hist, 12288usize)

        var all_asc = true
        var all_desc = true
        var prev_ek: u64 = 0u64
        var i: usize = 0usize
        while i < len {
            let elem = __mem_read[T](ptr, i)
            let k = key(elem)
            __mem_forget[T](move elem)
            let ek = __sort_key_encode[K](k)
            if i > 0usize {
                if ek < prev_ek {
                    all_asc = false
                }
                if !(ek < prev_ek) {
                    all_desc = false
                }
            }
            prev_ek = ek
            __mem_write[(u64, usize)](pairs, i, (ek, i))
            let b0 = (ek & 2047u64).to_usize()
            let b1 = 2048usize + ((ek >> 11u64) & 2047u64).to_usize()
            let b2 = 4096usize + ((ek >> 22u64) & 2047u64).to_usize()
            let b3 = 6144usize + ((ek >> 33u64) & 2047u64).to_usize()
            let b4 = 8192usize + ((ek >> 44u64) & 2047u64).to_usize()
            let b5 = 10240usize + ((ek >> 55u64) & 511u64).to_usize()
            __mem_write[usize](hist, b0, __mem_read[usize](hist, b0) + 1usize)
            __mem_write[usize](hist, b1, __mem_read[usize](hist, b1) + 1usize)
            __mem_write[usize](hist, b2, __mem_read[usize](hist, b2) + 1usize)
            __mem_write[usize](hist, b3, __mem_read[usize](hist, b3) + 1usize)
            __mem_write[usize](hist, b4, __mem_read[usize](hist, b4) + 1usize)
            __mem_write[usize](hist, b5, __mem_read[usize](hist, b5) + 1usize)
            i += 1usize
        }
        if all_asc {
            __mem_dealloc[usize](hist, 12288usize)
            __mem_dealloc[(u64, usize)](pairs, len)
            return
        }
        if all_desc {
            __sort_reverse[T](ptr, 0usize, len)
            __mem_dealloc[usize](hist, 12288usize)
            __mem_dealloc[(u64, usize)](pairs, len)
            return
        }

        let scratch_pairs = __mem_alloc[(u64, usize)](len)
        var src = pairs
        var dst = scratch_pairs
        var pass: usize = 0usize
        while pass < 6usize {
            let base = pass * 2048usize
            let nb = if pass == 5usize { 512usize } else { 2048usize }
            let mask = if pass == 5usize { 511u64 } else { 2047u64 }
            let shift = (pass * 11usize).to_u64()
            if !__radix_prefix_sum(hist, base, nb, len) {
                i = 0usize
                while i < len {
                    let p = __mem_read[(u64, usize)](src, i)
                    let b = base + ((p.0 >> shift) & mask).to_usize()
                    let pos = __mem_read[usize](hist, b)
                    __mem_write[(u64, usize)](dst, pos, move p)
                    __mem_write[usize](hist, b, pos + 1usize)
                    i += 1usize
                }
                let tmp = src
                src = dst
                dst = tmp
            }
            pass += 1usize
        }

        let scratch_v = __mem_alloc[T](len)
        i = 0usize
        while i < len {
            let p = __mem_read[(u64, usize)](src, i)
            let v = __mem_read[T](ptr, p.1)
            __mem_write[T](scratch_v, i, move v)
            i += 1usize
        }
        __mem_copy_nonoverlapping[T](scratch_v, ptr, len)
        __mem_dealloc[T](scratch_v, len)
        __mem_dealloc[(u64, usize)](scratch_pairs, len)
        __mem_dealloc[usize](hist, 12288usize)
        __mem_dealloc[(u64, usize)](pairs, len)
        return
    }

    var cached = List[(K, usize)].with_capacity(len)
    var i: usize = 0usize
    while i < len {
        let elem = __mem_read[T](ptr, i)
        let k = key(elem)
        __mem_forget[T](move elem)
        cached.push((move k, i))
        i += 1usize
    }
    if kkind == 10i32 || kkind == 11i32 {
        cached.sort_by(fn(a: (K, usize), b: (K, usize)) => __sort_key_encode[K](a.0) < __sort_key_encode[K](b.0))
    } else {
        cached.sort_by(fn(a: (K, usize), b: (K, usize)) => a.0 < b.0)
    }
    let cached_ptr = cached.ptr.addr()
    let scratch_v = __mem_alloc[T](len)
    i = 0usize
    while i < len {
        let p = __mem_read[(K, usize)](cached_ptr, i)
        let idx = p.1
        __mem_forget[(K, usize)](move p)
        let v = __mem_read[T](ptr, idx)
        __mem_write[T](scratch_v, i, move v)
        i += 1usize
    }
    __mem_copy_nonoverlapping[T](scratch_v, ptr, len)
    __mem_dealloc[T](scratch_v, len)
}

// ---------------------------------------------------------------------------
// Public APIs on `SliceMut[T]` and `List[T]`
// ---------------------------------------------------------------------------

impl[T] SliceMut[T] {
    pub fn sort_by(inout self, cmp: fn(T, T) -> bool) {
        __driftsort_by[T](__slice_mut_ptr[T](self), __slice_mut_len[T](self), cmp)
    }

    pub fn sort_unstable_by(inout self, cmp: fn(T, T) -> bool) {
        __ipnsort_by[T](__slice_mut_ptr[T](self), __slice_mut_len[T](self), cmp)
    }

    pub fn sort_by_key[K: Ord](inout self, key: fn(T) -> K) {
        __sort_by_key_impl[T, K](__slice_mut_ptr[T](self), __slice_mut_len[T](self), key)
    }
}

impl[T: Ord] SliceMut[T] {
    pub fn sort(inout self) {
        __sort_dispatch[T](__slice_mut_ptr[T](self), __slice_mut_len[T](self), true)
    }

    pub fn sort_unstable(inout self) {
        __sort_dispatch[T](__slice_mut_ptr[T](self), __slice_mut_len[T](self), false)
    }
}

impl[T] List[T] {
    pub fn sort_by(inout self, cmp: fn(T, T) -> bool) {
        __driftsort_by[T](self.ptr.addr(), self.len, cmp)
    }

    pub fn sort_unstable_by(inout self, cmp: fn(T, T) -> bool) {
        __ipnsort_by[T](self.ptr.addr(), self.len, cmp)
    }

    pub fn sort_by_key[K: Ord](inout self, key: fn(T) -> K) {
        __sort_by_key_impl[T, K](self.ptr.addr(), self.len, key)
    }
}

impl[T: Ord] List[T] {
    pub fn sort(inout self) {
        __sort_dispatch[T](self.ptr.addr(), self.len, true)
    }

    pub fn sort_unstable(inout self) {
        __sort_dispatch[T](self.ptr.addr(), self.len, false)
    }
}

// ---------------------------------------------------------------------------
// `@soa List[T]` column-aware `sort_by_key` helpers (Stage 3.6 Part C)
// ---------------------------------------------------------------------------

// Sorts pre-extracted keys `keys_ptr[0..len]` and writes the sorted index permutation
// into `perm_ptr[0..len]`. Consumes/drops all `K` elements in `keys_ptr` (caller only
// frees `keys_ptr` raw memory).
// Returns: `0` = already sorted, `1` = strictly reversed, `2` = permutation written to `perm_ptr`.
pub fn __soa_sort_key_perm[K: Ord](keys_ptr: usize, perm_ptr: usize, len: usize) -> i32 {
    if len < 2usize {
        return 0i32
    }
    let kkind = __ty_sort_kind[K]()
    if __sort_dispatch_enabled() && kkind != 0i32 && len >= 1000000usize {
        let pairs = __mem_alloc[(u64, usize)](len)
        let hist = __mem_alloc[usize](12288usize)
        __mem_zero[usize](hist, 12288usize)

        var all_asc = true
        var all_desc = true
        var prev_ek: u64 = 0u64
        var i: usize = 0usize
        while i < len {
            let k = __mem_read[K](keys_ptr, i)
            let ek = __sort_key_encode[K](k)
            if i > 0usize {
                if ek < prev_ek {
                    all_asc = false
                }
                if !(ek < prev_ek) {
                    all_desc = false
                }
            }
            prev_ek = ek
            __mem_write[(u64, usize)](pairs, i, (ek, i))
            let b0 = (ek & 2047u64).to_usize()
            let b1 = 2048usize + ((ek >> 11u64) & 2047u64).to_usize()
            let b2 = 4096usize + ((ek >> 22u64) & 2047u64).to_usize()
            let b3 = 6144usize + ((ek >> 33u64) & 2047u64).to_usize()
            let b4 = 8192usize + ((ek >> 44u64) & 2047u64).to_usize()
            let b5 = 10240usize + ((ek >> 55u64) & 511u64).to_usize()
            __mem_write[usize](hist, b0, __mem_read[usize](hist, b0) + 1usize)
            __mem_write[usize](hist, b1, __mem_read[usize](hist, b1) + 1usize)
            __mem_write[usize](hist, b2, __mem_read[usize](hist, b2) + 1usize)
            __mem_write[usize](hist, b3, __mem_read[usize](hist, b3) + 1usize)
            __mem_write[usize](hist, b4, __mem_read[usize](hist, b4) + 1usize)
            __mem_write[usize](hist, b5, __mem_read[usize](hist, b5) + 1usize)
            i += 1usize
        }
        if all_asc {
            __mem_dealloc[usize](hist, 12288usize)
            __mem_dealloc[(u64, usize)](pairs, len)
            return 0i32
        }
        if all_desc {
            __mem_dealloc[usize](hist, 12288usize)
            __mem_dealloc[(u64, usize)](pairs, len)
            return 1i32
        }

        let scratch_pairs = __mem_alloc[(u64, usize)](len)
        var src = pairs
        var dst = scratch_pairs
        var pass: usize = 0usize
        while pass < 6usize {
            let base = pass * 2048usize
            let nb = if pass == 5usize { 512usize } else { 2048usize }
            let mask = if pass == 5usize { 511u64 } else { 2047u64 }
            let shift = (pass * 11usize).to_u64()
            if !__radix_prefix_sum(hist, base, nb, len) {
                i = 0usize
                while i < len {
                    let p = __mem_read[(u64, usize)](src, i)
                    let b = base + ((p.0 >> shift) & mask).to_usize()
                    let pos = __mem_read[usize](hist, b)
                    __mem_write[(u64, usize)](dst, pos, move p)
                    __mem_write[usize](hist, b, pos + 1usize)
                    i += 1usize
                }
                let tmp = src
                src = dst
                dst = tmp
            }
            pass += 1usize
        }

        i = 0usize
        while i < len {
            let p = __mem_read[(u64, usize)](src, i)
            __mem_write[usize](perm_ptr, i, p.1)
            i += 1usize
        }
        __mem_dealloc[(u64, usize)](scratch_pairs, len)
        __mem_dealloc[usize](hist, 12288usize)
        __mem_dealloc[(u64, usize)](pairs, len)
        return 2i32
    }

    // Non-primitive `K`, small `len`, or `--no-sort-dispatch`: driftsort on `(K, orig_idx)`.
    var cached = List[(K, usize)].with_capacity(len)
    var i: usize = 0usize
    while i < len {
        let k = __mem_read[K](keys_ptr, i)
        cached.push((move k, i))
        i += 1usize
    }
    if kkind == 10i32 || kkind == 11i32 {
        cached.sort_by(fn(a: (K, usize), b: (K, usize)) => __sort_key_encode[K](a.0) < __sort_key_encode[K](b.0))
    } else {
        cached.sort_by(fn(a: (K, usize), b: (K, usize)) => a.0 < b.0)
    }
    let cached_ptr = cached.ptr.addr()
    i = 0usize
    while i < len {
        let p = __mem_read[(K, usize)](cached_ptr, i)
        let idx = p.1
        __mem_forget[(K, usize)](move p)
        __mem_write[usize](perm_ptr, i, idx)
        i += 1usize
    }
    2i32
}

// Applies a permutation `perm_ptr[0..len]` to a single `@soa` column `col_ptr[0..len]`
// using one per-column scratch buffer (sequential writes, Drop-safe).
pub fn __soa_gather_col[F](col_ptr: usize, perm_ptr: usize, len: usize) {
    let scratch = __mem_alloc[F](len)
    var i: usize = 0usize
    while i < len {
        let idx = __mem_read[usize](perm_ptr, i)
        let v = __mem_read[F](col_ptr, idx)
        __mem_write[F](scratch, i, move v)
        i += 1usize
    }
    __mem_copy_nonoverlapping[F](scratch, col_ptr, len)
    __mem_dealloc[F](scratch, len)
}

// Reverses a single `@soa` column in place (zero scratch allocation).
pub fn __soa_reverse_col[F](col_ptr: usize, len: usize) {
    __sort_reverse[F](col_ptr, 0usize, len)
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
