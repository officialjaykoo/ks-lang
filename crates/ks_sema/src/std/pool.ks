// Typed Generational Slab Pool — Stage 2, Milestone 9.
// `Pool[T]` stores same-size objects in a doubling flat slab (SoA metadata + data
// allocated through `__ks_alloc` starting at 64 slots) with O(1) `insert` / `remove` /
// `get` / `with_ref` / `with_mut`, O(1) free-list slot reuse, and 32-bit generation
// counters on `Handle[T]` so stale handles are always detected safely.

@lang(Handle) pub type Handle[T] {
    idx: u32,
    gen: u32,
}

impl[T] Handle[T] {
    pub fn invalid() -> Handle[T] {
        Handle[T](idx: 0u32, gen: 0u32)
    }

    pub fn index(self) -> u32 {
        self.idx
    }

    pub fn generation(self) -> u32 {
        self.gen
    }
}

impl[T] Copyable for Handle[T] {
    fn copy(self) -> Handle[T] {
        Handle[T](idx: self.idx, gen: self.gen)
    }
}

impl[T] Eq for Handle[T] {
    fn eq(self, other: Handle[T]) -> bool {
        self.idx == other.idx && self.gen == other.gen
    }
}

impl[T] Hash for Handle[T] {
    fn hash(self) -> u64 {
        let combined = self.idx.to_u64().shl(32u64).bit_or(self.gen.to_u64())
        __hash_mix_u64(combined)
    }
}

type PoolMeta {
    gen: u32,
    occupied: u8,
    next_free: u32,
}

@lang(Pool, owns_memory) pub type Pool[T] {
    meta_ptr: *PoolMeta,
    data_ptr: *T,
    len: usize,
    cap: usize,
    live: usize,
    free_head: u32,
}

unsafe impl[T: Sendable] Sendable for Pool[T] {}
unsafe impl[T: Sync] Sync for Pool[T] {}

impl[T] Pool[T] {
    pub fn new() -> Pool[T] {
        Pool[T](
            meta_ptr: Ptr[PoolMeta].null(),
            data_ptr: Ptr[T].null(),
            len: 0usize,
            cap: 0usize,
            live: 0usize,
            free_head: 4294967295u32,
        )
    }

    pub fn with_capacity(cap: usize) -> Pool[T] {
        if cap == 0usize {
            return Pool[T].new()
        }
        let mp = __ptr_alloc[PoolMeta](cap)
        let dp = __ptr_alloc[T](cap)
        Pool[T](
            meta_ptr: mp,
            data_ptr: dp,
            len: 0usize,
            cap: cap,
            live: 0usize,
            free_head: 4294967295u32,
        )
    }

    pub fn len(self) -> usize {
        self.live
    }

    pub fn capacity(self) -> usize {
        self.cap
    }

    pub fn is_empty(self) -> bool {
        self.live == 0usize
    }

    @cold
    fn grow(inout self) {
        let max_usize = 0usize - 1usize
        if self.cap > max_usize / 2usize {
            __abort()
        }
        let new_cap = if self.cap == 0usize { 64usize } else { self.cap * 2usize }
        if self.cap == 0usize {
            self.meta_ptr = __ptr_alloc[PoolMeta](new_cap)
            self.data_ptr = __ptr_alloc[T](new_cap)
        } else {
            self.meta_ptr = __ptr_realloc[PoolMeta](self.meta_ptr, self.cap, new_cap)
            self.data_ptr = __ptr_realloc[T](self.data_ptr, self.cap, new_cap)
        }
        self.cap = new_cap
    }

    pub fn insert(inout self, move val: T) -> Handle[T] {
        if self.free_head != 4294967295u32 {
            let slot_idx = self.free_head.to_usize()
            let meta = __ptr_read[PoolMeta](self.meta_ptr, slot_idx)
            self.free_head = meta.next_free
            let new_meta = PoolMeta(gen: meta.gen, occupied: 1u8, next_free: 4294967295u32)
            __ptr_write[PoolMeta](self.meta_ptr, slot_idx, move new_meta)
            __ptr_write[T](self.data_ptr, slot_idx, move val)
            self.live += 1usize
            return Handle[T](idx: slot_idx.wrapping_to_u32(), gen: meta.gen)
        }
        if self.len >= 4294967295usize {
            __abort()
        }
        if self.len == self.cap {
            self.grow()
        }
        let slot_idx = self.len
        self.len += 1usize
        let m = PoolMeta(gen: 1u32, occupied: 1u8, next_free: 4294967295u32)
        __ptr_write[PoolMeta](self.meta_ptr, slot_idx, move m)
        __ptr_write[T](self.data_ptr, slot_idx, move val)
        self.live += 1usize
        Handle[T](idx: slot_idx.wrapping_to_u32(), gen: 1u32)
    }

    pub fn is_alive(self, h: Handle[T]) -> bool {
        if h.gen == 0u32 {
            return false
        }
        let i = h.idx.to_usize()
        if i >= self.len {
            return false
        }
        let m = __ptr_read[PoolMeta](self.meta_ptr, i)
        m.occupied != 0u8 && m.gen == h.gen
    }

    pub fn remove(inout self, h: Handle[T]) -> Option[T] {
        if !self.is_alive(h) {
            return None
        }
        let i = h.idx.to_usize()
        let m = __ptr_read[PoolMeta](self.meta_ptr, i)
        let val = __ptr_read[T](self.data_ptr, i)
        var next_gen = m.gen + 1u32
        if next_gen == 0u32 {
            next_gen = 1u32
        }
        let updated = PoolMeta(gen: next_gen, occupied: 0u8, next_free: self.free_head)
        __ptr_write[PoolMeta](self.meta_ptr, i, move updated)
        self.free_head = h.idx
        self.live -= 1usize
        Some(val)
    }

    pub fn set(inout self, h: Handle[T], move val: T) -> bool {
        if !self.is_alive(h) {
            return false
        }
        let i = h.idx.to_usize()
        __ptr_drop_in_place[T](self.data_ptr, i)
        __ptr_write[T](self.data_ptr, i, move val)
        true
    }

    // Internal helper for compiler-lowered `with_ref` / `with_mut`: returns a pointer to the element, or null.
    pub fn __slot_addr(self, h: Handle[T]) -> *T {
        if !self.is_alive(h) {
            return Ptr[T].null()
        }
        __ptr_offset[T](self.data_ptr, h.idx.to_usize())
    }
}

impl[T: Copyable] Pool[T] {
    pub fn get(self, h: Handle[T]) -> Option[T] {
        if !self.is_alive(h) {
            return None
        }
        let i = h.idx.to_usize()
        let v = __ptr_read[T](self.data_ptr, i)
        let cloned = v.copy()
        __mem_forget[T](move v)
        Some(cloned)
    }
}

impl[T] Drop for Pool[T] {
    fn drop(inout self) {
        if self.cap > 0usize {
            var i: usize = 0usize
            while i < self.len {
                let m = __ptr_read[PoolMeta](self.meta_ptr, i)
                if m.occupied != 0u8 {
                    __ptr_drop_in_place[T](self.data_ptr, i)
                }
                i += 1usize
            }
            __ptr_dealloc[PoolMeta](self.meta_ptr, self.cap)
            __ptr_dealloc[T](self.data_ptr, self.cap)
            self.meta_ptr = Ptr[PoolMeta].null()
            self.data_ptr = Ptr[T].null()
            self.len = 0usize
            self.cap = 0usize
            self.live = 0usize
            self.free_head = 4294967295u32
        }
    }
}
