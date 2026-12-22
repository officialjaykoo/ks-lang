// Container iterators and remaining M1 container methods:
// - Slice / SliceMut / List / Bytes / Str / String / Map / Set iterators
// - List.sort, sort_by, retain, binary_search
// - Str/String chars, bytes, lines, split
// - Set union, intersection, difference

impl[T] Slice[T] {
    pub fn iter(self) -> SliceIter[T] {
        SliceIter[T](ptr: __slice_raw_ptr[T](self), idx: 0usize, len: __slice_len[T](self))
    }
}

impl[T] SliceMut[T] {
    pub fn iter(self) -> SliceIter[T] {
        SliceIter[T](ptr: __slice_mut_raw_ptr[T](self), idx: 0usize, len: __slice_mut_len[T](self))
    }

    pub fn iter_mut(inout self) -> SliceMutIter[T] {
        SliceMutIter[T](ptr: __slice_mut_raw_ptr[T](self), idx: 0usize, len: __slice_mut_len[T](self))
    }
}

impl[T] List[T] {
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
            let v = __ptr_read[T](self.ptr, read)
            let keep = pred(v)
            if keep {
                if write != read {
                    __ptr_write[T](self.ptr, write, move v)
                } else {
                    __mem_forget[T](move v)
                }
                write += 1usize
            }
            read += 1usize
        }
        self.len = write
    }

    // Iterative quicksort with insertion sort for small subarrays (O(n log n), in-place).
    // `sort`, `sort_by`, `sort_unstable`, `sort_unstable_by` live in `std/sort.ks`.
}

impl[T: Ord] List[T] {
    pub fn binary_search(self, target: T) -> Result[usize, usize] {
        var lo: usize = 0usize
        var hi = self.len
        while lo < hi {
            let mid = lo + (hi - lo) / 2usize
            let elem = __ptr_read[T](self.ptr, mid)
            let is_lt = elem < target
            let is_gt = target < elem
            __mem_forget[T](move elem)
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

// --- Str / String iterators (`Chars`, `Lines`, `Split`) ---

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
        var end = start
        while end < self.len && __ptr_read[u8](self.ptr, end) != 10u8 {
            end += 1usize
        }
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
        let rem = __str_from_raw(__ptr_offset[u8](self.ptr, start), self.len - start)
        let sep = __str_from_raw(self.sep_ptr, self.sep_len)
        match rem.find(sep) {
            Some(pos) => {
                self.idx = start + pos + self.sep_len
                Some(__str_from_raw(__ptr_offset[u8](self.ptr, start), pos))
            }
            None => {
                self.done = true
                self.idx = self.len
                Some(__str_from_raw(__ptr_offset[u8](self.ptr, start), self.len - start))
            }
        }
    }
}

impl Str {
    pub fn chars(self) -> Chars {
        Chars(ptr: __str_raw_ptr(self), idx: 0usize, len: __str_len(self))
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

    pub fn bytes(self) -> SliceIter[u8] {
        self.as_str().bytes()
    }

    pub fn lines(self) -> Lines {
        self.as_str().lines()
    }

    pub fn split(self, sep: Str) -> Split {
        self.as_str().split(sep)
    }

    pub fn iter(self) -> Chars {
        self.as_str().chars()
    }

    pub fn into_iter(move self) -> ListIntoIter[u8] {
        let data = self.buf
        __mem_forget[String](move self)
        data.into_iter()
    }
}

// --- Map & Set iterators ---

@lang(MapIter, second_class) pub type MapIter[K, V] {
    ctrl: *u8,
    keys: *K,
    vals: *V,
    idx: usize,
    cap: usize,
}

impl[K: Copyable, V: Copyable] Iter for MapIter[K, V] {
    type Item = (K, V)
    fn next(inout self) -> Option[(K, V)] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __ptr_read[K](self.keys, i)
                let kc = k.copy()
                __mem_forget[K](move k)
                let v = __ptr_read[V](self.vals, i)
                let vc = v.copy()
                __mem_forget[V](move v)
                return Some((kc, vc))
            }
        }
        None
    }
}

@lang(MapIterMut, second_class) pub type MapIterMut[K, V] {
    ctrl: *u8,
    keys: *K,
    vals: *V,
    idx: usize,
    cap: usize,
}

impl[K: Copyable, V] Iter for MapIterMut[K, V] {
    type Item = (K, MutElem[V])
    fn next(inout self) -> Option[(K, MutElem[V])] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __ptr_read[K](self.keys, i)
                let kc = k.copy()
                __mem_forget[K](move k)
                return Some((kc, MutElem[V](ptr: __ptr_offset[V](self.vals, i))))
            }
        }
        None
    }
}

@lang(MapKeys, second_class) pub type MapKeys[K, V] {
    ctrl: *u8,
    keys: *K,
    idx: usize,
    cap: usize,
}

impl[K: Copyable, V] Iter for MapKeys[K, V] {
    type Item = K
    fn next(inout self) -> Option[K] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __ptr_read[K](self.keys, i)
                let kc = k.copy()
                __mem_forget[K](move k)
                return Some(kc)
            }
        }
        None
    }
}

@lang(MapValues, second_class) pub type MapValues[K, V] {
    ctrl: *u8,
    vals: *V,
    idx: usize,
    cap: usize,
}

impl[K, V: Copyable] Iter for MapValues[K, V] {
    type Item = V
    fn next(inout self) -> Option[V] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                let v = __ptr_read[V](self.vals, i)
                let vc = v.copy()
                __mem_forget[V](move v)
                return Some(vc)
            }
        }
        None
    }
}

@lang(MapIntoIter, owns_memory) pub type MapIntoIter[K, V] {
    ctrl: *u8,
    keys: *K,
    vals: *V,
    idx: usize,
    cap: usize,
}

unsafe impl[K: Sendable, V: Sendable] Sendable for MapIntoIter[K, V] {}
unsafe impl[K: Sync, V: Sync] Sync for MapIntoIter[K, V] {}

impl[K, V] Iter for MapIntoIter[K, V] {
    type Item = (K, V)
    fn next(inout self) -> Option[(K, V)] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __ptr_read[K](self.keys, i)
                let v = __ptr_read[V](self.vals, i)
                __ptr_write[u8](self.ctrl, i, 0u8)
                return Some((k, v))
            }
        }
        None
    }
}

impl[K, V] Drop for MapIntoIter[K, V] {
    fn drop(inout self) {
        if self.cap > 0usize {
            var i = self.idx
            while i < self.cap {
                if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                    __ptr_drop_in_place[K](self.keys, i)
                    __ptr_drop_in_place[V](self.vals, i)
                }
                i += 1usize
            }
            __ptr_dealloc[u8](self.ctrl, self.cap + 16usize)
            __ptr_dealloc[K](self.keys, self.cap)
            __ptr_dealloc[V](self.vals, self.cap)
            self.ctrl = Ptr[u8].null()
            self.keys = Ptr[K].null()
            self.vals = Ptr[V].null()
            self.cap = 0usize
        }
    }
}

impl[K, V] Map[K, V] {
    pub fn iter(self) -> MapIter[K, V] {
        MapIter[K, V](ctrl: self.ctrl, keys: self.keys, vals: self.vals, idx: 0usize, cap: self.cap)
    }

    pub fn iter_mut(inout self) -> MapIterMut[K, V] {
        MapIterMut[K, V](ctrl: self.ctrl, keys: self.keys, vals: self.vals, idx: 0usize, cap: self.cap)
    }

    pub fn keys(self) -> MapKeys[K, V] {
        MapKeys[K, V](ctrl: self.ctrl, keys: self.keys, idx: 0usize, cap: self.cap)
    }

    pub fn values(self) -> MapValues[K, V] {
        MapValues[K, V](ctrl: self.ctrl, vals: self.vals, idx: 0usize, cap: self.cap)
    }

    pub fn into_iter(move self) -> MapIntoIter[K, V] {
        let out = MapIntoIter[K, V](
            ctrl: self.ctrl,
            keys: self.keys,
            vals: self.vals,
            idx: 0usize,
            cap: self.cap,
        )
        __mem_forget[Map[K, V]](move self)
        out
    }
}

@lang(SetIter, second_class) pub type SetIter[T] {
    ctrl: *u8,
    keys: *T,
    idx: usize,
    cap: usize,
}

impl[T: Copyable] Iter for SetIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __ptr_read[T](self.keys, i)
                let kc = k.copy()
                __mem_forget[T](move k)
                return Some(kc)
            }
        }
        None
    }
}

@lang(SetIntoIter) pub type SetIntoIter[T] {
    inner: MapIntoIter[T, u8],
}

impl[T] Iter for SetIntoIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        match self.inner.next() {
            Some(pair) => Some(pair.0),
            None => None,
        }
    }
}

@lang(UnionIter, second_class) pub type UnionIter[T] {
    a_ctrl: *u8,
    a_keys: *T,
    a_cap: usize,
    a_idx: usize,
    b_ctrl: *u8,
    b_keys: *T,
    b_cap: usize,
    b_idx: usize,
}

impl[T: Hash + Eq + Copyable] Iter for UnionIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        while self.a_idx < self.a_cap {
            let i = self.a_idx
            self.a_idx += 1usize
            if __ptr_read[u8](self.a_ctrl, i) >= 0x80u8 {
                let k = __ptr_read[T](self.a_keys, i)
                let kc = k.copy()
                __mem_forget[T](move k)
                return Some(kc)
            }
        }
        while self.b_idx < self.b_cap {
            let i = self.b_idx
            self.b_idx += 1usize
            if __ptr_read[u8](self.b_ctrl, i) >= 0x80u8 {
                let k = __ptr_read[T](self.b_keys, i)
                let kc = k.copy()
                __mem_forget[T](move k)
                if !__raw_table_contains[T](self.a_ctrl, self.a_keys, self.a_cap, kc) {
                    return Some(kc)
                }
            }
        }
        None
    }
}

@lang(IntersectionIter, second_class) pub type IntersectionIter[T] {
    a_ctrl: *u8,
    a_keys: *T,
    a_cap: usize,
    a_idx: usize,
    b_ctrl: *u8,
    b_keys: *T,
    b_cap: usize,
}

impl[T: Hash + Eq + Copyable] Iter for IntersectionIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        while self.a_idx < self.a_cap {
            let i = self.a_idx
            self.a_idx += 1usize
            if __ptr_read[u8](self.a_ctrl, i) >= 0x80u8 {
                let k = __ptr_read[T](self.a_keys, i)
                let kc = k.copy()
                __mem_forget[T](move k)
                if __raw_table_contains[T](self.b_ctrl, self.b_keys, self.b_cap, kc) {
                    return Some(kc)
                }
            }
        }
        None
    }
}

@lang(DifferenceIter, second_class) pub type DifferenceIter[T] {
    a_ctrl: *u8,
    a_keys: *T,
    a_cap: usize,
    a_idx: usize,
    b_ctrl: *u8,
    b_keys: *T,
    b_cap: usize,
}

impl[T: Hash + Eq + Copyable] Iter for DifferenceIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        while self.a_idx < self.a_cap {
            let i = self.a_idx
            self.a_idx += 1usize
            if __ptr_read[u8](self.a_ctrl, i) >= 0x80u8 {
                let k = __ptr_read[T](self.a_keys, i)
                let kc = k.copy()
                __mem_forget[T](move k)
                if !__raw_table_contains[T](self.b_ctrl, self.b_keys, self.b_cap, kc) {
                    return Some(kc)
                }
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
            let slot_k = __ptr_read[T](keys, idx)
            let eq = slot_k == key
            __mem_forget[T](move slot_k)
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
    false
}

impl[T] Set[T] {
    pub fn iter(self) -> SetIter[T] {
        SetIter[T](ctrl: self.inner.ctrl, keys: self.inner.keys, idx: 0usize, cap: self.inner.cap)
    }

    pub fn into_iter(move self) -> SetIntoIter[T] {
        let inner = self.inner
        __mem_forget[Set[T]](move self)
        SetIntoIter[T](inner: inner.into_iter())
    }

    pub fn union(self, other: Set[T]) -> UnionIter[T] {
        UnionIter[T](
            a_ctrl: self.inner.ctrl,
            a_keys: self.inner.keys,
            a_cap: self.inner.cap,
            a_idx: 0usize,
            b_ctrl: other.inner.ctrl,
            b_keys: other.inner.keys,
            b_cap: other.inner.cap,
            b_idx: 0usize,
        )
    }

    pub fn intersection(self, other: Set[T]) -> IntersectionIter[T] {
        IntersectionIter[T](
            a_ctrl: self.inner.ctrl,
            a_keys: self.inner.keys,
            a_cap: self.inner.cap,
            a_idx: 0usize,
            b_ctrl: other.inner.ctrl,
            b_keys: other.inner.keys,
            b_cap: other.inner.cap,
        )
    }

    pub fn difference(self, other: Set[T]) -> DifferenceIter[T] {
        DifferenceIter[T](
            a_ctrl: self.inner.ctrl,
            a_keys: self.inner.keys,
            a_cap: self.inner.cap,
            a_idx: 0usize,
            b_ctrl: other.inner.ctrl,
            b_keys: other.inner.keys,
            b_cap: other.inner.cap,
        )
    }
}
