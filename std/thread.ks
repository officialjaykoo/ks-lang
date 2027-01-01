// Threads of the operating system. The scheduler of tasks is in `std/core/tasks.ks`.

@lang(JoinHandle, owns_memory) pub type JoinHandle[T] {
    handle: usize,
    result_ptr: *T,
    // Of `std/core/cells.ks`: done as soon as the result is there.
    cell: usize,
}

unsafe impl [T: Sendable] Sendable for JoinHandle[T] {}
unsafe impl [T: Sendable] Sync for JoinHandle[T] {}

impl [T] JoinHandle[T] {
    /// Waits until the thread has ended, and takes its result.
    pub fn join(move self) -> T {
        __thread_blocks()
        self.__end()
    }

    /// The same with `io`: a task that waits with an `EventedIo` leaves its thread to the others.
    pub fn join_on(move self, io: Io) -> T {
        __cell_wait(io, self.cell)
        self.__end()
    }

    fn __end(move self) -> T {
        let h = self.handle
        let rp = self.result_ptr
        let cell = self.cell
        self.handle = 0usize
        self.result_ptr = Ptr[T].null()
        __mem_forget[JoinHandle[T]](move self)
        if h != 0usize {
            __thread_join(h)
        }
        __cell_give(cell)
        let val = __ptr_read[T](rp, 0usize)
        __ptr_dealloc[T](rp, 1usize)
        val
    }
}

impl [T] Drop for JoinHandle[T] {
    fn drop(inout self) {
        if self.handle != 0usize {
            __thread_blocks()
            __thread_join(self.handle)
            self.handle = 0usize
        }
        if !self.result_ptr.is_null() {
            __ptr_drop_in_place[T](self.result_ptr, 0usize)
            __ptr_dealloc[T](self.result_ptr, 1usize)
            self.result_ptr = Ptr[T].null()
            __cell_give(self.cell)
        }
    }
}

@lang(ThreadScope, second_class) pub type ThreadScope {
    handles_ptr: *List[usize],
}

impl ThreadScope {
    fn __push_handle(self, h: usize) {
        var xs = __ptr_read[List[usize]](self.handles_ptr, 0usize)
        xs.push(h)
        __ptr_write[List[usize]](self.handles_ptr, 0usize, move xs)
    }
}

impl Drop for ThreadScope {
    fn drop(inout self) {
        if !self.handles_ptr.is_null() {
            __thread_blocks()
            let xs = __ptr_read[List[usize]](self.handles_ptr, 0usize)
            var i: usize = 0usize
            while i < xs.len() {
                __thread_join(xs[i])
                i += 1usize
            }
            __ptr_dealloc[List[usize]](self.handles_ptr, 1usize)
            self.handles_ptr = Ptr[List[usize]].null()
        }
    }
}

// Starts a thread. The compiler puts its own code in the place of each call: `check_call` checks what
// the closure takes along.
pub fn thread_spawn[T: Sendable](f: fn() -> T) -> JoinHandle[T] {
    loop { assert(false) }
}

pub fn thread_scope(f: fn(ThreadScope)) {
    let ptr = __ptr_alloc[List[usize]](1usize)
    __ptr_write[List[usize]](ptr, 0usize, List[usize].new())
    let s = ThreadScope(handles_ptr: ptr)
    f(s)
}
