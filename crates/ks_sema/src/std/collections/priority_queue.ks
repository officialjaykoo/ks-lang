// A queue that gives the smallest value first: a heap in a `List`, with four children for each value. Compared with two, the heap is half as
// deep, and the four are next to each other in memory.

pub type PriorityQueue[T] {
    all: List[T],
}

impl[T] PriorityQueue[T] {
    pub fn new() -> PriorityQueue[T] { PriorityQueue[T](all: List[T].new()) }

    pub fn with_capacity(cap: usize) -> PriorityQueue[T] { PriorityQueue[T](all: List[T].with_capacity(cap)) }

    pub fn len(self) -> usize { self.all.len }

    pub fn is_empty(self) -> bool { self.all.len == 0usize }

    pub fn capacity(self) -> usize { self.all.cap }

    pub fn reserve(inout self, additional: usize) { self.all.reserve(additional) }

    pub fn clear(inout self) { self.all.clear() }

    /// The smallest one.
    pub fn first(self) -> Option[__Lent[T]] { self.all.first() }

    /// All of them, in the order of the heap: only the first one is known to be the smallest.
    pub fn iter(self) -> SliceIter[T] { self.all.iter() }
}

impl[T: Ord] PriorityQueue[T] {
    /// Takes the elements of a list. This is faster than a `push` for each: O(n).
    pub fn from_list(move all: List[T]) -> PriorityQueue[T] {
        var made = PriorityQueue[T](all: move all)
        let n = made.all.len
        if n > 1usize {
            var i = (n - 2usize) / 4usize + 1usize
            while i > 0usize {
                i -= 1usize
                let moving = __ptr_read[T](made.all.ptr, i)
                made.settle(i, move moving)
            }
        }
        made
    }

    pub fn push(inout self, move val: T) {
        let n = self.all.len
        self.all.reserve(1usize)
        self.all.len = n + 1usize
        self.raise(n, 0usize, move val)
    }

    /// Takes the smallest one out.
    pub fn pop_first(inout self) -> Option[T] {
        if self.all.len == 0usize {
            return None
        }
        let n = self.all.len - 1usize
        self.all.len = n
        let last = __ptr_read[T](self.all.ptr, n)
        if n == 0usize {
            return Some(last)
        }
        let first = __ptr_read[T](self.all.ptr, 0usize)
        self.settle(0usize, move last)
        Some(first)
    }

    /// Puts `val` where nothing is, at `at`, or further up, but not above `top`.
    fn raise(inout self, at: usize, top: usize, move val: T) {
        let p = self.all.ptr
        var i = at
        while i > top {
            let up = (i - 1usize) / 4usize
            if !(val < __place_at[T](p, up)) {
                break
            }
            __ptr_copy_nonoverlapping[T](__ptr_offset[T](p, up), __ptr_offset[T](p, i), 1usize)
            i = up
        }
        __ptr_write[T](p, i, move val)
    }

    /// Puts `val` at `at`, or further down. The gap goes to the end first, always to the smallest child, and `val` up from there: it came from
    /// the end and mostly stays there, and so it is compared less often.
    fn settle(inout self, at: usize, move val: T) {
        let (p, n) = (self.all.ptr, self.all.len)
        var i = at
        loop {
            let from = 4usize * i + 1usize
            if from >= n {
                break
            }
            var least = from
            if from + 3usize < n {
                let a = if __place_at[T](p, from + 1usize) < __place_at[T](p, from) { from + 1usize } else { from }
                let b = if __place_at[T](p, from + 3usize) < __place_at[T](p, from + 2usize) { from + 3usize } else { from + 2usize }
                least = if __place_at[T](p, b) < __place_at[T](p, a) { b } else { a }
            } else {
                for k in from + 1usize..n {
                    if __place_at[T](p, k) < __place_at[T](p, least) {
                        least = k
                    }
                }
            }
            __ptr_copy_nonoverlapping[T](__ptr_offset[T](p, least), __ptr_offset[T](p, i), 1usize)
            i = least
        }
        self.raise(i, at, move val)
    }
}

impl[T: Clone] Clone for PriorityQueue[T] {
    fn clone(self) -> PriorityQueue[T] { PriorityQueue[T](all: self.all.clone()) }
}

impl[T: Show] Show for PriorityQueue[T] {
    fn show(self, inout buf: String) { self.all.show(&buf) }
}

impl[T: Debug] Debug for PriorityQueue[T] {
    fn debug(self, inout buf: String) { self.all.debug(&buf) }
}
