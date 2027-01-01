// Modern standard-library sorting for `SliceMut[T]` and `List[T]`:
// - Unstable (`sort_unstable`, `sort_unstable_by`): ipnsort ported from Rust's
//   `core::slice::sort::unstable` (dual-licensed MIT / Apache-2.0, Lukas Bergdoll &
//   Orson Peters) in `std/core/sort_unstable.ks`.
// - Numbers of 32 and 64 bits, stable or not, with AVX2: a vectorized quicksort after Google
//   Highway's vqsort in `std/core/sort_vq.ks`.
// - Stable (`sort`, `sort_by`): driftsort ported from Rust's
//   `core::slice::sort::stable` (`drift.rs`, `merge.rs`, `quicksort.rs`,
//   `smallsort.rs`, `mod.rs`; dual-licensed MIT / Apache-2.0, Lukas Bergdoll &
//   Orson Peters) in `std/core/sort_stable.ks`. Adaptive natural runs + branchless stable
//   quicksort with equal-element fast path + bidirectional merge + stable sorting
//   networks.
// - Counting sort, LSD radix sort, and run probes live in `std/core/sort_radix.ks`.
// All inner loops use prelude memory intrinsics so there are zero bounds checks.

// `cmp` and `key` get the elements in place where they may change them through a `Mutex` or an
// atomic. The sorts below hold copies while they compare, so such elements do not go there.
fn __sort_slot[T](ptr: usize, i: usize) -> let T {
    __place_at[T](Ptr[T].from_addr(ptr), i)
}

fn __sort_key_at[T, K](ptr: usize, i: usize, key: fn(T) -> K) -> K {
    key(__sort_slot[T](ptr, i))
}

// Stable merge sort of the indices, and then one move of each element.
fn __sort_lent[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    if len < 2usize {
        return
    }
    let order = __mem_alloc[usize](len * 2usize)
    for i in 0usize..len {
        __mem_write[usize](order, i, i)
    }
    // The order so far is in one half, and goes to the other.
    var from: usize = 0usize
    var width: usize = 1usize
    while width < len {
        let to = len - from
        var lo: usize = 0usize
        while lo < len {
            let mid = if len - lo < width { len } else { lo + width }
            let hi = if len - mid < width { len } else { mid + width }
            var l = lo
            var r = mid
            for d in lo..hi {
                var takes_right = l == mid
                if l < mid && r < hi {
                    let a = __mem_read[usize](order, from + r)
                    let b = __mem_read[usize](order, from + l)
                    takes_right = cmp(__sort_slot[T](ptr, a), __sort_slot[T](ptr, b))
                }
                if takes_right {
                    __mem_write[usize](order, to + d, __mem_read[usize](order, from + r))
                    r += 1usize
                } else {
                    __mem_write[usize](order, to + d, __mem_read[usize](order, from + l))
                    l += 1usize
                }
            }
            lo = hi
        }
        from = to
        width *= 2usize
    }
    let sorted = __mem_alloc[T](len)
    for i in 0usize..len {
        __mem_write[T](sorted, i, __mem_read[T](ptr, __mem_read[usize](order, from + i)))
    }
    __mem_copy_nonoverlapping[T](sorted, ptr, len)
    __mem_dealloc[T](sorted, len)
    __mem_dealloc[usize](order, len * 2usize)
}

fn __sort_stable_by[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    if __ty_is_interior[T]() {
        __sort_lent[T](ptr, len, cmp)
    } else {
        __driftsort_by[T](ptr, len, cmp)
    }
}

fn __sort_unstable_by[T](ptr: usize, len: usize, cmp: fn(T, T) -> bool) {
    if __ty_is_interior[T]() {
        __sort_lent[T](ptr, len, cmp)
    } else {
        __ipnsort_by[T](ptr, len, cmp)
    }
}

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

fn __floor_log2(n: usize) -> usize {
    var x = n
    var r: usize = 0usize
    while x > 1usize {
        x = x / 2usize
        r += 1usize
    }
    r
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
        // Equal keys are the same bits, so the stable sort may be a quicksort too.
        if __simd_has_avx2() && kind >= 6i32 {
            // Few keys: here, without a call and without the maps of `__vq_sort`.
            if len <= __vq_insertion[T]() {
                if kind == 10i32 || kind == 11i32 {
                    __ipn_insertion_sort_shift_left[T](ptr, 0usize, len, 1usize, fn(a: T, b: T) => __sort_key_encode[T](a) < __sort_key_encode[T](b))
                } else {
                    __ipn_insertion_sort_shift_left[T](ptr, 0usize, len, 1usize, fn(a: T, b: T) => a < b)
                }
                return
            }
            if kind == 6i32 && __vq_sort[i32, __VQ_LANES_32, __VQ_KEY_UNSIGNED](ptr, len, stable) {
                return
            }
            if kind == 7i32 && __vq_sort[i32, __VQ_LANES_32, __VQ_KEY_SIGNED](ptr, len, stable) {
                return
            }
            if kind == 10i32 && __vq_sort[i32, __VQ_LANES_32, __VQ_KEY_FLOAT](ptr, len, stable) {
                return
            }
            if kind == 8i32 && __vq_sort[i64, __VQ_LANES_64, __VQ_KEY_UNSIGNED](ptr, len, stable) {
                return
            }
            if kind == 9i32 && __vq_sort[i64, __VQ_LANES_64, __VQ_KEY_SIGNED](ptr, len, stable) {
                return
            }
            if kind == 11i32 && __vq_sort[i64, __VQ_LANES_64, __VQ_KEY_FLOAT](ptr, len, stable) {
                return
            }
        }
    }

    if kind == 10i32 || kind == 11i32 {
        if stable {
            __driftsort_by[T](ptr, len, fn(a: T, b: T) => __sort_key_encode[T](a) < __sort_key_encode[T](b))
        } else {
            __ipnsort_by[T](ptr, len, fn(a: T, b: T) => __sort_key_encode[T](a) < __sort_key_encode[T](b))
        }
    } else if stable {
        __sort_stable_by[T](ptr, len, fn(a: T, b: T) => a < b)
    } else {
        __sort_unstable_by[T](ptr, len, fn(a: T, b: T) => a < b)
    }
}

// Keys with the places of their elements. One function for each type of key: with the closures in
// the functions that call this, each `sort_by_key` of a program would have its own copy of the sort.
fn __sort_pairs[K: Ord](inout pairs: List[(K, usize)]) {
    if __ty_sort_kind[K]() >= 10i32 {
        pairs.sort_by(fn(a: (K, usize), b: (K, usize)) => __sort_key_encode[K](a.0) < __sort_key_encode[K](b.0))
    } else {
        pairs.sort_by(fn(a: (K, usize), b: (K, usize)) => a.0 < b.0)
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
        if __sort_dispatch_enabled() && kkind != 0i32 && len >= 1000000usize && !__has_long_runs_key[T, K](ptr, len, key) {
            // Direct 6-pass 11-bit LSD radix sort on `T` (zero pair buffer, zero gather pass).
            let hist = __mem_alloc[usize](12288usize)
            __mem_zero[usize](hist, 12288usize)

            var all_asc = true
            var all_desc = true
            var prev_ek: u64 = 0u64
            var i: usize = 0usize
            while i < len {
                let k = __sort_key_at[T, K](ptr, i, key)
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
        // Known to the compiler, so that only one of the two sorts is made.
        if __ty_sort_kind[K]() >= 10i32 {
            __driftsort_by[T](ptr, len, fn(a: T, b: T) => __sort_key_encode[K](key(a)) < __sort_key_encode[K](key(b)))
        } else {
            __driftsort_by[T](ptr, len, fn(a: T, b: T) => key(a) < key(b))
        }
        return
    }

    // Larger (> 16 B) or non-`Copy` `T`: cache `key(elem)` once per element and permute once.
    if __sort_dispatch_enabled() && kkind != 0i32 && len >= 1000000usize && !__has_long_runs_key[T, K](ptr, len, key) {
        let pairs = __mem_alloc[(u64, usize)](len)
        let hist = __mem_alloc[usize](12288usize)
        __mem_zero[usize](hist, 12288usize)

        var all_asc = true
        var all_desc = true
        var prev_ek: u64 = 0u64
        var i: usize = 0usize
        while i < len {
            let k = __sort_key_at[T, K](ptr, i, key)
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
        let k = __sort_key_at[T, K](ptr, i, key)
        cached.push((move k, i))
        i += 1usize
    }
    __sort_pairs[K](&cached)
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

impl [T] SliceMut[T] {
    pub fn sort_by(inout self, cmp: fn(T, T) -> bool) {
        __sort_stable_by[T](__slice_mut_ptr[T](self), __slice_mut_len[T](self), cmp)
    }

    pub fn sort_unstable_by(inout self, cmp: fn(T, T) -> bool) {
        __sort_unstable_by[T](__slice_mut_ptr[T](self), __slice_mut_len[T](self), cmp)
    }

    pub fn sort_by_key[K: Ord](inout self, key: fn(T) -> K) {
        __sort_by_key_impl[T, K](__slice_mut_ptr[T](self), __slice_mut_len[T](self), key)
    }
}

impl [T: Ord] SliceMut[T] {
    pub fn sort(inout self) {
        __sort_dispatch[T](__slice_mut_ptr[T](self), __slice_mut_len[T](self), true)
    }

    pub fn sort_unstable(inout self) {
        __sort_dispatch[T](__slice_mut_ptr[T](self), __slice_mut_len[T](self), false)
    }
}

impl [T] List[T] {
    pub fn sort_by(inout self, cmp: fn(T, T) -> bool) {
        __sort_stable_by[T](self.ptr.addr(), self.len, cmp)
    }

    pub fn sort_unstable_by(inout self, cmp: fn(T, T) -> bool) {
        __sort_unstable_by[T](self.ptr.addr(), self.len, cmp)
    }

    pub fn sort_by_key[K: Ord](inout self, key: fn(T) -> K) {
        __sort_by_key_impl[T, K](self.ptr.addr(), self.len, key)
    }
}

impl [T: Ord] List[T] {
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
fn __soa_sort_key_perm[K: Ord](keys_ptr: usize, perm_ptr: usize, len: usize) -> i32 {
    if len < 2usize {
        return 0i32
    }
    let kkind = __ty_sort_kind[K]()
    if __sort_dispatch_enabled() && kkind != 0i32 && len >= 1000000usize && !__has_long_runs_encoded_keys[K](keys_ptr, len) {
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
    __sort_pairs[K](&cached)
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
fn __soa_gather_col[F](col_ptr: usize, perm_ptr: usize, len: usize) {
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
fn __soa_reverse_col[F](col_ptr: usize, len: usize) {
    __sort_reverse[F](col_ptr, 0usize, len)
}
