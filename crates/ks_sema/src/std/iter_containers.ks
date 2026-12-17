// Container iterators and remaining M1 container methods:
// - Slice / SliceMut / List / Bytes / Str / String / Map / Set iterators
// - List.sort, sort_by, retain, binary_search
// - Str/String chars, bytes, lines, split
// - Set union, intersection, difference

impl[T] Slice[T] {
    pub fn iter(self) -> SliceIter[T] {
        SliceIter[T](ptr: __slice_ptr[T](self), idx: 0usize, len: __slice_len[T](self))
    }
}

impl[T] SliceMut[T] {
    pub fn iter(self) -> SliceIter[T] {
        SliceIter[T](ptr: __slice_mut_ptr[T](self), idx: 0usize, len: __slice_mut_len[T](self))
    }

    pub fn iter_mut(inout self) -> SliceMutIter[T] {
        SliceMutIter[T](ptr: __slice_mut_ptr[T](self), idx: 0usize, len: __slice_mut_len[T](self))
    }
}

impl[T] List[T] {
    pub fn iter(self) -> SliceIter[T] {
        SliceIter[T](ptr: self.ptr, idx: 0usize, len: self.len)
    }

    pub fn iter_mut(inout self) -> SliceMutIter[T] {
        SliceMutIter[T](ptr: self.ptr, idx: 0usize, len: self.len)
    }

    pub fn into_iter(sink self) -> ListIntoIter[T] {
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
            let v = __mem_read[T](self.ptr, read)
            let keep = pred(v)
            if keep {
                if write != read {
                    __mem_write[T](self.ptr, write, move v)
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
    pub fn sort_by(inout self, cmp: fn(T, T) -> bool) {
        if self.len <= 1usize {
            return
        }
        var stack = List[(usize, usize)].new()
        stack.push((0usize, self.len - 1usize))
        while !stack.is_empty() {
            let (lo, hi) = stack.pop().unwrap()
            if hi <= lo {
                continue
            }
            if hi - lo <= 16usize {
                var i = lo + 1usize
                while i <= hi {
                    var j = i
                    while j > lo {
                        let a = __mem_read[T](self.ptr, j)
                        let b = __mem_read[T](self.ptr, j - 1usize)
                        let less = cmp(a, b)
                        __mem_forget[T](move a)
                        __mem_forget[T](move b)
                        if less {
                            self.swap(j, j - 1usize)
                            j -= 1usize
                        } else {
                            break
                        }
                    }
                    i += 1usize
                }
                continue
            }
            let mid = lo + (hi - lo) / 2usize
            self.swap(mid, hi)
            var store = lo
            var k = lo
            while k < hi {
                let a = __mem_read[T](self.ptr, k)
                let p = __mem_read[T](self.ptr, hi)
                let less = cmp(a, p)
                __mem_forget[T](move a)
                __mem_forget[T](move p)
                if less {
                    self.swap(store, k)
                    store += 1usize
                }
                k += 1usize
            }
            self.swap(store, hi)
            if store > lo + 1usize {
                stack.push((lo, store - 1usize))
            }
            if store + 1usize < hi {
                stack.push((store + 1usize, hi))
            }
        }
    }
}

impl[T: Ord] List[T] {
    pub fn sort(inout self) {
        self.sort_by(fn(a: T, b: T) => a < b)
    }

    pub fn binary_search(self, target: T) -> Result[usize, usize] {
        var lo: usize = 0usize
        var hi = self.len
        while lo < hi {
            let mid = lo + (hi - lo) / 2usize
            let elem = __mem_read[T](self.ptr, mid)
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

    pub fn into_iter(sink self) -> ListIntoIter[u8] {
        let data = self.data
        __mem_forget[Bytes](move self)
        data.into_iter()
    }
}

// --- Str / String iterators (`Chars`, `Lines`, `Split`) ---

pub type Chars {
    ptr: usize,
    idx: usize,
    len: usize,
}

impl Iter for Chars {
    type Item = char
    fn next(inout self) -> Option[char] {
        if self.idx >= self.len {
            return None
        }
        let b0 = __mem_read[u8](self.ptr, self.idx)
        if b0 < 0x80u8 {
            self.idx += 1usize
            return Some(b0.to_u32().try_to_char().unwrap())
        }
        if b0 < 0xE0u8 {
            let b1 = __mem_read[u8](self.ptr, self.idx + 1usize)
            self.idx += 2usize
            let cp = __bit_or_u64(
                __bit_shl_u64(__bit_and_u8(b0, 0x1Fu8).to_u64(), 6u64),
                __bit_and_u8(b1, 0x3Fu8).to_u64(),
            )
            return Some(cp.wrapping_to_u32().try_to_char().unwrap())
        }
        if b0 < 0xF0u8 {
            let b1 = __mem_read[u8](self.ptr, self.idx + 1usize)
            let b2 = __mem_read[u8](self.ptr, self.idx + 2usize)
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
        let b1 = __mem_read[u8](self.ptr, self.idx + 1usize)
        let b2 = __mem_read[u8](self.ptr, self.idx + 2usize)
        let b3 = __mem_read[u8](self.ptr, self.idx + 3usize)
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

pub type Lines {
    ptr: usize,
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
        while end < self.len && __mem_read[u8](self.ptr, end) != 10u8 {
            end += 1usize
        }
        let next_idx = if end < self.len { end + 1usize } else { end }
        var line_end = end
        if line_end > start && __mem_read[u8](self.ptr, line_end - 1usize) == 13u8 {
            line_end -= 1usize
        }
        self.idx = next_idx
        Some(__str_from_parts(self.ptr + start, line_end - start))
    }
}

pub type Split {
    ptr: usize,
    idx: usize,
    len: usize,
    sep_ptr: usize,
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
            return Some(__str_from_parts(self.ptr + self.idx, self.len - self.idx))
        }
        let start = self.idx
        let rem = __str_from_parts(self.ptr + start, self.len - start)
        let sep = __str_from_parts(self.sep_ptr, self.sep_len)
        match rem.find(sep) {
            Some(pos) => {
                self.idx = start + pos + self.sep_len
                Some(__str_from_parts(self.ptr + start, pos))
            }
            None => {
                self.done = true
                self.idx = self.len
                Some(__str_from_parts(self.ptr + start, self.len - start))
            }
        }
    }
}

impl Str {
    pub fn chars(self) -> Chars {
        Chars(ptr: __str_ptr(self), idx: 0usize, len: __str_len(self))
    }

    pub fn bytes(self) -> SliceIter[u8] {
        SliceIter[u8](ptr: __str_ptr(self), idx: 0usize, len: __str_len(self))
    }

    pub fn lines(self) -> Lines {
        Lines(ptr: __str_ptr(self), idx: 0usize, len: __str_len(self))
    }

    pub fn split(self, sep: Str) -> Split {
        Split(
            ptr: __str_ptr(self),
            idx: 0usize,
            len: __str_len(self),
            sep_ptr: __str_ptr(sep),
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

    pub fn into_iter(sink self) -> ListIntoIter[u8] {
        let data = self.buf
        __mem_forget[String](move self)
        data.into_iter()
    }
}

// --- Map & Set iterators ---

pub type MapIter[K, V] {
    ctrl: usize,
    keys: usize,
    vals: usize,
    idx: usize,
    cap: usize,
}

impl[K: Copyable, V: Copyable] Iter for MapIter[K, V] {
    type Item = (K, V)
    fn next(inout self) -> Option[(K, V)] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __mem_read[K](self.keys, i)
                let kc = k.copy()
                __mem_forget[K](move k)
                let v = __mem_read[V](self.vals, i)
                let vc = v.copy()
                __mem_forget[V](move v)
                return Some((kc, vc))
            }
        }
        None
    }
}

pub type MapIterMut[K, V] {
    ctrl: usize,
    keys: usize,
    vals: usize,
    idx: usize,
    cap: usize,
}

impl[K: Copyable, V] Iter for MapIterMut[K, V] {
    type Item = (K, MutElem[V])
    fn next(inout self) -> Option[(K, MutElem[V])] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __mem_read[K](self.keys, i)
                let kc = k.copy()
                __mem_forget[K](move k)
                let vsz = __mem_size_of[V]()
                let vp = self.vals + i * vsz
                return Some((kc, MutElem[V](ptr: vp)))
            }
        }
        None
    }
}

pub type MapKeys[K, V] {
    ctrl: usize,
    keys: usize,
    idx: usize,
    cap: usize,
}

impl[K: Copyable, V] Iter for MapKeys[K, V] {
    type Item = K
    fn next(inout self) -> Option[K] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __mem_read[K](self.keys, i)
                let kc = k.copy()
                __mem_forget[K](move k)
                return Some(kc)
            }
        }
        None
    }
}

pub type MapValues[K, V] {
    ctrl: usize,
    vals: usize,
    idx: usize,
    cap: usize,
}

impl[K, V: Copyable] Iter for MapValues[K, V] {
    type Item = V
    fn next(inout self) -> Option[V] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                let v = __mem_read[V](self.vals, i)
                let vc = v.copy()
                __mem_forget[V](move v)
                return Some(vc)
            }
        }
        None
    }
}

pub type MapIntoIter[K, V] {
    ctrl: usize,
    keys: usize,
    vals: usize,
    idx: usize,
    cap: usize,
}

impl[K, V] Iter for MapIntoIter[K, V] {
    type Item = (K, V)
    fn next(inout self) -> Option[(K, V)] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __mem_read[K](self.keys, i)
                let v = __mem_read[V](self.vals, i)
                __mem_write[u8](self.ctrl, i, 0u8)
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
                if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                    __mem_drop_in_place[K](self.keys, i)
                    __mem_drop_in_place[V](self.vals, i)
                }
                i += 1usize
            }
            __mem_dealloc[u8](self.ctrl, self.cap)
            __mem_dealloc[K](self.keys, self.cap)
            __mem_dealloc[V](self.vals, self.cap)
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

    pub fn into_iter(sink self) -> MapIntoIter[K, V] {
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

pub type SetIter[T] {
    ctrl: usize,
    keys: usize,
    idx: usize,
    cap: usize,
}

impl[T: Copyable] Iter for SetIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        while self.idx < self.cap {
            let i = self.idx
            self.idx += 1usize
            if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __mem_read[T](self.keys, i)
                let kc = k.copy()
                __mem_forget[T](move k)
                return Some(kc)
            }
        }
        None
    }
}

pub type SetIntoIter[T] {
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

pub type UnionIter[T] {
    a_ctrl: usize,
    a_keys: usize,
    a_cap: usize,
    a_idx: usize,
    b_ctrl: usize,
    b_keys: usize,
    b_cap: usize,
    b_idx: usize,
}

impl[T: Hash + Eq + Copyable] Iter for UnionIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        while self.a_idx < self.a_cap {
            let i = self.a_idx
            self.a_idx += 1usize
            if __mem_read[u8](self.a_ctrl, i) >= 0x80u8 {
                let k = __mem_read[T](self.a_keys, i)
                let kc = k.copy()
                __mem_forget[T](move k)
                return Some(kc)
            }
        }
        while self.b_idx < self.b_cap {
            let i = self.b_idx
            self.b_idx += 1usize
            if __mem_read[u8](self.b_ctrl, i) >= 0x80u8 {
                let k = __mem_read[T](self.b_keys, i)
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

pub type IntersectionIter[T] {
    a_ctrl: usize,
    a_keys: usize,
    a_cap: usize,
    a_idx: usize,
    b_ctrl: usize,
    b_keys: usize,
    b_cap: usize,
}

impl[T: Hash + Eq + Copyable] Iter for IntersectionIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        while self.a_idx < self.a_cap {
            let i = self.a_idx
            self.a_idx += 1usize
            if __mem_read[u8](self.a_ctrl, i) >= 0x80u8 {
                let k = __mem_read[T](self.a_keys, i)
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

pub type DifferenceIter[T] {
    a_ctrl: usize,
    a_keys: usize,
    a_cap: usize,
    a_idx: usize,
    b_ctrl: usize,
    b_keys: usize,
    b_cap: usize,
}

impl[T: Hash + Eq + Copyable] Iter for DifferenceIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        while self.a_idx < self.a_cap {
            let i = self.a_idx
            self.a_idx += 1usize
            if __mem_read[u8](self.a_ctrl, i) >= 0x80u8 {
                let k = __mem_read[T](self.a_keys, i)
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

fn __raw_table_contains[T: Hash + Eq](ctrl: usize, keys: usize, cap: usize, key: T) -> bool {
    if cap == 0usize {
        return false
    }
    let h = key.hash()
    let tag = __map_ctrl_tag(h)
    let mask = (cap - 1usize).to_u64()
    var idx = __bit_and_u64(h, mask).to_usize()
    var probes: usize = 0usize
    while probes < cap {
        let c = __mem_read[u8](ctrl, idx)
        if c == 0u8 {
            return false
        }
        if c == tag {
            let slot_k = __mem_read[T](keys, idx)
            let eq = slot_k == key
            __mem_forget[T](move slot_k)
            if eq {
                return true
            }
        }
        idx = __bit_and_u64((idx + 1usize).to_u64(), mask).to_usize()
        probes += 1usize
    }
    false
}

impl[T] Set[T] {
    pub fn iter(self) -> SetIter[T] {
        SetIter[T](ctrl: self.inner.ctrl, keys: self.inner.keys, idx: 0usize, cap: self.inner.cap)
    }

    pub fn into_iter(sink self) -> SetIntoIter[T] {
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
