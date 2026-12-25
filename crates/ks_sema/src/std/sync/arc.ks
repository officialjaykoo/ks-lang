// ---------------------------------------------------------------------------
// Thread-safe Arc[T] and ArcWeak[T]
// Uses Rust's proven std::sync::Arc atomic ordering pattern:
// - Increment: Relaxed (abort on overflow > isize::MAX)
// - Decrement: Release
// - Before drop/dealloc: Acquire fence
// ---------------------------------------------------------------------------

@lang(Arc) pub type Arc[T] {
    ptr: *usize,
}

@lang(ArcWeak) pub type ArcWeak[T] {
    ptr: *usize,
}

unsafe impl[T: Sendable + Sync] Sendable for Arc[T] {}
unsafe impl[T: Sendable + Sync] Sync for Arc[T] {}
unsafe impl[T: Sendable + Sync] Sendable for ArcWeak[T] {}
unsafe impl[T: Sendable + Sync] Sync for ArcWeak[T] {}

impl[T] Arc[T] {
    pub fn new(move val: T) -> Arc[T] {
        let p = __mem_alloc_raw(__rc_alloc_size[T](), __rc_val_offset[T]()).cast[usize]()
        __ptr_write[usize](p, 0usize, 1usize)
        __ptr_write[usize](p, 1usize, 1usize)
        __ptr_write[T](__rc_val[T](p), 0usize, move val)
        Arc[T](ptr: p)
    }

    fn __value(self) -> let T {
        __place_at[T](__rc_val[T](self.ptr), 0usize)
    }

    pub fn strong_count(self) -> usize {
        if self.ptr.is_null() {
            return 0usize
        }
        __atomic_load[usize](self.ptr.addr(), 1i32)
    }

    pub fn weak_count(self) -> usize {
        if self.ptr.is_null() {
            return 0usize
        }
        let s = __atomic_load[usize](self.ptr.addr(), 1i32)
        if s == 0usize {
            return 0usize
        }
        let w = __atomic_load[usize](self.ptr.addr() + 8usize, 1i32)
        if w == 0usize || w == 18446744073709551615usize {
            return 0usize
        }
        w - 1usize
    }

    pub fn ptr_eq(self, other: Arc[T]) -> bool {
        self.ptr.addr() == other.ptr.addr()
    }

    pub fn clone(self) -> Arc[T] {
        let old = __atomic_fetch_add[usize](self.ptr.addr(), 1usize, 0i32)
        if old > 9223372036854775807usize {
            __abort("too many references to an `Arc`")
        }
        Arc[T](ptr: self.ptr)
    }

    pub fn downgrade(self) -> ArcWeak[T] {
        var cur = __atomic_load[usize](self.ptr.addr() + 8usize, 0i32)
        while true {
            if cur == 18446744073709551615usize {
                cur = __atomic_load[usize](self.ptr.addr() + 8usize, 0i32)
                continue
            }
            if cur > 9223372036854775807usize {
                __abort("too many weak references to an `Arc`")
            }
            let (ok, prev) = __atomic_cmpxchg[usize](self.ptr.addr() + 8usize, cur, cur + 1usize, 1i32, 0i32)
            if ok {
                return ArcWeak[T](ptr: self.ptr)
            }
            cur = prev
        }
        ArcWeak[T](ptr: self.ptr)
    }

    fn __is_unique(self) -> bool {
        if self.ptr.is_null() {
            return false
        }
        let (locked, _) = __atomic_cmpxchg[usize](
            self.ptr.addr() + 8usize,
            1usize,
            18446744073709551615usize,
            1i32,
            0i32,
        )
        if !locked {
            return false
        }
        let is_one = __atomic_load[usize](self.ptr.addr(), 1i32) == 1usize
        __atomic_store[usize](self.ptr.addr() + 8usize, 1usize, 2i32)
        is_one
    }
}

impl[T] Arc[T] {
    pub fn get(self) -> __Lent[T] {
        __lend[T](__rc_val[T](self.ptr), 0usize)
    }
}

impl[T: Copyable] Arc[T] {
    fn __make_unique(inout self) {
        if self.__is_unique() {
            return
        }
        let v = __ptr_read[T](__rc_val[T](self.ptr), 0usize)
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
        if !self.ptr.is_null() {
            let p = self.ptr
            self.ptr = Ptr[usize].null()
            if __atomic_fetch_sub[usize](p.addr(), 1usize, 2i32) == 1usize {
                __atomic_fence(1i32)
                __ptr_drop_in_place[T](__rc_val[T](p), 0usize)
                if __atomic_fetch_sub[usize](p.addr() + 8usize, 1usize, 2i32) == 1usize {
                    __atomic_fence(1i32)
                    __rc_dealloc[T](p)
                }
            }
        }
    }
}

impl[T] ArcWeak[T] {
    pub fn new() -> ArcWeak[T] {
        ArcWeak[T](ptr: Ptr[usize].null())
    }

    pub fn strong_count(self) -> usize {
        if self.ptr.is_null() {
            return 0usize
        }
        __atomic_load[usize](self.ptr.addr(), 1i32)
    }

    pub fn weak_count(self) -> usize {
        if self.ptr.is_null() {
            return 0usize
        }
        let s = __atomic_load[usize](self.ptr.addr(), 1i32)
        if s == 0usize {
            return 0usize
        }
        let w = __atomic_load[usize](self.ptr.addr() + 8usize, 1i32)
        if w == 0usize || w == 18446744073709551615usize {
            return 0usize
        }
        w - 1usize
    }

    pub fn clone(self) -> ArcWeak[T] {
        if !self.ptr.is_null() {
            let old = __atomic_fetch_add[usize](self.ptr.addr() + 8usize, 1usize, 0i32)
            if old > 9223372036854775807usize {
                __abort("too many weak references to an `Arc`")
            }
        }
        ArcWeak[T](ptr: self.ptr)
    }

    pub fn upgrade(self) -> Option[Arc[T]] {
        if self.ptr.is_null() {
            return None
        }
        var n = __atomic_load[usize](self.ptr.addr(), 0i32)
        while true {
            if n == 0usize {
                return None
            }
            if n > 9223372036854775807usize {
                __abort("too many references to an `Arc`")
            }
            let (ok, prev) = __atomic_cmpxchg[usize](self.ptr.addr(), n, n + 1usize, 1i32, 0i32)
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
        if !self.ptr.is_null() {
            let p = self.ptr
            self.ptr = Ptr[usize].null()
            if __atomic_fetch_sub[usize](p.addr() + 8usize, 1usize, 2i32) == 1usize {
                __atomic_fence(1i32)
                __rc_dealloc[T](p)
            }
        }
    }
}
