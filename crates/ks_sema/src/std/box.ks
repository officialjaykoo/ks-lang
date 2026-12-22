@lang(Box, owns_memory) pub type Box[T] {
    ptr: *T,
}

unsafe impl[T: Sendable] Sendable for Box[T] {}
unsafe impl[T: Sync] Sync for Box[T] {}

impl[T] Box[T] {
    pub fn new(move val: T) -> Box[T] {
        let p = __ptr_alloc[T](1usize)
        __ptr_write[T](p, 0usize, move val)
        Box[T](ptr: p)
    }

    pub fn into_inner(move self) -> T {
        let p = self.ptr
        let val = __ptr_read[T](p, 0usize)
        __ptr_dealloc[T](p, 1usize)
        __mem_forget[Box[T]](move self)
        val
    }

    pub fn set(inout self, move val: T) {
        __ptr_drop_in_place[T](self.ptr, 0usize)
        __ptr_write[T](self.ptr, 0usize, move val)
    }
}

impl[T: Copyable] Box[T] {
    pub fn get(self) -> T {
        let v = __ptr_read[T](self.ptr, 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        cloned
    }
}

impl[T] Drop for Box[T] {
    fn drop(inout self) {
        if !self.ptr.is_null() {
            __ptr_drop_in_place[T](self.ptr, 0usize)
            __ptr_dealloc[T](self.ptr, 1usize)
            self.ptr = Ptr[T].null()
        }
    }
}

impl[T: Copyable] Copyable for Box[T] {
    fn copy(self) -> Box[T] {
        let v = __ptr_read[T](self.ptr, 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        Box[T].new(move cloned)
    }
}
