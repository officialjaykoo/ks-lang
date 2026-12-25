@lang(TaskGroup, second_class) pub type TaskGroup {
    ptr: *u8,
}

impl Drop for TaskGroup {
    fn drop(inout self) {
        if !self.ptr.is_null() {
            __jobs_wait(self.ptr.addr())
            self.ptr = Ptr[u8].null()
        }
    }
}

/// A task that `g.start` of a `task_group` started, and its result. Without `wait`, the result is dropped.
/// It stays in the function that started the task.
@lang(Task, owns_memory) pub type Task[T] {
    at: *T,
}

impl[T] Task[T] {
    /// Waits until the task is done, and takes its result.
    pub fn wait(move self, io: Io) -> T {
        let at = self.at
        __mem_forget[Task[T]](move self)
        let cell = at.addr() - 64usize
        if !__cell_is_done(cell) {
            io.__wait_task(cell)
        }
        let val = __ptr_read[T](at, 0usize)
        __cell_give(cell)
        val
    }

    /// True if `wait` would not wait.
    pub fn is_done(self) -> bool { __cell_is_done(self.at.addr() - 64usize) }
}

impl[T] Drop for Task[T] {
    fn drop(inout self) {
        let cell = self.at.addr() - 64usize
        if __atomic_swap[u32](cell + 8usize, 3u32, 4i32) == 2u32 {
            __ptr_drop_in_place[T](self.at, 0usize)
            __cell_give(cell)
        }
    }
}
