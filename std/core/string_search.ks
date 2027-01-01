// Byte comparison, string search, splitting, replacing, and joining.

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

impl [T: __Text] List[T] {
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
