// Modern standard-library sorting for `SliceMut[T]` and `List[T]`:
// - Unstable (`sort_unstable`, `sort_unstable_by`): ipnsort ported from Rust's
//   `core::slice::sort::unstable` (dual-licensed MIT / Apache-2.0, Lukas Bergdoll &
//   Orson Peters). An optional AVX2 SIMD quicksort for `u64`/`i64`/`u32`/`i32`
//   (ported from Intel `x86-simd-sort`, BSD-3-Clause) lives in `std/sort_simd.ks`
//   and is off by default.
// - Stable: Driftsort-style adaptive natural-run merge sort (`sort`, `sort_by`) —
//   O(n) on sorted/reversed inputs, guaranteed O(n log n) worst-case, preserves
//   relative order of equal elements, single scratch buffer.
// All inner loops use prelude memory intrinsics so there are zero bounds checks.

fn __sort_lt[T](ptr: usize, i: usize, j: usize, cmp: fn(T, T) -> bool) -> bool {
    let a = __mem_read[T](ptr, i);
    let b = __mem_read[T](ptr, j);
    let res = cmp(a, b);
    __mem_forget[T](move a);
    __mem_forget[T](move b);
    res
}

fn __sort_swap[T](ptr: usize, i: usize, j: usize) {
    let a = __mem_read[T](ptr, i);
    let b = __mem_read[T](ptr, j);
    __mem_write[T](ptr, i, move b);
    __mem_write[T](ptr, j, move a)
}

fn __sort_reverse[T](ptr: usize, lo: usize, hi: usize) {
    if hi <= lo + 1usize {
        return
    }
    let mut l = lo;
    let mut r = hi - 1usize;
    while l < r {
        __sort_swap[T](ptr, l, r);
        l += 1usize;
        r -= 1usize;
    }
}

// Strictly stable shift-based insertion sort on `[lo, hi)`.
fn __insertion_sort[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) {
    if hi <= lo + 1usize {
        return
    }
    let mut i = lo + 1usize;
    while i < hi {
        if __sort_lt[T](ptr, i, i - 1usize, cmp) {
            let val = __mem_read[T](ptr, i);
            let mut hole = i;
            while hole > lo {
                let prev = __mem_read[T](ptr, hole - 1usize);
                let less = cmp(val, prev);
                if less {
                    __mem_write[T](ptr, hole, move prev);
                    hole -= 1usize;
                } else {
                    __mem_forget[T](move prev);
                    break
                }
            }
            __mem_write[T](ptr, hole, move val)
        }
        i += 1usize;
    }
}

// ---------------------------------------------------------------------------
// Unstable ipnsort (ported from Rust's `core::slice::sort::unstable`, MIT/Apache-2.0)
// ---------------------------------------------------------------------------

// Heapsort fallback on `[lo, hi)` guaranteeing O(n log n) worst case (marked cold+noinline).
fn __ipn_sift_down[T](ptr: usize, lo: usize, start: usize, end: usize, cmp: fn(T, T) -> bool) {
    let mut root = start;
    while root * 2usize + 1usize < end {
        let mut child = root * 2usize + 1usize;
        if child + 1usize < end && __sort_lt[T](ptr, lo + child, lo + child + 1usize, cmp) {
            child += 1usize;
        }
        if __sort_lt[T](ptr, lo + root, lo + child, cmp) {
            __sort_swap[T](ptr, lo + root, lo + child);
            root = child;
        } else {
            return
        }
    }
}

fn __ipn_heapsort[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) {
    let n = hi - lo;
    if n <= 1usize {
        return
    }
    let mut i = n / 2usize;
    while i > 0usize {
        i -= 1usize;
        __ipn_sift_down[T](ptr, lo, i, n, cmp)
    }
    let mut end = n;
    while end > 1usize {
        end -= 1usize;
        __sort_swap[T](ptr, lo, lo + end);
        __ipn_sift_down[T](ptr, lo, 0usize, end, cmp)
    }
}

// Pivot selection: recursive pseudomedian of 3 approximating sqrt(n) samples.
// PSEUDO_MEDIAN_REC_THRESHOLD = 64 (matches Rust `shared/pivot.rs`).
fn __ipn_median3[T](ptr: usize, a: usize, b: usize, c: usize, cmp: fn(T, T) -> bool) -> usize {
    let x = __sort_lt[T](ptr, a, b, cmp);
    let y = __sort_lt[T](ptr, a, c, cmp);
    if x == y {
        let z = __sort_lt[T](ptr, b, c, cmp);
        if z != x { c } else { b }
    } else {
        a
    }
}

fn __ipn_median3_rec[T](ptr: usize, a: usize, b: usize, c: usize, n: usize, cmp: fn(T, T) -> bool) -> usize {
    let mut ma = a;
    let mut mb = b;
    let mut mc = c;
    if n * 8usize >= 64usize {
        let n8 = n / 8usize;
        ma = __ipn_median3_rec[T](ptr, ma, ma + n8 * 4usize, ma + n8 * 7usize, n8, cmp);
        mb = __ipn_median3_rec[T](ptr, mb, mb + n8 * 4usize, mb + n8 * 7usize, n8, cmp);
        mc = __ipn_median3_rec[T](ptr, mc, mc + n8 * 4usize, mc + n8 * 7usize, n8, cmp);
    }
    __ipn_median3[T](ptr, ma, mb, mc, cmp)
}

fn __ipn_choose_pivot[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) -> usize {
    let len = hi - lo;
    let len_div_8 = len / 8usize;
    let a = lo;
    let b = lo + len_div_8 * 4usize;
    let c = lo + len_div_8 * 7usize;
    if len < 64usize {
        __ipn_median3[T](ptr, a, b, c, cmp)
    } else {
        __ipn_median3_rec[T](ptr, a, b, c, len_div_8, cmp)
    }
}

// Small-sort primitives (matches Rust `shared/smallsort.rs`).
fn __ipn_insertion_sort_shift_left[T](ptr: usize, lo: usize, hi: usize, offset: usize, cmp: fn(T, T) -> bool) {
    let mut tail = lo + offset;
    while tail < hi {
        if __sort_lt[T](ptr, tail, tail - 1usize, cmp) {
            let tmp = __mem_read[T](ptr, tail);
            let mut dst = tail;
            let mut sift = tail - 1usize;
            while true {
                let sv = __mem_read[T](ptr, sift);
                __mem_write[T](ptr, dst, move sv);
                dst = sift;
                if sift == lo {
                    break
                }
                sift -= 1usize;
                let pv = __mem_read[T](ptr, sift);
                let lt = cmp(tmp, pv);
                __mem_forget[T](move pv);
                if !lt {
                    break
                }
            }
            __mem_write[T](ptr, dst, move tmp)
        }
        tail += 1usize;
    }
}

fn __ipn_swap_if_less[T](ptr: usize, base: usize, a_pos: usize, b_pos: usize, cmp: fn(T, T) -> bool) {
    let ia = base + a_pos;
    let ib = base + b_pos;
    let va = __mem_read[T](ptr, ia);
    let vb = __mem_read[T](ptr, ib);
    let should_swap = cmp(vb, va);
    __mem_forget[T](move va);
    __mem_forget[T](move vb);
    let a_src = if should_swap { ib } else { ia };
    let b_src = if should_swap { ia } else { ib };
    let new_a = __mem_read[T](ptr, a_src);
    let new_b = __mem_read[T](ptr, b_src);
    __mem_write[T](ptr, ia, move new_a);
    __mem_write[T](ptr, ib, move new_b)
}

// Optimal 9-element sorting network (25 compare-exchanges).
fn __ipn_sort9_optimal[T](ptr: usize, base: usize, cmp: fn(T, T) -> bool) {
    __ipn_swap_if_less[T](ptr, base, 0usize, 3usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 1usize, 7usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 2usize, 5usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 4usize, 8usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 0usize, 7usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 2usize, 4usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 3usize, 8usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 5usize, 6usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 0usize, 2usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 1usize, 3usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 4usize, 5usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 7usize, 8usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 1usize, 4usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 3usize, 6usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 5usize, 7usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 0usize, 1usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 2usize, 4usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 3usize, 5usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 6usize, 8usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 2usize, 3usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 4usize, 5usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 6usize, 7usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 1usize, 2usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 3usize, 4usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 5usize, 6usize, cmp)
}

// Optimal 13-element sorting network (45 compare-exchanges).
fn __ipn_sort13_optimal[T](ptr: usize, base: usize, cmp: fn(T, T) -> bool) {
    __ipn_swap_if_less[T](ptr, base, 0usize, 12usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 1usize, 10usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 2usize, 9usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 3usize, 7usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 5usize, 11usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 6usize, 8usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 1usize, 6usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 2usize, 3usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 4usize, 11usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 7usize, 9usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 8usize, 10usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 0usize, 4usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 1usize, 2usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 3usize, 6usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 7usize, 8usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 9usize, 10usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 11usize, 12usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 4usize, 6usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 5usize, 9usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 8usize, 11usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 10usize, 12usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 0usize, 5usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 3usize, 8usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 4usize, 7usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 6usize, 11usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 9usize, 10usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 0usize, 1usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 2usize, 5usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 6usize, 9usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 7usize, 8usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 10usize, 11usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 1usize, 3usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 2usize, 4usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 5usize, 6usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 9usize, 10usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 1usize, 2usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 3usize, 4usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 5usize, 7usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 6usize, 8usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 2usize, 3usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 4usize, 5usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 6usize, 7usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 8usize, 9usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 3usize, 4usize, cmp);
    __ipn_swap_if_less[T](ptr, base, 5usize, 6usize, cmp)
}

// Branchless bidirectional merge of `src[..len/2]` and `src[len/2..len]` into `dst`.
fn __ipn_bidirectional_merge[T](src: usize, len: usize, dst: usize, cmp: fn(T, T) -> bool) {
    let len_div_2 = len / 2usize;
    let mut left: usize = 0usize;
    let mut right = len_div_2;
    let mut d: usize = 0usize;
    let mut left_rev = len_div_2 - 1usize;
    let mut right_rev = len - 1usize;
    let mut d_rev = len - 1usize;

    let mut k: usize = 0usize;
    while k < len_div_2 {
        // merge_up
        let lv = __mem_read[T](src, left);
        let rv = __mem_read[T](src, right);
        let is_l = !cmp(rv, lv);
        __mem_forget[T](move lv);
        __mem_forget[T](move rv);
        let up_src = if is_l { left } else { right };
        let up_val = __mem_read[T](src, up_src);
        __mem_write[T](dst, d, move up_val);
        left += if is_l { 1usize } else { 0usize };
        right += if is_l { 0usize } else { 1usize };
        d += 1usize;

        // merge_down
        let lvr = __mem_read[T](src, left_rev);
        let rvr = __mem_read[T](src, right_rev);
        let is_lr = !cmp(rvr, lvr);
        __mem_forget[T](move lvr);
        __mem_forget[T](move rvr);
        let dn_src = if is_lr { right_rev } else { left_rev };
        let dn_val = __mem_read[T](src, dn_src);
        __mem_write[T](dst, d_rev, move dn_val);
        right_rev -= if is_lr { 1usize } else { 0usize };
        left_rev -= if is_lr { 0usize } else { 1usize };
        d_rev -= 1usize;

        k += 1usize;
    }

    let left_end = left_rev + 1usize;
    if __bit_and_u64(len.to_u64(), 1u64) != 0u64 {
        let left_nonempty = left < left_end;
        let last_src = if left_nonempty { left } else { right };
        let last_val = __mem_read[T](src, last_src);
        __mem_write[T](dst, d, move last_val)
    }
}

// Network small-sort for small types (`size <= 8`, threshold 32).
fn __ipn_small_sort_network[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) {
    let len = hi - lo;
    if len < 2usize {
        return
    }
    let len_div_2 = len / 2usize;
    let no_merge = len < 18usize;
    let mut r_lo = lo;
    let mut r_hi = if no_merge { hi } else { lo + len_div_2 };

    while true {
        let r_len = r_hi - r_lo;
        let presorted = if r_len >= 13usize {
            __ipn_sort13_optimal[T](ptr, r_lo, cmp);
            13usize
        } else if r_len >= 9usize {
            __ipn_sort9_optimal[T](ptr, r_lo, cmp);
            9usize
        } else {
            1usize
        };
        __ipn_insertion_sort_shift_left[T](ptr, r_lo, r_hi, presorted, cmp);
        if no_merge || r_lo != lo {
            break
        }
        r_lo = lo + len_div_2;
        r_hi = hi;
    }

    if !no_merge {
        let mut scratch_buf: Array[u64, 32] = Array.filled(0u64);
        let scratch = ptr_of(&scratch_buf).cast[u8]().addr();
        let base_addr = ptr + lo * __mem_size_of[T]();
        __ipn_bidirectional_merge[T](base_addr, len, scratch, cmp);
        __mem_copy_nonoverlapping[T](scratch, base_addr, len)
    }
}

// Branchless cyclic Lomuto partition (matches Rust `partition_lomuto_branchless_cyclic`).
fn __ipn_partition_lomuto[T](base_ptr: usize, len: usize, pivot_ptr: usize, cmp: fn(T, T) -> bool) -> usize {
    if len == 0usize {
        return 0usize
    }
    let gap_val = __mem_read[T](base_ptr, 0usize);
    let mut gap_pos: usize = 0usize;
    let mut num_lt: usize = 0usize;
    let mut right: usize = 1usize;

    let unroll_len = if __mem_size_of[T]() <= 16usize { 2usize } else { 1usize };
    let unroll_end = len - (unroll_len - 1usize);
    while right < unroll_end {
        if unroll_len == 2usize {
            // Step 1
            let rv1 = __mem_read[T](base_ptr, right);
            let pv1 = __mem_read[T](pivot_ptr, 0usize);
            let lt1 = cmp(rv1, pv1);
            __mem_forget[T](move pv1);
            let lv1 = __mem_read[T](base_ptr, num_lt);
            __mem_write[T](base_ptr, gap_pos, move lv1);
            __mem_write[T](base_ptr, num_lt, move rv1);
            gap_pos = right;
            num_lt += if lt1 { 1usize } else { 0usize };
            right += 1usize;

            // Step 2
            let rv2 = __mem_read[T](base_ptr, right);
            let pv2 = __mem_read[T](pivot_ptr, 0usize);
            let lt2 = cmp(rv2, pv2);
            __mem_forget[T](move pv2);
            let lv2 = __mem_read[T](base_ptr, num_lt);
            __mem_write[T](base_ptr, gap_pos, move lv2);
            __mem_write[T](base_ptr, num_lt, move rv2);
            gap_pos = right;
            num_lt += if lt2 { 1usize } else { 0usize };
            right += 1usize;
        } else {
            let rv = __mem_read[T](base_ptr, right);
            let pv = __mem_read[T](pivot_ptr, 0usize);
            let lt = cmp(rv, pv);
            __mem_forget[T](move pv);
            let lv = __mem_read[T](base_ptr, num_lt);
            __mem_write[T](base_ptr, gap_pos, move lv);
            __mem_write[T](base_ptr, num_lt, move rv);
            gap_pos = right;
            num_lt += if lt { 1usize } else { 0usize };
            right += 1usize;
        }
    }
    if right < len {
        let rv = __mem_read[T](base_ptr, right);
        let pv = __mem_read[T](pivot_ptr, 0usize);
        let lt = cmp(rv, pv);
        __mem_forget[T](move pv);
        let lv = __mem_read[T](base_ptr, num_lt);
        __mem_write[T](base_ptr, gap_pos, move lv);
        __mem_write[T](base_ptr, num_lt, move rv);
        gap_pos = right;
        num_lt += if lt { 1usize } else { 0usize };
    }
    // Finalize cyclic permutation with saved `gap_val`.
    let pv_end = __mem_read[T](pivot_ptr, 0usize);
    let lt_end = cmp(gap_val, pv_end);
    __mem_forget[T](move pv_end);
    let lv_end = __mem_read[T](base_ptr, num_lt);
    __mem_write[T](base_ptr, gap_pos, move lv_end);
    __mem_write[T](base_ptr, num_lt, move gap_val);
    num_lt += if lt_end { 1usize } else { 0usize };
    num_lt
}

// Flipped branchless cyclic Lomuto partition (`!cmp(pivot, elem)`) for equal-element filtering.
fn __ipn_partition_lomuto_eq[T](base_ptr: usize, len: usize, pivot_ptr: usize, cmp: fn(T, T) -> bool) -> usize {
    if len == 0usize {
        return 0usize
    }
    let gap_val = __mem_read[T](base_ptr, 0usize);
    let mut gap_pos: usize = 0usize;
    let mut num_lt: usize = 0usize;
    let mut right: usize = 1usize;
    while right < len {
        let rv = __mem_read[T](base_ptr, right);
        let pv = __mem_read[T](pivot_ptr, 0usize);
        let le = !cmp(pv, rv);
        __mem_forget[T](move pv);
        let lv = __mem_read[T](base_ptr, num_lt);
        __mem_write[T](base_ptr, gap_pos, move lv);
        __mem_write[T](base_ptr, num_lt, move rv);
        gap_pos = right;
        num_lt += if le { 1usize } else { 0usize };
        right += 1usize;
    }
    let pv_end = __mem_read[T](pivot_ptr, 0usize);
    let le_end = !cmp(pv_end, gap_val);
    __mem_forget[T](move pv_end);
    let lv_end = __mem_read[T](base_ptr, num_lt);
    __mem_write[T](base_ptr, gap_pos, move lv_end);
    __mem_write[T](base_ptr, num_lt, move gap_val);
    num_lt += if le_end { 1usize } else { 0usize };
    num_lt
}

// Branchy Hoare partition for large types (`size > 96`, marked cold+noinline).
fn __ipn_partition_hoare_slow[T](base_ptr: usize, len: usize, pivot_ptr: usize, cmp: fn(T, T) -> bool) -> usize {
    if len == 0usize {
        return 0usize
    }
    let mut left: usize = 0usize;
    let mut right = len;
    while true {
        while left < right {
            let lv = __mem_read[T](base_ptr, left);
            let pv = __mem_read[T](pivot_ptr, 0usize);
            let lt = cmp(lv, pv);
            __mem_forget[T](move lv);
            __mem_forget[T](move pv);
            if !lt {
                break
            }
            left += 1usize;
        }
        while left < right {
            right -= 1usize;
            let rv = __mem_read[T](base_ptr, right);
            let pv = __mem_read[T](pivot_ptr, 0usize);
            let lt = cmp(rv, pv);
            __mem_forget[T](move rv);
            __mem_forget[T](move pv);
            if lt {
                break
            }
        }
        if left >= right {
            break
        }
        __sort_swap[T](base_ptr, left, right);
        left += 1usize;
    }
    left
}

fn __ipn_partition[T](ptr: usize, lo: usize, hi: usize, pivot_pos: usize, cmp: fn(T, T) -> bool) -> usize {
    let len = hi - lo;
    if len == 0usize {
        return 0usize
    }
    __sort_swap[T](ptr, lo, pivot_pos);
    let elem_sz = __mem_size_of[T]();
    let pivot_ptr = ptr + lo * elem_sz;
    let rest_ptr = pivot_ptr + elem_sz;
    let rest_len = len - 1usize;
    let num_lt = if elem_sz <= 96usize {
        __ipn_partition_lomuto[T](rest_ptr, rest_len, pivot_ptr, cmp)
    } else {
        __ipn_partition_hoare_slow[T](rest_ptr, rest_len, pivot_ptr, cmp)
    };
    __sort_swap[T](ptr, lo, lo + num_lt);
    num_lt
}

fn __ipn_partition_eq[T](ptr: usize, lo: usize, hi: usize, pivot_pos: usize, cmp: fn(T, T) -> bool) -> usize {
    let len = hi - lo;
    if len == 0usize {
        return 0usize
    }
    __sort_swap[T](ptr, lo, pivot_pos);
    let elem_sz = __mem_size_of[T]();
    let pivot_ptr = ptr + lo * elem_sz;
    let rest_ptr = pivot_ptr + elem_sz;
    let rest_len = len - 1usize;
    let num_lt = __ipn_partition_lomuto_eq[T](rest_ptr, rest_len, pivot_ptr, cmp);
    __sort_swap[T](ptr, lo, lo + num_lt);
    num_lt
}

fn __floor_log2(n: usize) -> usize {
    let mut x = n;
    let mut r: usize = 0usize;
    while x > 1usize {
        x = x / 2usize;
        r += 1usize;
    }
    r
}

// Main recursive ipnsort quicksort loop (matches Rust `unstable/quicksort.rs`).
fn __ipn_quicksort[T](ptr: usize, lo_in: usize, hi_in: usize, has_anc_in: bool, limit_in: usize, cmp: fn(T, T) -> bool) {
    let mut lo = lo_in;
    let mut hi = hi_in;
    let mut has_anc = has_anc_in;
    let mut limit = limit_in;
    let small_thresh = if __mem_size_of[T]() <= 8usize { 32usize } else { 16usize };
    while true {
        let len = hi - lo;
        if len <= small_thresh {
            if __mem_size_of[T]() <= 8usize {
                __ipn_small_sort_network[T](ptr, lo, hi, cmp)
            } else if len >= 2usize {
                __ipn_insertion_sort_shift_left[T](ptr, lo, hi, 1usize, cmp)
            }
            return
        }
        if limit == 0usize {
            __ipn_heapsort[T](ptr, lo, hi, cmp);
            return
        }
        limit -= 1usize;

        let pivot_pos = __ipn_choose_pivot[T](ptr, lo, hi, cmp);
        if has_anc && !__sort_lt[T](ptr, lo - 1usize, pivot_pos, cmp) {
            let num_lt = __ipn_partition_eq[T](ptr, lo, hi, pivot_pos, cmp);
            lo = lo + num_lt + 1usize;
            has_anc = false;
            continue
        }

        let num_lt = __ipn_partition[T](ptr, lo, hi, pivot_pos, cmp);
        let pivot_final = lo + num_lt;
        __ipn_quicksort[T](ptr, lo, pivot_final, has_anc, limit, cmp);
        lo = pivot_final + 1usize;
        has_anc = true;
    }
}

// Outlined ipnsort entrypoint (marked noinline, matches Rust `unstable/mod.rs::ipnsort`).
fn __ipn_sort_main[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    // Existing sorted/reversed run detection.
    let mut run_len: usize = 2usize;
    let mut was_reversed = false;
    if __sort_lt[T](ptr, 1usize, 0usize, cmp) {
        was_reversed = true;
        while run_len < len && __sort_lt[T](ptr, run_len, run_len - 1usize, cmp) {
            run_len += 1usize;
        }
    } else {
        while run_len < len && !__sort_lt[T](ptr, run_len, run_len - 1usize, cmp) {
            run_len += 1usize;
        }
    }
    if run_len == len {
        if was_reversed {
            __sort_reverse[T](ptr, 0usize, len)
        }
        return
    }
    let limit = 2usize * __floor_log2(len);
    __ipn_quicksort[T](ptr, 0usize, len, false, limit, cmp)
}

fn __ipnsort_by[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    if len < 2usize {
        return
    }
    if len <= 20usize {
        __ipn_insertion_sort_shift_left[T](ptr, 0usize, len, 1usize, cmp);
        return
    }
    __ipn_sort_main[T](ptr, len, cmp)
}

// ---------------------------------------------------------------------------
// Stable Driftsort-style adaptive natural-run merge sort
// ---------------------------------------------------------------------------

// Merges sorted adjacent runs `[left, mid)` and `[mid, right)` stably using `scratch`.
fn __stable_merge[T](
    ptr: usize,
    scratch: usize,
    left: usize,
    mid: usize,
    right: usize,
    cmp: fn(T, T) -> bool,
) {
    let l_len = mid - left;
    let r_len = right - mid;
    if l_len == 0usize || r_len == 0usize {
        return
    }
    // Fast path: already in order.
    if !__sort_lt[T](ptr, mid, mid - 1usize, cmp) {
        return
    }
    let elem_sz = __mem_size_of[T]();
    if l_len <= r_len {
        __mem_copy_nonoverlapping[T](ptr + left * elem_sz, scratch, l_len);
        let mut li: usize = 0usize;
        let mut ri = mid;
        let mut dst = left;
        while li < l_len && ri < right {
            let lv = __mem_read[T](scratch, li);
            let rv = __mem_read[T](ptr, ri);
            let right_smaller = cmp(rv, lv);
            if right_smaller {
                __mem_forget[T](move lv);
                __mem_write[T](ptr, dst, move rv);
                ri += 1usize;
            } else {
                __mem_forget[T](move rv);
                __mem_write[T](ptr, dst, move lv);
                li += 1usize;
            }
            dst += 1usize;
        }
        if li < l_len {
            __mem_copy_nonoverlapping[T](scratch + li * elem_sz, ptr + dst * elem_sz, l_len - li)
        }
    } else {
        __mem_copy_nonoverlapping[T](ptr + mid * elem_sz, scratch, r_len);
        let mut li = mid;
        let mut ri = r_len;
        let mut dst = right;
        while li > left && ri > 0usize {
            let lv = __mem_read[T](ptr, li - 1usize);
            let rv = __mem_read[T](scratch, ri - 1usize);
            let right_smaller = cmp(rv, lv);
            dst -= 1usize;
            if right_smaller {
                __mem_forget[T](move rv);
                __mem_write[T](ptr, dst, move lv);
                li -= 1usize;
            } else {
                __mem_forget[T](move lv);
                __mem_write[T](ptr, dst, move rv);
                ri -= 1usize;
            }
        }
        if ri > 0usize {
            __mem_copy_nonoverlapping[T](scratch, ptr + left * elem_sz, ri)
        }
    }
}

fn __driftsort_by[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    if len <= 1usize {
        return
    }
    if len <= 24usize {
        __insertion_sort[T](ptr, 0usize, len, cmp);
        return
    }

    let scratch = __mem_alloc[T](len);
    let mut run_start: Array[usize, 64] = Array.filled(0usize);
    let mut run_len: Array[usize, 64] = Array.filled(0usize);
    let rs_p = ptr_of(&run_start).cast[usize]().addr();
    let rl_p = ptr_of(&run_len).cast[usize]().addr();
    let mut nruns: usize = 0usize;

    let mut i: usize = 0usize;
    while i < len {
        let start = i;
        let mut end = i + 1usize;
        if end < len {
            if __sort_lt[T](ptr, end, start, cmp) {
                // Strictly descending run: safe to reverse without breaking stability.
                end += 1usize;
                while end < len && __sort_lt[T](ptr, end, end - 1usize, cmp) {
                    end += 1usize;
                }
                __sort_reverse[T](ptr, start, end)
            } else {
                // Non-decreasing run.
                end += 1usize;
                while end < len && !__sort_lt[T](ptr, end, end - 1usize, cmp) {
                    end += 1usize;
                }
            }
        }
        let mut rlen = end - start;
        if rlen < 24usize {
            let target = if start + 24usize < len { start + 24usize } else { len };
            __insertion_sort[T](ptr, start, target, cmp);
            end = target;
            rlen = end - start;
        }
        __mem_write[usize](rs_p, nruns, start);
        __mem_write[usize](rl_p, nruns, rlen);
        nruns += 1usize;
        i = end;

        // Maintain Timsort/Driftsort merge invariant on the run stack.
        while nruns > 1usize {
            let mut n = nruns - 2usize;
            let ln = __mem_read[usize](rl_p, n);
            let ln1 = __mem_read[usize](rl_p, n + 1usize);
            if n > 0usize && __mem_read[usize](rl_p, n - 1usize) <= ln + ln1 {
                if __mem_read[usize](rl_p, n - 1usize) < ln1 {
                    n -= 1usize;
                }
                let s0 = __mem_read[usize](rs_p, n);
                let l0 = __mem_read[usize](rl_p, n);
                let l1 = __mem_read[usize](rl_p, n + 1usize);
                __stable_merge[T](ptr, scratch, s0, s0 + l0, s0 + l0 + l1, cmp);
                __mem_write[usize](rl_p, n, l0 + l1);
                if n + 2usize < nruns {
                    __mem_write[usize](rs_p, n + 1usize, __mem_read[usize](rs_p, n + 2usize));
                    __mem_write[usize](rl_p, n + 1usize, __mem_read[usize](rl_p, n + 2usize))
                }
                nruns -= 1usize;
            } else if ln <= ln1 {
                let s0 = __mem_read[usize](rs_p, n);
                __stable_merge[T](ptr, scratch, s0, s0 + ln, s0 + ln + ln1, cmp);
                __mem_write[usize](rl_p, n, ln + ln1);
                nruns -= 1usize;
            } else {
                break
            }
        }
    }

    // Collapse remaining runs on the stack.
    while nruns > 1usize {
        let mut n = nruns - 2usize;
        if n > 0usize && __mem_read[usize](rl_p, n - 1usize) < __mem_read[usize](rl_p, n + 1usize) {
            n -= 1usize;
        }
        let s0 = __mem_read[usize](rs_p, n);
        let l0 = __mem_read[usize](rl_p, n);
        let l1 = __mem_read[usize](rl_p, n + 1usize);
        __stable_merge[T](ptr, scratch, s0, s0 + l0, s0 + l0 + l1, cmp);
        __mem_write[usize](rl_p, n, l0 + l1);
        if n + 2usize < nruns {
            __mem_write[usize](rs_p, n + 1usize, __mem_read[usize](rs_p, n + 2usize));
            __mem_write[usize](rl_p, n + 1usize, __mem_read[usize](rl_p, n + 2usize))
        }
        nruns -= 1usize;
    }

    __mem_dealloc[T](scratch, len)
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
}

impl[T: Ord] SliceMut[T] {
    pub fn sort(inout self) {
        self.sort_by(fn(a: T, b: T) => a < b)
    }

    pub fn sort_unstable(inout self) {
        self.sort_unstable_by(fn(a: T, b: T) => a < b)
    }
}

impl[T] List[T] {
    pub fn sort_by(inout self, cmp: fn(T, T) -> bool) {
        __driftsort_by[T](self.ptr.addr(), self.len, cmp)
    }

    pub fn sort_unstable_by(inout self, cmp: fn(T, T) -> bool) {
        __ipnsort_by[T](self.ptr.addr(), self.len, cmp)
    }
}

impl[T: Ord] List[T] {
    pub fn sort(inout self) {
        self.sort_by(fn(a: T, b: T) => a < b)
    }

    pub fn sort_unstable(inout self) {
        self.sort_unstable_by(fn(a: T, b: T) => a < b)
    }
}

// Internal prelude self-test hook for Stage 3.6 AVX2 SIMD builtins (monomorphized only when called).
pub fn __simd_selftest_avx2() -> bool {
    assert(__popcnt_u32(0u32) == 0u32);
    assert(__popcnt_u32(0b10110101u32) == 5u32);
    assert(__popcnt_u32(0xFFFFFFFFu32) == 32u32);

    if !__simd_has_avx2() {
        return false
    }

    // --- 64-bit unsigned (`u64x4`) ---
    let mut buf_u64: Array[u64, 6] = [99u64, 10u64, 0xFFFFFFFFFFFFFFFFu64, 5u64, 42u64, 77u64];
    let base_u64 = ptr_of(&buf_u64).cast[u8]().addr() + 8usize; // unaligned/offset +8B -> [10, u64::MAX, 5, 42]
    let vu64 = __simd_load_u64x4(base_u64);
    assert(vu64[0] == 10u64 && vu64[1] == 0xFFFFFFFFFFFFFFFFu64 && vu64[2] == 5u64 && vu64[3] == 42u64);

    let piv_u64 = __simd_splat_u64x4(20u64);
    assert(piv_u64[0] == 20u64 && piv_u64[3] == 20u64);

    let m_u64 = __simd_cmp_lt_u64x4(vu64, piv_u64);
    let mm_u64 = __simd_movemask_u64x4(m_u64);
    assert(mm_u64 == 0b0101u32); // lanes 0 (10) and 2 (5) < 20; lane 1 (u64::MAX) is NOT < 20
    assert(__popcnt_u32(mm_u64) == 2u32);

    let bl_u64 = __simd_blend_u64x4(m_u64, __simd_splat_u64x4(100u64), __simd_splat_u64x4(200u64));
    assert(bl_u64[0] == 200u64 && bl_u64[1] == 100u64 && bl_u64[2] == 200u64 && bl_u64[3] == 100u64);

    let perm_u64 = __simd_permute_u64x4(vu64, [3u32, 0u32, 2u32, 1u32]);
    assert(perm_u64[0] == 42u64 && perm_u64[1] == 10u64 && perm_u64[2] == 5u64 && perm_u64[3] == 0xFFFFFFFFFFFFFFFFu64);

    let mn_u64 = __simd_min_u64x4(vu64, piv_u64);
    let mx_u64 = __simd_max_u64x4(vu64, piv_u64);
    assert(mn_u64[0] == 10u64 && mn_u64[1] == 20u64 && mn_u64[2] == 5u64 && mn_u64[3] == 20u64);
    assert(mx_u64[0] == 20u64 && mx_u64[1] == 0xFFFFFFFFFFFFFFFFu64 && mx_u64[2] == 20u64 && mx_u64[3] == 42u64);

    let mut out_u64: Array[u64, 5] = Array.filled(0u64);
    let out_u64_addr = ptr_of(&out_u64).cast[u8]().addr() + 8usize;
    __simd_store_u64x4(out_u64_addr, perm_u64);
    assert(out_u64[1] == 42u64 && out_u64[2] == 10u64 && out_u64[3] == 5u64 && out_u64[4] == 0xFFFFFFFFFFFFFFFFu64);

    let mut cs_u64: Array[u64, 4] = Array.filled(0u64);
    let cnt_u64 = __simd_compress_store_u64x4(ptr_of(&cs_u64).cast[u8]().addr(), vu64, mm_u64);
    assert(cnt_u64 == 2usize && cs_u64[0] == 10u64 && cs_u64[1] == 5u64);
    let cnt_u64_zero = __simd_compress_store_u64x4(ptr_of(&cs_u64).cast[u8]().addr(), vu64, 0u32);
    assert(cnt_u64_zero == 0usize);
    let cnt_u64_all = __simd_compress_store_u64x4(ptr_of(&cs_u64).cast[u8]().addr(), vu64, 0xFu32);
    assert(cnt_u64_all == 4usize && cs_u64[0] == 10u64 && cs_u64[1] == 0xFFFFFFFFFFFFFFFFu64 && cs_u64[2] == 5u64 && cs_u64[3] == 42u64);

    // --- 64-bit signed (`i64x4`) ---
    let mut buf_i64: Array[i64, 4] = [-100i64, 50i64, -1i64, 0i64];
    let vi64 = __simd_load_i64x4(ptr_of(&buf_i64).cast[u8]().addr());
    let piv_i64 = __simd_splat_i64x4(0i64);
    let m_i64 = __simd_cmp_lt_i64x4(vi64, piv_i64);
    let mm_i64 = __simd_movemask_i64x4(m_i64);
    assert(mm_i64 == 0b0101u32); // -100 and -1 are < 0
    let mn_i64 = __simd_min_i64x4(vi64, piv_i64);
    let mx_i64 = __simd_max_i64x4(vi64, piv_i64);
    assert(mn_i64[0] == -100i64 && mn_i64[1] == 0i64 && mn_i64[2] == -1i64 && mn_i64[3] == 0i64);
    assert(mx_i64[0] == 0i64 && mx_i64[1] == 50i64 && mx_i64[2] == 0i64 && mx_i64[3] == 0i64);
    let bl_i64 = __simd_blend_i64x4(m_i64, piv_i64, vi64);
    assert(bl_i64[0] == -100i64 && bl_i64[1] == 0i64 && bl_i64[2] == -1i64 && bl_i64[3] == 0i64);
    let perm_i64 = __simd_permute_i64x4(vi64, [2u32, 3u32, 0u32, 1u32]);
    assert(perm_i64[0] == -1i64 && perm_i64[1] == 0i64 && perm_i64[2] == -100i64 && perm_i64[3] == 50i64);
    let mut cs_i64: Array[i64, 4] = Array.filled(0i64);
    __simd_store_i64x4(ptr_of(&cs_i64).cast[u8]().addr(), perm_i64);
    assert(cs_i64[0] == -1i64 && cs_i64[3] == 50i64);
    let cnt_i64 = __simd_compress_store_i64x4(ptr_of(&cs_i64).cast[u8]().addr(), vi64, mm_i64);
    assert(cnt_i64 == 2usize && cs_i64[0] == -100i64 && cs_i64[1] == -1i64);

    // --- 32-bit unsigned (`u32x8`) ---
    let mut buf_u32: Array[u32, 9] = [0u32, 5u32, 0xFFFFFFFFu32, 3u32, 100u32, 9u32, 10u32, 1u32, 50u32];
    let base_u32 = ptr_of(&buf_u32).cast[u8]().addr() + 4usize; // unaligned +4B
    let vu32 = __simd_load_u32x8(base_u32);
    let piv_u32 = __simd_splat_u32x8(10u32);
    let m_u32 = __simd_cmp_lt_u32x8(vu32, piv_u32);
    let mm_u32 = __simd_movemask_u32x8(m_u32);
    // lanes < 10: 0(5), 2(3), 4(9), 6(1) -> bits 0,2,4,6 = 0b01010101 = 85
    assert(mm_u32 == 85u32);
    assert(__popcnt_u32(mm_u32) == 4u32);
    let mn_u32 = __simd_min_u32x8(vu32, piv_u32);
    let mx_u32 = __simd_max_u32x8(vu32, piv_u32);
    assert(mn_u32[0] == 5u32 && mn_u32[1] == 10u32 && mx_u32[1] == 0xFFFFFFFFu32 && mx_u32[6] == 10u32);
    let bl_u32 = __simd_blend_u32x8(m_u32, __simd_splat_u32x8(0u32), vu32);
    assert(bl_u32[0] == 5u32 && bl_u32[1] == 0u32 && bl_u32[2] == 3u32 && bl_u32[6] == 1u32);
    let perm_u32 = __simd_permute_u32x8(vu32, [7u32, 6u32, 5u32, 4u32, 3u32, 2u32, 1u32, 0u32]);
    assert(perm_u32[0] == 50u32 && perm_u32[1] == 1u32 && perm_u32[7] == 5u32);
    let mut cs_u32: Array[u32, 8] = Array.filled(0u32);
    __simd_store_u32x8(ptr_of(&cs_u32).cast[u8]().addr(), perm_u32);
    assert(cs_u32[0] == 50u32 && cs_u32[7] == 5u32);
    let cnt_u32 = __simd_compress_store_u32x8(ptr_of(&cs_u32).cast[u8]().addr(), vu32, mm_u32);
    assert(cnt_u32 == 4usize && cs_u32[0] == 5u32 && cs_u32[1] == 3u32 && cs_u32[2] == 9u32 && cs_u32[3] == 1u32);

    // --- 32-bit signed (`i32x8`) ---
    let mut buf_i32: Array[i32, 8] = [-50i32, 10i32, -1i32, 0i32, 7i32, -200i32, 3i32, -4i32];
    let vi32 = __simd_load_i32x8(ptr_of(&buf_i32).cast[u8]().addr());
    let piv_i32 = __simd_splat_i32x8(0i32);
    let m_i32 = __simd_cmp_lt_i32x8(vi32, piv_i32);
    let mm_i32 = __simd_movemask_i32x8(m_i32);
    // lanes < 0: 0(-50), 2(-1), 5(-200), 7(-4) -> bits 0,2,5,7 = 1+4+32+128 = 165
    assert(mm_i32 == 165u32);
    let mn_i32 = __simd_min_i32x8(vi32, piv_i32);
    let mx_i32 = __simd_max_i32x8(vi32, piv_i32);
    assert(mn_i32[0] == -50i32 && mn_i32[1] == 0i32 && mx_i32[1] == 10i32 && mx_i32[5] == 0i32);
    let bl_i32 = __simd_blend_i32x8(m_i32, piv_i32, vi32);
    assert(bl_i32[0] == -50i32 && bl_i32[1] == 0i32 && bl_i32[5] == -200i32 && bl_i32[7] == -4i32);
    let perm_i32 = __simd_permute_i32x8(vi32, [5u32, 0u32, 7u32, 2u32, 3u32, 6u32, 4u32, 1u32]);
    assert(perm_i32[0] == -200i32 && perm_i32[1] == -50i32 && perm_i32[7] == 10i32);
    let mut cs_i32: Array[i32, 8] = Array.filled(0i32);
    __simd_store_i32x8(ptr_of(&cs_i32).cast[u8]().addr(), perm_i32);
    assert(cs_i32[0] == -200i32 && cs_i32[7] == 10i32);
    let cnt_i32 = __simd_compress_store_i32x8(ptr_of(&cs_i32).cast[u8]().addr(), vi32, mm_i32);
    assert(cnt_i32 == 4usize && cs_i32[0] == -50i32 && cs_i32[1] == -1i32 && cs_i32[2] == -200i32 && cs_i32[3] == -4i32);

    true
}

// Runtime-input prelude hook for IR gating tests (prevents -O3 from constant-folding the ops away).
pub fn __simd_gate_ir_probe(inout a: List[u64], inout b: List[u32], mask: u32) -> usize {
    if !__simd_has_avx2() {
        return 0usize
    }
    let pa = a.as_ptr().addr();
    let pb = b.as_ptr().addr();
    let v64 = __simd_load_u64x4(pa);
    let c64 = __simd_compress_store_u64x4(pa, v64, mask);
    let v32 = __simd_load_u32x8(pb);
    let c32 = __simd_compress_store_u32x8(pb, v32, mask);
    c64 + c32
}
