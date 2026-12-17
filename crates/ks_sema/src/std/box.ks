pub type Box[T] {
    ptr: usize,
}

impl[T] Box[T] {
    pub fn new(sink val: T) -> Box[T] {
        let p = __mem_alloc[T](1usize)
        __mem_write[T](p, 0usize, move val)
        Box[T](ptr: p)
    }

    pub fn into_inner(sink self) -> T {
        let p = self.ptr
        let val = __mem_read[T](p, 0usize)
        __mem_dealloc[T](p, 1usize)
        __mem_forget[Box[T]](move self)
        val
    }

    pub fn set(inout self, sink val: T) {
        __mem_drop_in_place[T](self.ptr, 0usize)
        __mem_write[T](self.ptr, 0usize, move val)
    }
}

impl[T: Copyable] Box[T] {
    pub fn get(self) -> T {
        let v = __mem_read[T](self.ptr, 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        cloned
    }
}

impl[T] Drop for Box[T] {
    fn drop(inout self) {
        if self.ptr != 0usize {
            __mem_drop_in_place[T](self.ptr, 0usize)
            __mem_dealloc[T](self.ptr, 1usize)
            self.ptr = 0usize
        }
    }
}

impl[T: Copyable] Copyable for Box[T] {
    fn copy(self) -> Box[T] {
        let v = __mem_read[T](self.ptr, 0usize)
        let cloned = v.copy()
        __mem_forget[T](move v)
        Box[T].new(move cloned)
    }
}
