// SwissTable-inspired open-addressed hash map with 1-byte control metadata per slot:
//   0x00        = EMPTY
//   0x7F        = DELETED (tombstone)
//   0x80 | h2   = FULL, where h2 = top 7 bits of 64-bit hash
// Load factor: max 7/8 (87.5%), power-of-two capacity (minimum 8).
@lang(Map, owns_memory) pub type Map[K, V] {
    ctrl: *u8,
    keys: *K,
    vals: *V,
    len: usize,
    used: usize,
    cap: usize,
}

unsafe impl [K: Sendable, V: Sendable] Sendable for Map[K, V] {}
unsafe impl [K: Sync, V: Sync] Sync for Map[K, V] {}

fn __map_ctrl_tag(h: u64) -> u8 {
    let h2 = __bit_shr_u64(h, 57u64).wrapping_to_u8()
    __bit_or_u8(0x80u8, h2)
}

// Bit `k` is set if slot `i + k` is full.
fn __map_full_16(ctrl: *u8, i: usize) -> u64 {
    unsafe {
        let group = __slice_from_raw[u8](__ptr_offset[u8](ctrl, i), 16usize)
        (Simd[u8, 16].load_unchecked(group, 0usize) >= Simd[u8, 16].splat(0x80u8)).to_bitmask()
    }
}

// The full slots of a table in turn: `bits` has those of the 16 slots before `idx` that are left.
type __MapScan {
    ctrl: *u8,
    cap: usize,
    idx: usize,
    bits: u64,
}

impl __MapScan {
    fn over(ctrl: *u8, cap: usize) -> __MapScan {
        __MapScan(ctrl: ctrl, cap: cap, idx: 0usize, bits: 0u64)
    }

    // The next full slot, or `cap`.
    fn next_slot(inout self) -> usize {
        while self.bits == 0u64 {
            if self.idx >= self.cap {
                return self.cap
            }
            self.bits = __map_full_16(self.ctrl, self.idx)
            self.idx += 16usize
        }
        let i = self.idx - 16usize + self.bits.trailing_zeros().to_usize()
        self.bits = self.bits & (self.bits - 1u64)
        i
    }
}

fn __map_next_pow2(n: usize) -> usize {
    if n > 0x8000000000000000usize {
        __abort("the capacity of a `Map` is too large")
    }
    var c: usize = 16usize
    while c < n {
        c = c * 2usize
    }
    c
}

impl [K: Hash + Eq, V] Map[K, V] {
    pub fn new() -> Map[K, V] {
        Map[K, V](ctrl: Ptr[u8].null(), keys: Ptr[K].null(), vals: Ptr[V].null(), len: 0usize, used: 0usize, cap: 0usize)
    }

    pub fn with_capacity(min_cap: usize) -> Map[K, V] {
        if min_cap == 0usize {
            return Map[K, V].new()
        }
        let max_usize = 18446744073709551615usize
        if min_cap > max_usize / 8usize {
            __abort("the capacity of a `Map` is too large")
        }
        let target = (min_cap * 8usize) / 7usize + 1usize
        let cap = __map_next_pow2(target)
        // Large ones come zeroed. `rehash` writes all of the new map, so it would not gain.
        let ctrl = if cap >= 65536usize { __ptr_alloc_zeroed[u8](cap + 16usize) } else { __ptr_alloc[u8](cap + 16usize) }
        if cap < 65536usize {
            __mem_zero[u8](ctrl.addr(), cap + 16usize)
        }
        let keys = __ptr_alloc[K](cap)
        let vals = __ptr_alloc[V](cap)
        Map[K, V](ctrl: ctrl, keys: keys, vals: vals, len: 0usize, used: 0usize, cap: cap)
    }

    pub fn len(self) -> usize {
        self.len
    }

    pub fn is_empty(self) -> bool {
        self.len == 0usize
    }

    pub fn capacity(self) -> usize {
        self.cap
    }

    fn set_ctrl(inout self, idx: usize, tag: u8) {
        __ptr_write[u8](self.ctrl, idx, tag)
        if idx < 16usize {
            __ptr_write[u8](self.ctrl, idx + self.cap, tag)
        }
    }

    @cold
    fn rehash(inout self, new_cap: usize) {
        let new_ctrl = __ptr_alloc[u8](new_cap + 16usize)
        __mem_zero[u8](new_ctrl.addr(), new_cap + 16usize)
        let new_keys = __ptr_alloc[K](new_cap)
        let new_vals = __ptr_alloc[V](new_cap)
        let mask = (new_cap - 1usize).to_u64()

        var i: usize = 0usize
        while i < self.cap {
            let c = __ptr_read[u8](self.ctrl, i)
            if c >= 0x80u8 {
                let k = __ptr_read[K](self.keys, i)
                let v = __ptr_read[V](self.vals, i)
                let h = k.hash()
                let tag = __map_ctrl_tag(h)
                var pos = __bit_and_u64(h, mask).to_usize()
                var empty_m = __simd_match_u8x16(__ptr_offset[u8](new_ctrl, pos), 0u8)
                while empty_m == 0u32 {
                    pos = __bit_and_u64((pos + 16usize).to_u64(), mask).to_usize()
                    empty_m = __simd_match_u8x16(__ptr_offset[u8](new_ctrl, pos), 0u8)
                }
                let bit = __ctz_u32(empty_m).to_usize()
                let idx = __bit_and_u64((pos + bit).to_u64(), mask).to_usize()
                __ptr_write[u8](new_ctrl, idx, tag)
                if idx < 16usize {
                    __ptr_write[u8](new_ctrl, idx + new_cap, tag)
                }
                __ptr_write[K](new_keys, idx, move k)
                __ptr_write[V](new_vals, idx, move v)
            }
            i += 1usize
        }

        if self.cap > 0usize {
            __ptr_dealloc[u8](self.ctrl, self.cap + 16usize)
            __ptr_dealloc[K](self.keys, self.cap)
            __ptr_dealloc[V](self.vals, self.cap)
        }
        self.ctrl = new_ctrl
        self.keys = new_keys
        self.vals = new_vals
        self.cap = new_cap
        self.used = self.len
    }

    pub fn reserve(inout self, additional: usize) {
        let max_usize = 18446744073709551615usize
        if additional > max_usize - self.used {
            __abort("the capacity of a `Map` is too large")
        }
        let needed = self.used + additional
        if self.cap > 0usize && needed <= (self.cap / 8usize) * 7usize {
            return
        }
        if self.len + additional > max_usize / 8usize {
            __abort("the capacity of a `Map` is too large")
        }
        var target = (self.len + additional) * 8usize / 7usize + 1usize
        if target < self.cap * 2usize {
            target = self.cap * 2usize
        }
        self.rehash(__map_next_pow2(target))
    }

    pub fn contains_key(self, key: K) -> bool {
        if self.len == 0usize {
            return false
        }
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        let mask = (self.cap - 1usize).to_u64()
        var pos = __bit_and_u64(h, mask).to_usize()
        loop {
            var m = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), tag)
            while m != 0u32 {
                let bit = __ctz_u32(m).to_usize()
                let idx = __bit_and_u64((pos + bit).to_u64(), mask).to_usize()
                let eq = __place_at[K](self.keys, idx) == key
                if eq {
                    return true
                }
                m = __bit_and_u64(m.to_u64(), (m - 1u32).to_u64()).wrapping_to_u32()
            }
            if __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0u8) != 0u32 {
                return false
            }
            pos = __bit_and_u64((pos + 16usize).to_u64(), mask).to_usize()
        }
    }

    @cold
    fn grow_one(inout self) {
        self.reserve(1usize)
    }

    fn find_empty_slot(self, h: u64) -> usize {
        let mask = (self.cap - 1usize).to_u64()
        var pos = __bit_and_u64(h, mask).to_usize()
        var em = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0u8)
        while em == 0u32 {
            pos = __bit_and_u64((pos + 16usize).to_u64(), mask).to_usize()
            em = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0u8)
        }
        let bit = __ctz_u32(em).to_usize()
        __bit_and_u64((pos + bit).to_u64(), mask).to_usize()
    }

    pub fn update(inout self, move key: K, move default: V, f: fn(V) -> V) {
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        if self.cap == 0usize {
            self.grow_one()
            let target = __bit_and_u64(h, (self.cap - 1usize).to_u64()).to_usize()
            self.used += 1usize
            let new_v = f(default)
            self.set_ctrl(target, tag)
            __ptr_write[K](self.keys, target, move key)
            __ptr_write[V](self.vals, target, move new_v)
            self.len += 1usize
            return
        }
        let mask = (self.cap - 1usize).to_u64()
        var pos = __bit_and_u64(h, mask).to_usize()
        var first_tombstone = self.cap
        loop {
            var m = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), tag)
            while m != 0u32 {
                let bit = __ctz_u32(m).to_usize()
                let idx = __bit_and_u64((pos + bit).to_u64(), mask).to_usize()
                let eq = __place_at[K](self.keys, idx) == key
                if eq {
                    let old_v = __ptr_read[V](self.vals, idx)
                    let new_v = f(old_v)
                    __ptr_write[V](self.vals, idx, move new_v)
                    return
                }
                m = __bit_and_u64(m.to_u64(), (m - 1u32).to_u64()).wrapping_to_u32()
            }
            if first_tombstone == self.cap {
                let tm = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0x7Fu8)
                if tm != 0u32 {
                    let tbit = __ctz_u32(tm).to_usize()
                    first_tombstone = __bit_and_u64((pos + tbit).to_u64(), mask).to_usize()
                }
            }
            let em = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0u8)
            if em != 0u32 {
                let ebit = __ctz_u32(em).to_usize()
                let eidx = __bit_and_u64((pos + ebit).to_u64(), mask).to_usize()
                var target = if first_tombstone < self.cap { first_tombstone } else { eidx }
                if target == eidx {
                    if (self.used + 1usize) * 8usize > self.cap * 7usize {
                        self.grow_one()
                        target = self.find_empty_slot(h)
                    }
                    self.used += 1usize
                }
                let new_v = f(default)
                self.set_ctrl(target, tag)
                __ptr_write[K](self.keys, target, move key)
                __ptr_write[V](self.vals, target, move new_v)
                self.len += 1usize
                return
            }
            pos = __bit_and_u64((pos + 16usize).to_u64(), mask).to_usize()
        }
    }

    /// The value of `key`, to change in place. A new key gets `default` first.
    pub fn get_or_insert(inout self, move key: K, move default: V) -> inout V {
        let slot = self.slot_for(move key, move default)
        __place_at[V](self.vals, slot)
    }

    fn slot_for(inout self, move key: K, move default: V) -> usize {
        if self.cap == 0usize {
            self.grow_one()
        }
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        let mask = (self.cap - 1usize).to_u64()
        var pos = __bit_and_u64(h, mask).to_usize()
        var target = self.cap
        loop {
            var m = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), tag)
            while m != 0u32 {
                let idx = __bit_and_u64((pos + __ctz_u32(m).to_usize()).to_u64(), mask).to_usize()
                if __place_at[K](self.keys, idx) == key {
                    return idx
                }
                m = m & (m - 1u32)
            }
            if target == self.cap {
                let deleted = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0x7Fu8)
                if deleted != 0u32 {
                    target = __bit_and_u64((pos + __ctz_u32(deleted).to_usize()).to_u64(), mask).to_usize()
                }
            }
            if __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0u8) != 0u32 {
                break
            }
            pos = __bit_and_u64((pos + 16usize).to_u64(), mask).to_usize()
        }
        // The slot of a key that was removed counts as used already.
        if target == self.cap {
            if (self.used + 1usize) * 8usize > self.cap * 7usize {
                self.grow_one()
            }
            target = self.find_empty_slot(h)
            self.used += 1usize
        }
        self.set_ctrl(target, tag)
        __ptr_write[K](self.keys, target, move key)
        __ptr_write[V](self.vals, target, move default)
        self.len += 1usize
        target
    }

    /// Keeps the keys and values for which `pred` is true.
    pub fn retain(inout self, pred: fn(K, V) -> bool) {
        var scan = __MapScan.over(self.ctrl, self.cap)
        loop {
            let i = scan.next_slot()
            if i == self.cap {
                break
            }
            if !pred(__place_at[K](self.keys, i), __place_at[V](self.vals, i)) {
                __ptr_drop_in_place[K](self.keys, i)
                __ptr_drop_in_place[V](self.vals, i)
                self.set_ctrl(i, 0x7Fu8)
                self.len -= 1usize
            }
        }
        // An empty map needs none of the marks that make a search go on.
        if self.len == 0usize && self.cap > 0usize {
            __mem_zero[u8](self.ctrl.addr(), self.cap + 16usize)
            self.used = 0usize
        }
    }

    pub fn insert(inout self, move key: K, move val: V) -> Option[V] {
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        if self.cap == 0usize {
            self.grow_one()
            let target = __bit_and_u64(h, (self.cap - 1usize).to_u64()).to_usize()
            self.used += 1usize
            self.set_ctrl(target, tag)
            __ptr_write[K](self.keys, target, move key)
            __ptr_write[V](self.vals, target, move val)
            self.len += 1usize
            return None
        }
        let mask = (self.cap - 1usize).to_u64()
        var pos = __bit_and_u64(h, mask).to_usize()
        var first_tombstone = self.cap
        loop {
            var m = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), tag)
            while m != 0u32 {
                let bit = __ctz_u32(m).to_usize()
                let idx = __bit_and_u64((pos + bit).to_u64(), mask).to_usize()
                let eq = __place_at[K](self.keys, idx) == key
                if eq {
                    let old_v = __ptr_read[V](self.vals, idx)
                    __ptr_write[V](self.vals, idx, move val)
                    return Some(old_v)
                }
                m = __bit_and_u64(m.to_u64(), (m - 1u32).to_u64()).wrapping_to_u32()
            }
            if first_tombstone == self.cap {
                let tm = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0x7Fu8)
                if tm != 0u32 {
                    let tbit = __ctz_u32(tm).to_usize()
                    first_tombstone = __bit_and_u64((pos + tbit).to_u64(), mask).to_usize()
                }
            }
            let em = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0u8)
            if em != 0u32 {
                let ebit = __ctz_u32(em).to_usize()
                let eidx = __bit_and_u64((pos + ebit).to_u64(), mask).to_usize()
                var target = if first_tombstone < self.cap { first_tombstone } else { eidx }
                if target == eidx {
                    if (self.used + 1usize) * 8usize > self.cap * 7usize {
                        self.grow_one()
                        target = self.find_empty_slot(h)
                    }
                    self.used += 1usize
                }
                self.set_ctrl(target, tag)
                __ptr_write[K](self.keys, target, move key)
                __ptr_write[V](self.vals, target, move val)
                self.len += 1usize
                return None
            }
            pos = __bit_and_u64((pos + 16usize).to_u64(), mask).to_usize()
        }
    }

    pub fn remove(inout self, key: K) -> Option[V] {
        if self.len == 0usize {
            return None
        }
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        let mask = (self.cap - 1usize).to_u64()
        var pos = __bit_and_u64(h, mask).to_usize()
        loop {
            var m = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), tag)
            while m != 0u32 {
                let bit = __ctz_u32(m).to_usize()
                let idx = __bit_and_u64((pos + bit).to_u64(), mask).to_usize()
                let eq = __place_at[K](self.keys, idx) == key
                if eq {
                    __ptr_drop_in_place[K](self.keys, idx)
                    let old_v = __ptr_read[V](self.vals, idx)
                    self.set_ctrl(idx, 0x7Fu8)
                    self.len -= 1usize
                    return Some(old_v)
                }
                m = __bit_and_u64(m.to_u64(), (m - 1u32).to_u64()).wrapping_to_u32()
            }
            if __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0u8) != 0u32 {
                return None
            }
            pos = __bit_and_u64((pos + 16usize).to_u64(), mask).to_usize()
        }
    }

    pub fn clear(inout self) {
        if self.cap == 0usize {
            return
        }
        var i: usize = 0usize
        while i < self.cap {
            if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                __ptr_drop_in_place[K](self.keys, i)
                __ptr_drop_in_place[V](self.vals, i)
            }
            i += 1usize
        }
        __mem_zero[u8](self.ctrl.addr(), self.cap + 16usize)
        self.len = 0usize
        self.used = 0usize
    }
}

impl [K: Hash + Eq, V] Map[K, V] {
    pub fn get(self, key: K) -> Option[__Lent[V]] {
        if self.len == 0usize {
            return None
        }
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        let mask = (self.cap - 1usize).to_u64()
        var pos = __bit_and_u64(h, mask).to_usize()
        loop {
            var m = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), tag)
            while m != 0u32 {
                let bit = __ctz_u32(m).to_usize()
                let idx = __bit_and_u64((pos + bit).to_u64(), mask).to_usize()
                let eq = __place_at[K](self.keys, idx) == key
                if eq {
                    return Some(__lend[V](self.vals, idx))
                }
                m = __bit_and_u64(m.to_u64(), (m - 1u32).to_u64()).wrapping_to_u32()
            }
            if __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0u8) != 0u32 {
                return None
            }
            pos = __bit_and_u64((pos + 16usize).to_u64(), mask).to_usize()
        }
    }
}

// `get`, `contains_key` and `remove` on a `Map[String, V]` take a `Str` as well, and `contains` and
// `remove` on a `Set[String]`: the compiler then calls these. Only for `K = String`.
impl [K, V] Map[K, V] {
    /// The slot of `key`, or `cap` if there is none.
    fn find_str(self, key: Str) -> usize {
        if self.len == 0usize {
            return self.cap
        }
        let keys = self.keys.cast[String]()
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        let mask = (self.cap - 1usize).to_u64()
        var pos = __bit_and_u64(h, mask).to_usize()
        loop {
            var m = __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), tag)
            while m != 0u32 {
                let bit = __ctz_u32(m).to_usize()
                let idx = __bit_and_u64((pos + bit).to_u64(), mask).to_usize()
                let eq = __place_at[String](keys, idx).as_str() == key
                if eq {
                    return idx
                }
                m = __bit_and_u64(m.to_u64(), (m - 1u32).to_u64()).wrapping_to_u32()
            }
            if __simd_match_u8x16(__ptr_offset[u8](self.ctrl, pos), 0u8) != 0u32 {
                return self.cap
            }
            pos = __bit_and_u64((pos + 16usize).to_u64(), mask).to_usize()
        }
    }

    fn get_str(self, key: Str) -> Option[__Lent[V]] {
        let idx = self.find_str(key)
        if idx == self.cap { None } else { Some(__lend[V](self.vals, idx)) }
    }

    fn contains_key_str(self, key: Str) -> bool {
        self.find_str(key) != self.cap
    }

    fn remove_str(inout self, key: Str) -> Option[V] {
        let idx = self.find_str(key)
        if idx == self.cap {
            return None
        }
        __ptr_drop_in_place[K](self.keys, idx)
        let old_v = __ptr_read[V](self.vals, idx)
        __ptr_write[u8](self.ctrl, idx, 0x7Fu8)
        if idx < 16usize {
            __ptr_write[u8](self.ctrl, idx + self.cap, 0x7Fu8)
        }
        self.len -= 1usize
        Some(old_v)
    }
}

impl [K, V] Drop for Map[K, V] {
    fn drop(inout self) {
        if self.cap > 0usize {
            var i: usize = 0usize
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
            self.len = 0usize
            self.used = 0usize
            self.cap = 0usize
        }
    }
}

impl [K: Hash + Eq + Clone, V: Clone] Clone for Map[K, V] {
    fn clone(self) -> Map[K, V] {
        var out = Map[K, V].with_capacity(self.len)
        var i: usize = 0usize
        while i < self.cap {
            if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                let kc = __place_at[K](self.keys, i).clone()
                let vc = __place_at[V](self.vals, i).clone()
                let _ = out.insert(move kc, move vc)
            }
            i += 1usize
        }
        out
    }
}

@lang(Set, owns_memory) pub type Set[T] {
    inner: Map[T, u8],
}

impl [T: Hash + Eq] Set[T] {
    pub fn new() -> Set[T] {
        Set[T](inner: Map[T, u8].new())
    }

    pub fn with_capacity(cap: usize) -> Set[T] {
        Set[T](inner: Map[T, u8].with_capacity(cap))
    }

    pub fn len(self) -> usize {
        self.inner.len()
    }

    pub fn is_empty(self) -> bool {
        self.inner.is_empty()
    }

    pub fn capacity(self) -> usize {
        self.inner.capacity()
    }

    pub fn insert(inout self, move val: T) -> bool {
        self.inner.insert(move val, 0u8).is_none()
    }

    pub fn remove(inout self, val: T) -> bool {
        self.inner.remove(val).is_some()
    }

    pub fn contains(self, val: T) -> bool {
        self.inner.contains_key(val)
    }

    pub fn clear(inout self) {
        self.inner.clear()
    }

    pub fn reserve(inout self, additional: usize) {
        self.inner.reserve(additional)
    }

    /// Keeps the elements for which `pred` is true.
    pub fn retain(inout self, pred: fn(T) -> bool) {
        self.inner.retain(fn(val, _) => pred(val))
    }
}

impl [T] Set[T] {
    fn contains_str(self, val: Str) -> bool {
        self.inner.contains_key_str(val)
    }

    fn remove_str(inout self, val: Str) -> bool {
        self.inner.remove_str(val).is_some()
    }
}

impl [T: Hash + Eq + Clone] Clone for Set[T] {
    fn clone(self) -> Set[T] {
        Set[T](inner: self.inner.clone())
    }
}

// An integer key with `hash_unseeded_u64` as its hash. One multiplication and a rotation, as in
// rustc-hash, was no faster, and keys that differ in their high bits only made misses 5 times slower.
pub type TrustedKey[K] {
    key: K,
}

impl [K] TrustedKey[K] {
    pub fn new(move key: K) -> TrustedKey[K] {
        TrustedKey[K](key: key)
    }

    pub fn get(self) -> K {
        self.key
    }
}

impl [K: __IntKey] Hash for TrustedKey[K] {
    fn hash(self) -> u64 {
        hash_unseeded_u64(self.key.bits())
    }
}

impl [K: Eq] Eq for TrustedKey[K] {
    fn eq(self, rhs: TrustedKey[K]) -> bool {
        self.key == rhs.key
    }
}

impl [K: Show] Show for TrustedKey[K] {
    fn show(self, inout buf: String) {
        self.key.show(&buf)
    }
}

impl [K: Debug] Debug for TrustedKey[K] {
    fn debug(self, inout buf: String) {
        self.key.debug(&buf)
    }
}

trait __IntKey {
    fn bits(self) -> u64
}

impl __IntKey for i8 {
    fn bits(self) -> u64 { self.wrapping_to_u64() }
}
impl __IntKey for i16 {
    fn bits(self) -> u64 { self.wrapping_to_u64() }
}
impl __IntKey for i32 {
    fn bits(self) -> u64 { self.wrapping_to_u64() }
}
impl __IntKey for i64 {
    fn bits(self) -> u64 { self.wrapping_to_u64() }
}
impl __IntKey for isize {
    fn bits(self) -> u64 { self.wrapping_to_u64() }
}
impl __IntKey for u8 {
    fn bits(self) -> u64 { self.to_u64() }
}
impl __IntKey for u16 {
    fn bits(self) -> u64 { self.to_u64() }
}
impl __IntKey for u32 {
    fn bits(self) -> u64 { self.to_u64() }
}
impl __IntKey for u64 {
    fn bits(self) -> u64 { self }
}
impl __IntKey for usize {
    fn bits(self) -> u64 { self.to_u64() }
}
