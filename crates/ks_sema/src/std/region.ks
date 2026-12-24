// Region (Bump Arena) — Stage 2, Milestone 9 (updated: 512 B geometric chunks).
// `region r { ... }` creates a scoped bump arena backed by doubling chunks
// (starting at 512 B, matching bumpalo) allocated through `__ks_alloc`. All chunks
// are freed in bulk when the region block exits, with zero per-object `free` and
// zero per-object `Drop`. Small chunks with `align <= 16` hit the direct `malloc`
// fast path (lock-free LFH/tcache) instead of forcing over-aligned 64 KB blocks.
// Types with non-trivial `Drop` are statically rejected from region allocation (`E0035`),
// and any region-allocated value/view escaping `r` is statically rejected (`E0035`).

// In a loop, the compiler makes the region once and calls `__reset` at the end of each round, so that
// the next one finds its memory (`ks_mir/src/passes/regions.rs`).

type RegionChunk {
    ptr: *u8,
    cap: usize,
    align: usize,
}

@lang(Region, second_class, region_ref) pub type Region {
    cur_ptr: *u8,
    cur_off: usize,
    cur_cap: usize,
    cur_align: usize,
    old_chunks: List[RegionChunk],
}

@lang(RegionBox, second_class, region_ref) pub type RegionBox[T] {
    ptr: *T,
}

// The address is a `usize`, not a `*T`: LLVM's argument promotion skips pointers in recursive
// functions, so a tree walk would pass every id through the stack (binary-trees: 7% slower).
@lang(RegionId, region_ref) pub type RegionId[T] {
    addr: usize,
}

impl[T] RegionId[T] {
    pub fn invalid() -> RegionId[T] {
        RegionId[T](addr: 0usize)
    }

    pub fn is_valid(self) -> bool {
        self.addr != 0usize
    }
}

impl[T] Copyable for RegionId[T] {
    fn copy(self) -> RegionId[T] {
        RegionId[T](addr: self.addr)
    }
}

impl[T] Eq for RegionId[T] {
    fn eq(self, other: RegionId[T]) -> bool {
        self.addr == other.addr
    }
}

impl Region {
    fn __new() -> Region {
        Region(
            cur_ptr: Ptr[u8].null(),
            cur_off: 0usize,
            cur_cap: 0usize,
            cur_align: 16usize,
            old_chunks: List[RegionChunk].new(),
        )
    }

    pub fn chunk_count(self) -> usize {
        // A chunk that an earlier round of a loop left does not count until it is used.
        let cur = if self.cur_off > 0usize { 1usize } else { 0usize }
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

    @cold
    fn bump_alloc_slow(inout self, size: usize, align: usize) -> *u8 {
        let a = if align < 1usize { 1usize } else { align }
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

    fn bump_alloc(inout self, size: usize, align: usize) -> *u8 {
        let a = if align < 1usize { 1usize } else { align }
        let mask = (a - 1usize).to_u64()
        let start = __bit_and_u64(
            (self.cur_off + a - 1usize).to_u64(),
            __bit_xor_u64(mask, 0xFFFFFFFFFFFFFFFFu64),
        ).to_usize()
        if self.cur_cap > 0usize && start >= self.cur_off && start <= self.cur_cap && size <= self.cur_cap - start && (a <= 16usize || a <= self.cur_align) {
            self.cur_off = start + size
            return __ptr_offset[u8](self.cur_ptr, start)
        }
        self.bump_alloc_slow(size, a)
    }

    // Empties the region and keeps its largest chunk, which is the last one: rounds that need as much
    // as this one allocate nothing.
    fn __reset(inout self) {
        if self.old_chunks.len() > 0usize || self.cur_cap > 65536usize && self.cur_off < self.cur_cap / 4usize {
            self.trim()
        }
        self.cur_off = 0usize
    }

    // A chunk above 64 KB goes if the round used less than a quarter of it. A round that filled it
    // comes before each time that happens, so it is never more work than to free it every round.
    @cold
    fn trim(inout self) {
        if self.old_chunks.len() == 0usize {
            self.free_current()
            return
        }
        self.free_old()
        self.old_chunks.clear()
    }

    fn free_current(inout self) {
        __mem_dealloc_raw(self.cur_ptr, self.cur_cap, self.cur_align)
        self.cur_ptr = Ptr[u8].null()
        self.cur_off = 0usize
        self.cur_cap = 0usize
    }

    fn free_old(self) {
        var i: usize = 0usize
        while i < self.old_chunks.len() {
            let c = self.old_chunks[i]
            __mem_dealloc_raw(c.ptr, c.cap, c.align)
            i += 1usize
        }
    }

    pub fn alloc[T](inout self, move val: T) -> RegionBox[T] {
        let sz = __mem_size_of[T]()
        let al = __mem_align_of[T]()
        let p = self.bump_alloc(sz, al).cast[T]()
        __ptr_write[T](p, 0usize, move val)
        RegionBox[T](ptr: p)
    }

    pub fn alloc_id[T](inout self, move val: T) -> RegionId[T] {
        let sz = __mem_size_of[T]()
        let al = __mem_align_of[T]()
        let p = self.bump_alloc(sz, al).cast[T]()
        __ptr_write[T](p, 0usize, move val)
        RegionId[T](addr: p.addr())
    }

    // A copy, not a place: `id` may belong to another region, whose `set` would change the place
    // behind a view of this one. What a region holds has no `Drop`, so the copy allocates nothing.
    pub fn get[T: Copyable](self, id: RegionId[T]) -> T {
        if id.addr == 0usize {
            __abort("this `RegionId` names no value")
        }
        let v = __ptr_read[T](Ptr[T].from_addr(id.addr), 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        cloned
    }

    pub fn set[T](inout self, id: RegionId[T], move val: T) {
        if id.addr == 0usize {
            __abort("this `RegionId` names no value")
        }
        __ptr_write[T](Ptr[T].from_addr(id.addr), 0usize, move val)
    }

    pub fn alloc_slice[T: Copyable](inout self, len: usize, fill: T) -> SliceMut[T] {
        if len == 0usize {
            return __slice_mut_from_raw[T](Ptr[T].from_addr(__mem_align_of[T]()), 0usize)
        }
        let elem_sz = __mem_size_of[T]()
        if elem_sz > 0usize && len > 18446744073709551615usize / elem_sz {
            __abort("an allocation in a region is too large")
        }
        let sz = elem_sz * len
        let al = __mem_align_of[T]()
        let p = self.bump_alloc(sz, al).cast[T]()
        var i: usize = 0usize
        while i < len {
            __ptr_write[T](p, i, fill.copy())
            i += 1usize
        }
        __slice_mut_from_raw[T](p, len)
    }
}

impl Drop for Region {
    fn drop(inout self) {
        if self.cur_cap > 0usize {
            self.free_current()
        }
        self.free_old()
    }
}

impl[T] RegionBox[T] {
    pub fn as_ptr(self) -> *T {
        self.ptr
    }

    pub fn value(self) -> let T {
        __place_at[T](self.ptr, 0usize)
    }

    pub fn value_mut(inout self) -> inout T {
        __place_at[T](self.ptr, 0usize)
    }

    pub fn set(inout self, move val: T) {
        self.value_mut() = move val
    }
}

impl[T] RegionBox[T] {
    pub fn get(self) -> __Lent[T] {
        __lend[T](self.ptr, 0usize)
    }
}
