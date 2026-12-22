// Double-ended queue: a ring buffer in one allocation, as Rust's `VecDeque`. The values are at
// `head`, `head + 1`, ... and go on from the start of the memory after its end.
@lang(Deque, owns_memory) pub type Deque[T] {
    ptr: *T,
    head: usize,
    len: usize,
    cap: usize,
}

unsafe impl[T: Sendable] Sendable for Deque[T] {}
unsafe impl[T: Sync] Sync for Deque[T] {}

impl[T] Deque[T] {
    pub fn new() -> Deque[T] {
        Deque[T](ptr: Ptr[T].null(), head: 0usize, len: 0usize, cap: 0usize)
    }

    pub fn with_capacity(cap: usize) -> Deque[T] {
        if cap == 0usize {
            return Deque[T].new()
        }
        Deque[T](ptr: __ptr_alloc[T](cap), head: 0usize, len: 0usize, cap: cap)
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

    // Where value `i` is in memory. `i` is at most `cap`.
    fn slot(self, i: usize) -> usize {
        // `head + i` cannot overflow: both are at most `cap`, and an allocation is below 2^63 bytes.
        let at = __wrapping_add_u64(self.head.to_u64(), i.to_u64()).to_usize()
        if at >= self.cap { at - self.cap } else { at }
    }

    @cold
    fn move_to(inout self, new_cap: usize) {
        let p = __ptr_alloc[T](new_cap)
        if self.cap > 0usize {
            let to_end = self.cap - self.head
            let first = if self.len < to_end { self.len } else { to_end }
            __ptr_copy_nonoverlapping[T](__ptr_offset[T](self.ptr, self.head), p, first)
            __ptr_copy_nonoverlapping[T](self.ptr, __ptr_offset[T](p, first), self.len - first)
            __ptr_dealloc[T](self.ptr, self.cap)
        }
        self.ptr = p
        self.head = 0usize
        self.cap = new_cap
    }

    pub fn reserve(inout self, additional: usize) {
        if additional <= self.cap - self.len {
            return
        }
        let needed = self.len + additional
        let double = self.cap * 2usize
        let new_cap = if double < needed { needed } else { double }
        self.move_to(if new_cap < 4usize { 4usize } else { new_cap })
    }

    pub fn push_back(inout self, move val: T) {
        if self.len == self.cap {
            self.reserve(1usize)
        }
        __ptr_write[T](self.ptr, self.slot(self.len), move val)
        self.len += 1usize
    }

    pub fn push_front(inout self, move val: T) {
        if self.len == self.cap {
            self.reserve(1usize)
        }
        self.head = if self.head == 0usize { self.cap - 1usize } else { self.head - 1usize }
        __ptr_write[T](self.ptr, self.head, move val)
        self.len += 1usize
    }

    pub fn pop_front(inout self) -> Option[T] {
        if self.len == 0usize {
            return None
        }
        let at = self.head
        self.head = self.slot(1usize)
        self.len -= 1usize
        Some(__ptr_read[T](self.ptr, at))
    }

    pub fn pop_back(inout self) -> Option[T] {
        if self.len == 0usize {
            return None
        }
        self.len -= 1usize
        Some(__ptr_read[T](self.ptr, self.slot(self.len)))
    }

    // Value `i` from the front, in place. Aborts if there is none.
    pub fn value(self, i: usize) -> let T {
        if i >= self.len {
            __abort()
        }
        __place_at[T](self.ptr, self.slot(i))
    }

    pub fn value_mut(inout self, i: usize) -> inout T {
        if i >= self.len {
            __abort()
        }
        __place_at[T](self.ptr, self.slot(i))
    }

    pub fn clear(inout self) {
        var i: usize = 0usize
        while i < self.len {
            __ptr_drop_in_place[T](self.ptr, self.slot(i))
            i += 1usize
        }
        self.head = 0usize
        self.len = 0usize
    }

    pub fn iter(self) -> DequeIter[T] {
        DequeIter[T](ptr: self.ptr, head: self.head, len: self.len, cap: self.cap)
    }
}

impl[T] Deque[T] {
    pub fn get(self, i: usize) -> Option[__Lent[T]] {
        if i >= self.len {
            return None
        }
        Some(__lend[T](self.ptr, self.slot(i)))
    }

    pub fn front(self) -> Option[__Lent[T]] {
        self.get(0usize)
    }

    pub fn back(self) -> Option[__Lent[T]] {
        if self.len == 0usize {
            return None
        }
        self.get(self.len - 1usize)
    }
}

impl[T] Index for Deque[T] {
    type Idx = usize
    type Output = __Lent[T]
    fn index(self, idx: usize) -> __Lent[T] {
        if idx >= self.len {
            __abort()
        }
        __lend[T](self.ptr, self.slot(idx))
    }
}

impl[T] Drop for Deque[T] {
    fn drop(inout self) {
        if self.cap > 0usize {
            self.clear()
            __ptr_dealloc[T](self.ptr, self.cap)
            self.ptr = Ptr[T].null()
            self.cap = 0usize
        }
    }
}

impl[T: Copyable] Copyable for Deque[T] {
    fn copy(self) -> Deque[T] {
        var out = Deque[T].with_capacity(self.len)
        for x in self.iter() {
            out.push_back(x.copy())
        }
        out
    }
}

impl[T: Show] Show for Deque[T] {
    fn show(self, inout buf: String) {
        buf.push('[')
        var i: usize = 0usize
        while i < self.len {
            if i > 0usize {
                buf.push_str(", ")
            }
            self.value(i).show(&buf)
            i += 1usize
        }
        buf.push(']')
    }
}

impl[T: Debug] Debug for Deque[T] {
    fn debug(self, inout buf: String) {
        buf.push('[')
        var i: usize = 0usize
        while i < self.len {
            if i > 0usize {
                buf.push_str(", ")
            }
            self.value(i).debug(&buf)
            i += 1usize
        }
        buf.push(']')
    }
}

@lang(DequeIter, second_class) pub type DequeIter[T] {
    ptr: *T,
    head: usize,
    len: usize,
    cap: usize,
}

impl[T] Iter for DequeIter[T] {
    type Item = __Lent[T]
    fn next(inout self) -> Option[__Lent[T]] {
        if self.len == 0usize {
            return None
        }
        let x: __Lent[T] = __lend[T](self.ptr, self.head)
        self.head = if self.head + 1usize == self.cap { 0usize } else { self.head + 1usize }
        self.len -= 1usize
        Some(x)
    }
}
