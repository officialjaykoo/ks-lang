// Modern standard-library sorting for `SliceMut[T]` and `List[T]`:
// - Unstable: pdqsort / BlockQuicksort (`sort_unstable`, `sort_unstable_by`) —
//   zero heap allocation, branchless 64-element block partitioning, Tukey's ninther
//   pivot selection, O(n) equal-element & already-sorted fast paths, heapsort fallback.
// - Stable: Driftsort-style adaptive natural-run merge sort (`sort`, `sort_by`) —
//   O(n) on sorted/reversed inputs, guaranteed O(n log n) worst-case, preserves
//   relative order of equal elements, single scratch buffer.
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

// Attempts up to 8 element shifts; returns true if `[lo, hi)` is now sorted.
fn __partial_insertion_sort[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) -> bool {
    if hi <= lo + 1usize {
        return true
    }
    var moves: usize = 0usize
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
                    moves += 1usize
                } else {
                    __mem_forget[T](move prev)
                    break
                }
            }
            __mem_write[T](ptr, hole, move val)
            if moves > 8usize {
                return false
            }
        }
        i += 1usize
    }
    true
}

// Heapsort fallback on `[lo, hi)` guaranteeing O(n log n) worst case.
fn __sift_down[T](ptr: usize, lo: usize, start: usize, end: usize, cmp: fn(T, T) -> bool) {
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

fn __heapsort[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) {
    let n = hi - lo
    if n <= 1usize {
        return
    }
    var i = n / 2usize
    while i > 0usize {
        i -= 1usize
        __sift_down[T](ptr, lo, i, n, cmp)
    }
    var end = n
    while end > 1usize {
        end -= 1usize
        __sort_swap[T](ptr, lo, lo + end)
        __sift_down[T](ptr, lo, 0usize, end, cmp)
    }
}

fn __sort2[T](ptr: usize, a: usize, b: usize, cmp: fn(T, T) -> bool) {
    if __sort_lt[T](ptr, b, a, cmp) {
        __sort_swap[T](ptr, a, b)
    }
}

fn __sort3[T](ptr: usize, a: usize, b: usize, c: usize, cmp: fn(T, T) -> bool) {
    __sort2[T](ptr, a, b, cmp)
    __sort2[T](ptr, b, c, cmp)
    __sort2[T](ptr, a, b, cmp)
}

// Partitions elements equal to `ptr[lo]` to the left; returns new start index.
fn __partition_equal[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) -> usize {
    var l = lo + 1usize
    var r = hi
    while true {
        while l < r && !__sort_lt[T](ptr, lo, l, cmp) {
            l += 1usize
        }
        while l < r && __sort_lt[T](ptr, lo, r - 1usize, cmp) {
            r -= 1usize
        }
        if l >= r {
            break
        }
        r -= 1usize
        __sort_swap[T](ptr, l, r)
        l += 1usize
    }
    l
}

// Branchless BlockQuicksort partition (block size 64) with pivot at `ptr[lo]`.
// Returns `(pivot_pos, already_partitioned)`.
fn __partition_block[T](ptr: usize, lo: usize, hi: usize, cmp: fn(T, T) -> bool) -> (usize, bool) {
    let pivot = __mem_read[T](ptr, lo)
    var l = lo + 1usize
    var r = hi

    while l < r {
        let lv = __mem_read[T](ptr, l)
        let lt = cmp(lv, pivot)
        __mem_forget[T](move lv)
        if !lt {
            break
        }
        l += 1usize
    }
    while l < r {
        let rv = __mem_read[T](ptr, r - 1usize)
        let lt = cmp(rv, pivot)
        __mem_forget[T](move rv)
        if lt {
            break
        }
        r -= 1usize
    }

    if l >= r {
        let ppos = l - 1usize
        if ppos != lo {
            let moved = __mem_read[T](ptr, ppos)
            __mem_write[T](ptr, lo, move moved)
        }
        __mem_write[T](ptr, ppos, move pivot)
        return (ppos, true)
    }

    r -= 1usize
    __sort_swap[T](ptr, l, r)
    l += 1usize

    var off_l: Array[u8, 64] = Array.filled(0u8)
    var off_r: Array[u8, 64] = Array.filled(0u8)
    let ol_ptr = ptr_of(&off_l).cast[u8]().addr()
    let or_ptr = ptr_of(&off_r).cast[u8]().addr()
    var num_l: usize = 0usize
    var num_r: usize = 0usize
    var start_l: usize = 0usize
    var start_r: usize = 0usize

    while r - l >= 128usize {
        if num_l == 0usize {
            start_l = 0usize
            var i: usize = 0usize
            while i < 64usize {
                __mem_write[u8](ol_ptr, num_l, i.wrapping_to_u8())
                let lv = __mem_read[T](ptr, l + i)
                let ge = !cmp(lv, pivot)
                __mem_forget[T](move lv)
                if ge {
                    num_l += 1usize
                }
                i += 1usize
            }
        }
        if num_r == 0usize {
            start_r = 0usize
            var i: usize = 0usize
            while i < 64usize {
                __mem_write[u8](or_ptr, num_r, (i + 1usize).wrapping_to_u8())
                let rv = __mem_read[T](ptr, r - 1usize - i)
                let lt = cmp(rv, pivot)
                __mem_forget[T](move rv)
                if lt {
                    num_r += 1usize
                }
                i += 1usize
            }
        }

        let m = if num_l < num_r { num_l } else { num_r }
        if m > 0usize {
            // Cyclic swap of `m` pairs (2m + 1 moves instead of 3m).
            let first_l = l + __mem_read[u8](ol_ptr, start_l).to_usize()
            let first_r = r - __mem_read[u8](or_ptr, start_r).to_usize()
            let tmp = __mem_read[T](ptr, first_l)
            let fr_val = __mem_read[T](ptr, first_r)
            __mem_write[T](ptr, first_l, move fr_val)
            var prev_r = first_r
            var k: usize = 1usize
            while k < m {
                let il = l + __mem_read[u8](ol_ptr, start_l + k).to_usize()
                let ir = r - __mem_read[u8](or_ptr, start_r + k).to_usize()
                let lv = __mem_read[T](ptr, il)
                __mem_write[T](ptr, prev_r, move lv)
                let rv = __mem_read[T](ptr, ir)
                __mem_write[T](ptr, il, move rv)
                prev_r = ir
                k += 1usize
            }
            __mem_write[T](ptr, prev_r, move tmp)
        }

        num_l -= m
        num_r -= m
        start_l += m
        start_r += m
        if num_l == 0usize {
            l += 64usize
        }
        if num_r == 0usize {
            r -= 64usize
        }
    }

    // Finish remaining `< 128` elements in `[l, r)` with scalar Hoare scan.
    // Every element `< l` is `< pivot` and every element `>= r` is `>= pivot`.
    while true {
        while l < r {
            let lv = __mem_read[T](ptr, l)
            let lt = cmp(lv, pivot)
            __mem_forget[T](move lv)
            if !lt {
                break
            }
            l += 1usize
        }
        while l < r {
            let rv = __mem_read[T](ptr, r - 1usize)
            let lt = cmp(rv, pivot)
            __mem_forget[T](move rv)
            if lt {
                break
            }
            r -= 1usize
        }
        if l >= r {
            break
        }
        r -= 1usize
        __sort_swap[T](ptr, l, r)
        l += 1usize
    }

    let ppos = l - 1usize
    if ppos != lo {
        let moved = __mem_read[T](ptr, ppos)
        __mem_write[T](ptr, lo, move moved)
    }
    __mem_write[T](ptr, ppos, move pivot)
    (ppos, false)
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

// Iterative pdqsort (zero heap allocation, max stack depth <= 64).
fn __pdqsort_by[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    if len <= 1usize {
        return
    }
    if len <= 24usize {
        __insertion_sort[T](ptr, 0usize, len, cmp)
        return
    }

    var lo_arr: Array[usize, 64] = Array.filled(0usize)
    var hi_arr: Array[usize, 64] = Array.filled(0usize)
    var lim_arr: Array[usize, 64] = Array.filled(0usize)
    var pred_arr: Array[u8, 64] = Array.filled(0u8)
    let lo_p = ptr_of(&lo_arr).cast[usize]().addr()
    let hi_p = ptr_of(&hi_arr).cast[usize]().addr()
    let lim_p = ptr_of(&lim_arr).cast[usize]().addr()
    let pred_p = ptr_of(&pred_arr).cast[u8]().addr()

    var sp: usize = 0usize
    var lo: usize = 0usize
    var hi: usize = len
    var bad_allowed: usize = __floor_log2(len)
    var has_pred: u8 = 0u8
    var was_balanced = true

    while true {
        let size = hi - lo
        if size <= 24usize {
            __insertion_sort[T](ptr, lo, hi, cmp)
            if sp == 0usize {
                return
            }
            sp -= 1usize
            lo = __mem_read[usize](lo_p, sp)
            hi = __mem_read[usize](hi_p, sp)
            bad_allowed = __mem_read[usize](lim_p, sp)
            has_pred = __mem_read[u8](pred_p, sp)
            was_balanced = true
            continue
        }

        // Pivot selection: median-of-3 for size <= 128, Tukey's ninther for size > 128.
        let s2 = size / 2usize
        if size > 128usize {
            __sort3[T](ptr, lo, lo + s2, hi - 1usize, cmp)
            __sort3[T](ptr, lo + 1usize, lo + (s2 - 1usize), hi - 2usize, cmp)
            __sort3[T](ptr, lo + 2usize, lo + (s2 + 1usize), hi - 3usize, cmp)
            __sort3[T](ptr, lo + (s2 - 1usize), lo + s2, lo + (s2 + 1usize), cmp)
            __sort_swap[T](ptr, lo, lo + s2)
        } else {
            __sort3[T](ptr, lo + s2, lo, hi - 1usize, cmp)
        }

        // If pivot equals predecessor (`!(pred < pivot)`), partition equal elements out.
        if has_pred != 0u8 && !__sort_lt[T](ptr, lo - 1usize, lo, cmp) {
            lo = __partition_equal[T](ptr, lo, hi, cmp)
            continue
        }

        let (ppos, already_part) = __partition_block[T](ptr, lo, hi, cmp)
        let l_size = ppos - lo
        let r_size = hi - (ppos + 1usize)
        let highly_unbalanced = l_size < size / 8usize || r_size < size / 8usize

        if highly_unbalanced {
            if bad_allowed == 0usize {
                __heapsort[T](ptr, lo, hi, cmp)
                if sp == 0usize {
                    return
                }
                sp -= 1usize
                lo = __mem_read[usize](lo_p, sp)
                hi = __mem_read[usize](hi_p, sp)
                bad_allowed = __mem_read[usize](lim_p, sp)
                has_pred = __mem_read[u8](pred_p, sp)
                was_balanced = true
                continue
            }
            bad_allowed -= 1usize
            if l_size >= 24usize {
                __sort_swap[T](ptr, lo, lo + l_size / 4usize)
                __sort_swap[T](ptr, ppos - 1usize, ppos - l_size / 4usize)
                if l_size > 128usize {
                    __sort_swap[T](ptr, lo + 1usize, lo + (l_size / 4usize + 1usize))
                    __sort_swap[T](ptr, lo + 2usize, lo + (l_size / 4usize + 2usize))
                    __sort_swap[T](ptr, ppos - 2usize, ppos - (l_size / 4usize + 1usize))
                    __sort_swap[T](ptr, ppos - 3usize, ppos - (l_size / 4usize + 2usize))
                }
            }
            if r_size >= 24usize {
                __sort_swap[T](ptr, ppos + 1usize, ppos + 1usize + r_size / 4usize)
                __sort_swap[T](ptr, hi - 1usize, hi - r_size / 4usize)
                if r_size > 128usize {
                    __sort_swap[T](ptr, ppos + 2usize, ppos + 2usize + r_size / 4usize)
                    __sort_swap[T](ptr, ppos + 3usize, ppos + 3usize + r_size / 4usize)
                    __sort_swap[T](ptr, hi - 2usize, hi - (r_size / 4usize + 1usize))
                    __sort_swap[T](ptr, hi - 3usize, hi - (r_size / 4usize + 2usize))
                }
            }
        } else if already_part && was_balanced {
            if __partial_insertion_sort[T](ptr, lo, ppos, cmp) && __partial_insertion_sort[T](ptr, ppos + 1usize, hi, cmp) {
                if sp == 0usize {
                    return
                }
                sp -= 1usize
                lo = __mem_read[usize](lo_p, sp)
                hi = __mem_read[usize](hi_p, sp)
                bad_allowed = __mem_read[usize](lim_p, sp)
                has_pred = __mem_read[u8](pred_p, sp)
                was_balanced = true
                continue
            }
        }
        was_balanced = !highly_unbalanced

        // Push the LARGER partition onto the stack and loop on the SMALLER one
        // so stack depth is strictly <= floor(log2(len)) <= 64.
        if l_size >= r_size {
            if l_size > 1usize {
                __mem_write[usize](lo_p, sp, lo)
                __mem_write[usize](hi_p, sp, ppos)
                __mem_write[usize](lim_p, sp, bad_allowed)
                __mem_write[u8](pred_p, sp, has_pred)
                sp += 1usize
            }
            lo = ppos + 1usize
            has_pred = 1u8
        } else {
            if r_size > 1usize {
                __mem_write[usize](lo_p, sp, ppos + 1usize)
                __mem_write[usize](hi_p, sp, hi)
                __mem_write[usize](lim_p, sp, bad_allowed)
                __mem_write[u8](pred_p, sp, 1u8)
                sp += 1usize
            }
            hi = ppos
        }
    }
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
    let l_len = mid - left
    let r_len = right - mid
    if l_len == 0usize || r_len == 0usize {
        return
    }
    // Fast path: already in order.
    if !__sort_lt[T](ptr, mid, mid - 1usize, cmp) {
        return
    }
    let elem_sz = __mem_size_of[T]()
    if l_len <= r_len {
        __mem_copy_nonoverlapping[T](ptr + left * elem_sz, scratch, l_len)
        var li: usize = 0usize
        var ri = mid
        var dst = left
        while li < l_len && ri < right {
            let lv = __mem_read[T](scratch, li)
            let rv = __mem_read[T](ptr, ri)
            let right_smaller = cmp(rv, lv)
            if right_smaller {
                __mem_forget[T](move lv)
                __mem_write[T](ptr, dst, move rv)
                ri += 1usize
            } else {
                __mem_forget[T](move rv)
                __mem_write[T](ptr, dst, move lv)
                li += 1usize
            }
            dst += 1usize
        }
        if li < l_len {
            __mem_copy_nonoverlapping[T](scratch + li * elem_sz, ptr + dst * elem_sz, l_len - li)
        }
    } else {
        __mem_copy_nonoverlapping[T](ptr + mid * elem_sz, scratch, r_len)
        var li = mid
        var ri = r_len
        var dst = right
        while li > left && ri > 0usize {
            let lv = __mem_read[T](ptr, li - 1usize)
            let rv = __mem_read[T](scratch, ri - 1usize)
            let right_smaller = cmp(rv, lv)
            dst -= 1usize
            if right_smaller {
                __mem_forget[T](move rv)
                __mem_write[T](ptr, dst, move lv)
                li -= 1usize
            } else {
                __mem_forget[T](move lv)
                __mem_write[T](ptr, dst, move rv)
                ri -= 1usize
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
        __insertion_sort[T](ptr, 0usize, len, cmp)
        return
    }

    let scratch = __mem_alloc[T](len)
    var run_start: Array[usize, 64] = Array.filled(0usize)
    var run_len: Array[usize, 64] = Array.filled(0usize)
    let rs_p = ptr_of(&run_start).cast[usize]().addr()
    let rl_p = ptr_of(&run_len).cast[usize]().addr()
    var nruns: usize = 0usize

    var i: usize = 0usize
    while i < len {
        let start = i
        var end = i + 1usize
        if end < len {
            if __sort_lt[T](ptr, end, start, cmp) {
                // Strictly descending run: safe to reverse without breaking stability.
                end += 1usize
                while end < len && __sort_lt[T](ptr, end, end - 1usize, cmp) {
                    end += 1usize
                }
                __sort_reverse[T](ptr, start, end)
            } else {
                // Non-decreasing run.
                end += 1usize
                while end < len && !__sort_lt[T](ptr, end, end - 1usize, cmp) {
                    end += 1usize
                }
            }
        }
        var rlen = end - start
        if rlen < 24usize {
            let target = if start + 24usize < len { start + 24usize } else { len }
            __insertion_sort[T](ptr, start, target, cmp)
            end = target
            rlen = end - start
        }
        __mem_write[usize](rs_p, nruns, start)
        __mem_write[usize](rl_p, nruns, rlen)
        nruns += 1usize
        i = end

        // Maintain Timsort/Driftsort merge invariant on the run stack.
        while nruns > 1usize {
            var n = nruns - 2usize
            let ln = __mem_read[usize](rl_p, n)
            let ln1 = __mem_read[usize](rl_p, n + 1usize)
            if n > 0usize && __mem_read[usize](rl_p, n - 1usize) <= ln + ln1 {
                if __mem_read[usize](rl_p, n - 1usize) < ln1 {
                    n -= 1usize
                }
                let s0 = __mem_read[usize](rs_p, n)
                let l0 = __mem_read[usize](rl_p, n)
                let l1 = __mem_read[usize](rl_p, n + 1usize)
                __stable_merge[T](ptr, scratch, s0, s0 + l0, s0 + l0 + l1, cmp)
                __mem_write[usize](rl_p, n, l0 + l1)
                if n + 2usize < nruns {
                    __mem_write[usize](rs_p, n + 1usize, __mem_read[usize](rs_p, n + 2usize))
                    __mem_write[usize](rl_p, n + 1usize, __mem_read[usize](rl_p, n + 2usize))
                }
                nruns -= 1usize
            } else if ln <= ln1 {
                let s0 = __mem_read[usize](rs_p, n)
                __stable_merge[T](ptr, scratch, s0, s0 + ln, s0 + ln + ln1, cmp)
                __mem_write[usize](rl_p, n, ln + ln1)
                nruns -= 1usize
            } else {
                break
            }
        }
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
        __stable_merge[T](ptr, scratch, s0, s0 + l0, s0 + l0 + l1, cmp)
        __mem_write[usize](rl_p, n, l0 + l1)
        if n + 2usize < nruns {
            __mem_write[usize](rs_p, n + 1usize, __mem_read[usize](rs_p, n + 2usize))
            __mem_write[usize](rl_p, n + 1usize, __mem_read[usize](rl_p, n + 2usize))
        }
        nruns -= 1usize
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
        __pdqsort_by[T](__slice_mut_ptr[T](self), __slice_mut_len[T](self), cmp)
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
        __pdqsort_by[T](self.ptr.addr(), self.len, cmp)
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
