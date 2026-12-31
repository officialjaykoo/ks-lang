// Text without a loop over single bytes: compare, search, and numbers to and from decimal digits.

fn __bytes_word(p: *u8, at: usize) -> u64 { __ptr_read_unaligned[u64](p, at) }

/// If the `n` bytes at `a` and at `b` are the same. Up to 16 bytes, two reads that overlap have them
/// all, and none is outside of them. With a known `n`, only the reads for that length are left.
fn __bytes_equal(a: *u8, b: *u8, n: usize) -> bool {
    if n > 16usize {
        return __bytes_equal_far(a, b, n)
    }
    if n >= 8usize {
        let last = n - 8usize
        return ((__bytes_word(a, 0usize) ^ __bytes_word(b, 0usize)) | (__bytes_word(a, last) ^ __bytes_word(b, last))) == 0u64
    }
    if n >= 4usize {
        let last = n - 4usize
        let start = __ptr_read_unaligned[u32](a, 0usize) ^ __ptr_read_unaligned[u32](b, 0usize)
        return (start | (__ptr_read_unaligned[u32](a, last) ^ __ptr_read_unaligned[u32](b, last))) == 0u32
    }
    if n >= 2usize {
        let last = n - 2usize
        let start = __ptr_read_unaligned[u16](a, 0usize) ^ __ptr_read_unaligned[u16](b, 0usize)
        return (start | (__ptr_read_unaligned[u16](a, last) ^ __ptr_read_unaligned[u16](b, last))) == 0u16
    }
    n == 0usize || __ptr_read[u8](a, 0usize) == __ptr_read[u8](b, 0usize)
}

/// `__bytes_equal` for more than 16 bytes. Not inlined, so that the code for short ones is.
@noinline
fn __bytes_equal_far(a: *u8, b: *u8, n: usize) -> bool {
    unsafe {
        if n < 32usize {
            let last = n - 16usize
            let same = (__bytes_load[16](a, 0usize) == __bytes_load[16](b, 0usize)) & (__bytes_load[16](a, last) == __bytes_load[16](b, last))
            return same.all()
        }
        // The last block overlaps the one before.
        let last = n - 32usize
        var i: usize = 0usize
        while i < last {
            if (__bytes_load[32](a, i) != __bytes_load[32](b, i)).any() {
                return false
            }
            i += 32usize
        }
        (__bytes_load[32](a, last) == __bytes_load[32](b, last)).all()
    }
}

/// If `a`, of `n` bytes, comes before `b`, of `m`.
fn __bytes_less(a: *u8, n: usize, b: *u8, m: usize) -> bool {
    let both = if n < m { n } else { m }
    if both > 0usize {
        // Decides most comparisons, and the processor guesses it better than which of the loops runs.
        let (x, y) = (__ptr_read[u8](a, 0usize), __ptr_read[u8](b, 0usize))
        if x != y {
            return x < y
        }
    }
    var i: usize = 0usize
    while i + 8usize <= both {
        let (x, y) = (__bytes_word(a, i), __bytes_word(b, i))
        if x != y {
            // The first byte that differs is the lowest one.
            let at = __ctz_u64(x ^ y) & 56u64
            return ((x >> at) & 255u64) < ((y >> at) & 255u64)
        }
        i += 8usize
    }
    while i < both {
        let (x, y) = (__ptr_read[u8](a, i), __ptr_read[u8](b, i))
        if x != y {
            return x < y
        }
        i += 1usize
    }
    n < m
}

/// A bit for each of the 32 places from `at` on where the first and the last byte of the wanted text
/// fit, which are few.
unsafe fn __search_mask(p: *u8, at: usize, first: Simd[u8, 32], last: Simd[u8, 32], to_last: usize) -> u64 {
    ((__bytes_load[32](p, at) == first) & (__bytes_load[32](p, at + to_last) == last)).to_bitmask()
}

/// `__bytes_search` for at least 32 places from `from` to `places` where the text could start.
fn __bytes_search_far(p: *u8, from: usize, places: usize, wanted: *u8, m: usize) -> usize {
    let to_last = m - 1usize
    var i = from
    unsafe {
        let first = Simd[u8, 32].splat(__ptr_read[u8](wanted, 0usize))
        let last = Simd[u8, 32].splat(__ptr_read[u8](wanted, to_last))
        while i < places {
            // The last block overlaps the one before, whose places it finds unfit again.
            let at = if i + 32usize <= places { i } else { places - 32usize }
            var mask = __search_mask(p, at, first, last, to_last)
            while mask != 0u64 {
                let place = at + mask.trailing_zeros().to_usize()
                if __bytes_equal(__ptr_offset[u8](p, place + 1usize), __ptr_offset[u8](wanted, 1usize), m - 2usize) {
                    return place
                }
                mask = mask & (mask - 1u64)
            }
            i += 32usize
        }
    }
    places + to_last
}

/// Where the `m` bytes at `wanted` first are in the bytes at `p` from `from` on, or `n`. `m` is not 0.
fn __bytes_search(p: *u8, from: usize, n: usize, wanted: *u8, m: usize) -> usize {
    if m == 1usize {
        return __bytes_find(p, from, n, __ptr_read[u8](wanted, 0usize))
    }
    if m > n - from {
        return n
    }
    let to_last = m - 1usize
    let places = n - to_last
    if places - from >= 32usize {
        return __bytes_search_far(p, from, places, wanted, m)
    }
    let (first, last) = (__ptr_read[u8](wanted, 0usize), __ptr_read[u8](wanted, to_last))
    var i = from
    while i < places {
        if __ptr_read[u8](p, i) == first && __ptr_read[u8](p, i + to_last) == last && __bytes_equal(__ptr_offset[u8](p, i + 1usize), __ptr_offset[u8](wanted, 1usize), m - 2usize) {
            return i
        }
        i += 1usize
    }
    n
}

/// Where the `m` bytes at `wanted` last are in the `n` bytes at `p`, or `n`. `m` is not 0.
fn __bytes_search_last(p: *u8, n: usize, wanted: *u8, m: usize) -> usize {
    if m > n {
        return n
    }
    let to_last = m - 1usize
    let (first, last) = (__ptr_read[u8](wanted, 0usize), __ptr_read[u8](wanted, to_last))
    var i = n - to_last
    while i > 0usize {
        i -= 1usize
        // The first and the last byte say no at most places.
        if __ptr_read[u8](p, i + to_last) == last && __ptr_read[u8](p, i) == first && (m <= 2usize || __bytes_equal(__ptr_offset[u8](p, i + 1usize), __ptr_offset[u8](wanted, 1usize), m - 2usize)) {
            return i
        }
    }
    n
}

impl Str {
    /// The parts before `at` and from `at + skipped` on.
    fn __around(self, at: usize, skipped: usize) -> (Str, Str) {
        let (p, after) = (__str_raw_ptr(self), at + skipped)
        (__str_from_raw(p, at), __str_from_raw(__ptr_offset[u8](p, after), __str_len(self) - after))
    }

    /// The text after `prefix`, or `None` if it does not start with it.
    pub fn strip_prefix(self, prefix: Str) -> Option[Str] {
        if self.starts_with(prefix) { Some(self.__around(0usize, __str_len(prefix)).1) } else { None }
    }

    /// The text before `suffix`, or `None` if it does not end with it.
    pub fn strip_suffix(self, suffix: Str) -> Option[Str] {
        if self.ends_with(suffix) { Some(self.__around(__str_len(self) - __str_len(suffix), 0usize).0) } else { None }
    }

    /// The text before and after the first `sep`. An empty `sep` is at the start.
    pub fn split_once(self, sep: Str) -> Option[(Str, Str)] {
        match self.find(sep) {
            Some(at) => Some(self.__around(at, __str_len(sep))),
            None => None,
        }
    }

    /// The text before and after the last `sep`. An empty `sep` is at the end.
    pub fn rsplit_once(self, sep: Str) -> Option[(Str, Str)] {
        let (n, m) = (__str_len(self), __str_len(sep))
        if m == 0usize {
            return Some(self.__around(n, 0usize))
        }
        let at = __bytes_search_last(__str_raw_ptr(self), n, __str_raw_ptr(sep), m)
        if at < n { Some(self.__around(at, m)) } else { None }
    }

    /// A copy with `to` in place of each `from`, looked for from the start and not in what was put
    /// there. The same text if `from` is empty.
    pub fn replaced(self, from: Str, to: Str) -> String {
        let (p, n) = (__str_raw_ptr(self), __str_len(self))
        let m = __str_len(from)
        var out = String.with_capacity(n)
        var at: usize = 0usize
        while m > 0usize {
            let place = __bytes_search(p, at, n, __str_raw_ptr(from), m)
            if place >= n {
                break
            }
            out.push_str(__str_from_raw(__ptr_offset[u8](p, at), place - at))
            out.push_str(to)
            at = place + m
        }
        out.push_str(__str_from_raw(__ptr_offset[u8](p, at), n - at))
        out
    }
}

impl String {
    pub fn strip_prefix(self, prefix: Str) -> Option[Str] {
        self.as_str().strip_prefix(prefix)
    }

    pub fn strip_suffix(self, suffix: Str) -> Option[Str] {
        self.as_str().strip_suffix(suffix)
    }

    pub fn split_once(self, sep: Str) -> Option[(Str, Str)] {
        self.as_str().split_once(sep)
    }

    pub fn rsplit_once(self, sep: Str) -> Option[(Str, Str)] {
        self.as_str().rsplit_once(sep)
    }

    pub fn replaced(self, from: Str, to: Str) -> String {
        self.as_str().replaced(from, to)
    }
}

trait __Text {
    fn text(self) -> Str
}
impl __Text for Str {
    fn text(self) -> Str { self }
}
impl __Text for String {
    fn text(self) -> Str { self.as_str() }
}

impl[T: __Text] List[T] {
    /// One text of all, with `sep` between them.
    pub fn joined(self, sep: Str) -> String {
        if self.len == 0usize {
            return String.new()
        }
        var n = __str_len(sep) * (self.len - 1usize)
        var i: usize = 0usize
        while i < self.len {
            n += __str_len(__place_at[T](self.ptr, i).text())
            i += 1usize
        }
        var out = String.with_capacity(n)
        i = 0usize
        while i < self.len {
            if i > 0usize {
                out.push_str(sep)
            }
            out.push_str(__place_at[T](self.ptr, i).text())
            i += 1usize
        }
        out
    }
}

// --- Numbers to text ---

/// 10 to the power of `n`, which is at most 19.
fn __pow10_u64(n: usize) -> u64 {
    let powers: Array[u64, 32] = [
        1u64, 10u64, 100u64, 1000u64, 10000u64, 100000u64, 1000000u64, 10000000u64, 100000000u64, 1000000000u64,
        10000000000u64, 100000000000u64, 1000000000000u64, 10000000000000u64, 100000000000000u64,
        1000000000000000u64, 10000000000000000u64, 100000000000000000u64, 1000000000000000000u64,
        10000000000000000000u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64,
    ]
    powers[n & 31usize]
}

/// How many decimal digits `v` has.
fn __decimal_len(v: u64) -> usize {
    // 1233 / 4096 is a little more than log10(2).
    let least = ((64u64 - __clz_u64(v | 1u64)) * 1233u64 >> 12u64).to_usize()
    if least > 0usize && v < __pow10_u64(least) { least } else { least + 1usize }
}

/// Writes the two digits of `v`, which is below 100.
fn __write_pair(p: *u8, at: usize, v: u64) {
    let pairs = "00010203040506070809101112131415161718192021222324252627282930313233343536373839404142434445464748495051525354555657585960616263646566676869707172737475767778798081828384858687888990919293949596979899"
    __ptr_copy_nonoverlapping[u8](__ptr_offset[u8](__str_raw_ptr(pairs), v.to_usize() * 2usize), __ptr_offset[u8](p, at), 2usize)
}

/// Writes the lowest `len` digits of `val` to `p[at..at + len]`, with zeros in front.
fn __write_digits(p: *u8, at: usize, len: usize, val: u64) {
    var v = val
    var i = len
    while i >= 4usize {
        let four = v % 10000u64
        v = v / 10000u64
        i -= 4usize
        __write_pair(p, at + i, four / 100u64)
        __write_pair(p, at + i + 2usize, four % 100u64)
    }
    if i >= 2usize {
        i -= 2usize
        __write_pair(p, at + i, v % 100u64)
        v = v / 100u64
    }
    if i > 0usize {
        __ptr_write[u8](p, at, 48u8 + (v % 10u64).wrapping_to_u8())
    }
}

/// The 8 digits of `v`, which is below 100000000, as text in a word: the first digit is the lowest byte. The pairs of 4, 2 and 1 digits are
/// split at the same time.
fn __digits_word(v: u64) -> u64 {
    let fours = v / 10000u64 | (v % 10000u64) << 32u64
    let high = (fours * 10486u64 >> 20u64) & 0x7f0000007fu64
    let pairs = high | (fours - high * 100u64) << 16u64
    let tens = (pairs * 103u64 >> 10u64) & 0x000f000f000f000fu64
    tens | (pairs - tens * 10u64) << 8u64
}

fn __put_word(p: *u8, at: usize, word: u64) {
    let from = word
    __ptr_copy_nonoverlapping[u8](unsafe { ptr_of(&from).cast[u8]() }, __ptr_offset[u8](p, at), 8usize)
}

/// Up to 8 digits in few instructions and without a branch that depends on the number: a program often waits for the memory that the
/// numbers come from, and the processor goes on with the next ones meanwhile only as far as its window reaches.
fn __fmt_decimal(v: u64, is_negative: bool, inout buf: String) {
    if v >= 100000000u64 || buf.buf.cap - buf.buf.len < 25usize {
        __fmt_long(v, is_negative, &buf)
        return
    }
    let p = buf.buf.ptr
    __ptr_write[u8](p, buf.buf.len, 45u8)
    let at = buf.buf.len + is_negative.to_u8().to_usize()
    let digits = __digits_word(v)
    // The last digit counts also if it is 0.
    let zeros = __ctz_u64(digits | 1u64 << 56u64) & 56u64
    __put_word(p, at, (digits | 0x3030303030303030u64) >> zeros)
    buf.buf.len = at + 8usize - (zeros >> 3u64).to_usize()
}

/// The same for all numbers, and where there is little room.
@noinline
fn __fmt_long(v: u64, is_negative: bool, inout buf: String) {
    // Words of 8 digits, without a branch for the number of digits. There has to be room for all of a word.
    if v >= 100000000u64 && buf.buf.cap - buf.buf.len >= 25usize {
        let p = buf.buf.ptr
        __ptr_write[u8](p, buf.buf.len, 45u8)
        var at = buf.buf.len + is_negative.to_u8().to_usize()
        let is_longest = v >= 10000000000000000u64
        let high = v / 100000000u64
        let first = __digits_word(if is_longest { v / 10000000000000000u64 } else { high })
        let zeros = __ctz_u64(first) & 56u64
        __put_word(p, at, (first | 0x3030303030303030u64) >> zeros)
        at += 8usize - (zeros >> 3u64).to_usize()
        if is_longest {
            __put_word(p, at, __digits_word(high % 100000000u64) | 0x3030303030303030u64)
            at += 8usize
        }
        __put_word(p, at, __digits_word(v % 100000000u64) | 0x3030303030303030u64)
        buf.buf.len = at + 8usize
        return
    }
    let len = __decimal_len(v)
    let sign = is_negative.to_u8().to_usize()
    buf.buf.reserve(sign + len)
    let at = buf.buf.len
    if is_negative {
        __ptr_write[u8](buf.buf.ptr, at, 45u8)
    }
    __write_digits(buf.buf.ptr, at + sign, len, v)
    buf.buf.len = at + sign + len
}

fn __fmt_u128(v: u128, is_negative: bool, inout buf: String) {
    let limit = 10000000000000000000u128
    if v < limit {
        __fmt_decimal(v.wrapping_to_u64(), is_negative, &buf)
        return
    }
    // At most 20 digits are left, so this ends after one more round.
    __fmt_u128(v / limit, is_negative, &buf)
    buf.buf.reserve(19usize)
    __write_digits(buf.buf.ptr, buf.buf.len, 19usize, (v % limit).wrapping_to_u64())
    buf.buf.len += 19usize
}

fn __f64_bits(x: f64) -> u64 {
    let v = x
    unsafe { ptr_of(&v).cast[u64]().read() }
}

fn __f64_from_bits(bits: u64) -> f64 {
    let v = bits
    unsafe { ptr_of(&v).cast[f64]().read() }
}

/// 2 to the power of `n`, for a normal number.
fn __f64_pow2(n: i64) -> f64 { __f64_from_bits((n + 1023).wrapping_to_u64() << 52u64) }

/// `m * 2^up`.
fn __fmt_large(m: u64, up: usize, inout buf: String) {
    // The number in words of 32 bits, the lowest first.
    var words = List[u32].filled(up / 32usize, 0u32)
    let wide = m.to_u128() << (up % 32usize).to_u128()
    words.push(wide.wrapping_to_u32())
    words.push((wide >> 32u128).wrapping_to_u32())
    words.push((wide >> 64u128).wrapping_to_u32())
    // 9 digits each, the lowest first.
    var parts = List[u64].new()
    while !words.is_empty() {
        var left = 0u64
        for i in 0usize..words.len() {
            let k = words.len() - 1usize - i
            let v = left << 32u64 | words[k].to_u64()
            words[k] = (v / 1000000000u64).wrapping_to_u32()
            left = v % 1000000000u64
        }
        parts.push(left)
        while words.len > 0usize && __ptr_read[u32](words.ptr, words.len - 1usize) == 0u32 {
            words.len -= 1usize
        }
    }
    buf.buf.reserve(parts.len() * 9usize)
    __fmt_decimal(parts.pop().unwrap(), false, &buf)
    for i in 0usize..parts.len() {
        __write_digits(buf.buf.ptr, buf.buf.len, 9usize, parts[parts.len() - 1usize - i])
        buf.buf.len += 9usize
    }
}

/// The point and `prec` digits of `m / 2^down`, which is below 1 and behind the text of `buf` from
/// `start` on. Rounds that up if need be.
fn __fmt_fraction(m: u64, down: usize, prec: usize, start: usize, inout buf: String) {
    // The fraction in words of 32 bits, the lowest first. What is carried out of it is a digit.
    let count = (down + 31usize) / 32usize
    var words = List[u32].filled(count + 3usize, 0u32)
    let wide = m.to_u128() << (count * 32usize - down).to_u128()
    __ptr_write[u32](words.ptr, 0usize, wide.wrapping_to_u32())
    __ptr_write[u32](words.ptr, 1usize, (wide >> 32u128).wrapping_to_u32())
    __ptr_write[u32](words.ptr, 2usize, (wide >> 64u128).wrapping_to_u32())
    words.len = count
    buf.buf.reserve(prec + 1usize)
    if prec > 0usize {
        buf.push('.')
    }
    var to_do = prec
    while to_do > 0usize {
        let digits = if to_do < 9usize { to_do } else { 9usize }
        let scale = __pow10_u64(digits)
        var carry = 0u64
        for i in 0usize..words.len() {
            let v = words[i].to_u64() * scale + carry
            words[i] = v.wrapping_to_u32()
            carry = v >> 32u64
        }
        __write_digits(buf.buf.ptr, buf.buf.len, digits, carry)
        buf.buf.len += digits
        to_do -= digits
    }
    let top = words.pop().unwrap_or(0u32)
    var is_more = top > 0x80000000u32
    for w in words {
        is_more = is_more || w != 0u32
    }
    var i = buf.buf.len
    if top < 0x80000000u32 || (!is_more && __ptr_read[u8](buf.buf.ptr, i - 1usize) & 1u8 == 0u8) {
        return
    }
    while i > start {
        i -= 1usize
        let c = __ptr_read[u8](buf.buf.ptr, i)
        if c >= 48u8 && c < 57u8 {
            __ptr_write[u8](buf.buf.ptr, i, c + 1u8)
            return
        }
        if c == 57u8 {
            __ptr_write[u8](buf.buf.ptr, i, 48u8)
        }
    }
    buf.buf.insert(checked start, 49u8)
}

/// `x` with `prec` digits after the point, rounded from the exact value, half to even. `false` if it
/// is not finite.
fn __fmt_fixed(x: f64, prec: usize, inout buf: String) -> bool {
    let bits = __f64_bits(x)
    let exponent = (bits >> 52u64) & 2047u64
    if exponent == 2047u64 {
        return false
    }
    let low = bits & 0xFFFFFFFFFFFFFu64
    // The value is `m / 2^down`, or `m * 2^-down`.
    let m = if exponent == 0u64 { low } else { low | 0x10000000000000u64 }
    let down = 1075 - (if exponent == 0u64 { 1 } else { exponent.wrapping_to_i64() })
    let is_negative = bits >> 63u64 == 1u64
    if exponent > 1086u64 || prec > 17usize {
        if is_negative {
            buf.push('-')
        }
        let start = buf.buf.len
        if down <= 0 {
            __fmt_large(m, (0 - down).wrapping_to_usize(), &buf)
            __fmt_fraction(0u64, 32usize, prec, start, &buf)
        } else {
            let shift = down.wrapping_to_usize()
            __fmt_decimal(if shift < 64usize { m >> shift.to_u64() } else { 0u64 }, false, &buf)
            __fmt_fraction(if shift < 64usize { m & ((1u64 << shift.to_u64()) - 1u64) } else { m }, shift, prec, start, &buf)
        }
        return true
    }
    var whole = 0u64
    var part = 0u64
    if down <= 0 {
        whole = m << (0 - down).wrapping_to_u64()
    } else if down < 120 {
        let shift = down.wrapping_to_u64()
        whole = if shift < 64u64 { m >> shift } else { 0u64 }
        let rest = if shift < 64u64 { m & ((1u64 << shift) - 1u64) } else { m }
        let scale = __pow10_u64(prec)
        // Below 2^53 * 2^57: exact.
        let wide = rest.to_u128() * scale.to_u128()
        let by = down.wrapping_to_u128()
        part = (wide >> by).wrapping_to_u64()
        let left = wide & ((1u128 << by) - 1u128)
        let half = 1u128 << (by - 1u128)
        let is_odd = (if prec == 0usize { whole } else { part }) & 1u64 == 1u64
        if left > half || (left == half && is_odd) {
            part += 1u64
        }
        if part == scale {
            whole += 1u64
            part = 0u64
        }
    }
    // Behind 120 places it is less than half of the last digit.
    __fmt_decimal(whole, is_negative, &buf)
    if prec > 0usize {
        buf.buf.reserve(prec + 1usize)
        __ptr_write[u8](buf.buf.ptr, buf.buf.len, 46u8)
        __write_digits(buf.buf.ptr, buf.buf.len + 1usize, prec, part)
        buf.buf.len += prec + 1usize
    }
    true
}

/// Upper 128 bits of `10^k` (rounded down, bit 127 set) for `k` in `-342..=324`.
fn __pow10_128_raw(k: i64) -> (u64, u64) {
    let high: Array[u64, 667] = [
        0xEEF453D6923BD65Au64, 0x9558B4661B6565F8u64, 0xBAAEE17FA23EBF76u64, 0xE95A99DF8ACE6F53u64,
        0x91D8A02BB6C10594u64, 0xB64EC836A47146F9u64, 0xE3E27A444D8D98B7u64, 0x8E6D8C6AB0787F72u64,
        0xB208EF855C969F4Fu64, 0xDE8B2B66B3BC4723u64, 0x8B16FB203055AC76u64, 0xADDCB9E83C6B1793u64,
        0xD953E8624B85DD78u64, 0x87D4713D6F33AA6Bu64, 0xA9C98D8CCB009506u64, 0xD43BF0EFFDC0BA48u64,
        0x84A57695FE98746Du64, 0xA5CED43B7E3E9188u64, 0xCF42894A5DCE35EAu64, 0x818995CE7AA0E1B2u64,
        0xA1EBFB4219491A1Fu64, 0xCA66FA129F9B60A6u64, 0xFD00B897478238D0u64, 0x9E20735E8CB16382u64,
        0xC5A890362FDDBC62u64, 0xF712B443BBD52B7Bu64, 0x9A6BB0AA55653B2Du64, 0xC1069CD4EABE89F8u64,
        0xF148440A256E2C76u64, 0x96CD2A865764DBCAu64, 0xBC807527ED3E12BCu64, 0xEBA09271E88D976Bu64,
        0x93445B8731587EA3u64, 0xB8157268FDAE9E4Cu64, 0xE61ACF033D1A45DFu64, 0x8FD0C16206306BABu64,
        0xB3C4F1BA87BC8696u64, 0xE0B62E2929ABA83Cu64, 0x8C71DCD9BA0B4925u64, 0xAF8E5410288E1B6Fu64,
        0xDB71E91432B1A24Au64, 0x892731AC9FAF056Eu64, 0xAB70FE17C79AC6CAu64, 0xD64D3D9DB981787Du64,
        0x85F0468293F0EB4Eu64, 0xA76C582338ED2621u64, 0xD1476E2C07286FAAu64, 0x82CCA4DB847945CAu64,
        0xA37FCE126597973Cu64, 0xCC5FC196FEFD7D0Cu64, 0xFF77B1FCBEBCDC4Fu64, 0x9FAACF3DF73609B1u64,
        0xC795830D75038C1Du64, 0xF97AE3D0D2446F25u64, 0x9BECCE62836AC577u64, 0xC2E801FB244576D5u64,
        0xF3A20279ED56D48Au64, 0x9845418C345644D6u64, 0xBE5691EF416BD60Cu64, 0xEDEC366B11C6CB8Fu64,
        0x94B3A202EB1C3F39u64, 0xB9E08A83A5E34F07u64, 0xE858AD248F5C22C9u64, 0x91376C36D99995BEu64,
        0xB58547448FFFFB2Du64, 0xE2E69915B3FFF9F9u64, 0x8DD01FAD907FFC3Bu64, 0xB1442798F49FFB4Au64,
        0xDD95317F31C7FA1Du64, 0x8A7D3EEF7F1CFC52u64, 0xAD1C8EAB5EE43B66u64, 0xD863B256369D4A40u64,
        0x873E4F75E2224E68u64, 0xA90DE3535AAAE202u64, 0xD3515C2831559A83u64, 0x8412D9991ED58091u64,
        0xA5178FFF668AE0B6u64, 0xCE5D73FF402D98E3u64, 0x80FA687F881C7F8Eu64, 0xA139029F6A239F72u64,
        0xC987434744AC874Eu64, 0xFBE9141915D7A922u64, 0x9D71AC8FADA6C9B5u64, 0xC4CE17B399107C22u64,
        0xF6019DA07F549B2Bu64, 0x99C102844F94E0FBu64, 0xC0314325637A1939u64, 0xF03D93EEBC589F88u64,
        0x96267C7535B763B5u64, 0xBBB01B9283253CA2u64, 0xEA9C227723EE8BCBu64, 0x92A1958A7675175Fu64,
        0xB749FAED14125D36u64, 0xE51C79A85916F484u64, 0x8F31CC0937AE58D2u64, 0xB2FE3F0B8599EF07u64,
        0xDFBDCECE67006AC9u64, 0x8BD6A141006042BDu64, 0xAECC49914078536Du64, 0xDA7F5BF590966848u64,
        0x888F99797A5E012Du64, 0xAAB37FD7D8F58178u64, 0xD5605FCDCF32E1D6u64, 0x855C3BE0A17FCD26u64,
        0xA6B34AD8C9DFC06Fu64, 0xD0601D8EFC57B08Bu64, 0x823C12795DB6CE57u64, 0xA2CB1717B52481EDu64,
        0xCB7DDCDDA26DA268u64, 0xFE5D54150B090B02u64, 0x9EFA548D26E5A6E1u64, 0xC6B8E9B0709F109Au64,
        0xF867241C8CC6D4C0u64, 0x9B407691D7FC44F8u64, 0xC21094364DFB5636u64, 0xF294B943E17A2BC4u64,
        0x979CF3CA6CEC5B5Au64, 0xBD8430BD08277231u64, 0xECE53CEC4A314EBDu64, 0x940F4613AE5ED136u64,
        0xB913179899F68584u64, 0xE757DD7EC07426E5u64, 0x9096EA6F3848984Fu64, 0xB4BCA50B065ABE63u64,
        0xE1EBCE4DC7F16DFBu64, 0x8D3360F09CF6E4BDu64, 0xB080392CC4349DECu64, 0xDCA04777F541C567u64,
        0x89E42CAAF9491B60u64, 0xAC5D37D5B79B6239u64, 0xD77485CB25823AC7u64, 0x86A8D39EF77164BCu64,
        0xA8530886B54DBDEBu64, 0xD267CAA862A12D66u64, 0x8380DEA93DA4BC60u64, 0xA46116538D0DEB78u64,
        0xCD795BE870516656u64, 0x806BD9714632DFF6u64, 0xA086CFCD97BF97F3u64, 0xC8A883C0FDAF7DF0u64,
        0xFAD2A4B13D1B5D6Cu64, 0x9CC3A6EEC6311A63u64, 0xC3F490AA77BD60FCu64, 0xF4F1B4D515ACB93Bu64,
        0x991711052D8BF3C5u64, 0xBF5CD54678EEF0B6u64, 0xEF340A98172AACE4u64, 0x9580869F0E7AAC0Eu64,
        0xBAE0A846D2195712u64, 0xE998D258869FACD7u64, 0x91FF83775423CC06u64, 0xB67F6455292CBF08u64,
        0xE41F3D6A7377EECAu64, 0x8E938662882AF53Eu64, 0xB23867FB2A35B28Du64, 0xDEC681F9F4C31F31u64,
        0x8B3C113C38F9F37Eu64, 0xAE0B158B4738705Eu64, 0xD98DDAEE19068C76u64, 0x87F8A8D4CFA417C9u64,
        0xA9F6D30A038D1DBCu64, 0xD47487CC8470652Bu64, 0x84C8D4DFD2C63F3Bu64, 0xA5FB0A17C777CF09u64,
        0xCF79CC9DB955C2CCu64, 0x81AC1FE293D599BFu64, 0xA21727DB38CB002Fu64, 0xCA9CF1D206FDC03Bu64,
        0xFD442E4688BD304Au64, 0x9E4A9CEC15763E2Eu64, 0xC5DD44271AD3CDBAu64, 0xF7549530E188C128u64,
        0x9A94DD3E8CF578B9u64, 0xC13A148E3032D6E7u64, 0xF18899B1BC3F8CA1u64, 0x96F5600F15A7B7E5u64,
        0xBCB2B812DB11A5DEu64, 0xEBDF661791D60F56u64, 0x936B9FCEBB25C995u64, 0xB84687C269EF3BFBu64,
        0xE65829B3046B0AFAu64, 0x8FF71A0FE2C2E6DCu64, 0xB3F4E093DB73A093u64, 0xE0F218B8D25088B8u64,
        0x8C974F7383725573u64, 0xAFBD2350644EEACFu64, 0xDBAC6C247D62A583u64, 0x894BC396CE5DA772u64,
        0xAB9EB47C81F5114Fu64, 0xD686619BA27255A2u64, 0x8613FD0145877585u64, 0xA798FC4196E952E7u64,
        0xD17F3B51FCA3A7A0u64, 0x82EF85133DE648C4u64, 0xA3AB66580D5FDAF5u64, 0xCC963FEE10B7D1B3u64,
        0xFFBBCFE994E5C61Fu64, 0x9FD561F1FD0F9BD3u64, 0xC7CABA6E7C5382C8u64, 0xF9BD690A1B68637Bu64,
        0x9C1661A651213E2Du64, 0xC31BFA0FE5698DB8u64, 0xF3E2F893DEC3F126u64, 0x986DDB5C6B3A76B7u64,
        0xBE89523386091465u64, 0xEE2BA6C0678B597Fu64, 0x94DB483840B717EFu64, 0xBA121A4650E4DDEBu64,
        0xE896A0D7E51E1566u64, 0x915E2486EF32CD60u64, 0xB5B5ADA8AAFF80B8u64, 0xE3231912D5BF60E6u64,
        0x8DF5EFABC5979C8Fu64, 0xB1736B96B6FD83B3u64, 0xDDD0467C64BCE4A0u64, 0x8AA22C0DBEF60EE4u64,
        0xAD4AB7112EB3929Du64, 0xD89D64D57A607744u64, 0x87625F056C7C4A8Bu64, 0xA93AF6C6C79B5D2Du64,
        0xD389B47879823479u64, 0x843610CB4BF160CBu64, 0xA54394FE1EEDB8FEu64, 0xCE947A3DA6A9273Eu64,
        0x811CCC668829B887u64, 0xA163FF802A3426A8u64, 0xC9BCFF6034C13052u64, 0xFC2C3F3841F17C67u64,
        0x9D9BA7832936EDC0u64, 0xC5029163F384A931u64, 0xF64335BCF065D37Du64, 0x99EA0196163FA42Eu64,
        0xC06481FB9BCF8D39u64, 0xF07DA27A82C37088u64, 0x964E858C91BA2655u64, 0xBBE226EFB628AFEAu64,
        0xEADAB0ABA3B2DBE5u64, 0x92C8AE6B464FC96Fu64, 0xB77ADA0617E3BBCBu64, 0xE55990879DDCAABDu64,
        0x8F57FA54C2A9EAB6u64, 0xB32DF8E9F3546564u64, 0xDFF9772470297EBDu64, 0x8BFBEA76C619EF36u64,
        0xAEFAE51477A06B03u64, 0xDAB99E59958885C4u64, 0x88B402F7FD75539Bu64, 0xAAE103B5FCD2A881u64,
        0xD59944A37C0752A2u64, 0x857FCAE62D8493A5u64, 0xA6DFBD9FB8E5B88Eu64, 0xD097AD07A71F26B2u64,
        0x825ECC24C873782Fu64, 0xA2F67F2DFA90563Bu64, 0xCBB41EF979346BCAu64, 0xFEA126B7D78186BCu64,
        0x9F24B832E6B0F436u64, 0xC6EDE63FA05D3143u64, 0xF8A95FCF88747D94u64, 0x9B69DBE1B548CE7Cu64,
        0xC24452DA229B021Bu64, 0xF2D56790AB41C2A2u64, 0x97C560BA6B0919A5u64, 0xBDB6B8E905CB600Fu64,
        0xED246723473E3813u64, 0x9436C0760C86E30Bu64, 0xB94470938FA89BCEu64, 0xE7958CB87392C2C2u64,
        0x90BD77F3483BB9B9u64, 0xB4ECD5F01A4AA828u64, 0xE2280B6C20DD5232u64, 0x8D590723948A535Fu64,
        0xB0AF48EC79ACE837u64, 0xDCDB1B2798182244u64, 0x8A08F0F8BF0F156Bu64, 0xAC8B2D36EED2DAC5u64,
        0xD7ADF884AA879177u64, 0x86CCBB52EA94BAEAu64, 0xA87FEA27A539E9A5u64, 0xD29FE4B18E88640Eu64,
        0x83A3EEEEF9153E89u64, 0xA48CEAAAB75A8E2Bu64, 0xCDB02555653131B6u64, 0x808E17555F3EBF11u64,
        0xA0B19D2AB70E6ED6u64, 0xC8DE047564D20A8Bu64, 0xFB158592BE068D2Eu64, 0x9CED737BB6C4183Du64,
        0xC428D05AA4751E4Cu64, 0xF53304714D9265DFu64, 0x993FE2C6D07B7FABu64, 0xBF8FDB78849A5F96u64,
        0xEF73D256A5C0F77Cu64, 0x95A8637627989AADu64, 0xBB127C53B17EC159u64, 0xE9D71B689DDE71AFu64,
        0x9226712162AB070Du64, 0xB6B00D69BB55C8D1u64, 0xE45C10C42A2B3B05u64, 0x8EB98A7A9A5B04E3u64,
        0xB267ED1940F1C61Cu64, 0xDF01E85F912E37A3u64, 0x8B61313BBABCE2C6u64, 0xAE397D8AA96C1B77u64,
        0xD9C7DCED53C72255u64, 0x881CEA14545C7575u64, 0xAA242499697392D2u64, 0xD4AD2DBFC3D07787u64,
        0x84EC3C97DA624AB4u64, 0xA6274BBDD0FADD61u64, 0xCFB11EAD453994BAu64, 0x81CEB32C4B43FCF4u64,
        0xA2425FF75E14FC31u64, 0xCAD2F7F5359A3B3Eu64, 0xFD87B5F28300CA0Du64, 0x9E74D1B791E07E48u64,
        0xC612062576589DDAu64, 0xF79687AED3EEC551u64, 0x9ABE14CD44753B52u64, 0xC16D9A0095928A27u64,
        0xF1C90080BAF72CB1u64, 0x971DA05074DA7BEEu64, 0xBCE5086492111AEAu64, 0xEC1E4A7DB69561A5u64,
        0x9392EE8E921D5D07u64, 0xB877AA3236A4B449u64, 0xE69594BEC44DE15Bu64, 0x901D7CF73AB0ACD9u64,
        0xB424DC35095CD80Fu64, 0xE12E13424BB40E13u64, 0x8CBCCC096F5088CBu64, 0xAFEBFF0BCB24AAFEu64,
        0xDBE6FECEBDEDD5BEu64, 0x89705F4136B4A597u64, 0xABCC77118461CEFCu64, 0xD6BF94D5E57A42BCu64,
        0x8637BD05AF6C69B5u64, 0xA7C5AC471B478423u64, 0xD1B71758E219652Bu64, 0x83126E978D4FDF3Bu64,
        0xA3D70A3D70A3D70Au64, 0xCCCCCCCCCCCCCCCCu64, 0x8000000000000000u64, 0xA000000000000000u64,
        0xC800000000000000u64, 0xFA00000000000000u64, 0x9C40000000000000u64, 0xC350000000000000u64,
        0xF424000000000000u64, 0x9896800000000000u64, 0xBEBC200000000000u64, 0xEE6B280000000000u64,
        0x9502F90000000000u64, 0xBA43B74000000000u64, 0xE8D4A51000000000u64, 0x9184E72A00000000u64,
        0xB5E620F480000000u64, 0xE35FA931A0000000u64, 0x8E1BC9BF04000000u64, 0xB1A2BC2EC5000000u64,
        0xDE0B6B3A76400000u64, 0x8AC7230489E80000u64, 0xAD78EBC5AC620000u64, 0xD8D726B7177A8000u64,
        0x878678326EAC9000u64, 0xA968163F0A57B400u64, 0xD3C21BCECCEDA100u64, 0x84595161401484A0u64,
        0xA56FA5B99019A5C8u64, 0xCECB8F27F4200F3Au64, 0x813F3978F8940984u64, 0xA18F07D736B90BE5u64,
        0xC9F2C9CD04674EDEu64, 0xFC6F7C4045812296u64, 0x9DC5ADA82B70B59Du64, 0xC5371912364CE305u64,
        0xF684DF56C3E01BC6u64, 0x9A130B963A6C115Cu64, 0xC097CE7BC90715B3u64, 0xF0BDC21ABB48DB20u64,
        0x96769950B50D88F4u64, 0xBC143FA4E250EB31u64, 0xEB194F8E1AE525FDu64, 0x92EFD1B8D0CF37BEu64,
        0xB7ABC627050305ADu64, 0xE596B7B0C643C719u64, 0x8F7E32CE7BEA5C6Fu64, 0xB35DBF821AE4F38Bu64,
        0xE0352F62A19E306Eu64, 0x8C213D9DA502DE45u64, 0xAF298D050E4395D6u64, 0xDAF3F04651D47B4Cu64,
        0x88D8762BF324CD0Fu64, 0xAB0E93B6EFEE0053u64, 0xD5D238A4ABE98068u64, 0x85A36366EB71F041u64,
        0xA70C3C40A64E6C51u64, 0xD0CF4B50CFE20765u64, 0x82818F1281ED449Fu64, 0xA321F2D7226895C7u64,
        0xCBEA6F8CEB02BB39u64, 0xFEE50B7025C36A08u64, 0x9F4F2726179A2245u64, 0xC722F0EF9D80AAD6u64,
        0xF8EBAD2B84E0D58Bu64, 0x9B934C3B330C8577u64, 0xC2781F49FFCFA6D5u64, 0xF316271C7FC3908Au64,
        0x97EDD871CFDA3A56u64, 0xBDE94E8E43D0C8ECu64, 0xED63A231D4C4FB27u64, 0x945E455F24FB1CF8u64,
        0xB975D6B6EE39E436u64, 0xE7D34C64A9C85D44u64, 0x90E40FBEEA1D3A4Au64, 0xB51D13AEA4A488DDu64,
        0xE264589A4DCDAB14u64, 0x8D7EB76070A08AECu64, 0xB0DE65388CC8ADA8u64, 0xDD15FE86AFFAD912u64,
        0x8A2DBF142DFCC7ABu64, 0xACB92ED9397BF996u64, 0xD7E77A8F87DAF7FBu64, 0x86F0AC99B4E8DAFDu64,
        0xA8ACD7C0222311BCu64, 0xD2D80DB02AABD62Bu64, 0x83C7088E1AAB65DBu64, 0xA4B8CAB1A1563F52u64,
        0xCDE6FD5E09ABCF26u64, 0x80B05E5AC60B6178u64, 0xA0DC75F1778E39D6u64, 0xC913936DD571C84Cu64,
        0xFB5878494ACE3A5Fu64, 0x9D174B2DCEC0E47Bu64, 0xC45D1DF942711D9Au64, 0xF5746577930D6500u64,
        0x9968BF6ABBE85F20u64, 0xBFC2EF456AE276E8u64, 0xEFB3AB16C59B14A2u64, 0x95D04AEE3B80ECE5u64,
        0xBB445DA9CA61281Fu64, 0xEA1575143CF97226u64, 0x924D692CA61BE758u64, 0xB6E0C377CFA2E12Eu64,
        0xE498F455C38B997Au64, 0x8EDF98B59A373FECu64, 0xB2977EE300C50FE7u64, 0xDF3D5E9BC0F653E1u64,
        0x8B865B215899F46Cu64, 0xAE67F1E9AEC07187u64, 0xDA01EE641A708DE9u64, 0x884134FE908658B2u64,
        0xAA51823E34A7EEDEu64, 0xD4E5E2CDC1D1EA96u64, 0x850FADC09923329Eu64, 0xA6539930BF6BFF45u64,
        0xCFE87F7CEF46FF16u64, 0x81F14FAE158C5F6Eu64, 0xA26DA3999AEF7749u64, 0xCB090C8001AB551Cu64,
        0xFDCB4FA002162A63u64, 0x9E9F11C4014DDA7Eu64, 0xC646D63501A1511Du64, 0xF7D88BC24209A565u64,
        0x9AE757596946075Fu64, 0xC1A12D2FC3978937u64, 0xF209787BB47D6B84u64, 0x9745EB4D50CE6332u64,
        0xBD176620A501FBFFu64, 0xEC5D3FA8CE427AFFu64, 0x93BA47C980E98CDFu64, 0xB8A8D9BBE123F017u64,
        0xE6D3102AD96CEC1Du64, 0x9043EA1AC7E41392u64, 0xB454E4A179DD1877u64, 0xE16A1DC9D8545E94u64,
        0x8CE2529E2734BB1Du64, 0xB01AE745B101E9E4u64, 0xDC21A1171D42645Du64, 0x899504AE72497EBAu64,
        0xABFA45DA0EDBDE69u64, 0xD6F8D7509292D603u64, 0x865B86925B9BC5C2u64, 0xA7F26836F282B732u64,
        0xD1EF0244AF2364FFu64, 0x8335616AED761F1Fu64, 0xA402B9C5A8D3A6E7u64, 0xCD036837130890A1u64,
        0x802221226BE55A64u64, 0xA02AA96B06DEB0FDu64, 0xC83553C5C8965D3Du64, 0xFA42A8B73ABBF48Cu64,
        0x9C69A97284B578D7u64, 0xC38413CF25E2D70Du64, 0xF46518C2EF5B8CD1u64, 0x98BF2F79D5993802u64,
        0xBEEEFB584AFF8603u64, 0xEEAABA2E5DBF6784u64, 0x952AB45CFA97A0B2u64, 0xBA756174393D88DFu64,
        0xE912B9D1478CEB17u64, 0x91ABB422CCB812EEu64, 0xB616A12B7FE617AAu64, 0xE39C49765FDF9D94u64,
        0x8E41ADE9FBEBC27Du64, 0xB1D219647AE6B31Cu64, 0xDE469FBD99A05FE3u64, 0x8AEC23D680043BEEu64,
        0xADA72CCC20054AE9u64, 0xD910F7FF28069DA4u64, 0x87AA9AFF79042286u64, 0xA99541BF57452B28u64,
        0xD3FA922F2D1675F2u64, 0x847C9B5D7C2E09B7u64, 0xA59BC234DB398C25u64, 0xCF02B2C21207EF2Eu64,
        0x8161AFB94B44F57Du64, 0xA1BA1BA79E1632DCu64, 0xCA28A291859BBF93u64, 0xFCB2CB35E702AF78u64,
        0x9DEFBF01B061ADABu64, 0xC56BAEC21C7A1916u64, 0xF6C69A72A3989F5Bu64, 0x9A3C2087A63F6399u64,
        0xC0CB28A98FCF3C7Fu64, 0xF0FDF2D3F3C30B9Fu64, 0x969EB7C47859E743u64, 0xBC4665B596706114u64,
        0xEB57FF22FC0C7959u64, 0x9316FF75DD87CBD8u64, 0xB7DCBF5354E9BECEu64, 0xE5D3EF282A242E81u64,
        0x8FA475791A569D10u64, 0xB38D92D760EC4455u64, 0xE070F78D3927556Au64, 0x8C469AB843B89562u64,
        0xAF58416654A6BABBu64, 0xDB2E51BFE9D0696Au64, 0x88FCF317F22241E2u64, 0xAB3C2FDDEEAAD25Au64,
        0xD60B3BD56A5586F1u64, 0x85C7056562757456u64, 0xA738C6BEBB12D16Cu64, 0xD106F86E69D785C7u64,
        0x82A45B450226B39Cu64, 0xA34D721642B06084u64, 0xCC20CE9BD35C78A5u64, 0xFF290242C83396CEu64,
        0x9F79A169BD203E41u64, 0xC75809C42C684DD1u64, 0xF92E0C3537826145u64, 0x9BBCC7A142B17CCBu64,
        0xC2ABF989935DDBFEu64, 0xF356F7EBF83552FEu64, 0x98165AF37B2153DEu64, 0xBE1BF1B059E9A8D6u64,
        0xEDA2EE1C7064130Cu64, 0x9485D4D1C63E8BE7u64, 0xB9A74A0637CE2EE1u64, 0xE8111C87C5C1BA99u64,
        0x910AB1D4DB9914A0u64, 0xB54D5E4A127F59C8u64, 0xE2A0B5DC971F303Au64, 0x8DA471A9DE737E24u64,
        0xB10D8E1456105DADu64, 0xDD50F1996B947518u64, 0x8A5296FFE33CC92Fu64, 0xACE73CBFDC0BFB7Bu64,
        0xD8210BEFD30EFA5Au64, 0x8714A775E3E95C78u64, 0xA8D9D1535CE3B396u64, 0xD31045A8341CA07Cu64,
        0x83EA2B892091E44Du64, 0xA4E4B66B68B65D60u64, 0xCE1DE40642E3F4B9u64, 0x80D2AE83E9CE78F3u64,
        0xA1075A24E4421730u64, 0xC94930AE1D529CFCu64, 0xFB9B7CD9A4A7443Cu64, 0x9D412E0806E88AA5u64,
        0xC491798A08A2AD4Eu64, 0xF5B5D7EC8ACB58A2u64, 0x9991A6F3D6BF1765u64, 0xBFF610B0CC6EDD3Fu64,
        0xEFF394DCFF8A948Eu64, 0x95F83D0A1FB69CD9u64, 0xBB764C4CA7A4440Fu64, 0xEA53DF5FD18D5513u64,
        0x92746B9BE2F8552Cu64, 0xB7118682DBB66A77u64, 0xE4D5E82392A40515u64, 0x8F05B1163BA6832Du64,
        0xB2C71D5BCA9023F8u64, 0xDF78E4B2BD342CF6u64, 0x8BAB8EEFB6409C1Au64, 0xAE9672ABA3D0C320u64,
        0xDA3C0F568CC4F3E8u64, 0x8865899617FB1871u64, 0xAA7EEBFB9DF9DE8Du64, 0xD51EA6FA85785631u64,
        0x8533285C936B35DEu64, 0xA67FF273B8460356u64, 0xD01FEF10A657842Cu64, 0x8213F56A67F6B29Bu64,
        0xA298F2C501F45F42u64, 0xCB3F2F7642717713u64, 0xFE0EFB53D30DD4D7u64, 0x9EC95D1463E8A506u64,
        0xC67BB4597CE2CE48u64, 0xF81AA16FDC1B81DAu64, 0x9B10A4E5E9913128u64, 0xC1D4CE1F63F57D72u64,
        0xF24A01A73CF2DCCFu64, 0x976E41088617CA01u64, 0xBD49D14AA79DBC82u64, 0xEC9C459D51852BA2u64,
        0x93E1AB8252F33B45u64, 0xB8DA1662E7B00A17u64, 0xE7109BFBA19C0C9Du64, 0x906A617D450187E2u64,
        0xB484F9DC9641E9DAu64, 0xE1A63853BBD26451u64, 0x8D07E33455637EB2u64, 0xB049DC016ABC5E5Fu64,
        0xDC5C5301C56B75F7u64, 0x89B9B3E11B6329BAu64, 0xAC2820D9623BF429u64, 0xD732290FBACAF133u64,
        0x867F59A9D4BED6C0u64, 0xA81F301449EE8C70u64, 0xD226FC195C6A2F8Cu64, 0x83585D8FD9C25DB7u64,
        0xA42E74F3D032F525u64, 0xCD3A1230C43FB26Fu64, 0x80444B5E7AA7CF85u64, 0xA0555E361951C366u64,
        0xC86AB5C39FA63440u64, 0xFA856334878FC150u64, 0x9C935E00D4B9D8D2u64, 0xC3B8358109E84F07u64,
        0xF4A642E14C6262C8u64, 0x98E7E9CCCFBD7DBDu64, 0xBF21E44003ACDD2Cu64, 0xEEEA5D5004981478u64,
        0x95527A5202DF0CCBu64, 0xBAA718E68396CFFDu64, 0xE950DF20247C83FDu64, 0x91D28B7416CDD27Eu64,
        0xB6472E511C81471Du64, 0xE3D8F9E563A198E5u64, 0x8E679C2F5E44FF8Fu64, 0xB201833B35D63F73u64,
        0xDE81E40A034BCF4Fu64, 0x8B112E86420F6191u64, 0xADD57A27D29339F6u64, 0xD94AD8B1C7380874u64,
        0x87CEC76F1C830548u64, 0xA9C2794AE3A3C69Au64, 0xD433179D9C8CB841u64, 0x849FEEC281D7F328u64,
        0xA5C7EA73224DEFF3u64, 0xCF39E50FEAE16BEFu64, 0x81842F29F2CCE375u64, 0xA1E53AF46F801C53u64,
        0xCA5E89B18B602368u64, 0xFCF62C1DEE382C42u64, 0x9E19DB92B4E31BA9u64,
    ]
    let low: Array[u64, 667] = [
        0x113FAA2906A13B3Fu64, 0x4AC7CA59A424C507u64, 0x5D79BCF00D2DF649u64, 0xF4D82C2C107973DCu64,
        0x79071B9B8A4BE869u64, 0x9748E2826CDEE284u64, 0xFD1B1B2308169B25u64, 0xFE30F0F5E50E20F7u64,
        0xBDBD2D335E51A935u64, 0xAD2C788035E61382u64, 0x4C3BCB5021AFCC31u64, 0xDF4ABE242A1BBF3Du64,
        0xD71D6DAD34A2AF0Du64, 0x8672648C40E5AD68u64, 0x680EFDAF511F18C2u64, 0x0212BD1B2566DEF2u64,
        0x014BB630F7604B57u64, 0x419EA3BD35385E2Du64, 0x52064CAC828675B9u64, 0x7343EFEBD1940993u64,
        0x1014EBE6C5F90BF8u64, 0xD41A26E077774EF6u64, 0x8920B098955522B4u64, 0x55B46E5F5D5535B0u64,
        0xEB2189F734AA831Du64, 0xA5E9EC7501D523E4u64, 0x47B233C92125366Eu64, 0x999EC0BB696E840Au64,
        0xC00670EA43CA250Du64, 0x380406926A5E5728u64, 0xC605083704F5ECF2u64, 0xF7864A44C633682Eu64,
        0x7AB3EE6AFBE0211Du64, 0x5960EA05BAD82964u64, 0x6FB92487298E33BDu64, 0xA5D3B6D479F8E056u64,
        0x8F48A4899877186Cu64, 0x331ACDABFE94DE87u64, 0x9FF0C08B7F1D0B14u64, 0x07ECF0AE5EE44DD9u64,
        0xC9E82CD9F69D6150u64, 0xBE311C083A225CD2u64, 0x6DBD630A48AAF406u64, 0x092CBBCCDAD5B108u64,
        0x25BBF56008C58EA5u64, 0xAF2AF2B80AF6F24Eu64, 0x1AF5AF660DB4AEE1u64, 0x50D98D9FC890ED4Du64,
        0xE50FF107BAB528A0u64, 0x1E53ED49A96272C8u64, 0x25E8E89C13BB0F7Au64, 0x77B191618C54E9ACu64,
        0xD59DF5B9EF6A2417u64, 0x4B0573286B44AD1Du64, 0x4EE367F9430AEC32u64, 0x229C41F793CDA73Fu64,
        0x6B43527578C1110Fu64, 0x830A13896B78AAA9u64, 0x23CC986BC656D553u64, 0x2CBFBE86B7EC8AA8u64,
        0x7BF7D71432F3D6A9u64, 0xDAF5CCD93FB0CC53u64, 0xD1B3400F8F9CFF68u64, 0x23100809B9C21FA1u64,
        0xABD40A0C2832A78Au64, 0x16C90C8F323F516Cu64, 0xAE3DA7D97F6792E3u64, 0x99CD11CFDF41779Cu64,
        0x40405643D711D583u64, 0x482835EA666B2572u64, 0xDA3243650005EECFu64, 0x90BED43E40076A82u64,
        0x5A7744A6E804A291u64, 0x711515D0A205CB36u64, 0x0D5A5B44CA873E03u64, 0xE858790AFE9486C2u64,
        0x626E974DBE39A872u64, 0xFB0A3D212DC8128Fu64, 0x7CE66634BC9D0B99u64, 0x1C1FFFC1EBC44E80u64,
        0xA327FFB266B56220u64, 0x4BF1FF9F0062BAA8u64, 0x6F773FC3603DB4A9u64, 0xCB550FB4384D21D3u64,
        0x7E2A53A146606A48u64, 0x2EDA7444CBFC426Du64, 0xFA911155FEFB5308u64, 0x793555AB7EBA27CAu64,
        0x4BC1558B2F3458DEu64, 0x9EB1AAEDFB016F16u64, 0x465E15A979C1CADCu64, 0x0BFACD89EC191EC9u64,
        0xCEF980EC671F667Bu64, 0x82B7E12780E7401Au64, 0xD1B2ECB8B0908810u64, 0x861FA7E6DCB4AA15u64,
        0x67A791E093E1D49Au64, 0xE0C8BB2C5C6D24E0u64, 0x58FAE9F773886E18u64, 0xAF39A475506A899Eu64,
        0x6D8406C952429603u64, 0xC8E5087BA6D33B83u64, 0xFB1E4A9A90880A64u64, 0x5CF2EEA09A55067Fu64,
        0xF42FAA48C0EA481Eu64, 0xF13B94DAF124DA26u64, 0x76C53D08D6B70858u64, 0x54768C4B0C64CA6Eu64,
        0xA9942F5DCF7DFD09u64, 0xD3F93B35435D7C4Cu64, 0xC47BC5014A1A6DAFu64, 0x359AB6419CA1091Bu64,
        0xC30163D203C94B62u64, 0x79E0DE63425DCF1Du64, 0x985915FC12F542E4u64, 0x3E6F5B7B17B2939Du64,
        0xA705992CEECF9C42u64, 0x50C6FF782A838353u64, 0xA4F8BF5635246428u64, 0x871B7795E136BE99u64,
        0x28E2557B59846E3Fu64, 0x331AEADA2FE589CFu64, 0x3FF0D2C85DEF7621u64, 0x0FED077A756B53A9u64,
        0xD3E8495912C62894u64, 0x64712DD7ABBBD95Cu64, 0xBD8D794D96AACFB3u64, 0xECF0D7A0FC5583A0u64,
        0xF41686C49DB57244u64, 0x311C2875C522CED5u64, 0x7D633293366B828Bu64, 0xAE5DFF9C02033197u64,
        0xD9F57F830283FDFCu64, 0xD072DF63C324FD7Bu64, 0x4247CB9E59F71E6Du64, 0x52D9BE85F074E608u64,
        0x67902E276C921F8Bu64, 0x00BA1CD8A3DB53B6u64, 0x80E8A40ECCD228A4u64, 0x6122CD128006B2CDu64,
        0x796B805720085F81u64, 0xCBE3303674053BB0u64, 0xBEDBFC4411068A9Cu64, 0xEE92FB5515482D44u64,
        0x751BDD152D4D1C4Au64, 0xD262D45A78A0635Du64, 0x86FB897116C87C34u64, 0xD45D35E6AE3D4DA0u64,
        0x8974836059CCA109u64, 0x2BD1A438703FC94Bu64, 0x7B6306A34627DDCFu64, 0x1A3BC84C17B1D542u64,
        0x20CABA5F1D9E4A93u64, 0x547EB47B7282EE9Cu64, 0xE99E619A4F23AA43u64, 0x6405FA00E2EC94D4u64,
        0xDE83BC408DD3DD04u64, 0x9624AB50B148D445u64, 0x3BADD624DD9B0957u64, 0xE54CA5D70A80E5D6u64,
        0x5E9FCF4CCD211F4Cu64, 0x7647C3200069671Fu64, 0x29ECD9F40041E073u64, 0xF468107100525890u64,
        0x7182148D4066EEB4u64, 0xC6F14CD848405530u64, 0xB8ADA00E5A506A7Cu64, 0xA6D90811F0E4851Cu64,
        0x908F4A166D1DA663u64, 0x9A598E4E043287FEu64, 0x40EFF1E1853F29FDu64, 0xD12BEE59E68EF47Cu64,
        0x82BB74F8301958CEu64, 0xE36A52363C1FAF01u64, 0xDC44E6C3CB279AC1u64, 0x29AB103A5EF8C0B9u64,
        0x7415D448F6B6F0E7u64, 0x111B495B3464AD21u64, 0xCAB10DD900BEEC34u64, 0x3D5D514F40EEA742u64,
        0x0CB4A5A3112A5112u64, 0x47F0E785EABA72ABu64, 0x59ED216765690F56u64, 0x306869C13EC3532Cu64,
        0x1E414218C73A13FBu64, 0xE5D1929EF90898FAu64, 0xDF45F746B74ABF39u64, 0x6B8BBA8C328EB783u64,
        0x066EA92F3F326564u64, 0xC80A537B0EFEFEBDu64, 0xBD06742CE95F5F36u64, 0x2C48113823B73704u64,
        0xF75A15862CA504C5u64, 0x9A984D73DBE722FBu64, 0xC13E60D0D2E0EBBAu64, 0x318DF905079926A8u64,
        0xFDF17746497F7052u64, 0xFEB6EA8BEDEFA633u64, 0xFE64A52EE96B8FC0u64, 0x3DFDCE7AA3C673B0u64,
        0x06BEA10CA65C084Eu64, 0x486E494FCFF30A62u64, 0x5A89DBA3C3EFCCFAu64, 0xF89629465A75E01Cu64,
        0xF6BBB397F1135823u64, 0x746AA07DED582E2Cu64, 0xA8C2A44EB4571CDCu64, 0x92F34D62616CE413u64,
        0x77B020BAF9C81D17u64, 0x0ACE1474DC1D122Eu64, 0x0D819992132456BAu64, 0x10E1FFF697ED6C69u64,
        0xCA8D3FFA1EF463C1u64, 0xBD308FF8A6B17CB2u64, 0xAC7CB3F6D05DDBDEu64, 0x6BCDF07A423AA96Bu64,
        0x86C16C98D2C953C6u64, 0xE871C7BF077BA8B7u64, 0x11471CD764AD4972u64, 0xD598E40D3DD89BCFu64,
        0x4AFF1D108D4EC2C3u64, 0xCEDF722A585139BAu64, 0xC2974EB4EE658828u64, 0x733D226229FEEA32u64,
        0x0806357D5A3F525Fu64, 0xCA07C2DCB0CF26F7u64, 0xFC89B393DD02F0B5u64, 0xBBAC2078D443ACE2u64,
        0xD54B944B84AA4C0Du64, 0x0A9E795E65D4DF11u64, 0x4D4617B5FF4A16D5u64, 0x504BCED1BF8E4E45u64,
        0xE45EC2862F71E1D6u64, 0x5D767327BB4E5A4Cu64, 0x3A6A07F8D510F86Fu64, 0x890489F70A55368Bu64,
        0x2B45AC74CCEA842Eu64, 0x3B0B8BC90012929Du64, 0x09CE6EBB40173744u64, 0xCC420A6A101D0515u64,
        0x9FA946824A12232Du64, 0x47939822DC96ABF9u64, 0x59787E2B93BC56F7u64, 0x57EB4EDB3C55B65Au64,
        0xEDE622920B6B23F1u64, 0xE95FAB368E45ECEDu64, 0x11DBCB0218EBB414u64, 0xD652BDC29F26A119u64,
        0x4BE76D3346F0495Fu64, 0x6F70A4400C562DDBu64, 0xCB4CCD500F6BB952u64, 0x7E2000A41346A7A7u64,
        0x8ED400668C0C28C8u64, 0x728900802F0F32FAu64, 0x4F2B40A03AD2FFB9u64, 0xE2F610C84987BFA8u64,
        0x0DD9CA7D2DF4D7C9u64, 0x91503D1C79720DBBu64, 0x75A44C6397CE912Au64, 0xC986AFBE3EE11ABAu64,
        0xFBE85BADCE996168u64, 0xFAE27299423FB9C3u64, 0xDCCD879FC967D41Au64, 0x5400E987BBC1C920u64,
        0x290123E9AAB23B68u64, 0xF9A0B6720AAF6521u64, 0xF808E40E8D5B3E69u64, 0xB60B1D1230B20E04u64,
        0xB1C6F22B5E6F48C2u64, 0x1E38AEB6360B1AF3u64, 0x25C6DA63C38DE1B0u64, 0x579C487E5A38AD0Eu64,
        0x2D835A9DF0C6D851u64, 0xF8E431456CF88E65u64, 0x1B8E9ECB641B58FFu64, 0xE272467E3D222F3Fu64,
        0x5B0ED81DCC6ABB0Fu64, 0x98E947129FC2B4E9u64, 0x3F2398D747B36224u64, 0x8EEC7F0D19A03AADu64,
        0x1953CF68300424ACu64, 0x5FA8C3423C052DD7u64, 0x3792F412CB06794Du64, 0xE2BBD88BBEE40BD0u64,
        0x5B6ACEAEAE9D0EC4u64, 0xF245825A5A445275u64, 0xEED6E2F0F0D56712u64, 0x55464DD69685606Bu64,
        0xAA97E14C3C26B886u64, 0xD53DD99F4B3066A8u64, 0xE546A8038EFE4029u64, 0xDE98520472BDD033u64,
        0x963E66858F6D4440u64, 0xDDE7001379A44AA8u64, 0x5560C018580D5D52u64, 0xAAB8F01E6E10B4A6u64,
        0xCAB3961304CA70E8u64, 0x3D607B97C5FD0D22u64, 0x8CB89A7DB77C506Au64, 0x77F3608E92ADB242u64,
        0x55F038B237591ED3u64, 0x6B6C46DEC52F6688u64, 0x2323AC4B3B3DA015u64, 0xABEC975E0A0D081Au64,
        0x96E7BD358C904A21u64, 0x7E50D64177DA2E54u64, 0xDDE50BD1D5D0B9E9u64, 0x955E4EC64B44E864u64,
        0xBD5AF13BEF0B113Eu64, 0xECB1AD8AEACDD58Eu64, 0x67DE18EDA5814AF2u64, 0x80EACF948770CED7u64,
        0xA1258379A94D028Du64, 0x096EE45813A04330u64, 0x8BCA9D6E188853FCu64, 0x775EA264CF55347Du64,
        0x95364AFE032A819Du64, 0x3A83DDBD83F52204u64, 0xC4926A9672793542u64, 0x75B7053C0F178293u64,
        0x5324C68B12DD6338u64, 0xD3F6FC16EBCA5E03u64, 0x88F4BB1CA6BCF584u64, 0x2B31E9E3D06C32E5u64,
        0x3AFF322E62439FCFu64, 0x09BEFEB9FAD487C2u64, 0x4C2EBE687989A9B3u64, 0x0F9D37014BF60A10u64,
        0x538484C19EF38C94u64, 0x2865A5F206B06FB9u64, 0xF93F87B7442E45D3u64, 0xF78F69A51539D748u64,
        0xB573440E5A884D1Bu64, 0x31680A88F8953030u64, 0xFDC20D2B36BA7C3Du64, 0x3D32907604691B4Cu64,
        0xA63F9A49C2C1B10Fu64, 0x0FCF80DC33721D53u64, 0xD3C36113404EA4A8u64, 0x645A1CAC083126E9u64,
        0x3D70A3D70A3D70A3u64, 0xCCCCCCCCCCCCCCCCu64, 0x0000000000000000u64, 0x0000000000000000u64,
        0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64,
        0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64,
        0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64,
        0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64,
        0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64,
        0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64, 0x0000000000000000u64,
        0x0000000000000000u64, 0x0000000000000000u64, 0x4000000000000000u64, 0x5000000000000000u64,
        0xA400000000000000u64, 0x4D00000000000000u64, 0xF020000000000000u64, 0x6C28000000000000u64,
        0xC732000000000000u64, 0x3C7F400000000000u64, 0x4B9F100000000000u64, 0x1E86D40000000000u64,
        0x1314448000000000u64, 0x17D955A000000000u64, 0x5DCFAB0800000000u64, 0x5AA1CAE500000000u64,
        0xF14A3D9E40000000u64, 0x6D9CCD05D0000000u64, 0xE4820023A2000000u64, 0xDDA2802C8A800000u64,
        0xD50B2037AD200000u64, 0x4526F422CC340000u64, 0x9670B12B7F410000u64, 0x3C0CDD765F114000u64,
        0xA5880A69FB6AC800u64, 0x8EEA0D047A457A00u64, 0x72A4904598D6D880u64, 0x47A6DA2B7F864750u64,
        0x999090B65F67D924u64, 0xFFF4B4E3F741CF6Du64, 0xBFF8F10E7A8921A4u64, 0xAFF72D52192B6A0Du64,
        0x9BF4F8A69F764490u64, 0x02F236D04753D5B4u64, 0x01D762422C946590u64, 0x424D3AD2B7B97EF5u64,
        0xD2E0898765A7DEB2u64, 0x63CC55F49F88EB2Fu64, 0x3CBF6B71C76B25FBu64, 0x8BEF464E3945EF7Au64,
        0x97758BF0E3CBB5ACu64, 0x3D52EEED1CBEA317u64, 0x4CA7AAA863EE4BDDu64, 0x8FE8CAA93E74EF6Au64,
        0xB3E2FD538E122B44u64, 0x60DBBCA87196B616u64, 0xBC8955E946FE31CDu64, 0x6BABAB6398BDBE41u64,
        0xC696963C7EED2DD1u64, 0xFC1E1DE5CF543CA2u64, 0x3B25A55F43294BCBu64, 0x49EF0EB713F39EBEu64,
        0x6E3569326C784337u64, 0x49C2C37F07965404u64, 0xDC33745EC97BE906u64, 0x69A028BB3DED71A3u64,
        0xC40832EA0D68CE0Cu64, 0xF50A3FA490C30190u64, 0x792667C6DA79E0FAu64, 0x577001B891185938u64,
        0xED4C0226B55E6F86u64, 0x544F8158315B05B4u64, 0x696361AE3DB1C721u64, 0x03BC3A19CD1E38E9u64,
        0x04AB48A04065C723u64, 0x62EB0D64283F9C76u64, 0x3BA5D0BD324F8394u64, 0xCA8F44EC7EE36479u64,
        0x7E998B13CF4E1ECBu64, 0x9E3FEDD8C321A67Eu64, 0xC5CFE94EF3EA101Eu64, 0xBBA1F1D158724A12u64,
        0x2A8A6E45AE8EDC97u64, 0xF52D09D71A3293BDu64, 0x593C2626705F9C56u64, 0x6F8B2FB00C77836Cu64,
        0x0B6DFB9C0F956447u64, 0x4724BD4189BD5EACu64, 0x58EDEC91EC2CB657u64, 0x2F2967B66737E3EDu64,
        0xBD79E0D20082EE74u64, 0xECD8590680A3AA11u64, 0xE80E6F4820CC9495u64, 0x3109058D147FDCDDu64,
        0xBD4B46F0599FD415u64, 0x6C9E18AC7007C91Au64, 0x03E2CF6BC604DDB0u64, 0x84DB8346B786151Cu64,
        0xE612641865679A63u64, 0x4FCB7E8F3F60C07Eu64, 0xE3BE5E330F38F09Du64, 0x5CADF5BFD3072CC5u64,
        0x73D9732FC7C8F7F6u64, 0x2867E7FDDCDD9AFAu64, 0xB281E1FD541501B8u64, 0x1F225A7CA91A4226u64,
        0x3375788DE9B06958u64, 0x0052D6B1641C83AEu64, 0xC0678C5DBD23A49Au64, 0xF840B7BA963646E0u64,
        0xB650E5A93BC3D898u64, 0xA3E51F138AB4CEBEu64, 0xC66F336C36B10137u64, 0xB80B0047445D4184u64,
        0xA60DC059157491E5u64, 0x87C89837AD68DB2Fu64, 0x29BABE4598C311FBu64, 0xF4296DD6FEF3D67Au64,
        0x1899E4A65F58660Cu64, 0x5EC05DCFF72E7F8Fu64, 0x76707543F4FA1F73u64, 0x6A06494A791C53A8u64,
        0x0487DB9D17636892u64, 0x45A9D2845D3C42B6u64, 0x0B8A2392BA45A9B2u64, 0x8E6CAC7768D7141Eu64,
        0x3207D795430CD926u64, 0x7F44E6BD49E807B8u64, 0x5F16206C9C6209A6u64, 0x36DBA887C37A8C0Fu64,
        0xC2494954DA2C9789u64, 0xF2DB9BAA10B7BD6Cu64, 0x6F92829494E5ACC7u64, 0xCB772339BA1F17F9u64,
        0xFF2A760414536EFBu64, 0xFEF5138519684ABAu64, 0x7EB258665FC25D69u64, 0xEF2F773FFBD97A61u64,
        0xAAFB550FFACFD8FAu64, 0x95BA2A53F983CF38u64, 0xDD945A747BF26183u64, 0x94F971119AEEF9E4u64,
        0x7A37CD5601AAB85Du64, 0xAC62E055C10AB33Au64, 0x577B986B314D6009u64, 0xED5A7E85FDA0B80Bu64,
        0x14588F13BE847307u64, 0x596EB2D8AE258FC8u64, 0x6FCA5F8ED9AEF3BBu64, 0x25DE7BB9480D5854u64,
        0xAF561AA79A10AE6Au64, 0x1B2BA1518094DA04u64, 0x90FB44D2F05D0842u64, 0x353A1607AC744A53u64,
        0x42889B8997915CE8u64, 0x69956135FEBADA11u64, 0x43FAB9837E699095u64, 0x94F967E45E03F4BBu64,
        0x1D1BE0EEBAC278F5u64, 0x6462D92A69731732u64, 0x7D7B8F7503CFDCFEu64, 0x5CDA735244C3D43Eu64,
        0x3A0888136AFA64A7u64, 0x088AAA1845B8FDD0u64, 0x8AAD549E57273D45u64, 0x36AC54E2F678864Bu64,
        0x84576A1BB416A7DDu64, 0x656D44A2A11C51D5u64, 0x9F644AE5A4B1B325u64, 0x873D5D9F0DDE1FEEu64,
        0xA90CB506D155A7EAu64, 0x09A7F12442D588F2u64, 0x0C11ED6D538AEB2Fu64, 0x8F1668C8A86DA5FAu64,
        0xF96E017D694487BCu64, 0x37C981DCC395A9ACu64, 0x85BBE253F47B1417u64, 0x93956D7478CCEC8Eu64,
        0x387AC8D1970027B2u64, 0x06997B05FCC0319Eu64, 0x441FECE3BDF81F03u64, 0xD527E81CAD7626C3u64,
        0x8A71E223D8D3B074u64, 0xF6872D5667844E49u64, 0xB428F8AC016561DBu64, 0xE13336D701BEBA52u64,
        0xECC0024661173473u64, 0x27F002D7F95D0190u64, 0x31EC038DF7B441F4u64, 0x7E67047175A15271u64,
        0x0F0062C6E984D386u64, 0x52C07B78A3E60868u64, 0xA7709A56CCDF8A82u64, 0x88A66076400BB691u64,
        0x6ACFF893D00EA435u64, 0x0583F6B8C4124D43u64, 0xC3727A337A8B704Au64, 0x744F18C0592E4C5Cu64,
        0x1162DEF06F79DF73u64, 0x8ADDCB5645AC2BA8u64, 0x6D953E2BD7173692u64, 0xC8FA8DB6CCDD0437u64,
        0x1D9C9892400A22A2u64, 0x2503BEB6D00CAB4Bu64, 0x2E44AE64840FD61Du64, 0x5CEAECFED289E5D2u64,
        0x7425A83E872C5F47u64, 0xD12F124E28F77719u64, 0x82BD6B70D99AAA6Fu64, 0x636CC64D1001550Bu64,
        0x3C47F7E05401AA4Eu64, 0x65ACFAEC34810A71u64, 0x7F1839A741A14D0Du64, 0x1EDE48111209A050u64,
        0x934AED0AAB460432u64, 0xF81DA84D5617853Fu64, 0x36251260AB9D668Eu64, 0xC1D72B7C6B426019u64,
        0xB24CF65B8612F81Fu64, 0xDEE033F26797B627u64, 0x169840EF017DA3B1u64, 0x8E1F289560EE864Eu64,
        0xF1A6F2BAB92A27E2u64, 0xAE10AF696774B1DBu64, 0xACCA6DA1E0A8EF29u64, 0x17FD090A58D32AF3u64,
        0xDDFC4B4CEF07F5B0u64, 0x4ABDAF101564F98Eu64, 0x9D6D1AD41ABE37F1u64, 0x84C86189216DC5EDu64,
        0x32FD3CF5B4E49BB4u64, 0x3FBC8C33221DC2A1u64, 0x0FABAF3FEAA5334Au64, 0x29CB4D87F2A7400Eu64,
        0x743E20E9EF511012u64, 0x914DA9246B255416u64, 0x1AD089B6C2F7548Eu64, 0xA184AC2473B529B1u64,
        0xC9E5D72D90A2741Eu64, 0x7E2FA67C7A658892u64, 0xDDBB901B98FEEAB7u64, 0x552A74227F3EA565u64,
        0xD53A88958F87275Fu64, 0x8A892ABAF368F137u64, 0x2D2B7569B0432D85u64, 0x9C3B29620E29FC73u64,
        0x8349F3BA91B47B8Fu64, 0x241C70A936219A73u64, 0xED238CD383AA0110u64, 0xF4363804324A40AAu64,
        0xB143C6053EDCD0D5u64, 0xDD94B7868E94050Au64, 0xCA7CF2B4191C8326u64, 0xFD1C2F611F63A3F0u64,
        0xBC633B39673C8CECu64, 0xD5BE0503E085D813u64, 0x4B2D8644D8A74E18u64, 0xDDF8E7D60ED1219Eu64,
        0xCABB90E5C942B503u64, 0x3D6A751F3B936243u64, 0x0CC512670A783AD4u64, 0x27FB2B80668B24C5u64,
        0xB1F9F660802DEDF6u64, 0x5E7873F8A0396973u64, 0xDB0B487B6423E1E8u64, 0x91CE1A9A3D2CDA62u64,
        0x7641A140CC7810FBu64, 0xA9E904C87FCB0A9Du64, 0x546345FA9FBDCD44u64, 0xA97C177947AD4095u64,
        0x49ED8EABCCCC485Du64, 0x5C68F256BFFF5A74u64, 0x73832EEC6FFF3111u64, 0xC831FD53C5FF7EABu64,
        0xBA3E7CA8B77F5E55u64, 0x28CE1BD2E55F35EBu64, 0x7980D163CF5B81B3u64, 0xD7E105BCC332621Fu64,
        0x8DD9472BF3FEFAA7u64, 0xB14F98F6F0FEB951u64, 0x6ED1BF9A569F33D3u64, 0x0A862F80EC4700C8u64,
        0xCD27BB612758C0FAu64, 0x8038D51CB897789Cu64, 0xE0470A63E6BD56C3u64, 0x1858CCFCE06CAC74u64,
        0x0F37801E0C43EBC8u64, 0xD30560258F54E6BAu64, 0x47C6B82EF32A2069u64, 0x4CDC331D57FA5441u64,
        0xE0133FE4ADF8E952u64, 0x58180FDDD97723A6u64, 0x570F09EAA7EA7648u64, 0x2CD2CC6551E513DAu64,
        0xF8077F7EA65E58D1u64, 0xFB04AFAF27FAF782u64, 0x79C5DB9AF1F9B563u64, 0x18375281AE7822BCu64,
        0x8F2293910D0B15B5u64, 0xB2EB3875504DDB22u64, 0x5FA60692A46151EBu64, 0xDBC7C41BA6BCD333u64,
        0x12B9B522906C0800u64, 0xD768226B34870A00u64, 0xE6A1158300D46640u64, 0x60495AE3C1097FD0u64,
        0x385BB19CB14BDFC4u64, 0x46729E03DD9ED7B5u64, 0x6C07A2C26A8346D1u64,
    ]
    let i = (k + 342).wrapping_to_usize()
    (high[checked i], low[checked i])
}

/// The upper 128 bits of 10 to the power of `k`, from -292 to 324. One more if that leaves something out.
fn __pow10_u128(k: i64) -> u128 {
    let (hi, lo) = __pow10_128_raw(k)
    let bits = (hi.to_u128() << 64u128) | lo.to_u128()
    if k < 0 || k > 55 { bits + 1u128 } else { bits }
}

/// The part of `a * b` above its lowest 128 bits. Its lowest bit also says that something follows.
fn __mul_top(a: u128, b: u64) -> u64 {
    let low = (a & 0xFFFFFFFFFFFFFFFFu128) * b.to_u128() >> 64u128
    let all = (a >> 64u128) * b.to_u128() + low
    (all >> 64u128).wrapping_to_u64() | (all.wrapping_to_u64() > 1u64).to_u8().to_u64()
}

/// The shortest decimal number that reads back as `m * 2^e`, and of those the nearest one: digits, and
/// the power of 10 for them. `is_closer` if the next smaller value is only half as far away as the
/// next larger one. This is the Schubfach algorithm of Raffaello Giulietti.
fn __shortest_decimal(m: u64, e: i64, is_closer: bool) -> (u64, i64) {
    let k = (e * 1262611 - (if is_closer { 524031 } else { 0 })) >> 22
    let power = __pow10_u128(0 - k)
    let up = (e + ((0 - k) * 1741647 >> 19) + 1).wrapping_to_u64()
    // Everything below is 4 times as large as it says, so that the middles between two values are whole.
    let lower = __mul_top(power, (4u64 * m - (if is_closer { 1u64 } else { 2u64 })) << up)
    let value = __mul_top(power, (4u64 * m) << up)
    let upper = __mul_top(power, (4u64 * m + 2u64) << up)
    // A middle belongs to the value whose last bit is 0.
    let is_odd = m & 1u64
    let least = lower + is_odd
    let most = upper - is_odd
    let digits = value / 4u64
    if digits >= 10u64 {
        let fewer = digits / 10u64
        let below = least <= 40u64 * fewer
        let above = 40u64 * fewer + 40u64 <= most
        if below != above {
            return (fewer + above.to_u8().to_u64(), k + 1)
        }
    }
    let below = least <= 4u64 * digits
    let above = 4u64 * digits + 4u64 <= most
    if below != above {
        return (digits + above.to_u8().to_u64(), k)
    }
    let half = 4u64 * digits + 2u64
    let is_more = value > half || (value == half && digits & 1u64 == 1u64)
    (digits + is_more.to_u8().to_u64(), k)
}

/// Writes `e` and the signed exponent (`-325..=308`) to `p[pos..]`, updating `buf.buf.len`.
fn __fmt_exp(p: *u8, pos: usize, exp: i64, inout buf: String) {
    __ptr_write[u8](p, pos, 101u8)
    var at = pos + 1usize
    var u = exp.wrapping_to_u64()
    if exp < 0 {
        __ptr_write[u8](p, at, 45u8)
        at += 1usize
        u = (0 - exp).wrapping_to_u64()
    }
    if u >= 100u64 {
        __ptr_write[u8](p, at, 48u8 + (u / 100u64).wrapping_to_u8())
        __write_pair(p, at + 1usize, u % 100u64)
        buf.buf.len = at + 3usize
    } else if u >= 10u64 {
        __write_pair(p, at, u)
        buf.buf.len = at + 2usize
    } else {
        __ptr_write[u8](p, at, 48u8 + u.wrapping_to_u8())
        buf.buf.len = at + 1usize
    }
}

/// `m * 2^e` as the shortest text that reads back as the same number: `0.1`, `3`, `1e16`, `1.5e-6`.
fn __fmt_shortest(is_negative: bool, m: u64, e: i64, is_closer: bool, inout buf: String) {
    if buf.buf.cap - buf.buf.len < 36usize {
        buf.buf.reserve(36usize)
    }
    let p = buf.buf.ptr
    __ptr_write[u8](p, buf.buf.len, 45u8)
    let at = buf.buf.len + is_negative.to_u8().to_usize()
    if m == 0u64 {
        __ptr_write[u8](p, at, 48u8)
        buf.buf.len = at + 1usize
        return
    }
    var (digits, k) = __shortest_decimal(m, e, is_closer)
    if digits % 10u64 == 0u64 {
        while digits % 100u64 == 0u64 {
            digits = digits / 100u64
            k += 2
        }
        if digits % 10u64 == 0u64 {
            digits = digits / 10u64
            k += 1
        }
    }
    // Up to 8 digits live in one word: inserting `.` or leading zeros takes no division.
    if digits < 100000000u64 {
        let w = __digits_word(digits)
        let zeros = __ctz_u64(w | 1u64 << 56u64) & 56u64
        let word = (w | 0x3030303030303030u64) >> zeros
        let len = 8usize - (zeros >> 3u64).to_usize()
        let whole = len.wrapping_to_i64() + k
        if k < 0 && whole > 0 {
            let shift = whole.wrapping_to_u64() << 3u64
            let mask = (1u64 << shift) - 1u64
            __put_word(p, at, (word & mask) | (46u64 << shift))
            __put_word(p, at + whole.wrapping_to_usize() + 1usize, word >> shift)
            buf.buf.len = at + len + 1usize
            return
        }
        if k >= 0 && whole <= 16 {
            __put_word(p, at, word)
            __put_word(p, at + len, 0x3030303030303030u64)
            __put_word(p, at + len + 8usize, 0x3030303030303030u64)
            buf.buf.len = at + whole.wrapping_to_usize()
            return
        }
        if whole >= -4 && whole <= 0 {
            __put_word(p, at, 0x3030303030302E30u64)
            let lead = (2 - whole).wrapping_to_usize()
            __put_word(p, at + lead, word)
            buf.buf.len = at + lead + len
            return
        }
        __ptr_write[u8](p, at, word.wrapping_to_u8())
        var pos = at + 1usize
        if len > 1usize {
            __ptr_write[u8](p, pos, 46u8)
            __put_word(p, pos + 1usize, word >> 8u64)
            pos += len
        }
        __fmt_exp(p, pos, whole - 1, &buf)
        return
    }
    // 9 to 17 digits kept in registers `d0`, `d1`, `d2`, then placed directly with zero read-backs.
    let high = digits / 100000000u64
    let low = digits - high * 100000000u64
    let is_17 = high >= 100000000u64
    var d0 = 0u64
    var d1 = 0u64
    var d2 = 0u64
    var n0 = 0usize
    var len = 0usize
    if is_17 {
        let top = high / 100000000u64
        let mid = high - top * 100000000u64
        d0 = 48u64 + top
        d1 = __digits_word(mid) | 0x3030303030303030u64
        d2 = __digits_word(low) | 0x3030303030303030u64
        n0 = 1usize
        len = 17usize
    } else {
        let top_w = __digits_word(high)
        let zeros = __ctz_u64(top_w) & 56u64
        d0 = (top_w | 0x3030303030303030u64) >> zeros
        d1 = __digits_word(low) | 0x3030303030303030u64
        n0 = 8usize - (zeros >> 3u64).to_usize()
        len = n0 + 8usize
    }
    let whole = len.wrapping_to_i64() + k
    if k < 0 && whole > 0 && whole <= 16 {
        let w = whole.wrapping_to_usize()
        if w < n0 {
            let shift = w.to_u64() << 3u64
            let mask = (1u64 << shift) - 1u64
            __put_word(p, at, (d0 & mask) | (46u64 << shift))
            __put_word(p, at + w + 1usize, d0 >> shift)
            __put_word(p, at + n0 + 1usize, d1)
            if is_17 { __put_word(p, at + 10usize, d2) }
        } else if w == n0 {
            __put_word(p, at, d0)
            __ptr_write[u8](p, at + n0, 46u8)
            __put_word(p, at + n0 + 1usize, d1)
            if is_17 { __put_word(p, at + 10usize, d2) }
        } else {
            __put_word(p, at, d0)
            let r = w - n0
            if r < 8usize {
                let shift = r.to_u64() << 3u64
                let mask = (1u64 << shift) - 1u64
                __put_word(p, at + n0, (d1 & mask) | (46u64 << shift))
                __put_word(p, at + w + 1usize, d1 >> shift)
                if is_17 { __put_word(p, at + 10usize, d2) }
            } else if r == 8usize {
                __put_word(p, at + n0, d1)
                __ptr_write[u8](p, at + 9usize, 46u8)
                __put_word(p, at + 10usize, d2)
            } else {
                __put_word(p, at + n0, d1)
                let shift = (r - 8usize).to_u64() << 3u64
                let mask = (1u64 << shift) - 1u64
                __put_word(p, at + 9usize, (d2 & mask) | (46u64 << shift))
                __put_word(p, at + w + 1usize, d2 >> shift)
            }
        }
        buf.buf.len = at + len + 1usize
        return
    }
    if k >= 0 && whole <= 16 {
        __put_word(p, at, d0)
        __put_word(p, at + n0, d1)
        __put_word(p, at + len, 0x3030303030303030u64)
        buf.buf.len = at + whole.wrapping_to_usize()
        return
    }
    if whole >= -4 && whole <= 0 {
        __put_word(p, at, 0x3030303030302E30u64)
        let lead = (2 - whole).wrapping_to_usize()
        __put_word(p, at + lead, d0)
        __put_word(p, at + lead + n0, d1)
        if is_17 { __put_word(p, at + lead + 9usize, d2) }
        buf.buf.len = at + lead + len
        return
    }
    __ptr_write[u8](p, at, d0.wrapping_to_u8())
    __ptr_write[u8](p, at + 1usize, 46u8)
    if n0 > 1usize { __put_word(p, at + 2usize, d0 >> 8u64) }
    __put_word(p, at + n0 + 1usize, d1)
    if is_17 { __put_word(p, at + 10usize, d2) }
    __fmt_exp(p, at + len + 1usize, whole - 1, &buf)
}

fn __fmt_not_finite(is_nan: bool, is_negative: bool, inout buf: String) {
    buf.push_str(if is_nan { "nan" } else if is_negative { "-inf" } else { "inf" })
}

fn __fmt_f64_shortest(x: f64, inout buf: String) {
    let bits = __f64_bits(x)
    let low = bits & 0xFFFFFFFFFFFFFu64
    let exponent = (bits >> 52u64 & 2047u64).wrapping_to_i64()
    let is_negative = bits >> 63u64 == 1u64
    if exponent == 2047 {
        __fmt_not_finite(low != 0u64, is_negative, &buf)
    } else if exponent == 0 {
        __fmt_shortest(is_negative, low, -1074, false, &buf)
    } else {
        __fmt_shortest(is_negative, low | 0x10000000000000u64, exponent - 1075, low == 0u64 && exponent > 1, &buf)
    }
}

fn __fmt_f32_shortest(x: f32, inout buf: String) {
    let v = x
    let bits = unsafe { ptr_of(&v).cast[u32]().read() }.to_u64()
    let low = bits & 0x7FFFFFu64
    let exponent = (bits >> 23u64 & 255u64).wrapping_to_i64()
    let is_negative = bits >> 31u64 == 1u64
    if exponent == 255 {
        __fmt_not_finite(low != 0u64, is_negative, &buf)
    } else if exponent == 0 {
        __fmt_shortest(is_negative, low, -149, false, &buf)
    } else {
        __fmt_shortest(is_negative, low | 0x800000u64, exponent - 150, low == 0u64 && exponent > 1, &buf)
    }
}

// --- Numbers from text ---

/// Digits from `at` on: `value` with them behind it, wrapped if they are too many, and the index
/// after the last one.
fn __scan_digits(p: *u8, from: usize, n: usize, first: u64) -> (u64, usize) {
    var (value, i) = (first, from)
    while i + 8usize <= n {
        let (digits, count) = __bytes_word(p, i).leading_digits()
        value = value.wrapping_mul(__pow10_u64(count)).wrapping_add(digits)
        i += count
        if count < 8usize {
            return (value, i)
        }
    }
    while i < n {
        let digit = __ptr_read[u8](p, i).wrapping_sub(48u8)
        if digit > 9u8 {
            break
        }
        value = value.wrapping_mul(10u64).wrapping_add(digit.to_u64())
        i += 1usize
    }
    (value, i)
}

/// `m * 10^e`, rounded once. `None` where that takes more than what is done here.
fn __f64_from_decimal(m_in: u64, e_in: i64) -> Option[f64] {
    var (m, e) = (m_in, e_in)
    if m == 0u64 || e < -344 {
        return Some(0.0)
    }
    if e > 308 {
        return Some(__f64_from_bits(0x7FF0000000000000u64))
    }
    if m > 9007199254740992u64 {
        // Zeros at the end, as in `2.50000000000000000`.
        while m % 10u64 == 0u64 {
            m = m / 10u64
            e += 1
        }
    }
    if m <= 9007199254740992u64 && e >= -22 && e <= 22 {
        // Both are exact, so the result is rounded once.
        let powers: Array[f64, 32] = [
            1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18,
            1e19, 1e20, 1e21, 1e22, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ]
        let x = m.wrapping_to_i64().to_f64()
        return Some(if e < 0 { x / powers[(0 - e).wrapping_to_usize() & 31usize] } else { x * powers[e.wrapping_to_usize() & 31usize] })
    }
    if e > 308 {
        return Some(__f64_from_bits(0x7FF0000000000000u64))
    }
    if e < -342 {
        return None
    }
    if e == 0 {
        return Some(m.to_f64())
    }
    let (t1, t0) = __pow10_128_raw(e)
    let lz = __clz_u64(m)
    let w = m << lz
    var prod = w.to_u128() * t1.to_u128()
    var z_hi = (prod >> 64u128).wrapping_to_u64()
    if (z_hi & 0x1FFu64) == 0x1FFu64 {
        let lower = w.to_u128() * t0.to_u128()
        prod = prod + (lower >> 64u128)
        z_hi = (prod >> 64u128).wrapping_to_u64()
        if (z_hi & 0x1FFu64) == 0x1FFu64 && prod.wrapping_to_u64() == 0xFFFFFFFFFFFFFFFFu64 {
            return None
        }
    }
    let top_bit = z_hi >> 63u64
    let shift = top_bit + 9u64
    let mant = z_hi >> shift
    if (mant & 1u64) == 1u64 && (z_hi & ((1u64 << shift) - 1u64)) == 0u64 {
        return None
    }
    var mant2 = (mant + 1u64) >> 1u64
    var bin_exp = ((e * 217706) >> 16) - lz.wrapping_to_i64() + top_bit.wrapping_to_i64() + 1086
    if mant2 >= 0x20000000000000u64 {
        mant2 = mant2 >> 1u64
        bin_exp += 1
    }
    if bin_exp <= 0 || bin_exp >= 2047 {
        return None
    }
    Some(__f64_from_bits((bin_exp.wrapping_to_u64() << 52u64) | (mant2 & 0xFFFFFFFFFFFFFu64)))
}

// A whole number in words of 32 bits, the lowest first and the highest not 0.

fn __words_mul(inout words: List[u32], by: u64, add: u64) {
    var carry = add
    for i in 0usize..words.len() {
        let v = words[i].to_u64() * by + carry
        words[i] = v.wrapping_to_u32()
        carry = v >> 32u64
    }
    if carry != 0u64 {
        words.push(carry.wrapping_to_u32())
    }
}

fn __words_mul_pow10(inout words: List[u32], n: usize) {
    var left = n
    while left > 0usize {
        let some = if left < 9usize { left } else { 9usize }
        __words_mul(&words, __pow10_u64(some), 0u64)
        left -= some
    }
}

fn __words_bits(words: List[u32]) -> usize {
    let n = words.len
    if n == 0usize { 0usize } else { n * 32usize + 32usize - __clz_u64(__ptr_read[u32](words.ptr, n - 1usize).to_u64()).to_usize() }
}

fn __words_shift(inout words: List[u32], n: usize) {
    __words_mul(&words, 1u64 << (n % 32usize).to_u64(), 0u64)
    let more = n / 32usize
    let len = words.len
    words.reserve(more)
    __ptr_copy[u32](words.ptr, __ptr_offset[u32](words.ptr, more), len)
    for i in 0usize..more {
        __ptr_write[u32](words.ptr, i, 0u32)
    }
    words.len = len + more
}

/// Takes `b` from `a` if it is not larger.
fn __words_take(inout a: List[u32], b: List[u32]) -> bool {
    var n = a.len
    if n != b.len {
        if n < b.len {
            return false
        }
    } else {
        var i = n
        while i > 0usize && __ptr_read[u32](a.ptr, i - 1usize) == __ptr_read[u32](b.ptr, i - 1usize) {
            i -= 1usize
        }
        if i > 0usize && __ptr_read[u32](a.ptr, i - 1usize) < __ptr_read[u32](b.ptr, i - 1usize) {
            return false
        }
    }
    var borrow = 0u64
    for i in 0usize..n {
        let y = (if i < b.len { __ptr_read[u32](b.ptr, i).to_u64() } else { 0u64 }) + borrow
        let x = __ptr_read[u32](a.ptr, i).to_u64()
        __ptr_write[u32](a.ptr, i, x.wrapping_sub(y).wrapping_to_u32())
        borrow = (x < y).to_u8().to_u64()
    }
    while n > 0usize && __ptr_read[u32](a.ptr, n - 1usize) == 0u32 {
        n -= 1usize
    }
    a.len = n
    true
}

/// The number whose digits, with a point or not, are the `n` bytes at `p`, times 10 to the power of `e`
/// if there is no point. Exact for each, and slow.
@cold
fn __f64_exact(p: *u8, n: usize, e: i64) -> f64 {
    // No middle between two values has more than 767 digits. Of those behind 800 it only counts if
    // one is not 0.
    var top = List[u32].new()
    var count: usize = 0usize
    var exponent = e
    var has_more = false
    for i in 0usize..n {
        let digit = __ptr_read[u8](p, i).wrapping_sub(48u8)
        if digit > 9u8 || (digit == 0u8 && count == 0usize) {
            continue
        }
        if count < 800usize {
            if top.is_empty() { top.push(digit.to_u32()) } else { __words_mul(&top, 10u64, digit.to_u64()) }
            count += 1usize
        } else {
            has_more = has_more || digit != 0u8
            exponent += 1
        }
    }
    if has_more {
        __words_mul(&top, 10u64, 1u64)
        count += 1usize
        exponent -= 1
    }
    // The value is below 10^size, and at least a tenth of that.
    let size = count.wrapping_to_i64() + exponent
    if count == 0usize || size < -330 {
        return 0.0
    }
    if size > 320 {
        return __f64_from_bits(0x7FF0000000000000u64)
    }
    __f64_exact_words(&top, exponent)
}

@cold
@noinline
fn __f64_exact_decimal(m: u64, e: i64) -> f64 {
    if m == 0u64 || e < -344 {
        return 0.0
    }
    if e > 308 {
        return __f64_from_bits(0x7FF0000000000000u64)
    }
    var top = List[u32].with_capacity(2usize)
    top.push(m.wrapping_to_u32())
    let hi = (m >> 32u64).wrapping_to_u32()
    if hi != 0u32 {
        top.push(hi)
    }
    __f64_exact_words(&top, e)
}

fn __f64_exact_words(inout top: List[u32], exponent: i64) -> f64 {
    var bottom = List[u32].new()
    bottom.push(1u32)
    if exponent < 0 {
        __words_mul_pow10(&bottom, (0 - exponent).wrapping_to_usize())
    } else {
        __words_mul_pow10(&top, exponent.wrapping_to_usize())
    }
    // Both with the same number of bits, so that `top / bottom` is between 1/2 and 2.
    let (a, b) = (__words_bits(top), __words_bits(bottom))
    if a < b { __words_shift(&top, b - a) } else { __words_shift(&bottom, a - b) }
    var highest = a.wrapping_to_i64() - b.wrapping_to_i64()
    var bits = 0u64
    var is_first = true
    while bits >> 63u64 == 0u64 {
        let one = __words_take(&top, bottom).to_u8().to_u64()
        if is_first && one == 0u64 {
            highest -= 1
        }
        is_first = false
        bits = bits << 1u64 | one
        __words_mul(&top, 2u64, 0u64)
    }
    if highest > 1023 {
        return __f64_from_bits(0x7FF0000000000000u64)
    }
    // Below 2^-1022 fewer bits are kept.
    let drop = if highest >= -1022 { 12u128 } else { (12 - 1022 - highest).wrapping_to_u128() }
    if drop > 65u128 {
        return 0.0
    }
    let all = bits.to_u128() << 1u128 | (!top.is_empty()).to_u8().to_u128()
    var kept = (all >> drop).wrapping_to_u64()
    let left = all & ((1u128 << drop) - 1u128)
    let half = 1u128 << (drop - 1u128)
    if left > half || (left == half && kept & 1u64 == 1u64) {
        kept += 1u64
    }
    // One that is rounded up to the next power of 2 carries into the exponent.
    __f64_from_bits(if highest >= -1022 { ((highest + 1022).wrapping_to_u64() << 52u64) + kept } else { kept })
}

/// For more than 19 digits, with a point or not, times 10 to the power of `e` if there is no point:
/// `None` if the first 19 do not decide what the nearest value is.
fn __f64_from_first_digits(p: *u8, from: usize, end: usize, e: i64) -> Option[f64] {
    var value = 0u64
    var exponent = e
    for i in from..end {
        let digit = __ptr_read[u8](p, i).wrapping_sub(48u8)
        if digit <= 9u8 {
            if value < 1000000000000000000u64 {
                value = value * 10u64 + digit.to_u64()
            } else {
                exponent += 1
            }
        }
    }
    let least = __f64_from_decimal(value, exponent)?
    if __f64_from_decimal(value + 1u64, exponent)? == least { Some(least) } else { None }
}

/// `inf`, `infinity` or `nan`, in small or large letters.
@cold
fn __f64_by_name(p: *u8, n: usize) -> Option[f64] {
    let name = String.from_str(__str_from_raw(p, n)).lowercased()
    if name.as_str() == "inf" || name.as_str() == "infinity" {
        Some(__f64_from_bits(0x7FF0000000000000u64))
    } else if name.as_str() == "nan" {
        Some(__f64_from_bits(0x7FF8000000000000u64))
    } else {
        None
    }
}

impl f64 {
    /// The nearest `f64` to `mantissa * 10^exponent` (round half to even); `0.0` or infinite outside the range.
    pub fn from_decimal(mantissa: u64, exponent: i64) -> f64 {
        match __f64_from_decimal(mantissa, exponent) {
            Some(x) => x,
            None => __f64_exact_decimal(mantissa, exponent),
        }
    }

    /// The number of all of `s`, with spaces around it or not: `-12`, `.5`, `1.25e-3`, `inf`, `nan`. The
    /// nearest `f64`; one that is too large is infinite.
    pub fn try_parse(s: Slice[u8]) -> Option[f64] {
        let p = __slice_raw_ptr[u8](s)
        var n = s.len()
        var i = __skip_ascii_ws(p, 0usize, n)
        while n > i && __is_ascii_ws(__ptr_read[u8](p, n - 1usize)) {
            n -= 1usize
        }
        let sign = if i < n { __ptr_read[u8](p, i) } else { 0u8 }
        if sign == 45u8 || sign == 43u8 {
            i += 1usize
        }
        let start = i
        let (whole, point) = __scan_digits(p, i, n, 0u64)
        var (value, end) = (whole, point)
        var digits = point - start
        var exponent: i64 = 0
        if point < n && __ptr_read[u8](p, point) == 46u8 {
            let (all, behind_all) = __scan_digits(p, point + 1usize, n, whole)
            value = all
            end = behind_all
            let behind = end - point - 1usize
            digits += behind
            exponent = 0 - behind.wrapping_to_i64()
        }
        if digits == 0usize {
            let x = __f64_by_name(__ptr_offset[u8](p, start), n - start)?
            return Some(if sign == 45u8 { -x } else { x })
        }
        let last_digit = end
        if end < n && (__ptr_read[u8](p, end) | 32u8) == 101u8 {
            let mark = if end + 1usize < n { __ptr_read[u8](p, end + 1usize) } else { 0u8 }
            let from = if mark == 45u8 || mark == 43u8 { end + 2usize } else { end + 1usize }
            var at = from
            var e: i64 = 0
            while at < n && __ptr_read[u8](p, at).wrapping_sub(48u8) <= 9u8 {
                // More digits do not change the result: it is 0 or infinite.
                if e < 100000000000000000 {
                    e = e * 10 + __ptr_read[u8](p, at).wrapping_sub(48u8).to_i64()
                }
                at += 1usize
            }
            if at == from {
                return None
            }
            exponent += if mark == 45u8 { 0 - e } else { e }
            end = at
        }
        if end != n {
            return None
        }
        // 19 digits always fit.
        let x = if digits <= 19usize { __f64_from_decimal(value, exponent) } else { __f64_from_first_digits(p, start, last_digit, exponent) }
        let x = match x {
            Some(x) => x,
            None => __f64_exact(__ptr_offset[u8](p, start), last_digit - start, exponent),
        }
        Some(if sign == 45u8 { -x } else { x })
    }
}

impl Str {
    pub fn try_parse_f64(self) -> Option[f64] {
        f64.try_parse(self.as_bytes())
    }
}

impl String {
    pub fn try_parse_f64(self) -> Option[f64] {
        f64.try_parse(self.as_bytes())
    }
}
