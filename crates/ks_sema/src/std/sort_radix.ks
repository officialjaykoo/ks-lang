// Type-dispatched counting sort, 11-bit LSD radix sort, and presortedness run probes.
// Presortedness run probes are grounded in Rust driftsort's `find_existing_run` /
// `min_good_run_len = __sqrt_approx(len)` (dual-licensed MIT / Apache-2.0).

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

// Cheap presortedness check before LSD radix dispatch.
// Grounded in Rust driftsort's `find_existing_run` + `min_good_run_len = __sqrt_approx(len)`:
// probes 8 evenly spaced offsets starting at 0 (bounded to `min_good_run_len` elements each).
// On random input each probe exits in ~2.7 elements (~22 reads total, <1 us); on sorted,
// reversed, or long-run inputs (e.g. blocks16) probe 0 hits `min_good_run_len` and keeps driftsort.
fn __probe_run_32(ptr: usize, start: usize, len: usize, min_run: usize, mode: i32) -> bool {
    if min_run < 2usize || len - start < min_run {
        return false
    }
    let limit = start + min_run
    let k0 = __enc32(__mem_read[u32](ptr, start), mode)
    let k1 = __enc32(__mem_read[u32](ptr, start + 1usize), mode)
    var idx = start + 2usize
    if k1 < k0 {
        var prev = k1
        while idx < limit {
            let cur = __enc32(__mem_read[u32](ptr, idx), mode)
            if !(cur < prev) {
                return false
            }
            prev = cur
            idx += 1usize
        }
        true
    } else {
        var prev = k1
        while idx < limit {
            let cur = __enc32(__mem_read[u32](ptr, idx), mode)
            if cur < prev {
                return false
            }
            prev = cur
            idx += 1usize
        }
        true
    }
}

fn __has_long_runs_32(ptr: usize, len: usize, mode: i32) -> bool {
    let min_run = __sqrt_approx(len)
    let step = len / 8usize
    var p: usize = 0usize
    while p < 8usize {
        if __probe_run_32(ptr, p * step, len, min_run, mode) {
            return true
        }
        p += 1usize
    }
    false
}

fn __probe_run_64(ptr: usize, start: usize, len: usize, min_run: usize, mode: i32) -> bool {
    if min_run < 2usize || len - start < min_run {
        return false
    }
    let limit = start + min_run
    let k0 = __enc64(__mem_read[u64](ptr, start), mode)
    let k1 = __enc64(__mem_read[u64](ptr, start + 1usize), mode)
    var idx = start + 2usize
    if k1 < k0 {
        var prev = k1
        while idx < limit {
            let cur = __enc64(__mem_read[u64](ptr, idx), mode)
            if !(cur < prev) {
                return false
            }
            prev = cur
            idx += 1usize
        }
        true
    } else {
        var prev = k1
        while idx < limit {
            let cur = __enc64(__mem_read[u64](ptr, idx), mode)
            if cur < prev {
                return false
            }
            prev = cur
            idx += 1usize
        }
        true
    }
}

fn __has_long_runs_64(ptr: usize, len: usize, mode: i32) -> bool {
    let min_run = __sqrt_approx(len)
    let step = len / 8usize
    var p: usize = 0usize
    while p < 8usize {
        if __probe_run_64(ptr, p * step, len, min_run, mode) {
            return true
        }
        p += 1usize
    }
    false
}

fn __probe_run_key[T, K: Ord](ptr: usize, start: usize, len: usize, min_run: usize, key: fn(T) -> K) -> bool {
    if min_run < 2usize || len - start < min_run {
        return false
    }
    let limit = start + min_run
    let e0 = __mem_read[T](ptr, start)
    let k0_raw = key(e0)
    __mem_forget[T](move e0)
    let k0 = __sort_key_encode[K](k0_raw)
    let e1 = __mem_read[T](ptr, start + 1usize)
    let k1_raw = key(e1)
    __mem_forget[T](move e1)
    let k1 = __sort_key_encode[K](k1_raw)
    var idx = start + 2usize
    if k1 < k0 {
        var prev = k1
        while idx < limit {
            let ev = __mem_read[T](ptr, idx)
            let kv = key(ev)
            __mem_forget[T](move ev)
            let cur = __sort_key_encode[K](kv)
            if !(cur < prev) {
                return false
            }
            prev = cur
            idx += 1usize
        }
        true
    } else {
        var prev = k1
        while idx < limit {
            let ev = __mem_read[T](ptr, idx)
            let kv = key(ev)
            __mem_forget[T](move ev)
            let cur = __sort_key_encode[K](kv)
            if cur < prev {
                return false
            }
            prev = cur
            idx += 1usize
        }
        true
    }
}

fn __has_long_runs_key[T, K: Ord](ptr: usize, len: usize, key: fn(T) -> K) -> bool {
    let min_run = __sqrt_approx(len)
    let step = len / 8usize
    var p: usize = 0usize
    while p < 8usize {
        if __probe_run_key[T, K](ptr, p * step, len, min_run, key) {
            return true
        }
        p += 1usize
    }
    false
}

fn __probe_run_encoded_keys[K: Ord](keys_ptr: usize, start: usize, len: usize, min_run: usize) -> bool {
    if min_run < 2usize || len - start < min_run {
        return false
    }
    let limit = start + min_run
    let k0 = __sort_key_encode[K](__mem_read[K](keys_ptr, start))
    let k1 = __sort_key_encode[K](__mem_read[K](keys_ptr, start + 1usize))
    var idx = start + 2usize
    if k1 < k0 {
        var prev = k1
        while idx < limit {
            let cur = __sort_key_encode[K](__mem_read[K](keys_ptr, idx))
            if !(cur < prev) {
                return false
            }
            prev = cur
            idx += 1usize
        }
        true
    } else {
        var prev = k1
        while idx < limit {
            let cur = __sort_key_encode[K](__mem_read[K](keys_ptr, idx))
            if cur < prev {
                return false
            }
            prev = cur
            idx += 1usize
        }
        true
    }
}

fn __has_long_runs_encoded_keys[K: Ord](keys_ptr: usize, len: usize) -> bool {
    let min_run = __sqrt_approx(len)
    let step = len / 8usize
    var p: usize = 0usize
    while p < 8usize {
        if __probe_run_encoded_keys[K](keys_ptr, p * step, len, min_run) {
            return true
        }
        p += 1usize
    }
    false
}
