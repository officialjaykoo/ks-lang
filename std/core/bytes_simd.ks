// Functions over bytes, in vectors of `__BYTE_LANES`.
// - The end of the bytes, where there is no full vector left, is one vector that overlaps the last
//   one: both are read before one is written.
// - A table of 256 is 16 lookups of 16 entries. Only the rows that change a byte are looked up, and
//   the result is the byte `^` what the lookups give. A table that changes letters has 2 or 4 rows.

/// 32 for AVX2. `__bytes_reversed` has one order of lanes for each width.
comptime let __BYTE_LANES: usize = 32

/// With fewer bytes, one lookup in memory per byte is faster: for 8 rows at most, and for more.
comptime let __BYTE_MAP_MIN: usize = 256
comptime let __BYTE_MAP_MIN_ALL: usize = 1024

unsafe fn __bytes_load[comptime N: usize](p: *u8, at: usize) -> Simd[u8, N] {
    Simd[u8, N].load_unchecked(__slice_from_raw[u8](__ptr_offset[u8](p, at), N), 0usize)
}

unsafe fn __bytes_store[comptime N: usize](v: Simd[u8, N], p: *u8, at: usize) {
    var to = __slice_mut_from_raw[u8](__ptr_offset[u8](p, at), N)
    v.store_unchecked(&to, 0usize)
}

fn __bytes_reversed[comptime N: usize](v: Simd[u8, N]) -> Simd[u8, N] {
    if N == 16usize {
        v.shuffle(15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0)
    } else {
        v.shuffle(
            31, 30, 29, 28, 27, 26, 25, 24, 23, 22, 21, 20, 19, 18, 17, 16,
            15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0,
        )
    }
}

type __ByteRows {
    // The rows that change a byte, as `16 * row` and `table[i] ^ i`; the row twice. The others are 0,
    // which changes nothing.
    start: Array[Simd[u8, __BYTE_LANES], 16],
    change: Array[Simd[u8, __BYTE_LANES], 16],
    len: usize,
}

// `len` is 17 if there are more than `most`.
fn __byte_rows(table: Array[u8, 256], most: usize) -> __ByteRows requires most <= 16usize {
    let zero = Simd[u8, __BYTE_LANES].splat(0u8)
    let none = Simd[u8, 16].splat(0u8)
    let lane = Simd[u8, 16].from(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15)
    var rows = __ByteRows(start: Array.filled(zero), change: Array.filled(zero), len: 0usize)
    for row in 0usize..16usize {
        // All before this one change a byte.
        let start = (row * 16usize).wrapping_to_u8()
        let change = Simd[u8, 16].load(table, row * 16usize) ^ (lane + Simd[u8, 16].splat(start))
        if (change != none).any() {
            if rows.len >= most {
                rows.len = 17usize
                break
            }
            var twice: Array[u8, __BYTE_LANES] = Array.filled(0u8)
            for at in 0usize..__BYTE_LANES / 16usize {
                change.store(&twice, at * 16usize)
            }
            rows.start[rows.len] = Simd[u8, __BYTE_LANES].splat(start)
            rows.change[rows.len] = Simd[u8, __BYTE_LANES].load(twice, 0usize)
            rows.len += 1usize
        }
    }
    rows
}

// With the first `ROWS` rows.
fn __byte_rows_map[comptime ROWS: usize](v: Simd[u8, __BYTE_LANES], rows: __ByteRows) -> Simd[u8, __BYTE_LANES] {
    var out = v
    for r in 0usize..16usize {
        if r < ROWS {
            out = out ^ rows.change[r].table_lookup_16(v - rows.start[r])
        }
    }
    out
}

unsafe fn __bytes_map_rows[comptime ROWS: usize](p: *u8, n: usize, rows: __ByteRows) {
    let last = __byte_rows_map[ROWS](__bytes_load[__BYTE_LANES](p, n - __BYTE_LANES), rows)
    var i = 0usize
    while i + __BYTE_LANES <= n {
        __bytes_store[__BYTE_LANES](__byte_rows_map[ROWS](__bytes_load[__BYTE_LANES](p, i), rows), p, i)
        i += __BYTE_LANES
    }
    __bytes_store[__BYTE_LANES](last, p, n - __BYTE_LANES)
}

// For long input. `false`: not worth it, nothing is done.
@noinline
fn __bytes_map_far(p: *u8, n: usize, table: Array[u8, 256]) -> bool {
    let rows = __byte_rows(table, if n < __BYTE_MAP_MIN_ALL { 8usize } else { 16usize })
    if rows.len > 16usize {
        return false
    }
    unsafe {
        if rows.len <= 2usize {
            __bytes_map_rows[2](p, n, rows)
        } else if rows.len <= 4usize {
            __bytes_map_rows[4](p, n, rows)
        } else if rows.len <= 8usize {
            __bytes_map_rows[8](p, n, rows)
        } else {
            __bytes_map_rows[16](p, n, rows)
        }
    }
    true
}

fn __bytes_map(p: *u8, n: usize, table: Array[u8, 256]) {
    if n < __BYTE_MAP_MIN || !__bytes_map_far(p, n, table) {
        for i in 0usize..n {
            __ptr_write[u8](p, i, table[__ptr_read[u8](p, i).to_usize()])
        }
    }
}

@noinline
fn __bytes_reverse(p: *u8, n: usize) {
    var lo = 0usize
    var left = n
    unsafe {
        while left >= 2usize * __BYTE_LANES {
            let a = __bytes_load[__BYTE_LANES](p, lo)
            let b = __bytes_load[__BYTE_LANES](p, lo + left - __BYTE_LANES)
            __bytes_store[__BYTE_LANES](__bytes_reversed[__BYTE_LANES](b), p, lo)
            __bytes_store[__BYTE_LANES](__bytes_reversed[__BYTE_LANES](a), p, lo + left - __BYTE_LANES)
            lo += __BYTE_LANES
            left -= 2usize * __BYTE_LANES
        }
        if left >= __BYTE_LANES {
            __bytes_reverse_ends[__BYTE_LANES](p, lo, left)
            return
        }
        if left >= 16usize {
            __bytes_reverse_ends[16](p, lo, left)
            return
        }
    }
    while left >= 2usize {
        let a = __ptr_read[u8](p, lo)
        __ptr_write[u8](p, lo, __ptr_read[u8](p, lo + left - 1usize))
        __ptr_write[u8](p, lo + left - 1usize, a)
        lo += 1usize
        left -= 2usize
    }
}

// From `N` to `2 * N` bytes.
unsafe fn __bytes_reverse_ends[comptime N: usize](p: *u8, at: usize, n: usize) {
    let a = __bytes_load[N](p, at)
    let b = __bytes_load[N](p, at + n - N)
    __bytes_store[N](__bytes_reversed[N](b), p, at)
    __bytes_store[N](__bytes_reversed[N](a), p, at + n - N)
}

// For `n >= __BYTE_LANES`. The last two vectors may overlap.
unsafe fn __bytes_reverse_map_rows[comptime ROWS: usize](p: *u8, n: usize, table: Array[u8, 256], rows: __ByteRows) {
    var lo = 0usize
    var left = n
    while left >= __BYTE_LANES {
        let a = __bytes_reversed[__BYTE_LANES](__bytes_load[__BYTE_LANES](p, lo))
        let b = __bytes_reversed[__BYTE_LANES](__bytes_load[__BYTE_LANES](p, lo + left - __BYTE_LANES))
        __bytes_store[__BYTE_LANES](__byte_rows_map[ROWS](b, rows), p, lo)
        __bytes_store[__BYTE_LANES](__byte_rows_map[ROWS](a, rows), p, lo + left - __BYTE_LANES)
        if left <= 2usize * __BYTE_LANES {
            return
        }
        lo += __BYTE_LANES
        left -= 2usize * __BYTE_LANES
    }
    __bytes_reverse_map_each(p, lo, left, table)
}

fn __bytes_reverse_map_each(p: *u8, at: usize, n: usize, table: Array[u8, 256]) {
    var lo = at
    var left = n
    while left >= 2usize {
        let a = table[__ptr_read[u8](p, lo).to_usize()]
        __ptr_write[u8](p, lo, table[__ptr_read[u8](p, lo + left - 1usize).to_usize()])
        __ptr_write[u8](p, lo + left - 1usize, a)
        lo += 1usize
        left -= 2usize
    }
    if left == 1usize {
        __ptr_write[u8](p, lo, table[__ptr_read[u8](p, lo).to_usize()])
    }
}

// For long input. `false`: not worth it, nothing is done.
@noinline
fn __bytes_reverse_map_far(p: *u8, n: usize, table: Array[u8, 256]) -> bool {
    let rows = __byte_rows(table, if n < __BYTE_MAP_MIN_ALL { 8usize } else { 16usize })
    if rows.len > 16usize {
        return false
    }
    unsafe {
        if rows.len <= 2usize {
            __bytes_reverse_map_rows[2](p, n, table, rows)
        } else if rows.len <= 4usize {
            __bytes_reverse_map_rows[4](p, n, table, rows)
        } else if rows.len <= 8usize {
            __bytes_reverse_map_rows[8](p, n, table, rows)
        } else {
            __bytes_reverse_map_rows[16](p, n, table, rows)
        }
    }
    true
}

fn __bytes_reverse_map(p: *u8, n: usize, table: Array[u8, 256]) {
    if n < __BYTE_MAP_MIN || !__bytes_reverse_map_far(p, n, table) {
        __bytes_reverse_map_each(p, 0usize, n, table)
    }
}

/// The index of the first `b` from `from` on, or `n` if there is none.
fn __bytes_find(p: *u8, from: usize, n: usize, b: u8) -> usize {
    var i = from
    unsafe {
        let wanted = Simd[u8, __BYTE_LANES].splat(b)
        while i + __BYTE_LANES <= n {
            let hits = (__bytes_load[__BYTE_LANES](p, i) == wanted).to_bitmask()
            if hits != 0u64 {
                return i + hits.trailing_zeros().to_usize()
            }
            i += __BYTE_LANES
        }
        // None in the vectors before, so the first hit in the last one is behind them.
        if n >= from + __BYTE_LANES && i < n {
            let hits = (__bytes_load[__BYTE_LANES](p, n - __BYTE_LANES) == wanted).to_bitmask()
            return if hits != 0u64 { n - __BYTE_LANES + hits.trailing_zeros().to_usize() } else { n }
        }
        if i + 16usize <= n {
            let hits = (__bytes_load[16](p, i) == Simd[u8, 16].splat(b)).to_bitmask()
            if hits != 0u64 {
                return i + hits.trailing_zeros().to_usize()
            }
            i += 16usize
        }
    }
    while i < n && __ptr_read[u8](p, i) != b {
        i += 1usize
    }
    i
}

// Only for `T = u8`.
trait __Byte {}
impl __Byte for u8 {}

impl [T: __Byte] Slice[T] {
    /// The index of the first `b`.
    pub fn find_byte(self, b: u8) -> Option[usize] {
        let at = __bytes_find(__slice_raw_ptr[T](self).cast[u8](), 0usize, self.len(), b)
        if at < self.len() { __some_within(at, 1usize, self.len()) } else { None }
    }
}

impl [T: __Byte] SliceMut[T] {
    /// `table[b]` in place of each byte `b`.
    pub fn map_bytes(self, table: Array[u8, 256]) {
        __bytes_map(__slice_mut_raw_ptr[T](self).cast[u8](), self.len(), table)
    }

    /// `map_bytes` and `reverse` in one pass.
    pub fn reverse_map_bytes(self, table: Array[u8, 256]) {
        __bytes_reverse_map(__slice_mut_raw_ptr[T](self).cast[u8](), self.len(), table)
    }
}

impl [T] SliceMut[T] {
    /// The last element first.
    pub fn reverse(self) {
        __reverse[T](__slice_mut_raw_ptr[T](self), self.len())
    }
}

fn __reverse[T](p: *T, n: usize) {
    if __mem_size_of[T]() == 1usize {
        __bytes_reverse(p.cast[u8](), n)
        return
    }
    for i in 0usize..n / 2usize {
        let a = __ptr_read[T](p, i)
        __ptr_write[T](p, i, __ptr_read[T](p, n - 1usize - i))
        __ptr_write[T](p, n - 1usize - i, move a)
    }
}

impl Bytes {
    pub fn reverse(inout self) {
        self.data.reverse()
    }

    pub fn map_bytes(inout self, table: Array[u8, 256]) {
        __bytes_map(self.data.ptr, self.data.len, table)
    }

    pub fn reverse_map_bytes(inout self, table: Array[u8, 256]) {
        __bytes_reverse_map(self.data.ptr, self.data.len, table)
    }
}
