// SwissTable-inspired open-addressed hash map with 1-byte control metadata per slot:
//   0x00        = EMPTY
//   0x7F        = DELETED (tombstone)
//   0x80 | h2   = FULL, where h2 = top 7 bits of 64-bit hash
// Load factor: max 7/8 (87.5%), power-of-two capacity (minimum 8).
pub type Map[K, V] {
    ctrl: usize,
    keys: usize,
    vals: usize,
    len: usize,
    used: usize,
    cap: usize,
}

fn __map_ctrl_tag(h: u64) -> u8 {
    let h2 = __bit_shr_u64(h, 57u64).wrapping_to_u8()
    __bit_or_u8(0x80u8, h2)
}

fn __map_next_pow2(n: usize) -> usize {
    var c: usize = 8usize
    while c < n {
        c = c * 2usize
    }
    c
}

impl[K: Hash + Eq, V] Map[K, V] {
    pub fn new() -> Map[K, V] {
        Map[K, V](ctrl: 0usize, keys: 0usize, vals: 0usize, len: 0usize, used: 0usize, cap: 0usize)
    }

    pub fn with_capacity(min_cap: usize) -> Map[K, V] {
        if min_cap == 0usize {
            return Map[K, V].new()
        }
        let target = (min_cap * 8usize) / 7usize + 1usize
        let cap = __map_next_pow2(target)
        let ctrl = __mem_alloc[u8](cap)
        __mem_zero[u8](ctrl, cap)
        let keys = __mem_alloc[K](cap)
        let vals = __mem_alloc[V](cap)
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

    fn rehash(inout self, new_cap: usize) {
        let new_ctrl = __mem_alloc[u8](new_cap)
        __mem_zero[u8](new_ctrl, new_cap)
        let new_keys = __mem_alloc[K](new_cap)
        let new_vals = __mem_alloc[V](new_cap)
        let mask = (new_cap - 1usize).to_u64()

        var i: usize = 0usize
        while i < self.cap {
            let c = __mem_read[u8](self.ctrl, i)
            if c >= 0x80u8 {
                let k = __mem_read[K](self.keys, i)
                let v = __mem_read[V](self.vals, i)
                let h = k.hash()
                let tag = __map_ctrl_tag(h)
                var idx = __bit_and_u64(h, mask).to_usize()
                while __mem_read[u8](new_ctrl, idx) >= 0x80u8 {
                    idx = __bit_and_u64((idx + 1usize).to_u64(), mask).to_usize()
                }
                __mem_write[u8](new_ctrl, idx, tag)
                __mem_write[K](new_keys, idx, move k)
                __mem_write[V](new_vals, idx, move v)
            }
            i += 1usize
        }

        if self.cap > 0usize {
            __mem_dealloc[u8](self.ctrl, self.cap)
            __mem_dealloc[K](self.keys, self.cap)
            __mem_dealloc[V](self.vals, self.cap)
        }
        self.ctrl = new_ctrl
        self.keys = new_keys
        self.vals = new_vals
        self.cap = new_cap
        self.used = self.len
    }

    pub fn reserve(inout self, additional: usize) {
        let needed = self.used + additional
        if self.cap > 0usize && needed * 8usize <= self.cap * 7usize {
            return
        }
        var target = (self.len + additional) * 8usize / 7usize + 1usize
        if target < self.cap * 2usize {
            target = self.cap * 2usize
        }
        self.rehash(__map_next_pow2(target))
    }

    pub fn has_key(self, key: K) -> bool {
        if self.len == 0usize {
            return false
        }
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        let mask = (self.cap - 1usize).to_u64()
        var idx = __bit_and_u64(h, mask).to_usize()
        var probes: usize = 0usize
        while probes < self.cap {
            let c = __mem_read[u8](self.ctrl, idx)
            if c == 0u8 {
                return false
            }
            if c == tag {
                let slot_k = __mem_read[K](self.keys, idx)
                let eq = slot_k == key
                __mem_forget[K](move slot_k)
                if eq {
                    return true
                }
            }
            idx = __bit_and_u64((idx + 1usize).to_u64(), mask).to_usize()
            probes += 1usize
        }
        false
    }

    pub fn insert(inout self, sink key: K, sink val: V) -> Option[V] {
        if self.cap == 0usize || (self.used + 1usize) * 8usize > self.cap * 7usize {
            self.reserve(1usize)
        }
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        let mask = (self.cap - 1usize).to_u64()
        var idx = __bit_and_u64(h, mask).to_usize()
        var first_tombstone = self.cap
        var probes: usize = 0usize
        while probes < self.cap {
            let c = __mem_read[u8](self.ctrl, idx)
            if c == 0u8 {
                let target = if first_tombstone < self.cap { first_tombstone } else { idx }
                if target == idx {
                    self.used += 1usize
                }
                __mem_write[u8](self.ctrl, target, tag)
                __mem_write[K](self.keys, target, move key)
                __mem_write[V](self.vals, target, move val)
                self.len += 1usize
                return None
            }
            if c == 0x7Fu8 {
                if first_tombstone == self.cap {
                    first_tombstone = idx
                }
            } else if c == tag {
                let slot_k = __mem_read[K](self.keys, idx)
                let eq = slot_k == key
                __mem_forget[K](move slot_k)
                if eq {
                    let old_v = __mem_read[V](self.vals, idx)
                    __mem_write[V](self.vals, idx, move val)
                    return Some(old_v)
                }
            }
            idx = __bit_and_u64((idx + 1usize).to_u64(), mask).to_usize()
            probes += 1usize
        }
        // Fallback when table was full of tombstones.
        __mem_write[u8](self.ctrl, first_tombstone, tag)
        __mem_write[K](self.keys, first_tombstone, move key)
        __mem_write[V](self.vals, first_tombstone, move val)
        self.len += 1usize
        None
    }

    pub fn remove(inout self, key: K) -> Option[V] {
        if self.len == 0usize {
            return None
        }
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        let mask = (self.cap - 1usize).to_u64()
        var idx = __bit_and_u64(h, mask).to_usize()
        var probes: usize = 0usize
        while probes < self.cap {
            let c = __mem_read[u8](self.ctrl, idx)
            if c == 0u8 {
                return None
            }
            if c == tag {
                let slot_k = __mem_read[K](self.keys, idx)
                let eq = slot_k == key
                __mem_forget[K](move slot_k)
                if eq {
                    __mem_drop_in_place[K](self.keys, idx)
                    let old_v = __mem_read[V](self.vals, idx)
                    __mem_write[u8](self.ctrl, idx, 0x7Fu8)
                    self.len -= 1usize
                    return Some(old_v)
                }
            }
            idx = __bit_and_u64((idx + 1usize).to_u64(), mask).to_usize()
            probes += 1usize
        }
        None
    }

    pub fn clear(inout self) {
        if self.cap == 0usize {
            return
        }
        var i: usize = 0usize
        while i < self.cap {
            if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                __mem_drop_in_place[K](self.keys, i)
                __mem_drop_in_place[V](self.vals, i)
            }
            i += 1usize
        }
        __mem_zero[u8](self.ctrl, self.cap)
        self.len = 0usize
        self.used = 0usize
    }
}

impl[K: Hash + Eq, V: Copyable] Map[K, V] {
    pub fn get(self, key: K) -> Option[V] {
        if self.len == 0usize {
            return None
        }
        let h = key.hash()
        let tag = __map_ctrl_tag(h)
        let mask = (self.cap - 1usize).to_u64()
        var idx = __bit_and_u64(h, mask).to_usize()
        var probes: usize = 0usize
        while probes < self.cap {
            let c = __mem_read[u8](self.ctrl, idx)
            if c == 0u8 {
                return None
            }
            if c == tag {
                let slot_k = __mem_read[K](self.keys, idx)
                let eq = slot_k == key
                __mem_forget[K](move slot_k)
                if eq {
                    let slot_v = __mem_read[V](self.vals, idx)
                    let cloned = slot_v.copy()
                    __mem_forget[V](move slot_v)
                    return Some(cloned)
                }
            }
            idx = __bit_and_u64((idx + 1usize).to_u64(), mask).to_usize()
            probes += 1usize
        }
        None
    }
}

impl[K, V] Drop for Map[K, V] {
    fn drop(inout self) {
        if self.cap > 0usize {
            var i: usize = 0usize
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
            self.ctrl = 0usize
            self.keys = 0usize
            self.vals = 0usize
            self.len = 0usize
            self.used = 0usize
            self.cap = 0usize
        }
    }
}

impl[K: Hash + Eq + Copyable, V: Copyable] Copyable for Map[K, V] {
    fn copy(self) -> Map[K, V] {
        var out = Map[K, V].with_capacity(self.len)
        var i: usize = 0usize
        while i < self.cap {
            if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                let k = __mem_read[K](self.keys, i)
                let kc = k.copy()
                __mem_forget[K](move k)
                let v = __mem_read[V](self.vals, i)
                let vc = v.copy()
                __mem_forget[V](move v)
                let _ = out.insert(move kc, move vc)
            }
            i += 1usize
        }
        out
    }
}

pub type Set[T] {
    inner: Map[T, u8],
}

impl[T: Hash + Eq] Set[T] {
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

    pub fn insert(inout self, sink val: T) -> bool {
        self.inner.insert(move val, 0u8).is_none()
    }

    pub fn remove(inout self, val: T) -> bool {
        self.inner.remove(val).is_some()
    }

    pub fn contains(self, val: T) -> bool {
        self.inner.has_key(val)
    }

    pub fn clear(inout self) {
        self.inner.clear()
    }

    pub fn reserve(inout self, additional: usize) {
        self.inner.reserve(additional)
    }
}

impl[T: Hash + Eq + Copyable] Copyable for Set[T] {
    fn copy(self) -> Set[T] {
        Set[T](inner: self.inner.copy())
    }
}
