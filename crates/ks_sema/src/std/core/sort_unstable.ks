// Unstable ipnsort for `SliceMut[T]` and `List[T]`.
// Ported from Rust's `core::slice::sort::unstable` (dual-licensed MIT / Apache-2.0,
// Lukas Bergdoll & Orson Peters). Shared helpers live in `std/core/sort.ks`.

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

@cold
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

@noinline fn __ipn_median3_rec[T](ptr: usize, a: usize, b: usize, c: usize, n: usize, cmp: fn(T, T) -> bool) -> usize {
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

    // If not, `cmp` is no order, and some elements would be there twice. The left half is used up
    // but for the last element, and then the right one is too: together they gave `len` elements.
    assert(left_end - left <= __bit_and_u64(len.to_u64(), 1u64).to_usize())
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
@cold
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

// Outlined ipnsort entrypoint (matches Rust `unstable/mod.rs::ipnsort`).
@noinline fn __ipn_sort_main[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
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
    if __mem_size_of[T]() == 0usize {
        return
    }
    if len < 2usize {
        return
    }
    if len <= 20usize {
        __ipn_insertion_sort_shift_left[T](ptr, 0usize, len, 1usize, cmp)
        return
    }
    __ipn_sort_main[T](ptr, len, cmp)
}
