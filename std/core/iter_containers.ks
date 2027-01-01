// Container iterators and remaining M1 container methods:
// - Slice / SliceMut / List / Bytes / Str / String / Map / Set iterators
// - List.sort, sort_by, retain, binary_search
// - Str/String chars, bytes, lines, split
// - Set union, intersection, difference

impl [T] Slice[T] {
    pub fn iter(self) -> SliceIter[T] {
        SliceIter[T](ptr: __slice_raw_ptr[T](self), idx: 0usize, len: __slice_len[T](self))
    }
}

impl [T] SliceMut[T] {
    pub fn iter(self) -> SliceIter[T] {
        SliceIter[T](ptr: __slice_mut_raw_ptr[T](self), idx: 0usize, len: __slice_mut_len[T](self))
    }

    pub fn iter_mut(inout self) -> SliceMutIter[T] {
        SliceMutIter[T](ptr: __slice_mut_raw_ptr[T](self), idx: 0usize, len: __slice_mut_len[T](self))
    }
}

impl [T] List[T] {
    pub fn iter(self) -> SliceIter[T] {
        SliceIter[T](ptr: self.ptr, idx: 0usize, len: self.len)
    }

    pub fn iter_mut(inout self) -> SliceMutIter[T] {
        SliceMutIter[T](ptr: self.ptr, idx: 0usize, len: self.len)
    }

    pub fn into_iter(move self) -> ListIntoIter[T] {
        let out = ListIntoIter[T](
            ptr: self.ptr,
            start: 0usize,
            end: self.len,
            cap: self.cap,
            reversed: false,
        )
        __mem_forget[List[T]](move self)
        out
    }

    pub fn retain(inout self, pred: fn(T) -> bool) {
        var write: usize = 0usize
        var read: usize = 0usize
        while read < self.len {
            // Lent in place: a change through a `Mutex` or an atomic has to stay in the element.
            if pred(__place_at[T](self.ptr, read)) {
                if write != read {
                    __ptr_write[T](self.ptr, write, __ptr_read[T](self.ptr, read))
                }
                write += 1usize
            } else {
                __ptr_drop_in_place[T](self.ptr, read)
            }
            read += 1usize
        }
        self.len = write
    }

    // Iterative quicksort with insertion sort for small subarrays (O(n log n), in-place).
    // `sort`, `sort_by`, `sort_unstable`, `sort_unstable_by` live in `std/core/sort.ks`.
}

impl [T: Ord] List[T] {
    pub fn binary_search(self, target: T) -> Result[usize, usize] {
        var lo: usize = 0usize
        var hi = self.len
        while lo < hi {
            let mid = lo + (hi - lo) / 2usize
            let is_lt = __place_at[T](self.ptr, mid) < target
            let is_gt = target < __place_at[T](self.ptr, mid)
            if is_lt {
                lo = mid + 1usize
            } else if is_gt {
                hi = mid
            } else {
                return Ok(mid)
            }
        }
        Err(lo)
    }
}

impl Bytes {
    pub fn iter(self) -> SliceIter[u8] {
        self.data.iter()
    }

    pub fn iter_mut(inout self) -> SliceMutIter[u8] {
        self.data.iter_mut()
    }

    pub fn into_iter(move self) -> ListIntoIter[u8] {
        let data = List[u8](ptr: self.data.ptr, len: self.data.len, cap: self.data.cap)
        __mem_forget[Bytes](move self)
        data.into_iter()
    }
}

// --- Str / String iterators (`Chars`, `CharIndices`, `Lines`, `Split`) ---

@lang(Chars, second_class) pub type Chars {
    ptr: *u8,
    idx: usize,
    len: usize,
}

impl Iter for Chars {
    type Item = char
    fn next(inout self) -> Option[char] {
        if self.idx >= self.len {
            return None
        }
        let b0 = __ptr_read[u8](self.ptr, self.idx)
        if b0 < 0x80u8 {
            self.idx += 1usize
            return Some(b0.to_u32().try_to_char().unwrap())
        }
        if b0 < 0xE0u8 {
            let b1 = __ptr_read[u8](self.ptr, self.idx + 1usize)
            self.idx += 2usize
            let cp = __bit_or_u64(
                __bit_shl_u64(__bit_and_u8(b0, 0x1Fu8).to_u64(), 6u64),
                __bit_and_u8(b1, 0x3Fu8).to_u64(),
            )
            return Some(cp.wrapping_to_u32().try_to_char().unwrap())
        }
        if b0 < 0xF0u8 {
            let b1 = __ptr_read[u8](self.ptr, self.idx + 1usize)
            let b2 = __ptr_read[u8](self.ptr, self.idx + 2usize)
            self.idx += 3usize
            let cp = __bit_or_u64(
                __bit_or_u64(
                    __bit_shl_u64(__bit_and_u8(b0, 0x0Fu8).to_u64(), 12u64),
                    __bit_shl_u64(__bit_and_u8(b1, 0x3Fu8).to_u64(), 6u64),
                ),
                __bit_and_u8(b2, 0x3Fu8).to_u64(),
            )
            return Some(cp.wrapping_to_u32().try_to_char().unwrap())
        }
        let b1 = __ptr_read[u8](self.ptr, self.idx + 1usize)
        let b2 = __ptr_read[u8](self.ptr, self.idx + 2usize)
        let b3 = __ptr_read[u8](self.ptr, self.idx + 3usize)
        self.idx += 4usize
        let cp = __bit_or_u64(
            __bit_or_u64(
                __bit_shl_u64(__bit_and_u8(b0, 0x07u8).to_u64(), 18u64),
                __bit_shl_u64(__bit_and_u8(b1, 0x3Fu8).to_u64(), 12u64),
            ),
            __bit_or_u64(
                __bit_shl_u64(__bit_and_u8(b2, 0x3Fu8).to_u64(), 6u64),
                __bit_and_u8(b3, 0x3Fu8).to_u64(),
            ),
        )
        Some(cp.wrapping_to_u32().try_to_char().unwrap())
    }
}

pub type CharIndices {
    chars: Chars,
}

impl Iter for CharIndices {
    type Item = (usize, char)
    fn next(inout self) -> Option[(usize, char)] {
        let at = self.chars.idx
        match self.chars.next() {
            Some(c) => Some((at, c)),
            None => None,
        }
    }
}

@lang(Lines, second_class) pub type Lines {
    ptr: *u8,
    idx: usize,
    len: usize,
}

impl Iter for Lines {
    type Item = Str
    fn next(inout self) -> Option[Str] {
        if self.idx >= self.len {
            return None
        }
        let start = self.idx
        let end = __bytes_find(self.ptr, start, self.len, 10u8)
        let next_idx = if end < self.len { end + 1usize } else { end }
        var line_end = end
        if line_end > start && __ptr_read[u8](self.ptr, line_end - 1usize) == 13u8 {
            line_end -= 1usize
        }
        self.idx = next_idx
        Some(__str_from_raw(__ptr_offset[u8](self.ptr, start), line_end - start))
    }
}

@lang(Split, second_class) pub type Split {
    ptr: *u8,
    idx: usize,
    len: usize,
    sep_ptr: *u8,
    sep_len: usize,
    done: bool,
}

impl Iter for Split {
    type Item = Str
    fn next(inout self) -> Option[Str] {
        if self.done {
            return None
        }
        if self.sep_len == 0usize {
            self.done = true
            return Some(__str_from_raw(__ptr_offset[u8](self.ptr, self.idx), self.len - self.idx))
        }
        let start = self.idx
        let end = __bytes_search(self.ptr, start, self.len, self.sep_ptr, self.sep_len)
        if end < self.len {
            self.idx = end + self.sep_len
        } else {
            self.done = true
            self.idx = self.len
        }
        Some(__str_from_raw(__ptr_offset[u8](self.ptr, start), end - start))
    }
}

/// The words of a text: what is between white space.
pub type SplitWhitespace {
    bytes: SliceIter[u8],
}

impl Iter for SplitWhitespace {
    type Item = Str
    fn next(inout self) -> Option[Str] {
        let (from, len) = (self.bytes.ptr, self.bytes.len)
        var start = self.bytes.idx
        while start < len && __is_ascii_ws(__ptr_read[u8](from, start)) {
            start += 1usize
        }
        var end = start
        while end < len && !__is_ascii_ws(__ptr_read[u8](from, end)) {
            end += 1usize
        }
        self.bytes.idx = end
        if start == end { None } else { Some(__str_from_raw(__ptr_offset[u8](from, start), end - start)) }
    }
}

impl Str {
    /// The words: the parts between spaces, tabs and line ends, none of them empty.
    pub fn split_whitespace(self) -> SplitWhitespace {
        SplitWhitespace(bytes: self.bytes())
    }

    pub fn chars(self) -> Chars {
        Chars(ptr: __str_raw_ptr(self), idx: 0usize, len: __str_len(self))
    }

    /// The characters, each with the byte offset where it starts.
    pub fn char_indices(self) -> CharIndices {
        CharIndices(chars: self.chars())
    }

    pub fn bytes(self) -> SliceIter[u8] {
        SliceIter[u8](ptr: __str_raw_ptr(self), idx: 0usize, len: __str_len(self))
    }

    pub fn lines(self) -> Lines {
        Lines(ptr: __str_raw_ptr(self), idx: 0usize, len: __str_len(self))
    }

    pub fn split(self, sep: Str) -> Split {
        Split(
            ptr: __str_raw_ptr(self),
            idx: 0usize,
            len: __str_len(self),
            sep_ptr: __str_raw_ptr(sep),
            sep_len: __str_len(sep),
            done: false,
        )
    }
}

impl String {
    pub fn chars(self) -> Chars {
        self.as_str().chars()
    }

    /// The characters, each with the byte offset where it starts.
    pub fn char_indices(self) -> CharIndices {
        self.as_str().char_indices()
    }

    pub fn bytes(self) -> SliceIter[u8] {
        self.as_str().bytes()
    }

    pub fn lines(self) -> Lines {
        self.as_str().lines()
    }

    pub fn split(self, sep: Str) -> Split {
        self.as_str().split(sep)
    }

    /// The words, as for `Str`.
    pub fn split_whitespace(self) -> SplitWhitespace {
        self.as_str().split_whitespace()
    }

    pub fn iter(self) -> Chars {
        self.as_str().chars()
    }

    pub fn into_iter(move self) -> ListIntoIter[u8] {
        self.buf.into_iter()
    }
}

// --- Map & Set iterators ---

@lang(MapIter, second_class) pub type MapIter[K, V] {
    scan: __MapScan,
    keys: *K,
    vals: *V,
}

impl [K, V] Iter for MapIter[K, V] {
    type Item = (__Lent[K], __Lent[V])
    fn next(inout self) -> Option[(__Lent[K], __Lent[V])] {
        let i = self.scan.next_slot()
        if i < self.scan.cap {
            return Some((__lend[K](self.keys, i), __lend[V](self.vals, i)))
        }
        None
    }
}

@lang(MapIterMut, second_class) pub type MapIterMut[K, V] {
    scan: __MapScan,
    keys: *K,
    vals: *V,
}

impl [K, V] Iter for MapIterMut[K, V] {
    type Item = (__Lent[K], MutElem[V])
    fn next(inout self) -> Option[(__Lent[K], MutElem[V])] {
        let i = self.scan.next_slot()
        if i < self.scan.cap {
            return Some((__lend[K](self.keys, i), MutElem[V](ptr: __ptr_offset[V](self.vals, i))))
        }
        None
    }
}

@lang(MapKeys, second_class) pub type MapKeys[K, V] {
    scan: __MapScan,
    keys: *K,
}

impl [K, V] Iter for MapKeys[K, V] {
    type Item = __Lent[K]
    fn next(inout self) -> Option[__Lent[K]] {
        let i = self.scan.next_slot()
        if i < self.scan.cap {
            return Some(__lend[K](self.keys, i))
        }
        None
    }
}

@lang(MapValues, second_class) pub type MapValues[K, V] {
    scan: __MapScan,
    vals: *V,
}

impl [K, V] Iter for MapValues[K, V] {
    type Item = __Lent[V]
    fn next(inout self) -> Option[__Lent[V]] {
        let i = self.scan.next_slot()
        if i < self.scan.cap {
            return Some(__lend[V](self.vals, i))
        }
        None
    }
}

@lang(MapIntoIter, owns_memory) pub type MapIntoIter[K, V] {
    scan: __MapScan,
    keys: *K,
    vals: *V,
}

unsafe impl [K: Sendable, V: Sendable] Sendable for MapIntoIter[K, V] {}
unsafe impl [K: Sync, V: Sync] Sync for MapIntoIter[K, V] {}

impl [K, V] Iter for MapIntoIter[K, V] {
    type Item = (K, V)
    fn next(inout self) -> Option[(K, V)] {
        let i = self.scan.next_slot()
        if i < self.scan.cap {
            let k = __ptr_read[K](self.keys, i)
            let v = __ptr_read[V](self.vals, i)
            return Some((k, v))
        }
        None
    }
}

impl [K, V] Drop for MapIntoIter[K, V] {
    fn drop(inout self) {
        let cap = self.scan.cap
        if cap > 0usize {
            var i = self.scan.next_slot()
            while i < cap {
                __ptr_drop_in_place[K](self.keys, i)
                __ptr_drop_in_place[V](self.vals, i)
                i = self.scan.next_slot()
            }
            __ptr_dealloc[u8](self.scan.ctrl, cap + 16usize)
            __ptr_dealloc[K](self.keys, cap)
            __ptr_dealloc[V](self.vals, cap)
            self.scan = __MapScan.over(Ptr[u8].null(), 0usize)
            self.keys = Ptr[K].null()
            self.vals = Ptr[V].null()
        }
    }
}

impl [K, V] Map[K, V] {
    pub fn iter(self) -> MapIter[K, V] {
        MapIter[K, V](scan: __MapScan.over(self.ctrl, self.cap), keys: self.keys, vals: self.vals)
    }

    pub fn iter_mut(inout self) -> MapIterMut[K, V] {
        MapIterMut[K, V](scan: __MapScan.over(self.ctrl, self.cap), keys: self.keys, vals: self.vals)
    }

    pub fn keys(self) -> MapKeys[K, V] {
        MapKeys[K, V](scan: __MapScan.over(self.ctrl, self.cap), keys: self.keys)
    }

    pub fn values(self) -> MapValues[K, V] {
        MapValues[K, V](scan: __MapScan.over(self.ctrl, self.cap), vals: self.vals)
    }

    pub fn into_iter(move self) -> MapIntoIter[K, V] {
        let out = MapIntoIter[K, V](
            scan: __MapScan.over(self.ctrl, self.cap),
            keys: self.keys,
            vals: self.vals,
        )
        __mem_forget[Map[K, V]](move self)
        out
    }
}

@lang(SetIter, second_class) pub type SetIter[T] {
    scan: __MapScan,
    keys: *T,
}

impl [T] Iter for SetIter[T] {
    type Item = __Lent[T]
    fn next(inout self) -> Option[__Lent[T]] {
        let i = self.scan.next_slot()
        if i < self.scan.cap {
            return Some(__lend[T](self.keys, i))
        }
        None
    }
}

@lang(SetIntoIter) pub type SetIntoIter[T] {
    inner: MapIntoIter[T, u8],
}

impl [T] Iter for SetIntoIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        match self.inner.next() {
            Some(pair) => Some(pair.0),
            None => None,
        }
    }
}

@lang(UnionIter, second_class) pub type UnionIter[T] {
    a_scan: __MapScan,
    a_keys: *T,
    b_scan: __MapScan,
    b_keys: *T,
}

impl [T: Hash + Eq] Iter for UnionIter[T] {
    type Item = __Lent[T]
    fn next(inout self) -> Option[__Lent[T]] {
        let i = self.a_scan.next_slot()
        if i < self.a_scan.cap {
            return Some(__lend[T](self.a_keys, i))
        }
        loop {
            let i = self.b_scan.next_slot()
            if i == self.b_scan.cap {
                break
            }
            if !__raw_table_contains[T](self.a_scan.ctrl, self.a_keys, self.a_scan.cap, __place_at[T](self.b_keys, i)) {
                return Some(__lend[T](self.b_keys, i))
            }
        }
        None
    }
}

@lang(IntersectionIter, second_class) pub type IntersectionIter[T] {
    a_scan: __MapScan,
    a_keys: *T,
    b_ctrl: *u8,
    b_keys: *T,
    b_cap: usize,
}

impl [T: Hash + Eq] Iter for IntersectionIter[T] {
    type Item = __Lent[T]
    fn next(inout self) -> Option[__Lent[T]] {
        loop {
            let i = self.a_scan.next_slot()
            if i == self.a_scan.cap {
                break
            }
            if __raw_table_contains[T](self.b_ctrl, self.b_keys, self.b_cap, __place_at[T](self.a_keys, i)) {
                return Some(__lend[T](self.a_keys, i))
            }
        }
        None
    }
}

@lang(DifferenceIter, second_class) pub type DifferenceIter[T] {
    a_scan: __MapScan,
    a_keys: *T,
    b_ctrl: *u8,
    b_keys: *T,
    b_cap: usize,
}

impl [T: Hash + Eq] Iter for DifferenceIter[T] {
    type Item = __Lent[T]
    fn next(inout self) -> Option[__Lent[T]] {
        loop {
            let i = self.a_scan.next_slot()
            if i == self.a_scan.cap {
                break
            }
            if !__raw_table_contains[T](self.b_ctrl, self.b_keys, self.b_cap, __place_at[T](self.a_keys, i)) {
                return Some(__lend[T](self.a_keys, i))
            }
        }
        None
    }
}

fn __raw_table_contains[T: Hash + Eq](ctrl: *u8, keys: *T, cap: usize, key: T) -> bool {
    if cap == 0usize {
        return false
    }
    let h = key.hash()
    let tag = __map_ctrl_tag(h)
    let mask = (cap - 1usize).to_u64()
    var pos = __bit_and_u64(h, mask).to_usize()
    loop {
        var m = __simd_match_u8x16(__ptr_offset[u8](ctrl, pos), tag)
        while m != 0u32 {
            let bit = __ctz_u32(m).to_usize()
            let idx = __bit_and_u64((pos + bit).to_u64(), mask).to_usize()
            let eq = __place_at[T](keys, idx) == key
            if eq {
                return true
            }
            m = __bit_and_u64(m.to_u64(), (m - 1u32).to_u64()).wrapping_to_u32()
        }
        if __simd_match_u8x16(__ptr_offset[u8](ctrl, pos), 0u8) != 0u32 {
            return false
        }
        pos = __bit_and_u64((pos + 16usize).to_u64(), mask).to_usize()
    }
}

impl [T] Set[T] {
    pub fn iter(self) -> SetIter[T] {
        SetIter[T](scan: __MapScan.over(self.inner.ctrl, self.inner.cap), keys: self.inner.keys)
    }

    pub fn into_iter(move self) -> SetIntoIter[T] {
        SetIntoIter[T](inner: self.inner.into_iter())
    }

    pub fn union(self, other: Set[T]) -> UnionIter[T] {
        UnionIter[T](
            a_scan: __MapScan.over(self.inner.ctrl, self.inner.cap),
            a_keys: self.inner.keys,
            b_scan: __MapScan.over(other.inner.ctrl, other.inner.cap),
            b_keys: other.inner.keys,
        )
    }

    pub fn intersection(self, other: Set[T]) -> IntersectionIter[T] {
        IntersectionIter[T](
            a_scan: __MapScan.over(self.inner.ctrl, self.inner.cap),
            a_keys: self.inner.keys,
            b_ctrl: other.inner.ctrl,
            b_keys: other.inner.keys,
            b_cap: other.inner.cap,
        )
    }

    pub fn difference(self, other: Set[T]) -> DifferenceIter[T] {
        DifferenceIter[T](
            a_scan: __MapScan.over(self.inner.ctrl, self.inner.cap),
            a_keys: self.inner.keys,
            b_ctrl: other.inner.ctrl,
            b_keys: other.inner.keys,
            b_cap: other.inner.cap,
        )
    }
}
