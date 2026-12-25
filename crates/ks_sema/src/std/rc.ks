// Reference Counting (Stage 2, Milestone 8):
// - `Rc[T]` & `RcWeak[T]`: single-threaded shared ownership (non-atomic, non-Sendable, non-Sync).
// - `Arc[T]` & `ArcWeak[T]`: thread-safe atomic shared ownership (Sendable + Sync iff T is Sendable + Sync),
//   in `std/sync/arc.ks`.
// Layout: `{ strong: usize, weak: usize }` at offsets 0 and 8, followed by `val: T` at
// `val_offset = max(16, align_of(T))` inside a block aligned to `max(16, align_of(T))`.
// Strong reference cycles leak (use `RcWeak[T]` / `ArcWeak[T]` to break cycles).

fn __rc_val_offset[T]() -> usize {
    let a = __mem_align_of[T]()
    if a <= 16usize { 16usize } else { a }
}

fn __rc_alloc_size[T]() -> usize {
    __rc_val_offset[T]() + __mem_size_of[T]()
}

fn __rc_val[T](p: *usize) -> *T {
    __ptr_offset[u8](p.cast[u8](), __rc_val_offset[T]()).cast[T]()
}

fn __rc_dealloc[T](p: *usize) {
    __mem_dealloc_raw(p.cast[u8](), __rc_alloc_size[T](), __rc_val_offset[T]())
}

// ---------------------------------------------------------------------------
// Single-threaded Rc[T] and RcWeak[T]
// ---------------------------------------------------------------------------

@lang(Rc) pub type Rc[T] {
    ptr: *usize,
}

@lang(RcWeak) pub type RcWeak[T] {
    ptr: *usize,
}

impl[T] Rc[T] {
    pub fn new(move val: T) -> Rc[T] {
        let p = __mem_alloc_raw(__rc_alloc_size[T](), __rc_val_offset[T]()).cast[usize]()
        __ptr_write[usize](p, 0usize, 1usize)
        __ptr_write[usize](p, 1usize, 1usize)
        __ptr_write[T](__rc_val[T](p), 0usize, move val)
        Rc[T](ptr: p)
    }

    pub fn strong_count(self) -> usize {
        if self.ptr.is_null() {
            return 0usize
        }
        __ptr_read[usize](self.ptr, 0usize)
    }

    pub fn weak_count(self) -> usize {
        if self.ptr.is_null() {
            return 0usize
        }
        let s = __ptr_read[usize](self.ptr, 0usize)
        if s == 0usize {
            return 0usize
        }
        __ptr_read[usize](self.ptr, 1usize) - 1usize
    }

    pub fn ptr_eq(self, other: Rc[T]) -> bool {
        self.ptr.addr() == other.ptr.addr()
    }

    pub fn clone(self) -> Rc[T] {
        let s = __ptr_read[usize](self.ptr, 0usize)
        if s >= 9223372036854775807usize {
            __abort("too many references to an `Rc`")
        }
        __ptr_write[usize](self.ptr, 0usize, s + 1usize)
        Rc[T](ptr: self.ptr)
    }

    pub fn downgrade(self) -> RcWeak[T] {
        let w = __ptr_read[usize](self.ptr, 1usize)
        if w >= 9223372036854775807usize {
            __abort("too many weak references to an `Rc`")
        }
        __ptr_write[usize](self.ptr, 1usize, w + 1usize)
        RcWeak[T](ptr: self.ptr)
    }

    fn __is_unique(self) -> bool {
        !self.ptr.is_null() && __ptr_read[usize](self.ptr, 0usize) == 1usize && __ptr_read[usize](self.ptr, 1usize) == 1usize
    }
}

impl[T] Rc[T] {
    pub fn get(self) -> __Lent[T] {
        __lend[T](__rc_val[T](self.ptr), 0usize)
    }
}

impl[T: Copyable] Rc[T] {
    fn __make_unique(inout self) {
        if __ptr_read[usize](self.ptr, 0usize) == 1usize && __ptr_read[usize](self.ptr, 1usize) == 1usize {
            return
        }
        let v = __ptr_read[T](__rc_val[T](self.ptr), 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        let fresh = Rc[T].new(move cloned)
        let old = self.ptr
        self.ptr = fresh.ptr
        __mem_forget[Rc[T]](move fresh)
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
        if !self.ptr.is_null() {
            let p = self.ptr
            self.ptr = Ptr[usize].null()
            let s = __ptr_read[usize](p, 0usize) - 1usize
            __ptr_write[usize](p, 0usize, s)
            if s == 0usize {
                __ptr_drop_in_place[T](__rc_val[T](p), 0usize)
                let w = __ptr_read[usize](p, 1usize) - 1usize
                __ptr_write[usize](p, 1usize, w)
                if w == 0usize {
                    __rc_dealloc[T](p)
                }
            }
        }
    }
}

impl[T] RcWeak[T] {
    pub fn new() -> RcWeak[T] {
        RcWeak[T](ptr: Ptr[usize].null())
    }

    pub fn strong_count(self) -> usize {
        if self.ptr.is_null() {
            return 0usize
        }
        __ptr_read[usize](self.ptr, 0usize)
    }

    pub fn weak_count(self) -> usize {
        if self.ptr.is_null() {
            return 0usize
        }
        let s = __ptr_read[usize](self.ptr, 0usize)
        if s == 0usize {
            return 0usize
        }
        __ptr_read[usize](self.ptr, 1usize) - 1usize
    }

    pub fn clone(self) -> RcWeak[T] {
        if !self.ptr.is_null() {
            let w = __ptr_read[usize](self.ptr, 1usize)
            if w >= 9223372036854775807usize {
                __abort("too many weak references to an `Rc`")
            }
            __ptr_write[usize](self.ptr, 1usize, w + 1usize)
        }
        RcWeak[T](ptr: self.ptr)
    }

    pub fn upgrade(self) -> Option[Rc[T]] {
        if self.ptr.is_null() {
            return None
        }
        let s = __ptr_read[usize](self.ptr, 0usize)
        if s == 0usize {
            return None
        }
        if s >= 9223372036854775807usize {
            __abort("too many references to an `Rc`")
        }
        __ptr_write[usize](self.ptr, 0usize, s + 1usize)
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
        if !self.ptr.is_null() {
            let p = self.ptr
            self.ptr = Ptr[usize].null()
            let w = __ptr_read[usize](p, 1usize) - 1usize
            __ptr_write[usize](p, 1usize, w)
            if w == 0usize {
                __rc_dealloc[T](p)
            }
        }
    }
}
