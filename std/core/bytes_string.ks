pub enum Utf8Error {
    InvalidUtf8,
}

@lang(Bytes, owns_memory) pub type Bytes {
    data: List[u8],
}

impl Bytes {
    pub fn new() -> Bytes {
        Bytes(data: List[u8].new())
    }

    pub fn with_capacity(cap: usize) -> Bytes {
        Bytes(data: List[u8].with_capacity(cap))
    }

    pub fn filled(len: usize, val: u8) -> Bytes {
        Bytes(data: List[u8].filled(len, val))
    }

    pub fn from_slice(s: Slice[u8]) -> Bytes {
        let n = s.len()
        var out = Bytes.with_capacity(n)
        out.push_slice(s)
        out
    }

    pub fn len(self) -> usize {
        self.data.len()
    }

    pub fn capacity(self) -> usize {
        self.data.capacity()
    }

    pub fn is_empty(self) -> bool {
        self.data.is_empty()
    }

    pub fn push(inout self, b: u8) {
        self.data.push(b)
    }

    pub fn push_slice(inout self, s: Slice[u8]) {
        let n = s.len()
        if n == 0usize {
            return
        }
        self.data.reserve(n)
        __ptr_copy_nonoverlapping[u8](__slice_raw_ptr[u8](s), __ptr_offset[u8](self.data.ptr, self.data.len), n)
        self.data.len += n
    }

    pub fn pop(inout self) -> Option[u8] {
        self.data.pop()
    }

    pub fn get(self, idx: usize) -> Option[u8] {
        self.data.get(idx)
    }

    pub fn set(inout self, idx: usize, b: u8) requires idx < self.len() {
        self.data.set(idx, b)
    }

    pub fn clear(inout self) {
        self.data.clear()
    }

    pub fn as_slice(self) -> Slice[u8] {
        self.data.as_slice()
    }

    pub fn as_slice_mut(inout self) -> SliceMut[u8] {
        self.data.as_slice_mut()
    }

    pub fn as_ptr(self) -> *u8 {
        self.data.as_ptr()
    }
}

impl Index for Bytes {
    type Idx = usize
    type Output = u8
    fn index(self, idx: usize) -> u8 requires idx < self.len() {
        self.data[idx]
    }
}

impl Clone for Bytes {
    fn clone(self) -> Bytes {
        Bytes(data: self.data.clone())
    }
}

impl Eq for Bytes {
    fn eq(self, rhs: Bytes) -> bool {
        self.data.len == rhs.data.len && __bytes_equal(self.data.ptr, rhs.data.ptr, self.data.len)
    }
}

impl Hash for Bytes {
    fn hash(self) -> u64 {
        let s = self.data.as_slice()
        __hash_bytes(__slice_ptr[u8](s), s.len())
    }
}

fn __is_utf8_valid_scalar_step(ptr: usize, len: usize, i: usize) -> usize {
    let b0 = __mem_read[u8](ptr, i)
    if b0 < 0x80u8 {
        return i + 1usize
    } else if b0 >= 0xC2u8 && b0 <= 0xDFu8 {
        if i + 1usize >= len {
            return len + 1usize
        }
        let b1 = __mem_read[u8](ptr, i + 1usize)
        if __bit_and_u8(b1, 0xC0u8) != 0x80u8 {
            return len + 1usize
        }
        return i + 2usize
    } else if b0 >= 0xE0u8 && b0 <= 0xEFu8 {
        if i + 2usize >= len {
            return len + 1usize
        }
        let b1 = __mem_read[u8](ptr, i + 1usize)
        let b2 = __mem_read[u8](ptr, i + 2usize)
        if __bit_and_u8(b1, 0xC0u8) != 0x80u8 || __bit_and_u8(b2, 0xC0u8) != 0x80u8 {
            return len + 1usize
        }
        if b0 == 0xE0u8 && b1 < 0xA0u8 {
            return len + 1usize
        }
        if b0 == 0xEDu8 && b1 >= 0xA0u8 {
            return len + 1usize
        }
        return i + 3usize
    } else if b0 >= 0xF0u8 && b0 <= 0xF4u8 {
        if i + 3usize >= len {
            return len + 1usize
        }
        let b1 = __mem_read[u8](ptr, i + 1usize)
        let b2 = __mem_read[u8](ptr, i + 2usize)
        let b3 = __mem_read[u8](ptr, i + 3usize)
        if __bit_and_u8(b1, 0xC0u8) != 0x80u8 || __bit_and_u8(b2, 0xC0u8) != 0x80u8 || __bit_and_u8(b3, 0xC0u8) != 0x80u8 {
            return len + 1usize
        }
        if b0 == 0xF0u8 && b1 < 0x90u8 {
            return len + 1usize
        }
        if b0 == 0xF4u8 && b1 >= 0x90u8 {
            return len + 1usize
        }
        return i + 4usize
    }
    len + 1usize
}

/// The lookup method of Keiser and Lemire (arXiv 2010.03090) for `s[i..i + 32]`: a bit for each byte
/// that cannot follow the ones before it, also if it ends a character too early.
fn __utf8_errors_32(s: Slice[u8], i: usize) -> u64 requires i >= 3usize && i + 32usize <= s.len() {
    let high = Simd[u8, 32].splat(0x80u8)
    let zero = Simd[u8, 32].splat(0u8)
    let cur = Simd[u8, 32].load(s, i)
    if ((cur & high) == zero).all() && s[i - 1usize] < 0xC0u8 && s[i - 2usize] < 0xE0u8 && s[i - 3usize] < 0xF0u8 {
        return 0u64
    }
    let first_high = Simd[u8, 32].from(
        0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8,
        0x80u8, 0x80u8, 0x80u8, 0x80u8, 0x21u8, 0x01u8, 0x15u8, 0x49u8,
        0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8,
        0x80u8, 0x80u8, 0x80u8, 0x80u8, 0x21u8, 0x01u8, 0x15u8, 0x49u8,
    )
    let first_low = Simd[u8, 32].from(
        0xE7u8, 0xA3u8, 0x83u8, 0x83u8, 0x8Bu8, 0xCBu8, 0xCBu8, 0xCBu8,
        0xCBu8, 0xCBu8, 0xCBu8, 0xCBu8, 0xCBu8, 0xDBu8, 0xCBu8, 0xCBu8,
        0xE7u8, 0xA3u8, 0x83u8, 0x83u8, 0x8Bu8, 0xCBu8, 0xCBu8, 0xCBu8,
        0xCBu8, 0xCBu8, 0xCBu8, 0xCBu8, 0xCBu8, 0xDBu8, 0xCBu8, 0xCBu8,
    )
    let second_high = Simd[u8, 32].from(
        0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8,
        0xE6u8, 0xAEu8, 0xBAu8, 0xBAu8, 0x01u8, 0x01u8, 0x01u8, 0x01u8,
        0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8,
        0xE6u8, 0xAEu8, 0xBAu8, 0xBAu8, 0x01u8, 0x01u8, 0x01u8, 0x01u8,
    )
    let prev1 = Simd[u8, 32].load(s, i - 1usize)
    let prev2 = Simd[u8, 32].load(s, i - 2usize)
    let prev3 = Simd[u8, 32].load(s, i - 3usize)
    let e1 = first_high.table_lookup_16(prev1 >> 4u8)
    let e2 = first_low.table_lookup_16(prev1 & Simd[u8, 32].splat(0x0Fu8))
    let e3 = second_high.table_lookup_16(cur >> 4u8)
    let is_34 = (prev2 >= Simd[u8, 32].splat(0xE0u8)) | (prev3 >= Simd[u8, 32].splat(0xF0u8))
    let err = (e1 & e2 & e3) ^ is_34.select(high, zero)
    (err != zero).to_bitmask()
}

fn __is_utf8_valid(ptr: usize, len: usize) -> bool {
    let s = __slice_from_parts[u8](ptr, len)
    var i: usize = 0usize

    // Short text, mostly ASCII. The last word overlaps the one before.
    if len < 32usize {
        var at: usize = 0usize
        while at + 8usize <= len && __mem_read_u64_unaligned(ptr, at) & 0x8080808080808080u64 == 0u64 {
            at += 8usize
        }
        if at + 8usize > len && len >= 8usize && __mem_read_u64_unaligned(ptr, len - 8usize) & 0x8080808080808080u64 == 0u64 {
            return true
        }
        if len < 16usize {
            while at < len {
                let next = __is_utf8_valid_scalar_step(ptr, len, at)
                if next > len {
                    return false
                }
                at = next
            }
            return true
        }
    }

    // 1. 32-byte SIMD ASCII fast path
    let high_32 = Simd[u8, 32].splat(0x80u8)
    let zero_32 = Simd[u8, 32].splat(0u8)
    while i + 128usize <= len {
        let v = Simd[u8, 32].load(s, i) | Simd[u8, 32].load(s, i + 32usize) | Simd[u8, 32].load(s, i + 64usize) | Simd[u8, 32].load(s, i + 96usize)
        if ((v & high_32) != zero_32).any() {
            break
        }
        i += 128usize
    }
    while i + 32usize <= len {
        let v = Simd[u8, 32].load(s, i)
        if ((v & high_32) != zero_32).any() {
            break
        }
        i += 32usize
    }
    if i >= len {
        return true
    }

    // Ensure at least 3 validated prefix bytes so overlapping prev1/prev2/prev3 loads are in-bounds
    while i < 3usize && i < len {
        let next = __is_utf8_valid_scalar_step(ptr, len, i)
        if next > len {
            return false
        }
        i = next
    }

    // 2. Lookup validation for text that is not all ASCII: 32 bytes at a time, then 16
    if i >= 3usize {
        while i + 32usize <= len {
            if __utf8_errors_32(s, i) != 0u64 {
                return false
            }
            i += 32usize
        }
    }
    if i >= 3usize {
        let high_16 = Simd[u8, 16].splat(0x80u8)
        let zero_16 = Simd[u8, 16].splat(0u8)
        let low_mask = Simd[u8, 16].splat(0x0Fu8)
        let e0_16 = Simd[u8, 16].splat(0xE0u8)
        let f0_16 = Simd[u8, 16].splat(0xF0u8)
        let byte_1_high = Simd[u8, 16].from(
            0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8, 0x02u8,
            0x80u8, 0x80u8, 0x80u8, 0x80u8, 0x21u8, 0x01u8, 0x15u8, 0x49u8,
        )
        let byte_1_low = Simd[u8, 16].from(
            0xE7u8, 0xA3u8, 0x83u8, 0x83u8, 0x8Bu8, 0xCBu8, 0xCBu8, 0xCBu8,
            0xCBu8, 0xCBu8, 0xCBu8, 0xCBu8, 0xCBu8, 0xDBu8, 0xCBu8, 0xCBu8,
        )
        let byte_2_high = Simd[u8, 16].from(
            0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8, 0x01u8,
            0xE6u8, 0xAEu8, 0xBAu8, 0xBAu8, 0x01u8, 0x01u8, 0x01u8, 0x01u8,
        )

        while i + 16usize <= len {
            let cur = Simd[u8, 16].load(s, i)
            if ((cur & high_16) == zero_16).all() && __mem_read[u8](ptr, i - 1usize) < 0xC0u8 && __mem_read[u8](ptr, i - 2usize) < 0xE0u8 && __mem_read[u8](ptr, i - 3usize) < 0xF0u8 {
                i += 16usize
                continue
            }
            let prev1 = Simd[u8, 16].load(s, i - 1usize)
            let prev2 = Simd[u8, 16].load(s, i - 2usize)
            let prev3 = Simd[u8, 16].load(s, i - 3usize)
            let e1 = byte_1_high.table_lookup_16(prev1 >> 4u8)
            let e2 = byte_1_low.table_lookup_16(prev1 & low_mask)
            let e3 = byte_2_high.table_lookup_16(cur >> 4u8)
            let is_34 = (prev2 >= e0_16) | (prev3 >= f0_16)
            let expected = is_34.select(high_16, zero_16)
            let err = (e1 & e2 & e3) ^ expected
            if (err != zero_16).any() {
                return false
            }
            i += 16usize
        }

        // Rewind past any incomplete multi-byte lead at the end of the last SIMD chunk
        if __mem_read[u8](ptr, i - 1usize) >= 0xC0u8 {
            i -= 1usize
        } else if __mem_read[u8](ptr, i - 2usize) >= 0xE0u8 {
            i -= 2usize
        } else if __mem_read[u8](ptr, i - 3usize) >= 0xF0u8 {
            i -= 3usize
        }
    }

    // 3. Scalar tail (< 16 bytes or trailing incomplete sequence)
    while i < len {
        let next = __is_utf8_valid_scalar_step(ptr, len, i)
        if next > len {
            return false
        }
        i = next
    }
    true
}

fn __is_ascii_ws(b: u8) -> bool {
    b == 32u8 || b == 9u8 || b == 10u8 || b == 13u8
}

/// The decimal number at `from`, and the index after its last digit. `None` without a digit, or if
/// it does not fit.
fn __scan_u64(p: *u8, from: usize, n: usize) -> Option[(u64, usize)] {
    var i = from
    while i < n && __ptr_read[u8](p, i) == 48u8 {
        i += 1usize
    }
    let start = i
    var value = 0u64
    // One by one, as most numbers are short and the processor guesses how many digits there are.
    let short = if n >= 13usize && i <= n - 13usize { i + 5usize } else { n }
    while i < short {
        let digit = __ptr_read[u8](p, i).wrapping_sub(48u8)
        if digit > 9u8 {
            return if i == from { None } else { Some((value, i)) }
        }
        value = value * 10u64 + digit.to_u64()
        i += 1usize
    }
    if short < n {
        return __scan_u64_long(p, start, n, value)
    }
    if i == from { None } else { Some((value, i)) }
}

/// Goes on behind the first 5 digits, which are `first`. The one at `start` is not 0.
@noinline
fn __scan_u64_long(p: *u8, start: usize, n: usize, first: u64) -> Option[(u64, usize)] {
    var i = start + 5usize
    var value = first
    // 19 digits always fit.
    let safe = if n - start > 19usize { start + 19usize } else { n }
    if i + 8usize <= safe {
        let pow10: Array[u64, 8] = [1u64, 10u64, 100u64, 1000u64, 10000u64, 100000u64, 1000000u64, 10000000u64]
        let (digits, count) = __mem_read_u64_unaligned(p.addr(), i).leading_digits()
        if count < 8usize {
            return Some((value * pow10[count & 7usize] + digits, i + count))
        }
        value = value * 100000000u64 + digits
        i += 8usize
    }
    while i < safe {
        let digit = __ptr_read[u8](p, i).wrapping_sub(48u8)
        if digit > 9u8 {
            return Some((value, i))
        }
        value = value * 10u64 + digit.to_u64()
        i += 1usize
    }
    if i < n {
        let digit = __ptr_read[u8](p, i).wrapping_sub(48u8)
        if digit <= 9u8 {
            if value > 1844674407370955161u64 || (value == 1844674407370955161u64 && digit > 5u8) {
                return None
            }
            value = value * 10u64 + digit.to_u64()
            i += 1usize
            if i < n && __ptr_read[u8](p, i).wrapping_sub(48u8) <= 9u8 {
                return None
            }
        }
    }
    Some((value, i))
}

/// The number of 1 to 19 digits at `at`, and the index behind it. That is `at` if it is another one, or the text ends soon: then
/// `__scan_u64` or `__scan_i64` has to look.
/// 8 digits at once: the processor cannot guess how many the next number has, and a loop over them costs more than this for all but
/// numbers that are equally long and have up to 4 digits.
fn __scan_fast(p: *u8, at: usize, n: usize) -> (u64, usize) {
    if n < 32usize || at > n - 32usize {
        return (0u64, at)
    }
    let (first, count) = __mem_read_u64_unaligned(p.addr(), at).leading_digits()
    if count < 6usize {
        return (first, at + count)
    }
    // Many lists have numbers of 6 to 10 digits, so there is no branch between 7 and 8. The second word counts if the first one is full.
    let pow10: Array[u64, 8] = [1u64, 10u64, 100u64, 1000u64, 10000u64, 100000u64, 1000000u64, 10000000u64]
    let (second, more) = __mem_read_u64_unaligned(p.addr(), at + 8usize).leading_digits()
    if count & more != 8usize {
        let masks: Array[u64, 2] = [0u64, 18446744073709551615u64]
        let all = masks[(count >> 3usize) & 1usize]
        let behind = more.to_u64() & ((count & 8usize) - (count >> 3usize)).to_u64()
        return (first * pow10[(behind & 7u64).to_usize()] + (second & all), at + count + behind.to_usize())
    }
    var value = first * 100000000u64 + second
    for i in at + 16usize..at + 19usize {
        let digit = __ptr_read[u8](p, i).wrapping_sub(48u8)
        if digit > 9u8 {
            return (value, i)
        }
        value = value * 10u64 + digit.to_u64()
    }
    // With one more digit it may not fit.
    if __ptr_read[u8](p, at + 19usize).wrapping_sub(48u8) > 9u8 { (value, at + 19usize) } else { (0u64, at) }
}

/// `__scan_u64` after an optional sign.
fn __scan_i64(p: *u8, from: usize, n: usize) -> Option[(i64, usize)] {
    let sign = if from < n { __ptr_read[u8](p, from) } else { 0u8 }
    let is_negative = sign == 45u8
    let (value, end) = __scan_u64(p, if is_negative || sign == 43u8 { from + 1usize } else { from }, n)?
    if is_negative {
        if value <= 9223372036854775808u64 { Some((0u64.wrapping_sub(value).wrapping_to_i64(), end)) } else { None }
    } else if value <= 9223372036854775807u64 {
        Some((value.wrapping_to_i64(), end))
    } else {
        None
    }
}

/// The number that 8 digits are. Not text, but their values 0 to 9; the first is the lowest byte.
fn __join_digits(d: u64) -> u64 {
    let pairs = d.wrapping_mul(10u64).wrapping_add(d >> 8u64)
    let low = (pairs & 0x000000FF000000FFu64).wrapping_mul(0x000F424000000064u64)
    let high = ((pairs >> 16u64) & 0x000000FF000000FFu64).wrapping_mul(0x0000271000000001u64)
    low.wrapping_add(high) >> 32u64
}

/// The top bit of each byte of `d` that is above 9. A carry only goes to the bytes behind one.
fn __above_nine(d: u64) -> u64 {
    (d.wrapping_add(0x7676767676767676u64) | d) & 0x8080808080808080u64
}

fn __read_4(p: *u8, at: usize) -> u64 {
    let low = __ptr_read[u8](p, at).to_u64() | (__ptr_read[u8](p, at + 1usize).to_u64() << 8u64)
    let high = __ptr_read[u8](p, at + 2usize).to_u64() | (__ptr_read[u8](p, at + 3usize).to_u64() << 8u64)
    low | (high << 16u64)
}

/// The number that all of the text from `from` to `n` is, if that is 1 to 19 digits. The length is
/// known, so nothing is guessed digit by digit: words from both ends, which may overlap.
fn __whole_u64(p: *u8, from: usize, n: usize) -> Option[u64] {
    let count = n - from
    if count >= 8usize {
        return __whole_u64_long(p, from, n)
    }
    if count >= 4usize {
        let empty = (8usize * (8usize - count)).to_u64()
        let text = (__read_4(p, from) << empty) | (__read_4(p, n - 4usize) << 32u64)
        let digits = text ^ (0x3030303030303030u64 << empty)
        return if __above_nine(digits) != 0u64 { None } else { Some(__join_digits(digits)) }
    }
    if count == 0usize {
        return None
    }
    let last = __ptr_read[u8](p, n - 1usize).wrapping_sub(48u8)
    if count == 1usize {
        return if last > 9u8 { None } else { Some(last.to_u64()) }
    }
    // The second one is the last one of two.
    let first = __ptr_read[u8](p, from).wrapping_sub(48u8)
    let second = __ptr_read[u8](p, from + 1usize).wrapping_sub(48u8)
    if first > 9u8 || second > 9u8 || last > 9u8 {
        return None
    }
    let two = first.to_u64() * 10u64 + second.to_u64()
    Some(if count == 2usize { two } else { two * 10u64 + last.to_u64() })
}

/// `__whole_u64` for 8 bytes of text and more. Not inline, so that the code for short numbers is small.
@noinline
fn __whole_u64_long(p: *u8, from: usize, n: usize) -> Option[u64] {
    let zeros = 0x3030303030303030u64
    let count = n - from
    if count > 19usize {
        return None
    }
    let start = __mem_read_u64_unaligned(p.addr(), from) ^ zeros
    let last = __mem_read_u64_unaligned(p.addr(), n - 8usize) ^ zeros
    if count > 16usize {
        let middle = __mem_read_u64_unaligned(p.addr(), n - 16usize) ^ zeros
        let first = start << (8usize * (24usize - count)).to_u64()
        if (__above_nine(last) | __above_nine(middle) | __above_nine(first)) != 0u64 {
            return None
        }
        let top = __join_digits(first) * 100000000u64 + __join_digits(middle)
        return Some(top * 100000000u64 + __join_digits(last))
    }
    // Two steps, as all 64 bits may go.
    let half = (4usize * (16usize - count)).to_u64()
    let first = (start << half) << half
    if (__above_nine(last) | __above_nine(first)) != 0u64 {
        return None
    }
    Some(__join_digits(first) * 100000000u64 + __join_digits(last))
}

/// A number with spaces around it, more digits, or none.
@noinline
fn __parse_i64_slow(p: *u8, n: usize) -> Option[i64] {
    let (value, end) = __scan_i64(p, __skip_ascii_ws(p, 0usize, n), n)?
    if __skip_ascii_ws(p, end, n) == n { Some(value) } else { None }
}

@noinline
fn __parse_u64_slow(p: *u8, n: usize) -> Option[u64] {
    let (value, end) = __scan_u64(p, __skip_plus(p, __skip_ascii_ws(p, 0usize, n), n), n)?
    if __skip_ascii_ws(p, end, n) == n { Some(value) } else { None }
}

fn __skip_plus(p: *u8, at: usize, n: usize) -> usize {
    if at < n && __ptr_read[u8](p, at) == 43u8 { at + 1usize } else { at }
}

fn __skip_ascii_ws(p: *u8, from: usize, n: usize) -> usize {
    // Mostly there is none, or a single space.
    if from >= n || !__is_ascii_ws(__ptr_read[u8](p, from)) {
        return from
    }
    var i = from + 1usize
    if i >= n || !__is_ascii_ws(__ptr_read[u8](p, i)) {
        return i
    }
    if i + 16usize <= n && (Simd[u8, 16].load(__slice_from_parts[u8](p.addr(), n), i) == Simd[u8, 16].splat(32u8)).all() {
        return __skip_ascii_ws_far(p, i + 16usize, n)
    }
    // Only branches depend on short runs, so that the processor goes on behind them; a mask would
    // make it wait.
    while i < n && __is_ascii_ws(__ptr_read[u8](p, i)) {
        i += 1usize
    }
    i
}

@noinline
fn __skip_ascii_ws_far(p: *u8, from: usize, n: usize) -> usize {
    var i = from
    let s = __slice_from_parts[u8](p.addr(), n)
    // In the lane of its low half, each of the four; no other byte finds itself there.
    let table = Simd[u8, 32].from(
        32u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 9u8, 10u8, 0u8, 0u8, 13u8, 0u8, 0u8,
        32u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 9u8, 10u8, 0u8, 0u8, 13u8, 0u8, 0u8,
    )
    let low = Simd[u8, 32].splat(15u8)
    while i + 32usize <= n {
        let v = Simd[u8, 32].load(s, i)
        let others = (table.table_lookup_16(v & low) != v).to_bitmask()
        if others != 0u64 {
            return i + others.trailing_zeros().to_usize()
        }
        i += 32usize
    }
    while i < n && __is_ascii_ws(__ptr_read[u8](p, i)) {
        i += 1usize
    }
    i
}

impl u64 {
    /// The 8 bytes from `at` on as one number; the first byte is the lowest.
    pub fn from_le_bytes(s: Slice[u8], at: usize) -> u64 requires at + 8 <= s.len() {
        __mem_read_u64_unaligned(__slice_ptr[u8](s), at)
    }

    /// Writes its 8 bytes to `out` from `at` on, the lowest byte first: the opposite of `from_le_bytes`. LLVM makes one store of it.
    pub fn to_le_bytes(self, out: SliceMut[u8], at: usize) requires at + 8 <= out.len() {
        __put_word(__slice_mut_raw_ptr[u8](out), at, self)
    }

    /// For 8 bytes of text from `from_le_bytes`: the number that the digits at the start are, and how
    /// many there are, 0 to 8.
    pub fn leading_digits(self) -> (u64, usize) {
        let x = self ^ 0x3030303030303030u64
        let count = __ctz_u64(__above_nine(x)) >> 3u64
        // The digits to the end of the word, with zeros in front. Two steps, as all 64 bits may go.
        let half = 32u64 - 4u64 * count
        (__join_digits((x << half) << half), count.to_usize())
    }
}

/// As for `usize`.
impl u64 {
    pub fn try_parse(s: Slice[u8]) -> Option[u64] {
        let (p, n) = (__slice_raw_ptr[u8](s), s.len())
        match __whole_u64(p, __skip_plus(p, 0usize, n), n) {
            Some(value) => Some(value),
            None => __parse_u64_slow(p, n),
        }
    }

    /// See `i64.try_next`.
    pub fn try_next(s: Slice[u8], inout at: usize) -> Option[u64] {
        let (p, n) = (__slice_raw_ptr[u8](s), s.len())
        at = __skip_ascii_ws(p, at, n)
        let (value, behind) = __scan_fast(p, at, n)
        if behind != at {
            at = behind
            return Some(value)
        }
        let (value, end) = __scan_u64(p, __skip_plus(p, at, n), n)?
        at = end
        Some(value)
    }
}

/// The number of all of `s`, with spaces around it or not, or one of the numbers in it.
impl i64 {
    pub fn try_parse(s: Slice[u8]) -> Option[i64] {
        let (p, n) = (__slice_raw_ptr[u8](s), s.len())
        let sign = if n > 0usize { __ptr_read[u8](p, 0usize) } else { 0u8 }
        // Numbers, as the signs of a list of numbers are hard to guess.
        let is_negative = (sign == 45u8).to_u8().to_u64()
        let from = is_negative.to_usize() + (sign == 43u8).to_u8().to_usize()
        match __whole_u64(p, from, n) {
            Some(value) => {
                if value > 9223372036854775807u64 + is_negative {
                    return None
                }
                Some((value ^ 0u64.wrapping_sub(is_negative)).wrapping_add(is_negative).wrapping_to_i64())
            },
            None => __parse_i64_slow(p, n),
        }
    }

    /// Skips spaces and line ends from `at` on, reads a number, and moves `at` behind it. `None` if
    /// there is none that fits: `at` is then where one was expected, or `s.len()` at the end.
    pub fn try_next(s: Slice[u8], inout at: usize) -> Option[i64] {
        let (p, n) = (__slice_raw_ptr[u8](s), s.len())
        at = __skip_ascii_ws(p, at, n)
        if at < n && __ptr_read[u8](p, at) == 45u8 {
            // So that this stays a branch: without one, every number would wait for its first byte.
            cold_path()
            let (size, behind) = __scan_fast(p, at + 1usize, n)
            if behind != at + 1usize && size <= 9223372036854775807u64 {
                at = behind
                return Some(0i64 - size.wrapping_to_i64())
            }
        } else {
            let (size, behind) = __scan_fast(p, at, n)
            if behind != at && size <= 9223372036854775807u64 {
                at = behind
                return Some(size.wrapping_to_i64())
            }
        }
        let (value, end) = __scan_i64(p, at, n)?
        at = end
        Some(value)
    }
}

impl usize {
    pub fn try_parse(s: Slice[u8]) -> Option[usize] {
        match u64.try_parse(s) {
            Some(value) => Some(value.to_usize()),
            None => None,
        }
    }

    /// See `i64.try_next`.
    pub fn try_next(s: Slice[u8], inout at: usize) -> Option[usize] {
        let (p, n) = (__slice_raw_ptr[u8](s), s.len())
        at = __skip_ascii_ws(p, at, n)
        let (value, behind) = __scan_fast(p, at, n)
        if behind != at {
            at = behind
            return Some(value.to_usize())
        }
        let (value, end) = __scan_u64(p, __skip_plus(p, at, n), n)?
        at = end
        Some(value.to_usize())
    }
}

/// For `s[i..i + 32]`: a bit for each `"`, and one for each `\`, byte below 32 and byte above 127.
fn __quote_masks(s: Slice[u8], i: usize) -> (u64, u64) requires i + 32usize <= s.len() {
    let v = Simd[u8, 32].load(s, i)
    // Apart: the position of the quote is what the caller waits for.
    let quotes = (v == Simd[u8, 32].splat(34u8)).to_bitmask()
    let others = (v == Simd[u8, 32].splat(92u8)) | (v - Simd[u8, 32].splat(32u8) > Simd[u8, 32].splat(95u8))
    (quotes, others.to_bitmask())
}

/// `Str.find_quote` for text that does not end in the first 32 bytes. Not inline, so that code that
/// reads short strings stays small.
@noinline
fn __find_quote_far(s: Slice[u8], at: usize) -> (usize, bool) {
    let n = s.len()
    var i = at
    var seen = 0u64
    while i + 32usize <= n {
        let (quotes, others) = __quote_masks(s, i)
        if quotes != 0u64 {
            return (i + quotes.trailing_zeros().to_usize(), (seen | (others & (quotes - 1u64) & !quotes)) == 0u64)
        }
        seen = seen | others
        i += 32usize
    }
    while i < n && s[i] != 34u8 {
        if s[i] == 92u8 || s[i] < 32u8 || s[i] > 127u8 {
            seen = 1u64
        }
        i += 1usize
    }
    (if i < n { i } else { n }, seen == 0u64)
}

impl Str {
    pub fn try_from_utf8(s: Slice[u8]) -> Result[Str, Utf8Error] {
        let p = __slice_ptr[u8](s)
        let n = s.len()
        if !__is_utf8_valid(p, n) {
            return Err(Utf8Error.InvalidUtf8)
        }
        Ok(__str_from_parts(p, n))
    }

    /// For code that looks at 32 bytes at a time anyway: bit `k` is set if `s[at + k]` cannot come
    /// next in UTF-8. A character that is cut off sets the bit of the byte behind it, so look one
    /// byte further than the text. `at` is where a character starts, or the next block.
    pub fn utf8_errors(s: Slice[u8], at: usize) -> u64 requires at >= 3 && at + 32 <= s.len() {
        __utf8_errors_32(s, at)
    }

    /// The index of the first byte from `at` on that is no space, tab or line end, or `s.len()`.
    pub fn skip_ascii_ws(s: Slice[u8], at: usize) -> usize {
        let end = __skip_ascii_ws(__slice_raw_ptr[u8](s), at, s.len())
        if end < s.len() { end } else { s.len() }
    }

    /// The index of the first `"` from `at` on, or `s.len()`. And whether the bytes before it are plain:
    /// ASCII without `\` and without bytes below 32.
    pub fn find_quote(s: Slice[u8], at: usize) -> (usize, bool) {
        // `at + 32` could wrap for an `at` that is no index.
        if at >= s.len() {
            return (s.len(), true)
        }
        if at + 32usize <= s.len() {
            let (quotes, others) = __quote_masks(s, at)
            if quotes != 0u64 {
                return (at + quotes.trailing_zeros().to_usize(), (others & (quotes - 1u64) & !quotes) == 0u64)
            }
        }
        __find_quote_far(s, at)
    }

    /// `s` as text without a check. It must be valid UTF-8.
    pub unsafe fn from_utf8_unchecked(s: Slice[u8]) -> Str {
        __str_from_parts(__slice_ptr[u8](s), s.len())
    }

    pub fn byte_len(self) -> usize {
        __str_len(self)
    }

    pub fn is_empty(self) -> bool {
        __str_len(self) == 0usize
    }

    pub fn as_bytes(self) -> Slice[u8] {
        __slice_from_parts[u8](__str_ptr(self), __str_len(self))
    }

    pub fn as_ptr(self) -> *u8 {
        Ptr[u8].from_addr(__str_ptr(self))
    }

    pub fn to_string(self) -> String {
        String.from_str(self)
    }

    pub fn try_parse_i64(self) -> Option[i64] {
        i64.try_parse(self.as_bytes())
    }

    pub fn try_parse_u64(self) -> Option[u64] {
        u64.try_parse(self.as_bytes())
    }

    pub fn try_parse_usize(self) -> Option[usize] {
        usize.try_parse(self.as_bytes())
    }

    pub fn count_chars(self) -> usize {
        let ptr = __str_ptr(self)
        let len = __str_len(self)
        var count: usize = 0usize
        var i: usize = 0usize
        while i < len {
            let b = __mem_read[u8](ptr, i)
            if __bit_and_u8(b, 0xC0u8) != 0x80u8 {
                count += 1usize
            }
            i += 1usize
        }
        count
    }

    pub fn trim_start(self) -> Str {
        let ptr = __str_ptr(self)
        let len = __str_len(self)
        var start: usize = 0usize
        while start < len && __is_ascii_ws(__mem_read[u8](ptr, start)) {
            start += 1usize
        }
        __str_from_parts(ptr + start, len - start)
    }

    pub fn trim_end(self) -> Str {
        let ptr = __str_ptr(self)
        var end = __str_len(self)
        while end > 0usize && __is_ascii_ws(__mem_read[u8](ptr, end - 1usize)) {
            end -= 1usize
        }
        __str_from_parts(ptr, end)
    }

    pub fn trim(self) -> Str {
        self.trim_start().trim_end()
    }

    pub fn starts_with(self, prefix: Str) -> bool {
        let plen = __str_len(prefix)
        if plen > __str_len(self) {
            return false
        }
        __bytes_equal(__str_raw_ptr(self), __str_raw_ptr(prefix), plen)
    }

    pub fn ends_with(self, suffix: Str) -> bool {
        let slen = __str_len(self)
        let xlen = __str_len(suffix)
        if xlen > slen {
            return false
        }
        __bytes_equal(__ptr_offset[u8](__str_raw_ptr(self), slen - xlen), __str_raw_ptr(suffix), xlen)
    }

    pub fn find(self, needle: Str) -> Option[usize] {
        let slen = __str_len(self)
        let nlen = __str_len(needle)
        if nlen == 0usize {
            return __some_within(0usize, needle.byte_len(), self.byte_len())
        }
        let at = __bytes_search(__str_raw_ptr(self), 0usize, slen, __str_raw_ptr(needle), nlen)
        if at < slen { __some_within(at, needle.byte_len(), self.byte_len()) } else { None }
    }

    pub fn contains(self, needle: Str) -> bool {
        self.find(needle).is_some()
    }
}

impl Eq for Str {
    fn eq(self, rhs: Str) -> bool {
        let len = __str_len(self)
        if len != __str_len(rhs) {
            return false
        }
        __bytes_equal(__str_raw_ptr(self), __str_raw_ptr(rhs), len)
    }
}

impl Ord for Str {
    fn lt(self, rhs: Str) -> bool {
        __bytes_less(__str_raw_ptr(self), __str_len(self), __str_raw_ptr(rhs), __str_len(rhs))
    }
}

impl Hash for Str {
    fn hash(self) -> u64 {
        __hash_bytes(__str_ptr(self), __str_len(self))
    }
}

@lang(String, owns_memory) pub type String {
    buf: List[u8],
}

/// Apart, so that `String.push` is small enough to be inlined.
@noinline
fn __push_wide(inout s: String, cp: u32) {
    s.buf.reserve(4usize)
    if cp < 0x800u32 {
        let b0 = __bit_or_u8(0xC0u8, __bit_shr_u64(cp.to_u64(), 6u64).wrapping_to_u8())
        let b1 = __bit_or_u8(0x80u8, __bit_and_u8(cp.wrapping_to_u8(), 0x3Fu8))
        s.buf.push(b0)
        s.buf.push(b1)
    } else if cp < 0x10000u32 {
        let u = cp.to_u64()
        let b0 = __bit_or_u8(0xE0u8, __bit_shr_u64(u, 12u64).wrapping_to_u8())
        let b1 = __bit_or_u8(0x80u8, __bit_and_u8(__bit_shr_u64(u, 6u64).wrapping_to_u8(), 0x3Fu8))
        let b2 = __bit_or_u8(0x80u8, __bit_and_u8(u.wrapping_to_u8(), 0x3Fu8))
        s.buf.push(b0)
        s.buf.push(b1)
        s.buf.push(b2)
    } else {
        let u = cp.to_u64()
        let b0 = __bit_or_u8(0xF0u8, __bit_shr_u64(u, 18u64).wrapping_to_u8())
        let b1 = __bit_or_u8(0x80u8, __bit_and_u8(__bit_shr_u64(u, 12u64).wrapping_to_u8(), 0x3Fu8))
        let b2 = __bit_or_u8(0x80u8, __bit_and_u8(__bit_shr_u64(u, 6u64).wrapping_to_u8(), 0x3Fu8))
        let b3 = __bit_or_u8(0x80u8, __bit_and_u8(u.wrapping_to_u8(), 0x3Fu8))
        s.buf.push(b0)
        s.buf.push(b1)
        s.buf.push(b2)
        s.buf.push(b3)
    }
}

impl String {
    pub fn new() -> String {
        String(buf: List[u8].new())
    }

    pub fn with_capacity(cap: usize) -> String {
        String(buf: List[u8].with_capacity(cap))
    }

    pub fn from_str(s: Str) -> String {
        let n = __str_len(s)
        var out = List[u8].with_capacity(n)
        if n > 0usize {
            __ptr_copy_nonoverlapping[u8](__str_raw_ptr(s), out.ptr, n)
            out.len = n
        }
        String(buf: out)
    }

    pub fn try_from_utf8(move bytes: Bytes) -> Result[String, Utf8Error] {
        let sl = bytes.as_slice()
        let ok = __is_utf8_valid(__slice_ptr[u8](sl), sl.len())
        if !ok {
            return Err(Utf8Error.InvalidUtf8)
        }
        let data = List[u8](ptr: bytes.data.ptr, len: bytes.data.len, cap: bytes.data.cap)
        __mem_forget[Bytes](move bytes)
        Ok(String(buf: move data))
    }

    pub fn byte_len(self) -> usize {
        self.buf.len()
    }

    pub fn as_ptr(self) -> *u8 {
        self.buf.as_ptr()
    }

    pub fn capacity(self) -> usize {
        self.buf.capacity()
    }

    pub fn is_empty(self) -> bool {
        self.buf.is_empty()
    }

    pub fn try_parse_i64(self) -> Option[i64] {
        self.as_str().try_parse_i64()
    }

    pub fn try_parse_u64(self) -> Option[u64] {
        self.as_str().try_parse_u64()
    }

    pub fn try_parse_usize(self) -> Option[usize] {
        self.as_str().try_parse_usize()
    }

    pub fn as_str(self) -> Str {
        __str_from_raw(self.buf.ptr, self.buf.len)
    }

    pub fn as_bytes(self) -> Slice[u8] {
        self.buf.as_slice()
    }

    pub fn into_bytes(move self) -> Bytes {
        let data = List[u8](ptr: self.buf.ptr, len: self.buf.len, cap: self.buf.cap)
        __mem_forget[String](move self)
        Bytes(data: move data)
    }

    pub fn to_string(self) -> String {
        self.clone()
    }

    pub fn count_chars(self) -> usize {
        self.as_str().count_chars()
    }

    pub fn push(inout self, c: char) {
        let cp = c.to_u32()
        if cp < 0x80u32 {
            self.buf.push(cp.wrapping_to_u8())
        } else {
            __push_wide(&self, cp)
        }
    }

    pub fn push_str(inout self, s: Str) {
        let n = __str_len(s)
        if n == 0usize {
            return
        }
        self.buf.reserve(n)
        __ptr_copy_nonoverlapping[u8](__str_raw_ptr(s), __ptr_offset[u8](self.buf.ptr, self.buf.len), n)
        self.buf.len += n
    }

    pub fn clear(inout self) {
        self.buf.clear()
    }

    pub fn truncate(inout self, new_len: usize) {
        if new_len >= self.buf.len {
            return
        }
        let b = __ptr_read[u8](self.buf.ptr, new_len)
        if __bit_and_u8(b, 0xC0u8) == 0x80u8 {
            __abort("the new length is inside a character")
        }
        self.buf.truncate(new_len)
    }

    pub fn trim(self) -> Str {
        self.as_str().trim()
    }

    pub fn trim_start(self) -> Str {
        self.as_str().trim_start()
    }

    pub fn trim_end(self) -> Str {
        self.as_str().trim_end()
    }

    pub fn starts_with(self, prefix: Str) -> bool {
        self.as_str().starts_with(prefix)
    }

    pub fn ends_with(self, suffix: Str) -> bool {
        self.as_str().ends_with(suffix)
    }

    pub fn contains(self, needle: Str) -> bool {
        self.as_str().contains(needle)
    }

    pub fn find(self, needle: Str) -> Option[usize] {
        match self.as_str().find(needle) {
            Some(i) => __some_within(i, needle.byte_len(), self.byte_len()),
            None => None,
        }
    }

    pub fn uppercase(inout self) {
        var i: usize = 0usize
        while i < self.buf.len {
            let b = __ptr_read[u8](self.buf.ptr, i)
            if b >= 97u8 && b <= 122u8 {
                __ptr_write[u8](self.buf.ptr, i, b - 32u8)
            }
            i += 1usize
        }
    }

    pub fn lowercase(inout self) {
        var i: usize = 0usize
        while i < self.buf.len {
            let b = __ptr_read[u8](self.buf.ptr, i)
            if b >= 65u8 && b <= 90u8 {
                __ptr_write[u8](self.buf.ptr, i, b + 32u8)
            }
            i += 1usize
        }
    }

    pub fn uppercased(self) -> String {
        var out = self.clone()
        out.uppercase()
        out
    }

    pub fn lowercased(self) -> String {
        var out = self.clone()
        out.lowercase()
        out
    }

    pub fn repeated(self, n: usize) -> String {
        var out = String.with_capacity(self.buf.len * n)
        let s = self.as_str()
        var i: usize = 0usize
        while i < n {
            out.push_str(s)
            i += 1usize
        }
        out
    }
}

impl Clone for String {
    fn clone(self) -> String {
        String(buf: self.buf.clone())
    }
}

impl Eq for String {
    fn eq(self, rhs: String) -> bool {
        self.as_str() == rhs.as_str()
    }
}

impl Ord for String {
    fn lt(self, rhs: String) -> bool {
        self.as_str() < rhs.as_str()
    }
}

impl Hash for String {
    fn hash(self) -> u64 {
        self.as_str().hash()
    }
}
