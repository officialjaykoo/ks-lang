// Data that may change behind a shared reference. It is not `Sync`: a type that shares one
// between threads must synchronize the access itself and say so with `unsafe impl Sync`.
@lang(UnsafeCell, interior) pub type UnsafeCell[T] {
    value: T,
}

impl [T] UnsafeCell[T] {
    pub fn new(move value: T) -> UnsafeCell[T] {
        UnsafeCell[T](value: value)
    }

    pub fn get(self) -> *T {
        Ptr[T].from_addr(__sync_addr_of[T](self.value))
    }

    pub fn into_inner(move self) -> T {
        let val = __ptr_read[T](self.get(), 0usize)
        __mem_forget[UnsafeCell[T]](move self)
        val
    }
}

// Makes the cell move-only: writes through one copy would not reach the others.
impl [T] Drop for UnsafeCell[T] {
    fn drop(inout self) {}
}
