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

impl[T] Box[T] {
    pub fn get(self) -> __Lent[T] {
        __lend[T](self.ptr, 0usize)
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
        Box[T].new(self.value().copy())
    }
}
