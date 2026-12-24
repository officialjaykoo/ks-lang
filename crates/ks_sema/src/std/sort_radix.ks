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

// Two passes of 11 bits over 64-bit keys that differ in their low 22 bits only.
fn __radix_sort_low22(ptr: usize, len: usize) {
    let hist = __mem_alloc[usize](4096usize)
    __mem_zero[usize](hist, 4096usize)
    for i in 0usize..len {
        let v = __mem_read[u64](ptr, i)
        let b0 = (v & 2047u64).to_usize()
        let b1 = 2048usize + ((v >> 11u64) & 2047u64).to_usize()
        __mem_write[usize](hist, b0, __mem_read[usize](hist, b0) + 1usize)
        __mem_write[usize](hist, b1, __mem_read[usize](hist, b1) + 1usize)
    }
    let _ = __radix_prefix_sum(hist, 0usize, 2048usize, len)
    let _ = __radix_prefix_sum(hist, 2048usize, 2048usize, len)
    let scratch = __mem_alloc[u64](len)
    for i in 0usize..len {
        let v = __mem_read[u64](ptr, i)
        let b = (v & 2047u64).to_usize()
        let pos = __mem_read[usize](hist, b)
        __mem_write[u64](scratch, pos, v)
        __mem_write[usize](hist, b, pos + 1usize)
    }
    for i in 0usize..len {
        let v = __mem_read[u64](scratch, i)
        let b = 2048usize + ((v >> 11u64) & 2047u64).to_usize()
        let pos = __mem_read[usize](hist, b)
        __mem_write[u64](ptr, pos, v)
        __mem_write[usize](hist, b, pos + 1usize)
    }
    __mem_dealloc[u64](scratch, len)
    __mem_dealloc[usize](hist, 4096usize)
}

// Cheap presortedness check before LSD radix dispatch.
// Grounded in Rust driftsort's `find_existing_run` + `min_good_run_len = __sqrt_approx(len)`:
// probes 8 evenly spaced offsets starting at 0 (bounded to `min_good_run_len` elements each).
// On random input each probe exits in ~2.7 elements (~22 reads total, <1 us); on sorted,
// reversed, or long-run inputs (e.g. blocks16) probe 0 hits `min_good_run_len` and keeps driftsort.
fn __probe_run_key[T, K: Ord](ptr: usize, start: usize, len: usize, min_run: usize, key: fn(T) -> K) -> bool {
    if min_run < 2usize || len - start < min_run {
        return false
    }
    let limit = start + min_run
    let k0_raw = __sort_key_at[T, K](ptr, start, key)
    let k0 = __sort_key_encode[K](k0_raw)
    let k1_raw = __sort_key_at[T, K](ptr, start + 1usize, key)
    let k1 = __sort_key_encode[K](k1_raw)
    var idx = start + 2usize
    if k1 < k0 {
        var prev = k1
        while idx < limit {
            let kv = __sort_key_at[T, K](ptr, idx, key)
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
            let kv = __sort_key_at[T, K](ptr, idx, key)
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
