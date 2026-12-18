// Region (Bump Arena) — Stage 2, Milestone 9 (updated: 512 B geometric chunks).
// `region r { ... }` creates a scoped bump arena backed by doubling chunks
// (starting at 512 B, matching bumpalo) allocated through `__ks_alloc`. All chunks
// are freed in bulk when the region block exits, with zero per-object `free` and
// zero per-object `Drop`. Small chunks with `align <= 16` hit the direct `malloc`
// fast path (lock-free LFH/tcache) instead of forcing over-aligned 64 KB blocks.
// Types with non-trivial `Drop` are statically rejected from region allocation (`E0035`),
// and any region-allocated value/view escaping `r` is statically rejected (`E0035`).

type RegionChunk {
    ptr: usize,
    cap: usize,
    align: usize,
}

pub type Region {
    cur_ptr: usize,
    cur_off: usize,
    cur_cap: usize,
    cur_align: usize,
    old_chunks: List[RegionChunk],
}

pub type RegionBox[T] {
    ptr: usize,
}

pub type RegionId[T] {
    chunk: u32,
    off: u32,
}

impl[T] RegionId[T] {
    pub fn invalid() -> RegionId[T] {
        RegionId[T](chunk: 4294967295u32, off: 0u32)
    }

    pub fn is_valid(self) -> bool {
        self.chunk != 4294967295u32
    }
}

impl[T] Copyable for RegionId[T] {
    fn copy(self) -> RegionId[T] {
        RegionId[T](chunk: self.chunk, off: self.off)
    }
}

impl[T] Eq for RegionId[T] {
    fn eq(self, other: RegionId[T]) -> bool {
        self.chunk == other.chunk && self.off == other.off
    }
}

impl Region {
    pub fn __new() -> Region {
        Region(
            cur_ptr: 0usize,
            cur_off: 0usize,
            cur_cap: 0usize,
            cur_align: 16usize,
            old_chunks: List[RegionChunk].new(),
        )
    }

    pub fn chunk_count(self) -> usize {
        let cur = if self.cur_cap > 0usize { 1usize } else { 0usize }
        cur + self.old_chunks.len()
    }

    pub fn bytes_used(self) -> usize {
        var total = self.cur_off
        var i: usize = 0usize
        while i < self.old_chunks.len() {
            total += self.old_chunks[i].cap
            i += 1usize
        }
        total
    }

    fn bump_alloc(inout self, size: usize, align: usize) -> usize {
        let a = if align < 1usize { 1usize } else { align }
        let rem = self.cur_off % a
        let pad = if rem == 0usize { 0usize } else { a - rem }
        let start = self.cur_off + pad
        if self.cur_cap > 0usize && start + size <= self.cur_cap && a <= self.cur_align {
            self.cur_off = start + size
            return self.cur_ptr + start
        }
        // Save previous chunk if active.
        if self.cur_cap > 0usize {
            self.old_chunks.push(RegionChunk(
                ptr: self.cur_ptr,
                cap: self.cur_cap,
                align: self.cur_align,
            ))
        }
        var new_cap = if self.cur_cap == 0usize { 512usize } else { self.cur_cap * 2usize }
        if new_cap < size {
            new_cap = size
        }
        let chunk_align = if a > 16usize { a } else { 16usize }
        let p = __mem_alloc_raw(new_cap, chunk_align)
        self.cur_ptr = p
        self.cur_cap = new_cap
        self.cur_align = chunk_align
        self.cur_off = size
        p
    }

    fn id_ptr(self, chunk: u32, off: u32, sz: usize) -> usize {
        let ci = chunk.to_usize()
        let o = off.to_usize()
        let n_old = self.old_chunks.len()
        if ci == n_old {
            if o + sz > self.cur_off {
                __abort()
            }
            return self.cur_ptr + o
        }
        if ci < n_old {
            let c = self.old_chunks[ci]
            if o + sz > c.cap {
                __abort()
            }
            return c.ptr + o
        }
        __abort()
        0usize
    }

    pub fn alloc[T](inout self, sink val: T) -> RegionBox[T] {
        let sz = __mem_size_of[T]()
        let al = __mem_align_of[T]()
        let p = self.bump_alloc(sz, al)
        __mem_write[T](p, 0usize, move val)
        RegionBox[T](ptr: p)
    }

    pub fn alloc_id[T](inout self, sink val: T) -> RegionId[T] {
        let sz = __mem_size_of[T]()
        let al = __mem_align_of[T]()
        let p = self.bump_alloc(sz, al)
        __mem_write[T](p, 0usize, move val)
        let off = p - self.cur_ptr
        if off > 4294967295usize {
            __abort()
        }
        RegionId[T](
            chunk: self.old_chunks.len().wrapping_to_u32(),
            off: off.wrapping_to_u32(),
        )
    }

    pub fn get[T: Copyable](self, id: RegionId[T]) -> T {
        let sz = __mem_size_of[T]()
        let p = self.id_ptr(id.chunk, id.off, sz)
        let v = __mem_read[T](p, 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        cloned
    }

    pub fn set[T](inout self, id: RegionId[T], sink val: T) {
        let sz = __mem_size_of[T]()
        let p = self.id_ptr(id.chunk, id.off, sz)
        __mem_write[T](p, 0usize, move val)
    }

    pub fn alloc_slice[T: Copyable](inout self, len: usize, fill: T) -> SliceMut[T] {
        if len == 0usize {
            return __slice_mut_from_parts[T](__mem_align_of[T](), 0usize)
        }
        let sz = __mem_size_of[T]() * len
        let al = __mem_align_of[T]()
        let p = self.bump_alloc(sz, al)
        var i: usize = 0usize
        while i < len {
            __mem_write[T](p, i, fill.copy())
            i += 1usize
        }
        __slice_mut_from_parts[T](p, len)
    }
}

impl Drop for Region {
    fn drop(inout self) {
        if self.cur_cap > 0usize {
            __mem_dealloc_raw(self.cur_ptr, self.cur_cap, self.cur_align)
            self.cur_ptr = 0usize
            self.cur_off = 0usize
            self.cur_cap = 0usize
        }
        var i: usize = 0usize
        while i < self.old_chunks.len() {
            let c = self.old_chunks[i]
            __mem_dealloc_raw(c.ptr, c.cap, c.align)
            i += 1usize
        }
    }
}

impl[T] RegionBox[T] {
    pub fn as_ptr(self) -> *T {
        Ptr[T].from_addr(self.ptr)
    }

    pub fn set(inout self, sink val: T) {
        __mem_write[T](self.ptr, 0usize, move val)
    }
}

impl[T: Copyable] RegionBox[T] {
    pub fn get(self) -> T {
        let v = __mem_read[T](self.ptr, 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        cloned
    }
}
