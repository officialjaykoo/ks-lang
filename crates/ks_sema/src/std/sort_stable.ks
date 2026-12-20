// Stable driftsort for `SliceMut[T]` and `List[T]`.
// Ported line-by-line from Rust's `core::slice::sort` (dual-licensed MIT / Apache-2.0,
// Lukas Bergdoll & Orson Peters: shared/smallsort.rs, stable/merge.rs,
// stable/quicksort.rs, stable/drift.rs, stable/mod.rs).

// ---------------------------------------------------------------------------
// Stable driftsort (ported line-by-line from Rust's `core::slice::sort`,
// MIT/Apache-2.0, Lukas Bergdoll & Orson Peters:
//   shared/smallsort.rs, stable/merge.rs, stable/quicksort.rs,
//   stable/drift.rs, stable/mod.rs)
// ---------------------------------------------------------------------------

fn __sort_lt_ptr[T](a_ptr: usize, b_ptr: usize, cmp: fn(T, T) -> bool) -> bool {
    let a = __mem_read[T](a_ptr, 0usize)
    let b = __mem_read[T](b_ptr, 0usize)
    let res = cmp(a, b)
    __mem_forget[T](move a)
    __mem_forget[T](move b)
    res
}

fn __clz_u64(x_in: u64) -> u8 {
    if x_in == 0u64 {
        return 64u8
    }
    var x = x_in
    var n: u8 = 0u8
    if (x & 0xFFFFFFFF00000000u64) == 0u64 {
        n += 32u8
        x = x << 32u64
    }
    if (x & 0xFFFF000000000000u64) == 0u64 {
        n += 16u8
        x = x << 16u64
    }
    if (x & 0xFF00000000000000u64) == 0u64 {
        n += 8u8
        x = x << 8u64
    }
    if (x & 0xF000000000000000u64) == 0u64 {
        n += 4u8
        x = x << 4u64
    }
    if (x & 0xC000000000000000u64) == 0u64 {
        n += 2u8
        x = x << 2u64
    }
    if (x & 0x8000000000000000u64) == 0u64 {
        n += 1u8
    }
    n
}

// --- shared/mod.rs: find_existing_run ---

fn __find_existing_run[T](v_ptr: usize, len: usize, cmp: fn(T, T) -> bool) -> (usize, bool) {
    if len < 2usize {
        return (len, false)
    }
    var run_len: usize = 2usize
    let is_descending = __sort_lt[T](v_ptr, 1usize, 0usize, cmp)
    if is_descending {
        while run_len < len && __sort_lt[T](v_ptr, run_len, run_len - 1usize, cmp) {
            run_len += 1usize
        }
    } else {
        while run_len < len && !__sort_lt[T](v_ptr, run_len, run_len - 1usize, cmp) {
            run_len += 1usize
        }
    }
    (run_len, is_descending)
}

// --- shared/smallsort.rs (stable small sort for Freeze-like types, threshold 32, scratch 48) ---

// Sorts range [begin_p, tail_p] assuming [begin_p, tail_p) is already sorted.
fn __drift_insert_tail[T](begin_p: usize, tail_p: usize, cmp: fn(T, T) -> bool) {
    let elem_sz = __mem_size_of[T]()
    var sift = tail_p - elem_sz
    if !__sort_lt_ptr[T](tail_p, sift, cmp) {
        return
    }
    let tmp = __mem_read[T](tail_p, 0usize)
    var gap = tail_p
    while true {
        let sv = __mem_read[T](sift, 0usize)
        __mem_write[T](gap, 0usize, move sv)
        gap = sift
        if sift == begin_p {
            break
        }
        sift -= elem_sz
        let sv2 = __mem_read[T](sift, 0usize)
        let lt = cmp(tmp, sv2)
        __mem_forget[T](move sv2)
        if !lt {
            break
        }
    }
    __mem_write[T](gap, 0usize, move tmp)
}

// Strictly stable 4-element sorting network (5 comparisons, pointer-select cmov) from `v_base` -> `dst`.
fn __drift_sort4_stable[T](v_base: usize, dst: usize, cmp: fn(T, T) -> bool) {
    let elem_sz = __mem_size_of[T]()
    let c1 = __sort_lt[T](v_base, 1usize, 0usize, cmp)
    let c2 = __sort_lt[T](v_base, 3usize, 2usize, cmp)
    let a = v_base + (if c1 { 1usize } else { 0usize }) * elem_sz
    let b = v_base + (if !c1 { 1usize } else { 0usize }) * elem_sz
    let c = v_base + (2usize + (if c2 { 1usize } else { 0usize })) * elem_sz
    let d = v_base + (2usize + (if !c2 { 1usize } else { 0usize })) * elem_sz

    let c3 = __sort_lt_ptr[T](c, a, cmp)
    let c4 = __sort_lt_ptr[T](d, b, cmp)
    let min_p = if c3 { c } else { a }
    let max_p = if c4 { b } else { d }
    let unknown_left = if c3 { a } else if c4 { c } else { b }
    let unknown_right = if c4 { d } else if c3 { b } else { c }

    let c5 = __sort_lt_ptr[T](unknown_right, unknown_left, cmp)
    let lo = if c5 { unknown_right } else { unknown_left }
    let hi = if c5 { unknown_left } else { unknown_right }

    let v0 = __mem_read[T](min_p, 0usize)
    let v1 = __mem_read[T](lo, 0usize)
    let v2 = __mem_read[T](hi, 0usize)
    let v3 = __mem_read[T](max_p, 0usize)
    __mem_write[T](dst, 0usize, move v0)
    __mem_write[T](dst, 1usize, move v1)
    __mem_write[T](dst, 2usize, move v2)
    __mem_write[T](dst, 3usize, move v3)
}

// Merge `src[0..len]` assuming `src[0..len/2]` and `src[len/2..len]` are sorted, writing to `dst[0..len]`.
fn __drift_bidirectional_merge[T](src: usize, len: usize, dst: usize, cmp: fn(T, T) -> bool) {
    let elem_sz = __mem_size_of[T]()
    let len_div_2 = len / 2usize

    var left = src
    var right = src + len_div_2 * elem_sz
    var out = dst

    var left_rev = src + (len_div_2 - 1usize) * elem_sz
    var right_rev = src + (len - 1usize) * elem_sz
    var out_rev = dst + (len - 1usize) * elem_sz

    var i: usize = 0usize
    while i < len_div_2 {
        // merge_up
        let is_l = !__sort_lt_ptr[T](right, left, cmp)
        let s_up = if is_l { left } else { right }
        let vu = __mem_read[T](s_up, 0usize)
        __mem_write[T](out, 0usize, move vu)
        right += if is_l { 0usize } else { elem_sz }
        left += if is_l { elem_sz } else { 0usize }
        out += elem_sz

        // merge_down
        let is_ld = !__sort_lt_ptr[T](right_rev, left_rev, cmp)
        let s_dn = if is_ld { right_rev } else { left_rev }
        let vd = __mem_read[T](s_dn, 0usize)
        __mem_write[T](out_rev, 0usize, move vd)
        right_rev -= if is_ld { elem_sz } else { 0usize }
        left_rev -= if is_ld { 0usize } else { elem_sz }
        out_rev -= elem_sz

        i += 1usize
    }

    let left_end = left_rev + elem_sz
    let right_end = right_rev + elem_sz

    if (len & 1usize) != 0usize {
        let left_nonempty = left < left_end
        let last_src = if left_nonempty { left } else { right }
        let vl = __mem_read[T](last_src, 0usize)
        __mem_write[T](out, 0usize, move vl)
        left += if left_nonempty { elem_sz } else { 0usize }
        right += if left_nonempty { 0usize } else { elem_sz }
    }

    assert(left == left_end && right == right_end)
}

// Sorts `v_base[0..8]` into `dst[0..8]` using `scratch_base[0..8]`.
fn __drift_sort8_stable[T](v_base: usize, dst: usize, scratch_base: usize, cmp: fn(T, T) -> bool) {
    let elem_sz = __mem_size_of[T]()
    __drift_sort4_stable[T](v_base, scratch_base, cmp)
    __drift_sort4_stable[T](v_base + 4usize * elem_sz, scratch_base + 4usize * elem_sz, cmp)
    __drift_bidirectional_merge[T](scratch_base, 8usize, dst, cmp)
}

// Rust `shared/smallsort.rs::small_sort_general_with_scratch` (threshold 32, scratch >= len + 16).
fn __drift_small_sort_general_with_scratch[T](
    v_base: usize,
    len: usize,
    scratch_base: usize,
    scratch_len: usize,
    cmp: fn(T, T) -> bool,
) {
    if len < 2usize {
        return
    }
    assert(scratch_len >= len + 16usize)

    let elem_sz = __mem_size_of[T]()
    let len_div_2 = len / 2usize

    let presorted_len = if elem_sz <= 16usize && len >= 16usize {
        __drift_sort8_stable[T](v_base, scratch_base, scratch_base + len * elem_sz, cmp)
        __drift_sort8_stable[T](
            v_base + len_div_2 * elem_sz,
            scratch_base + len_div_2 * elem_sz,
            scratch_base + (len + 8usize) * elem_sz,
            cmp,
        )
        8usize
    } else if len >= 8usize {
        __drift_sort4_stable[T](v_base, scratch_base, cmp)
        __drift_sort4_stable[T](v_base + len_div_2 * elem_sz, scratch_base + len_div_2 * elem_sz, cmp)
        4usize
    } else {
        __mem_copy_nonoverlapping[T](v_base, scratch_base, 1usize)
        __mem_copy_nonoverlapping[T](v_base + len_div_2 * elem_sz, scratch_base + len_div_2 * elem_sz, 1usize)
        1usize
    }

    // Extend left half [0..len_div_2) in scratch.
    var i = presorted_len
    while i < len_div_2 {
        let ev = __mem_read[T](v_base, i)
        __mem_write[T](scratch_base, i, move ev)
        __drift_insert_tail[T](scratch_base, scratch_base + i * elem_sz, cmp)
        i += 1usize
    }

    // Extend right half [len_div_2..len) in scratch.
    let src_r = v_base + len_div_2 * elem_sz
    let dst_r = scratch_base + len_div_2 * elem_sz
    let r_len = len - len_div_2
    i = presorted_len
    while i < r_len {
        let ev = __mem_read[T](src_r, i)
        __mem_write[T](dst_r, i, move ev)
        __drift_insert_tail[T](dst_r, dst_r + i * elem_sz, cmp)
        i += 1usize
    }

    __drift_bidirectional_merge[T](scratch_base, len, v_base, cmp)
}

// --- stable/merge.rs ---

// Rust `stable/merge.rs::merge`: copies only the shorter run into `scratch`, then branchlessly
// merges up (when left is shorter) or down (when right is shorter) into `v`.
fn __drift_merge[T](
    v_base: usize,
    len: usize,
    mid: usize,
    scratch_ptr: usize,
    scratch_len: usize,
    cmp: fn(T, T) -> bool,
) {
    let left_len = mid
    let right_len = len - mid
    let min_side = if left_len <= right_len { left_len } else { right_len }
    if mid == 0usize || mid >= len || scratch_len < min_side {
        return
    }

    let elem_sz = __mem_size_of[T]()
    let v_mid = v_base + mid * elem_sz
    let v_end = v_base + len * elem_sz

    let left_is_shorter = left_len <= right_len
    let save_base = if left_is_shorter { v_base } else { v_mid }
    let save_len = if left_is_shorter { left_len } else { right_len }

    __mem_copy_nonoverlapping[T](save_base, scratch_ptr, save_len)

    var start = scratch_ptr
    var end = scratch_ptr + save_len * elem_sz
    var dst = save_base

    if left_is_shorter {
        // MergeState::merge_up
        var right = v_mid
        while start != end && right != v_end {
            let consume_left = !__sort_lt_ptr[T](right, start, cmp)
            let src_p = if consume_left { start } else { right }
            let ev = __mem_read[T](src_p, 0usize)
            __mem_write[T](dst, 0usize, move ev)
            start += if consume_left { elem_sz } else { 0usize }
            right += if consume_left { 0usize } else { elem_sz }
            dst += elem_sz
        }
    } else {
        // MergeState::merge_down
        var out = v_end
        while true {
            let left = dst - elem_sz
            let right = end - elem_sz
            out -= elem_sz

            let consume_left = __sort_lt_ptr[T](right, left, cmp)
            let src_p = if consume_left { left } else { right }
            let ev = __mem_read[T](src_p, 0usize)
            __mem_write[T](out, 0usize, move ev)

            dst = left + (if consume_left { 0usize } else { elem_sz })
            end = right + (if consume_left { elem_sz } else { 0usize })

            if dst == v_base || end == scratch_ptr {
                break
            }
        }
    }

    // MergeState::drop: copy any remaining elements of the shorter run into the gap in `v`.
    if end > start {
        let rem = (end - start) / elem_sz
        __mem_copy_nonoverlapping[T](start, dst, rem)
    }
}

// --- stable/quicksort.rs ---

// Rust `stable/quicksort.rs::stable_partition` (`pivot_goes_left = false`, `towards_left = is_less(elem, pivot)`).
// Writes elements `< pivot` to the front of `scratch` and elements `>= pivot` to the back of
// `scratch` in reverse, branchlessly (4x unrolled for `size_of(T) <= 16`), then copies both back to `v`.
fn __drift_stable_partition[T](
    v_ptr: usize,
    len: usize,
    scratch_ptr: usize,
    scratch_len: usize,
    pivot_pos: usize,
    cmp: fn(T, T) -> bool,
) -> usize {
    assert(scratch_len >= len && pivot_pos < len)

    let elem_sz = __mem_size_of[T]()
    let pivot = __mem_read[T](v_ptr, pivot_pos)

    var scan_p = v_ptr
    var num_left: usize = 0usize
    var scratch_rev = scratch_ptr + len * elem_sz
    var loop_end_pos = pivot_pos

    while true {
        if elem_sz <= 16usize {
            let unroll_cnt = if loop_end_pos >= 3usize { loop_end_pos - 3usize } else { 0usize }
            let unroll_end = v_ptr + unroll_cnt * elem_sz
            while scan_p < unroll_end {
                let e0 = __mem_read[T](scan_p, 0usize)
                let tl0 = cmp(e0, pivot)
                scratch_rev -= elem_sz
                let d0 = (if tl0 { scratch_ptr } else { scratch_rev }) + num_left * elem_sz
                __mem_write[T](d0, 0usize, move e0)
                num_left += if tl0 { 1usize } else { 0usize }
                scan_p += elem_sz

                let e1 = __mem_read[T](scan_p, 0usize)
                let tl1 = cmp(e1, pivot)
                scratch_rev -= elem_sz
                let d1 = (if tl1 { scratch_ptr } else { scratch_rev }) + num_left * elem_sz
                __mem_write[T](d1, 0usize, move e1)
                num_left += if tl1 { 1usize } else { 0usize }
                scan_p += elem_sz

                let e2 = __mem_read[T](scan_p, 0usize)
                let tl2 = cmp(e2, pivot)
                scratch_rev -= elem_sz
                let d2 = (if tl2 { scratch_ptr } else { scratch_rev }) + num_left * elem_sz
                __mem_write[T](d2, 0usize, move e2)
                num_left += if tl2 { 1usize } else { 0usize }
                scan_p += elem_sz

                let e3 = __mem_read[T](scan_p, 0usize)
                let tl3 = cmp(e3, pivot)
                scratch_rev -= elem_sz
                let d3 = (if tl3 { scratch_ptr } else { scratch_rev }) + num_left * elem_sz
                __mem_write[T](d3, 0usize, move e3)
                num_left += if tl3 { 1usize } else { 0usize }
                scan_p += elem_sz
            }
        }

        let loop_end = v_ptr + loop_end_pos * elem_sz
        while scan_p < loop_end {
            let ev = __mem_read[T](scan_p, 0usize)
            let tl = cmp(ev, pivot)
            scratch_rev -= elem_sz
            let dst = (if tl { scratch_ptr } else { scratch_rev }) + num_left * elem_sz
            __mem_write[T](dst, 0usize, move ev)
            num_left += if tl { 1usize } else { 0usize }
            scan_p += elem_sz
        }

        if loop_end_pos == len {
            break
        }

        // Pivot goes right (`pivot_goes_left = false`), without comparing pivot with itself.
        scratch_rev -= elem_sz
        let pv_dst = scratch_rev + num_left * elem_sz
        let pv_val = __mem_read[T](scan_p, 0usize)
        __mem_write[T](pv_dst, 0usize, move pv_val)
        scan_p += elem_sz

        loop_end_pos = len
    }

    __mem_forget[T](move pivot)

    // Copy elements `< pivot` directly from scratch to `v`.
    if num_left > 0usize {
        __mem_copy_nonoverlapping[T](scratch_ptr, v_ptr, num_left)
    }

    // Copy elements `>= pivot` in reverse order from the back of scratch to `v`.
    let num_right = len - num_left
    var i: usize = 0usize
    while i < num_right {
        let rv = __mem_read[T](scratch_ptr, len - 1usize - i)
        __mem_write[T](v_ptr, num_left + i, move rv)
        i += 1usize
    }

    num_left
}

// Rust `stable/quicksort.rs::stable_partition` for the equal-elements fast path:
// `pivot_goes_left = true`, comparator `|a, b| !is_less(b, a)` (i.e. `!cmp(pivot, elem)`).
fn __drift_stable_partition_eq[T](
    v_ptr: usize,
    len: usize,
    scratch_ptr: usize,
    scratch_len: usize,
    pivot_pos: usize,
    cmp: fn(T, T) -> bool,
) -> usize {
    assert(scratch_len >= len && pivot_pos < len)

    let elem_sz = __mem_size_of[T]()
    let pivot = __mem_read[T](v_ptr, pivot_pos)

    var scan_p = v_ptr
    var num_left: usize = 0usize
    var scratch_rev = scratch_ptr + len * elem_sz
    var loop_end_pos = pivot_pos

    while true {
        if elem_sz <= 16usize {
            let unroll_cnt = if loop_end_pos >= 3usize { loop_end_pos - 3usize } else { 0usize }
            let unroll_end = v_ptr + unroll_cnt * elem_sz
            while scan_p < unroll_end {
                let e0 = __mem_read[T](scan_p, 0usize)
                let tl0 = !cmp(pivot, e0)
                scratch_rev -= elem_sz
                let d0 = (if tl0 { scratch_ptr } else { scratch_rev }) + num_left * elem_sz
                __mem_write[T](d0, 0usize, move e0)
                num_left += if tl0 { 1usize } else { 0usize }
                scan_p += elem_sz

                let e1 = __mem_read[T](scan_p, 0usize)
                let tl1 = !cmp(pivot, e1)
                scratch_rev -= elem_sz
                let d1 = (if tl1 { scratch_ptr } else { scratch_rev }) + num_left * elem_sz
                __mem_write[T](d1, 0usize, move e1)
                num_left += if tl1 { 1usize } else { 0usize }
                scan_p += elem_sz

                let e2 = __mem_read[T](scan_p, 0usize)
                let tl2 = !cmp(pivot, e2)
                scratch_rev -= elem_sz
                let d2 = (if tl2 { scratch_ptr } else { scratch_rev }) + num_left * elem_sz
                __mem_write[T](d2, 0usize, move e2)
                num_left += if tl2 { 1usize } else { 0usize }
                scan_p += elem_sz

                let e3 = __mem_read[T](scan_p, 0usize)
                let tl3 = !cmp(pivot, e3)
                scratch_rev -= elem_sz
                let d3 = (if tl3 { scratch_ptr } else { scratch_rev }) + num_left * elem_sz
                __mem_write[T](d3, 0usize, move e3)
                num_left += if tl3 { 1usize } else { 0usize }
                scan_p += elem_sz
            }
        }

        let loop_end = v_ptr + loop_end_pos * elem_sz
        while scan_p < loop_end {
            let ev = __mem_read[T](scan_p, 0usize)
            let tl = !cmp(pivot, ev)
            scratch_rev -= elem_sz
            let dst = (if tl { scratch_ptr } else { scratch_rev }) + num_left * elem_sz
            __mem_write[T](dst, 0usize, move ev)
            num_left += if tl { 1usize } else { 0usize }
            scan_p += elem_sz
        }

        if loop_end_pos == len {
            break
        }

        // Pivot goes left (`pivot_goes_left = true`), without comparing pivot with itself.
        scratch_rev -= elem_sz
        let pv_dst = scratch_ptr + num_left * elem_sz
        let pv_val = __mem_read[T](scan_p, 0usize)
        __mem_write[T](pv_dst, 0usize, move pv_val)
        num_left += 1usize
        scan_p += elem_sz

        loop_end_pos = len
    }

    __mem_forget[T](move pivot)

    if num_left > 0usize {
        __mem_copy_nonoverlapping[T](scratch_ptr, v_ptr, num_left)
    }

    let num_right = len - num_left
    var i: usize = 0usize
    while i < num_right {
        let rv = __mem_read[T](scratch_ptr, len - 1usize - i)
        __mem_write[T](v_ptr, num_left + i, move rv)
        i += 1usize
    }

    num_left
}

// Rust `stable/quicksort.rs::quicksort`.
fn __drift_quicksort[T](
    v_ptr_in: usize,
    len_in: usize,
    scratch_ptr: usize,
    scratch_len: usize,
    limit_in: usize,
    has_anc_in: bool,
    anc_ptr_in: usize,
    cmp: fn(T, T) -> bool,
) {
    let elem_sz = __mem_size_of[T]()
    var v_ptr = v_ptr_in
    var len = len_in
    var limit = limit_in
    var has_anc = has_anc_in
    var anc_ptr = anc_ptr_in

    while true {
        if len <= 32usize {
            __drift_small_sort_general_with_scratch[T](v_ptr, len, scratch_ptr, scratch_len, cmp)
            return
        }
        if limit == 0usize {
            // Too many bad pivots: switch to O(n log n) fallback (driftsort in eager mode).
            __drift_sort[T](v_ptr, len, scratch_ptr, scratch_len, true, cmp)
            return
        }
        limit -= 1usize

        let pivot_pos = __ipn_choose_pivot[T](v_ptr, 0usize, len, cmp)

        // Save pivot on this stack frame (strictly outside `v` and `scratch`) so `anc_ptr`
        // stays valid across the recursive right-hand call.
        var pivot_copy = __mem_read[T](v_ptr, pivot_pos)
        let p_addr = ptr_of(&pivot_copy).cast[u8]().addr()

        var perform_equal_partition = false
        if has_anc {
            let av = __mem_read[T](anc_ptr, 0usize)
            let pv = __mem_read[T](v_ptr, pivot_pos)
            perform_equal_partition = !cmp(av, pv)
            __mem_forget[T](move av)
            __mem_forget[T](move pv)
        }

        var left_partition_len: usize = 0usize
        if !perform_equal_partition {
            left_partition_len = __drift_stable_partition[T](v_ptr, len, scratch_ptr, scratch_len, pivot_pos, cmp)
            perform_equal_partition = left_partition_len == 0usize
        }

        if perform_equal_partition {
            let mid_eq = __drift_stable_partition_eq[T](v_ptr, len, scratch_ptr, scratch_len, pivot_pos, cmp)
            __mem_forget[T](move pivot_copy)
            v_ptr += mid_eq * elem_sz
            len -= mid_eq
            has_anc = false
            continue
        }

        // Process left side with next loop iter, right side with recursion.
        __drift_quicksort[T](
            v_ptr + left_partition_len * elem_sz,
            len - left_partition_len,
            scratch_ptr,
            scratch_len,
            limit,
            true,
            p_addr,
            cmp,
        )
        __mem_forget[T](move pivot_copy)
        len = left_partition_len
    }
}

// --- stable/drift.rs ---

fn __drift_run_sorted(length: usize) -> usize {
    (length << 1usize) | 1usize
}

fn __drift_run_unsorted(length: usize) -> usize {
    length << 1usize
}

fn __drift_run_is_sorted(run: usize) -> bool {
    (run & 1usize) == 1usize
}

fn __drift_run_len(run: usize) -> usize {
    run >> 1usize
}

fn __merge_tree_scale_factor(n: usize) -> u64 {
    let nu = n.to_u64()
    let num = 1u64 << 62u64
    (num + nu - 1u64) / nu
}

fn __merge_tree_depth(left: usize, mid: usize, right: usize, scale_factor: u64) -> u8 {
    let x = left.to_u64() + mid.to_u64()
    let y = mid.to_u64() + right.to_u64()
    __clz_u64((scale_factor * x) ^ (scale_factor * y))
}

fn __sqrt_approx(n: usize) -> usize {
    let ilog = __floor_log2(n | 1usize)
    let shift = (ilog + 1usize) / 2usize
    ((1usize << shift) + (n >> shift)) / 2usize
}

fn __drift_stable_quicksort[T](
    v_ptr: usize,
    len: usize,
    scratch_ptr: usize,
    scratch_len: usize,
    cmp: fn(T, T) -> bool,
) {
    let limit = 2usize * __floor_log2(len | 1usize)
    __drift_quicksort[T](v_ptr, len, scratch_ptr, scratch_len, limit, false, 0usize, cmp)
}

fn __drift_logical_merge[T](
    v_ptr: usize,
    len: usize,
    scratch_ptr: usize,
    scratch_len: usize,
    left: usize,
    right: usize,
    cmp: fn(T, T) -> bool,
) -> usize {
    let can_fit_in_scratch = len <= scratch_len
    if !can_fit_in_scratch || __drift_run_is_sorted(left) || __drift_run_is_sorted(right) {
        let elem_sz = __mem_size_of[T]()
        let l_len = __drift_run_len(left)
        if !__drift_run_is_sorted(left) {
            __drift_stable_quicksort[T](v_ptr, l_len, scratch_ptr, scratch_len, cmp)
        }
        if !__drift_run_is_sorted(right) {
            __drift_stable_quicksort[T](v_ptr + l_len * elem_sz, len - l_len, scratch_ptr, scratch_len, cmp)
        }
        __drift_merge[T](v_ptr, len, l_len, scratch_ptr, scratch_len, cmp)
        __drift_run_sorted(len)
    } else {
        __drift_run_unsorted(len)
    }
}

fn __drift_create_run[T](
    v_ptr: usize,
    len: usize,
    scratch_ptr: usize,
    scratch_len: usize,
    min_good_run_len: usize,
    eager_sort: bool,
    cmp: fn(T, T) -> bool,
) -> usize {
    if len >= min_good_run_len {
        let (run_len, was_reversed) = __find_existing_run[T](v_ptr, len, cmp)
        if run_len >= min_good_run_len {
            if was_reversed {
                __sort_reverse[T](v_ptr, 0usize, run_len)
            }
            return __drift_run_sorted(run_len)
        }
    }

    if eager_sort {
        let eager_run_len = if 32usize < len { 32usize } else { len }
        __drift_quicksort[T](v_ptr, eager_run_len, scratch_ptr, scratch_len, 0usize, false, 0usize, cmp)
        __drift_run_sorted(eager_run_len)
    } else {
        let uns_len = if min_good_run_len < len { min_good_run_len } else { len }
        __drift_run_unsorted(uns_len)
    }
}

// Rust `stable/drift.rs::sort` (powersort merge tree with 66-entry run stack).
fn __drift_sort[T](
    v_ptr: usize,
    len: usize,
    scratch_ptr: usize,
    scratch_len: usize,
    eager_sort: bool,
    cmp: fn(T, T) -> bool,
) {
    if len < 2usize {
        return
    }
    let elem_sz = __mem_size_of[T]()
    let scale_factor = __merge_tree_scale_factor(len)

    // MIN_SQRT_RUN_LEN = 64; 64 * 64 = 4096.
    let min_good_run_len = if len <= 4096usize {
        let half = len - len / 2usize
        if half < 64usize { half } else { 64usize }
    } else {
        __sqrt_approx(len)
    }

    var stack_len: usize = 0usize
    var runs: Array[usize, 66] = Array.filled(0usize)
    var desired_depths: Array[u8, 66] = Array.filled(0u8)
    let runs_p = ptr_of(&runs).cast[usize]().addr()
    let depths_p = ptr_of(&desired_depths).cast[u8]().addr()

    var scan_idx: usize = 0usize
    var prev_run = __drift_run_sorted(0usize)
    while true {
        var next_run = __drift_run_sorted(0usize)
        var desired_depth: u8 = 0u8
        if scan_idx < len {
            next_run = __drift_create_run[T](
                v_ptr + scan_idx * elem_sz,
                len - scan_idx,
                scratch_ptr,
                scratch_len,
                min_good_run_len,
                eager_sort,
                cmp,
            )
            desired_depth = __merge_tree_depth(
                scan_idx - __drift_run_len(prev_run),
                scan_idx,
                scan_idx + __drift_run_len(next_run),
                scale_factor,
            )
        }

        while stack_len > 1usize && __mem_read[u8](depths_p, stack_len - 1usize) >= desired_depth {
            let left = __mem_read[usize](runs_p, stack_len - 1usize)
            let merged_len = __drift_run_len(left) + __drift_run_len(prev_run)
            let merge_start_idx = scan_idx - merged_len
            prev_run = __drift_logical_merge[T](
                v_ptr + merge_start_idx * elem_sz,
                merged_len,
                scratch_ptr,
                scratch_len,
                left,
                prev_run,
                cmp,
            )
            stack_len -= 1usize
        }

        __mem_write[usize](runs_p, stack_len, prev_run)
        __mem_write[u8](depths_p, stack_len, desired_depth)
        stack_len += 1usize

        if scan_idx >= len {
            break
        }

        scan_idx += __drift_run_len(next_run)
        prev_run = next_run
    }

    if !__drift_run_is_sorted(prev_run) {
        __drift_stable_quicksort[T](v_ptr, len, scratch_ptr, scratch_len, cmp)
    }
}

// --- stable/mod.rs ---

// Outlined driftsort entrypoint (marked noinline in codegen, matches Rust `stable/mod.rs::driftsort_main`).
fn __drift_sort_main[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    let elem_sz = __mem_size_of[T]()
    let max_full_alloc = 8000000usize / elem_sz
    let half = len - len / 2usize
    let full_capped = if len < max_full_alloc { len } else { max_full_alloc }
    let m1 = if half > full_capped { half } else { full_capped }
    // SMALL_SORT_GENERAL_SCRATCH_LEN = 32 + 16 = 48.
    let alloc_len = if m1 > 48usize { m1 } else { 48usize }

    // 4096-byte stack scratch buffer when it fits `alloc_len` elements of `T` with proper alignment.
    var stack_buf: Array[u64, 512] = Array.filled(0u64)
    let raw_stack_p = ptr_of(&stack_buf).cast[u8]().addr()
    let elem_align = __mem_align_of[T]()
    let rem = raw_stack_p % elem_align
    let pad = if rem == 0usize { 0usize } else { elem_align - rem }
    let stack_p = raw_stack_p + pad
    let stack_cap = if pad < 4096usize { (4096usize - pad) / elem_sz } else { 0usize }

    let eager_sort = len <= 64usize
    if stack_cap >= alloc_len {
        __drift_sort[T](ptr, len, stack_p, stack_cap, eager_sort, cmp)
    } else {
        let heap_scratch = __mem_alloc[T](alloc_len)
        __drift_sort[T](ptr, len, heap_scratch, alloc_len, eager_sort, cmp)
        __mem_dealloc[T](heap_scratch, alloc_len)
    }
}

fn __driftsort_by[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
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
    __drift_sort_main[T](ptr, len, cmp)
}
