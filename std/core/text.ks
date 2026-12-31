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

/// The upper 128 bits of 10 to the power of `k`, from -292 to 324. One more if that leaves something out.
fn __pow10_u128(k: i64) -> u128 {
    // 10^k is 10^(20 * (i - 15)) * 10^r. The first is in the tables, as 192 bits rounded down.
    let high: Array[u64, 32] = [
        0xAB70FE17C79AC6CAu64, 0xE858AD248F5C22C9u64, 0x9D71AC8FADA6C9B5u64, 0xD5605FCDCF32E1D6u64,
        0x9096EA6F3848984Fu64, 0xC3F490AA77BD60FCu64, 0x84C8D4DFD2C63F3Bu64, 0xB3F4E093DB73A093u64,
        0xF3E2F893DEC3F126u64, 0xA54394FE1EEDB8FEu64, 0xDFF9772470297EBDu64, 0x97C560BA6B0919A5u64,
        0xCDB02555653131B6u64, 0x8B61313BBABCE2C6u64, 0xBCE5086492111AEAu64, 0x8000000000000000u64,
        0xAD78EBC5AC620000u64, 0xEB194F8E1AE525FDu64, 0x9F4F2726179A2245u64, 0xD7E77A8F87DAF7FBu64,
        0x924D692CA61BE758u64, 0xC646D63501A1511Du64, 0x865B86925B9BC5C2u64, 0xB616A12B7FE617AAu64,
        0xF6C69A72A3989F5Bu64, 0xA738C6BEBB12D16Cu64, 0xE2A0B5DC971F303Au64, 0x9991A6F3D6BF1765u64,
        0xD01FEF10A657842Cu64, 0x8D07E33455637EB2u64, 0xBF21E44003ACDD2Cu64, 0x81842F29F2CCE375u64,
    ]
    let middle: Array[u64, 32] = [
        0x6DBD630A48AAF406u64, 0xD1B3400F8F9CFF68u64, 0x6F773FC3603DB4A9u64, 0xFB1E4A9A90880A64u64,
        0x3FF0D2C85DEF7621u64, 0xBEDBFC4411068A9Cu64, 0x29ECD9F40041E073u64, 0x59ED216765690F56u64,
        0x5A89DBA3C3EFCCFAu64, 0xC2974EB4EE658828u64, 0x59787E2B93BC56F7u64, 0xDCCD879FC967D41Au64,
        0x3792F412CB06794Du64, 0x2323AC4B3B3DA015u64, 0x88F4BB1CA6BCF584u64, 0x0000000000000000u64,
        0x0000000000000000u64, 0x5DCFAB0800000000u64, 0x01D762422C946590u64, 0xDC33745EC97BE906u64,
        0x593C2626705F9C56u64, 0xB281E1FD541501B8u64, 0x0B8A2392BA45A9B2u64, 0x577B986B314D6009u64,
        0x8AAD549E57273D45u64, 0xB428F8AC016561DBu64, 0x2E44AE64840FD61Du64, 0xACCA6DA1E0A8EF29u64,
        0x2D2B7569B0432D85u64, 0xDB0B487B6423E1E8u64, 0xE0470A63E6BD56C3u64, 0xE6A1158300D46640u64,
    ]
    let low: Array[u64, 32] = [
        0x8CC946F70D834E0Bu64, 0xF910F9F648232F14u64, 0x463D96FF273DC67Du64, 0xEB30854F603DA8FCu64,
        0x94BF6773709BDDABu64, 0xF7954E1CEA8679B1u64, 0x75A99F7943138E73u64, 0x8FE5B452E6B166CDu64,
        0xD8ECB58659BE9C90u64, 0x9F36C7501C2FFA80u64, 0x40626443927A9C5Bu64, 0x021DA8C6F15375A1u64,
        0x256BFA5628F185F9u64, 0x3B62BE7BC1A0042Bu64, 0x181EA8059F76532Au64, 0x0000000000000000u64,
        0x0000000000000000u64, 0x0000000000000000u64, 0xD910000000000000u64, 0x3298E889D933B040u64,
        0x72047108D3E55592u64, 0xBFC0BA97646C0C8Fu64, 0x5C6658D409FB8BF7u64, 0x2381CF8591999D63u64,
        0x0E4709B7DB8059DCu64, 0x40A0F74CDA221398u64, 0xE028965C3F580ABCu64, 0x036EE4519D59A838u64,
        0x05FF7CAF730B919Du64, 0x7EC63730F500B406u64, 0x52522C084FC8E10Eu64, 0x21CEB9EC7B8C62EDu64,
    ]
    let i = (k + 300).wrapping_to_usize() / 20usize
    let r = __pow10_u64((k + 300).wrapping_to_usize() % 20usize)
    let by = (r << __clz_u64(r)).to_u128()
    let rest = middle[i & 31usize].to_u128() * by + (low[i & 31usize].to_u128() * by >> 64u128)
    let top = high[i & 31usize].to_u128() * by + (rest >> 64u128)
    // The first bit is a 1, or else the second one is.
    let bits = if top >> 127u128 == 1u128 { top } else { top << 1u128 | (rest >> 63u128 & 1u128) }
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
    // 9 to 17 digits written once at `at + 1`, then placed with `.` or `0.000...` without division.
    let is_17 = digits >= 10000000000000000u64
    let high = digits / 100000000u64
    let top = __digits_word(if is_17 { digits / 10000000000000000u64 } else { high })
    let zeros = __ctz_u64(top) & 56u64
    let n0 = 8usize - (zeros >> 3u64).to_usize()
    __put_word(p, at + 1usize, (top | 0x3030303030303030u64) >> zeros)
    var len = n0
    if is_17 {
        __put_word(p, at + 1usize + len, __digits_word(high % 100000000u64) | 0x3030303030303030u64)
        len += 8usize
    }
    __put_word(p, at + 1usize + len, __digits_word(digits % 100000000u64) | 0x3030303030303030u64)
    len += 8usize
    let whole = len.wrapping_to_i64() + k
    if k < 0 && whole > 0 && whole <= 16 {
        let w = whole.wrapping_to_usize()
        var j = 0usize
        if w >= 8usize {
            __put_word(p, at, __bytes_word(p, at + 1usize))
            j = 8usize
        }
        while j < w {
            __ptr_write[u8](p, at + j, __ptr_read[u8](p, at + j + 1usize))
            j += 1usize
        }
        __ptr_write[u8](p, at + w, 46u8)
        buf.buf.len = at + len + 1usize
        return
    }
    if k >= 0 && whole <= 16 {
        let b0 = __bytes_word(p, at + 1usize)
        let b1 = __bytes_word(p, at + 9usize)
        __put_word(p, at, b0)
        __put_word(p, at + 8usize, b1)
        __put_word(p, at + len, 0x3030303030303030u64)
        buf.buf.len = at + whole.wrapping_to_usize()
        return
    }
    if whole >= -4 && whole <= 0 {
        let b0 = __bytes_word(p, at + 1usize)
        let b1 = __bytes_word(p, at + 9usize)
        let b2 = __ptr_read[u8](p, at + 17usize)
        __put_word(p, at, 0x3030303030302E30u64)
        let lead = (2 - whole).wrapping_to_usize()
        __put_word(p, at + lead, b0)
        __put_word(p, at + lead + 8usize, b1)
        __ptr_write[u8](p, at + lead + 16usize, b2)
        buf.buf.len = at + lead + len
        return
    }
    __ptr_write[u8](p, at, __ptr_read[u8](p, at + 1usize))
    __ptr_write[u8](p, at + 1usize, 46u8)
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
    if m == 0u64 || e < -342 {
        return Some(0.0)
    }
    if e > 308 {
        return Some(__f64_from_bits(0x7FF0000000000000u64))
    }
    if e == 0 {
        return Some(m.to_f64())
    }
    // 10^e is 10^(20 * (k - 18)) * 10^r. The first is in the tables, as 128 bits rounded down.
    let high: Array[u64, 64] = [
        0x89BF722840327F82u64, 0xBAAEE17FA23EBF76u64, 0xFD00B897478238D0u64, 0xAB70FE17C79AC6CAu64,
        0xE858AD248F5C22C9u64, 0x9D71AC8FADA6C9B5u64, 0xD5605FCDCF32E1D6u64, 0x9096EA6F3848984Fu64,
        0xC3F490AA77BD60FCu64, 0x84C8D4DFD2C63F3Bu64, 0xB3F4E093DB73A093u64, 0xF3E2F893DEC3F126u64,
        0xA54394FE1EEDB8FEu64, 0xDFF9772470297EBDu64, 0x97C560BA6B0919A5u64, 0xCDB02555653131B6u64,
        0x8B61313BBABCE2C6u64, 0xBCE5086492111AEAu64, 0x8000000000000000u64, 0xAD78EBC5AC620000u64,
        0xEB194F8E1AE525FDu64, 0x9F4F2726179A2245u64, 0xD7E77A8F87DAF7FBu64, 0x924D692CA61BE758u64,
        0xC646D63501A1511Du64, 0x865B86925B9BC5C2u64, 0xB616A12B7FE617AAu64, 0xF6C69A72A3989F5Bu64,
        0xA738C6BEBB12D16Cu64, 0xE2A0B5DC971F303Au64, 0x9991A6F3D6BF1765u64, 0xD01FEF10A657842Cu64,
        0x8D07E33455637EB2u64, 0xBF21E44003ACDD2Cu64, 0x0000000000000000u64, 0x0000000000000000u64,
        0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64,
        0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64,
    ]
    let low: Array[u64, 64] = [
        0x16A7853CE21F945Fu64, 0x5D79BCF00D2DF649u64, 0x8920B098955522B4u64, 0x6DBD630A48AAF406u64,
        0xD1B3400F8F9CFF68u64, 0x6F773FC3603DB4A9u64, 0xFB1E4A9A90880A64u64, 0x3FF0D2C85DEF7621u64,
        0xBEDBFC4411068A9Cu64, 0x29ECD9F40041E073u64, 0x59ED216765690F56u64, 0x5A89DBA3C3EFCCFAu64,
        0xC2974EB4EE658828u64, 0x59787E2B93BC56F7u64, 0xDCCD879FC967D41Au64, 0x3792F412CB06794Du64,
        0x2323AC4B3B3DA015u64, 0x88F4BB1CA6BCF584u64, 0x0000000000000000u64, 0x0000000000000000u64,
        0x5DCFAB0800000000u64, 0x01D762422C946590u64, 0xDC33745EC97BE906u64, 0x593C2626705F9C56u64,
        0xB281E1FD541501B8u64, 0x0B8A2392BA45A9B2u64, 0x577B986B314D6009u64, 0x8AAD549E57273D45u64,
        0xB428F8AC016561DBu64, 0x2E44AE64840FD61Du64, 0xACCA6DA1E0A8EF29u64, 0x2D2B7569B0432D85u64,
        0xDB0B487B6423E1E8u64, 0xE0470A63E6BD56C3u64, 0x0000000000000000u64, 0x0000000000000000u64,
        0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64,
        0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64,
    ]
    let k = (e + 360).wrapping_to_usize() / 20usize
    let r = (e + 360).wrapping_to_usize() % 20usize
    let (t1, t0) = (high[k & 63usize].to_u128(), low[k & 63usize].to_u128())
    let up = __clz_u64(m)
    let more = __clz_u64(__pow10_u64(r))
    // Exact, and at least 2^126.
    let a = (m << up).to_u128() * (__pow10_u64(r) << more).to_u128()
    let (a1, a0) = (a >> 64u128, a & 0xFFFFFFFFFFFFFFFFu128)
    // The upper half of the product with the table, at most 4 too small.
    let product = a1 * t1 + (a1 * t0 >> 64u128) + (a0 * t1 >> 64u128)
    if product.wrapping_to_u64().wrapping_add(8u64) < 16u64 {
        // Perhaps nothing is behind the upper 64 bits, or one more belongs to them.
        return None
    }
    // 63 bits. The lowest one says that something follows.
    let x = ((product >> 65u128).wrapping_to_u64() | 1u64).wrapping_to_i64().to_f64()
    let table_exponent = (((k.wrapping_to_i64() - 18) * 20 * 217706) >> 16) - 127
    let exponent = 193 - (up + more).wrapping_to_i64() + table_exponent
    if exponent > 1000 {
        return Some(__f64_from_bits(0x7FF0000000000000u64))
    }
    if exponent < -1080 {
        // The result has fewer bits, so it must not be rounded to 53 before.
        return None
    }
    Some(if exponent < 0 { x * __f64_pow2(-64) * __f64_pow2(exponent + 64) } else { x * __f64_pow2(exponent) })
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
