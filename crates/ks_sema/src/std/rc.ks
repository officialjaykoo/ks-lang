// Reference Counting (Stage 2, Milestone 8):
// - `Rc[T]` & `RcWeak[T]`: single-threaded shared ownership (non-atomic, non-Sendable, non-Sync).
// - `Arc[T]` & `ArcWeak[T]`: thread-safe atomic shared ownership (Sendable + Sync iff T is Sendable + Sync).
// Both use a 16-byte header `{ strong: usize, weak: usize }` followed by inline `val: T` at offset 16.
// Strong reference cycles leak (use `RcWeak[T]` / `ArcWeak[T]` to break cycles).

// ---------------------------------------------------------------------------
// Single-threaded Rc[T] and RcWeak[T]
// ---------------------------------------------------------------------------

type RcInner[T] {
    strong: usize,
    weak: usize,
    val: T,
}

pub type Rc[T] {
    ptr: usize,
}

pub type RcWeak[T] {
    ptr: usize,
}

impl[T] Rc[T] {
    pub fn new(sink val: T) -> Rc[T] {
        let p = __mem_alloc[RcInner[T]](1usize)
        let inner = RcInner[T](strong: 1usize, weak: 1usize, val: move val)
        __mem_write[RcInner[T]](p, 0usize, move inner)
        Rc[T](ptr: p)
    }

    pub fn strong_count(self) -> usize {
        if self.ptr == 0usize {
            return 0usize
        }
        __mem_read[usize](self.ptr, 0usize)
    }

    pub fn weak_count(self) -> usize {
        if self.ptr == 0usize {
            return 0usize
        }
        let s = __mem_read[usize](self.ptr, 0usize)
        if s == 0usize {
            return 0usize
        }
        __mem_read[usize](self.ptr, 1usize) - 1usize
    }

    pub fn ptr_eq(self, other: Rc[T]) -> bool {
        self.ptr == other.ptr
    }

    pub fn clone(self) -> Rc[T] {
        let s = __mem_read[usize](self.ptr, 0usize)
        if s >= 9223372036854775807usize {
            __abort()
        }
        __mem_write[usize](self.ptr, 0usize, s + 1usize)
        Rc[T](ptr: self.ptr)
    }

    pub fn downgrade(self) -> RcWeak[T] {
        let w = __mem_read[usize](self.ptr, 1usize)
        if w >= 9223372036854775807usize {
            __abort()
        }
        __mem_write[usize](self.ptr, 1usize, w + 1usize)
        RcWeak[T](ptr: self.ptr)
    }

    pub fn __is_unique(self) -> bool {
        self.ptr != 0usize && __mem_read[usize](self.ptr, 0usize) == 1usize && __mem_read[usize](self.ptr, 1usize) == 1usize
    }
}

impl[T: Copyable] Rc[T] {
    pub fn get(self) -> T {
        let v = __mem_read[T](self.ptr + 16usize, 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        cloned
    }

    pub fn __make_unique(inout self) {
        if __mem_read[usize](self.ptr, 0usize) == 1usize && __mem_read[usize](self.ptr, 1usize) == 1usize {
            return
        }
        let v = __mem_read[T](self.ptr + 16usize, 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        let fresh = Rc[T].new(move cloned)
        let old = self.ptr
        self.ptr = fresh.ptr
        __mem_forget[Rc[T]](move fresh)
        // Decrement old strong count (and drop/dealloc old if it was unique with weak refs).
        let old_rc = Rc[T](ptr: old)
        let _ = old_rc
    }
}

impl[T] Copyable for Rc[T] {
    fn copy(self) -> Rc[T] {
        self.clone()
    }
}

impl[T] Drop for Rc[T] {
    fn drop(inout self) {
        if self.ptr != 0usize {
            let p = self.ptr
            self.ptr = 0usize
            let s = __mem_read[usize](p, 0usize) - 1usize
            __mem_write[usize](p, 0usize, s)
            if s == 0usize {
                __mem_drop_in_place[T](p + 16usize, 0usize)
                let w = __mem_read[usize](p, 1usize) - 1usize
                __mem_write[usize](p, 1usize, w)
                if w == 0usize {
                    __mem_dealloc[RcInner[T]](p, 1usize)
                }
            }
        }
    }
}

impl[T] RcWeak[T] {
    pub fn new() -> RcWeak[T] {
        RcWeak[T](ptr: 0usize)
    }

    pub fn strong_count(self) -> usize {
        if self.ptr == 0usize {
            return 0usize
        }
        __mem_read[usize](self.ptr, 0usize)
    }

    pub fn weak_count(self) -> usize {
        if self.ptr == 0usize {
            return 0usize
        }
        let s = __mem_read[usize](self.ptr, 0usize)
        if s == 0usize {
            return 0usize
        }
        __mem_read[usize](self.ptr, 1usize) - 1usize
    }

    pub fn clone(self) -> RcWeak[T] {
        if self.ptr != 0usize {
            let w = __mem_read[usize](self.ptr, 1usize)
            if w >= 9223372036854775807usize {
                __abort()
            }
            __mem_write[usize](self.ptr, 1usize, w + 1usize)
        }
        RcWeak[T](ptr: self.ptr)
    }

    pub fn upgrade(self) -> Option[Rc[T]] {
        if self.ptr == 0usize {
            return None
        }
        let s = __mem_read[usize](self.ptr, 0usize)
        if s == 0usize {
            return None
        }
        if s >= 9223372036854775807usize {
            __abort()
        }
        __mem_write[usize](self.ptr, 0usize, s + 1usize)
        Some(Rc[T](ptr: self.ptr))
    }
}

impl[T] Copyable for RcWeak[T] {
    fn copy(self) -> RcWeak[T] {
        self.clone()
    }
}

impl[T] Drop for RcWeak[T] {
    fn drop(inout self) {
        if self.ptr != 0usize {
            let p = self.ptr
            self.ptr = 0usize
            let w = __mem_read[usize](p, 1usize) - 1usize
            __mem_write[usize](p, 1usize, w)
            if w == 0usize {
                __mem_dealloc[RcInner[T]](p, 1usize)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Thread-safe Arc[T] and ArcWeak[T]
// Uses Rust's proven std::sync::Arc atomic ordering pattern:
// - Increment: Relaxed (abort on overflow > isize::MAX)
// - Decrement: Release
// - Before drop/dealloc: Acquire fence
// ---------------------------------------------------------------------------

type ArcInner[T] {
    strong: usize,
    weak: usize,
    val: T,
}

pub type Arc[T] {
    ptr: usize,
}

pub type ArcWeak[T] {
    ptr: usize,
}

impl[T] Arc[T] {
    pub fn new(sink val: T) -> Arc[T] {
        let p = __mem_alloc[ArcInner[T]](1usize)
        let inner = ArcInner[T](strong: 1usize, weak: 1usize, val: move val)
        __mem_write[ArcInner[T]](p, 0usize, move inner)
        Arc[T](ptr: p)
    }

    pub fn strong_count(self) -> usize {
        if self.ptr == 0usize {
            return 0usize
        }
        __atomic_load[usize](self.ptr, 1i32)
    }

    pub fn weak_count(self) -> usize {
        if self.ptr == 0usize {
            return 0usize
        }
        let s = __atomic_load[usize](self.ptr, 1i32)
        if s == 0usize {
            return 0usize
        }
        let w = __atomic_load[usize](self.ptr + 8usize, 1i32)
        if w == 0usize || w == 18446744073709551615usize {
            return 0usize
        }
        w - 1usize
    }

    pub fn ptr_eq(self, other: Arc[T]) -> bool {
        self.ptr == other.ptr
    }

    pub fn clone(self) -> Arc[T] {
        let old = __atomic_fetch_add[usize](self.ptr, 1usize, 0i32)
        if old > 9223372036854775807usize {
            __abort()
        }
        Arc[T](ptr: self.ptr)
    }

    pub fn downgrade(self) -> ArcWeak[T] {
        var cur = __atomic_load[usize](self.ptr + 8usize, 0i32)
        while true {
            if cur == 18446744073709551615usize {
                cur = __atomic_load[usize](self.ptr + 8usize, 0i32)
                continue
            }
            if cur > 9223372036854775807usize {
                __abort()
            }
            let (ok, prev) = __atomic_cmpxchg[usize](self.ptr + 8usize, cur, cur + 1usize, 1i32, 0i32)
            if ok {
                return ArcWeak[T](ptr: self.ptr)
            }
            cur = prev
        }
        ArcWeak[T](ptr: self.ptr)
    }

    // Race-free uniqueness check matching Rust's `Arc::is_unique`:
    // lock weak count (1 -> usize::MAX) with Acquire, check strong == 1 (Acquire),
    // then restore weak = 1 (Release).
    pub fn __is_unique(self) -> bool {
        if self.ptr == 0usize {
            return false
        }
        let (locked, _) = __atomic_cmpxchg[usize](
            self.ptr + 8usize,
            1usize,
            18446744073709551615usize,
            1i32,
            0i32,
        )
        if !locked {
            return false
        }
        let is_one = __atomic_load[usize](self.ptr, 1i32) == 1usize
        __atomic_store[usize](self.ptr + 8usize, 1usize, 2i32)
        is_one
    }
}

impl[T: Copyable] Arc[T] {
    pub fn get(self) -> T {
        let v = __mem_read[T](self.ptr + 16usize, 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        cloned
    }

    pub fn __make_unique(inout self) {
        if self.__is_unique() {
            return
        }
        let v = __mem_read[T](self.ptr + 16usize, 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        let fresh = Arc[T].new(move cloned)
        let old = self.ptr
        self.ptr = fresh.ptr
        __mem_forget[Arc[T]](move fresh)
        let old_arc = Arc[T](ptr: old)
        let _ = old_arc
    }
}

impl[T] Copyable for Arc[T] {
    fn copy(self) -> Arc[T] {
        self.clone()
    }
}

impl[T] Drop for Arc[T] {
    fn drop(inout self) {
        if self.ptr != 0usize {
            let p = self.ptr
            self.ptr = 0usize
            if __atomic_fetch_sub[usize](p, 1usize, 2i32) == 1usize {
                __atomic_fence(1i32)
                __mem_drop_in_place[T](p + 16usize, 0usize)
                if __atomic_fetch_sub[usize](p + 8usize, 1usize, 2i32) == 1usize {
                    __atomic_fence(1i32)
                    __mem_dealloc[ArcInner[T]](p, 1usize)
                }
            }
        }
    }
}

impl[T] ArcWeak[T] {
    pub fn new() -> ArcWeak[T] {
        ArcWeak[T](ptr: 0usize)
    }

    pub fn strong_count(self) -> usize {
        if self.ptr == 0usize {
            return 0usize
        }
        __atomic_load[usize](self.ptr, 1i32)
    }

    pub fn weak_count(self) -> usize {
        if self.ptr == 0usize {
            return 0usize
        }
        let s = __atomic_load[usize](self.ptr, 1i32)
        if s == 0usize {
            return 0usize
        }
        let w = __atomic_load[usize](self.ptr + 8usize, 1i32)
        if w == 0usize || w == 18446744073709551615usize {
            return 0usize
        }
        w - 1usize
    }

    pub fn clone(self) -> ArcWeak[T] {
        if self.ptr != 0usize {
            let old = __atomic_fetch_add[usize](self.ptr + 8usize, 1usize, 0i32)
            if old > 9223372036854775807usize {
                __abort()
            }
        }
        ArcWeak[T](ptr: self.ptr)
    }

    pub fn upgrade(self) -> Option[Arc[T]] {
        if self.ptr == 0usize {
            return None
        }
        var n = __atomic_load[usize](self.ptr, 0i32)
        while true {
            if n == 0usize {
                return None
            }
            if n > 9223372036854775807usize {
                __abort()
            }
            let (ok, prev) = __atomic_cmpxchg[usize](self.ptr, n, n + 1usize, 1i32, 0i32)
            if ok {
                return Some(Arc[T](ptr: self.ptr))
            }
            n = prev
        }
        None
    }
}

impl[T] Copyable for ArcWeak[T] {
    fn copy(self) -> ArcWeak[T] {
        self.clone()
    }
}

impl[T] Drop for ArcWeak[T] {
    fn drop(inout self) {
        if self.ptr != 0usize {
            let p = self.ptr
            self.ptr = 0usize
            if __atomic_fetch_sub[usize](p + 8usize, 1usize, 2i32) == 1usize {
                __atomic_fence(1i32)
                __mem_dealloc[ArcInner[T]](p, 1usize)
            }
        }
    }
}
