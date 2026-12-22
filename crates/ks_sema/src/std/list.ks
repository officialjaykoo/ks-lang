@lang(List, owns_memory) pub type List[T] {
    ptr: *T,
    len: usize,
    cap: usize,
}

unsafe impl[T: Sendable] Sendable for List[T] {}
unsafe impl[T: Sync] Sync for List[T] {}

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

    pub fn reserve(inout self, additional: usize) {
        if additional <= self.cap - self.len {
            return
        }
        let max_usize = 0usize - 1usize
        if additional > max_usize - self.len {
            __abort()
        }
        let needed = self.len + additional
        // Rust Vec growth policy: start at 4 (or needed), then double.
        var new_cap = if self.cap > max_usize / 2usize {
            needed
        } else {
            self.cap * 2usize
        }
        if new_cap < 4usize {
            new_cap = 4usize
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

    @cold
    fn grow(inout self) {
        var new_cap = self.cap * 2usize
        if new_cap < 4usize {
            new_cap = 4usize
        }
        if self.cap == 0usize {
            self.ptr = __ptr_alloc[T](new_cap)
        } else {
            self.ptr = __ptr_realloc[T](self.ptr, self.cap, new_cap)
        }
        self.cap = new_cap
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

    pub fn set(inout self, idx: usize, move val: T) {
        if idx >= self.len {
            __abort()
        }
        __ptr_drop_in_place[T](self.ptr, idx)
        __ptr_write[T](self.ptr, idx, move val)
    }

    pub fn insert(inout self, idx: usize, move val: T) {
        if idx > self.len {
            __abort()
        }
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

    pub fn remove(inout self, idx: usize) -> T {
        if idx >= self.len {
            __abort()
        }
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

    pub fn swap_remove(inout self, idx: usize) -> T {
        if idx >= self.len {
            __abort()
        }
        let last_idx = self.len - 1usize
        let val = __ptr_read[T](self.ptr, idx)
        if idx != last_idx {
            let last_val = __ptr_read[T](self.ptr, last_idx)
            __ptr_write[T](self.ptr, idx, move last_val)
        }
        self.len -= 1usize
        val
    }

    pub fn swap(inout self, i: usize, j: usize) {
        if i >= self.len || j >= self.len {
            __abort()
        }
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
        if self.len <= 1usize {
            return
        }
        var lo: usize = 0usize
        var hi = self.len - 1usize
        while lo < hi {
            self.swap(lo, hi)
            lo += 1usize
            hi -= 1usize
        }
    }
}

impl[T: Copyable] List[T] {
    pub fn filled(len: usize, val: T) -> List[T] {
        if len == 0usize {
            return List[T](ptr: Ptr[T].null(), len: 0usize, cap: 0usize)
        }
        let p = __ptr_alloc[T](len)
        var i: usize = 0usize
        while i < len {
            __ptr_write[T](p, i, val.copy())
            i += 1usize
        }
        List[T](ptr: p, len: len, cap: len)
    }

    pub fn get(self, idx: usize) -> Option[T] {
        if idx >= self.len {
            return None
        }
        let v = __ptr_read[T](self.ptr, idx)
        let cloned = v.copy()
        __mem_forget[T](move v)
        Some(cloned)
    }

    pub fn first(self) -> Option[T] {
        self.get(0usize)
    }

    pub fn last(self) -> Option[T] {
        if self.len == 0usize {
            return None
        }
        self.get(self.len - 1usize)
    }

    pub fn extend_from_slice(inout self, other: Slice[T]) {
        let n = __slice_len[T](other)
        if n == 0usize {
            return
        }
        self.reserve(n)
        let src = __slice_raw_ptr[T](other)
        let dst = __ptr_offset[T](self.ptr, self.len)
        if __ty_is_copy[T]() {
            __ptr_copy_nonoverlapping[T](src, dst, n)
        } else {
            var i: usize = 0usize
            while i < n {
                let v = __ptr_read[T](src, i)
                let cloned = v.copy()
                __mem_forget[T](move v)
                __ptr_write[T](dst, i, move cloned)
                i += 1usize
            }
        }
        self.len += n
    }
}

impl[T: Copyable] Index for List[T] {
    type Idx = usize
    type Output = T
    fn index(self, idx: usize) -> T {
        if idx >= self.len {
            __abort()
        }
        let v = __ptr_read[T](self.ptr, idx)
        let cloned = v.copy()
        __mem_forget[T](move v)
        cloned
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
            let v = __ptr_read[T](self.ptr, i)
            let cloned = v.copy()
            __mem_forget[T](move v)
            __ptr_write[T](out.ptr, i, move cloned)
            i += 1usize
        }
        out.len = self.len
        out
    }
}
