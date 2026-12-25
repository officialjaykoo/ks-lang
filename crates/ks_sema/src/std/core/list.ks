@lang(List, owns_memory) pub type List[T] {
    ptr: *T,
    len: usize,
    cap: usize,
}

unsafe impl[T: Sendable] Sendable for List[T] {}
unsafe impl[T: Sync] Sync for List[T] {}

/// The first capacity of a list that grows: 4 elements, and no less than 16 bytes.
fn __least_cap[T]() -> usize {
    let size = __mem_size_of[T]()
    if size == 1usize { 16usize } else if size == 2usize { 8usize } else { 4usize }
}

/// Memory for twice as many elements, with the old ones in it, and for how many. By value, so that the
/// list of a loop that calls `push` can stay in registers.
@cold
fn __grown[T](ptr: *T, cap: usize) -> (*T, usize) {
    let twice = cap * 2usize
    let least = __least_cap[T]()
    let new_cap = if twice < least { least } else { twice }
    let new = if cap == 0usize { __ptr_alloc[T](new_cap) } else { __ptr_realloc[T](ptr, cap, new_cap) }
    (new, new_cap)
}

impl[T] List[T] {
    pub fn new() -> List[T] {
        List[T](ptr: Ptr[T].null(), len: 0usize, cap: 0usize)
    }

    pub fn with_capacity(cap: usize) -> List[T] {
        if cap == 0usize {
            return List[T](ptr: Ptr[T].null(), len: 0usize, cap: 0usize)
        }
        let p = __ptr_alloc[T](cap)
        List[T](ptr: p, len: 0usize, cap: cap)
    }

    pub fn len(self) -> usize {
        self.len
    }

    pub fn capacity(self) -> usize {
        self.cap
    }

    pub fn is_empty(self) -> bool {
        self.len == 0usize
    }

    pub fn as_slice(self) -> Slice[T] {
        __slice_from_raw[T](self.ptr, self.len)
    }

    pub fn as_slice_mut(inout self) -> SliceMut[T] {
        __slice_mut_from_raw[T](self.ptr, self.len)
    }

    pub fn as_ptr(self) -> *T {
        self.ptr
    }

    /// Starts to load element `i` into the cache; for `i` out of range it does nothing useful, and no harm.
    pub fn prefetch(self, i: usize) {
        __ptr_prefetch[T](self.ptr, i)
    }

    pub fn reserve(inout self, additional: usize) {
        if additional > self.cap - self.len {
            self.make_room(additional)
        }
    }

    @cold
    fn make_room(inout self, additional: usize) {
        let max_usize = 18446744073709551615usize
        if additional > max_usize - self.len {
            __abort("the length of a `List` is too large")
        }
        let needed = self.len + additional
        // Rust Vec growth policy: start at 4 (or needed), then double. But 16 bytes at least.
        var new_cap = if self.cap > max_usize / 2usize {
            needed
        } else {
            self.cap * 2usize
        }
        let least = __least_cap[T]()
        if new_cap < least {
            new_cap = least
        }
        if new_cap < needed {
            new_cap = needed
        }
        if self.cap == 0usize {
            self.ptr = __ptr_alloc[T](new_cap)
        } else {
            self.ptr = __ptr_realloc[T](self.ptr, self.cap, new_cap)
        }
        self.cap = new_cap
    }

    fn grow(inout self) {
        let (ptr, cap) = __grown[T](self.ptr, self.cap)
        self.ptr = ptr
        self.cap = cap
    }

    pub fn push(inout self, move val: T) {
        if self.len == self.cap {
            self.grow()
        }
        __ptr_write[T](self.ptr, self.len, move val)
        self.len += 1usize
    }

    pub fn pop(inout self) -> Option[T] {
        if self.len == 0usize {
            return None
        }
        self.len -= 1usize
        Some(__ptr_read[T](self.ptr, self.len))
    }

    pub fn set(inout self, idx: usize, move val: T) requires idx < self.len() {
        __ptr_drop_in_place[T](self.ptr, idx)
        __ptr_write[T](self.ptr, idx, move val)
    }

    pub fn insert(inout self, idx: usize, move val: T) requires idx <= self.len() {
        if self.len == self.cap {
            self.reserve(1usize)
        }
        let tail_len = self.len - idx
        if tail_len > 0usize {
            let src = __ptr_offset[T](self.ptr, idx)
            let dst = __ptr_offset[T](self.ptr, idx + 1usize)
            __ptr_copy[T](src, dst, tail_len)
        }
        __ptr_write[T](self.ptr, idx, move val)
        self.len += 1usize
    }

    pub fn remove(inout self, idx: usize) -> T requires idx < self.len() {
        let val = __ptr_read[T](self.ptr, idx)
        let tail_len = self.len - idx - 1usize
        if tail_len > 0usize {
            let src = __ptr_offset[T](self.ptr, idx + 1usize)
            let dst = __ptr_offset[T](self.ptr, idx)
            __ptr_copy[T](src, dst, tail_len)
        }
        self.len -= 1usize
        val
    }

    pub fn swap_remove(inout self, idx: usize) -> T requires idx < self.len() {
        let last_idx = self.len - 1usize
        let val = __ptr_read[T](self.ptr, idx)
        if idx != last_idx {
            let last_val = __ptr_read[T](self.ptr, last_idx)
            __ptr_write[T](self.ptr, idx, move last_val)
        }
        self.len -= 1usize
        val
    }

    pub fn swap(inout self, i: usize, j: usize) requires i < self.len() && j < self.len() {
        if i == j {
            return
        }
        let a = __ptr_read[T](self.ptr, i)
        let b = __ptr_read[T](self.ptr, j)
        __ptr_write[T](self.ptr, i, move b)
        __ptr_write[T](self.ptr, j, move a)
    }

    pub fn truncate(inout self, new_len: usize) {
        if new_len >= self.len {
            return
        }
        var i = new_len
        while i < self.len {
            __ptr_drop_in_place[T](self.ptr, i)
            i += 1usize
        }
        self.len = new_len
    }

    pub fn clear(inout self) {
        self.truncate(0usize)
    }

    pub fn shrink(inout self) {
        if self.len == self.cap {
            return
        }
        if self.len == 0usize {
            if self.cap > 0usize {
                __ptr_dealloc[T](self.ptr, self.cap)
                self.ptr = Ptr[T].null()
                self.cap = 0usize
            }
            return
        }
        self.ptr = __ptr_realloc[T](self.ptr, self.cap, self.len)
        self.cap = self.len
    }

    pub fn reverse(inout self) {
        __reverse[T](self.ptr, self.len)
    }
}

// The element stays in the list: see `__Lent` in `iter.ks`.
impl[T] List[T] {
    pub fn get(self, idx: usize) -> Option[__Lent[T]] {
        if idx >= self.len {
            return None
        }
        Some(__lend[T](self.ptr, idx))
    }

    pub fn first(self) -> Option[__Lent[T]] {
        self.get(0usize)
    }

    pub fn last(self) -> Option[__Lent[T]] {
        if self.len == 0usize {
            return None
        }
        self.get(self.len - 1usize)
    }
}

impl[T: Copyable] List[T] {
    pub fn filled(len: usize, val: T) -> List[T] {
        if len == 0usize {
            return List[T](ptr: Ptr[T].null(), len: 0usize, cap: 0usize)
        }
        // A small one is faster to write here. A size that wraps stops in `__ptr_alloc`.
        if __copies_bits[T]() && len.wrapping_mul(__mem_size_of[T]()) >= 65536usize && __is_zero_bits[T](val) {
            return List[T](ptr: __ptr_alloc_zeroed[T](len), len: len, cap: len)
        }
        let p = __ptr_alloc[T](len)
        var i: usize = 0usize
        while i < len {
            __ptr_write[T](p, i, val.copy())
            i += 1usize
        }
        List[T](ptr: p, len: len, cap: len)
    }

    pub fn extend_from_slice(inout self, other: Slice[T]) {
        let n = __slice_len[T](other)
        if n == 0usize {
            return
        }
        self.reserve(n)
        let src = __slice_raw_ptr[T](other)
        let dst = __ptr_offset[T](self.ptr, self.len)
        if __copies_bits[T]() {
            __ptr_copy_nonoverlapping[T](src, dst, n)
        } else {
            var i: usize = 0usize
            while i < n {
                let cloned = __place_at[T](src, i).copy()
                __ptr_write[T](dst, i, move cloned)
                i += 1usize
            }
        }
        self.len += n
    }
}

impl[T] Index for List[T] {
    type Idx = usize
    type Output = __Lent[T]
    fn index(self, idx: usize) -> __Lent[T] requires idx < self.len() {
        __lend[T](self.ptr, idx)
    }
}

impl[T] Drop for List[T] {
    fn drop(inout self) {
        if self.cap > 0usize {
            var i: usize = 0usize
            while i < self.len {
                __ptr_drop_in_place[T](self.ptr, i)
                i += 1usize
            }
            __ptr_dealloc[T](self.ptr, self.cap)
            self.ptr = Ptr[T].null()
            self.len = 0usize
            self.cap = 0usize
        }
    }
}

impl[T: Copyable] Copyable for List[T] {
    fn copy(self) -> List[T] {
        var out = List[T].with_capacity(self.len)
        var i: usize = 0usize
        while i < self.len {
            let cloned = __place_at[T](self.ptr, i).copy()
            __ptr_write[T](out.ptr, i, move cloned)
            i += 1usize
        }
        out.len = self.len
        out
    }
}
