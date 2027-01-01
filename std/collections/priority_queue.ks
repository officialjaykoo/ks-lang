// A queue that gives the smallest value first: a heap in a `List`. A value that is `Copy` has four children. Compared with two, the heap is half
// as deep, and the four are next to each other in memory. But the way down takes three comparisons for each four, where two times two take two.
// To compare values with memory of their own, like texts, means to read that too, so these have two children.

pub type PriorityQueue[T] {
    all: List[T],
}

/// How many children a value has.
fn __children[T]() -> usize { if __ty_is_copy[T]() { 4usize } else { 2usize } }

impl [T] PriorityQueue[T] {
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

impl [T: Ord] PriorityQueue[T] {
    /// Takes the elements of a list. This is faster than a `push` for each: O(n).
    pub fn from_list(move all: List[T]) -> PriorityQueue[T] {
        var made = PriorityQueue[T](all: move all)
        let n = made.all.len
        if n > 1usize {
            var i = (n - 2usize) / __children[T]() + 1usize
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
            let up = (i - 1usize) / __children[T]()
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
            let from = __children[T]() * i + 1usize
            if from >= n {
                break
            }
            var least = from
            if !__ty_is_copy[T]() {
                if n > 4096usize && 4usize * i + 6usize < n {
                    // The children of both, one of which is next. In a small queue they are in the cache.
                    __ptr_prefetch[T](p, 4usize * i + 3usize)
                    __ptr_prefetch[T](p, 4usize * i + 6usize)
                }
                if from + 1usize < n {
                    least = from + (__place_at[T](p, from + 1usize) < __place_at[T](p, from)).to_u8().to_usize()
                }
                __ptr_copy_nonoverlapping[T](__ptr_offset[T](p, least), __ptr_offset[T](p, i), 1usize)
                i = least
                continue
            }
            if from + 3usize < n && __ty_is_copy[T]() && __mem_size_of[T]() <= 8usize {
                // The four are read once, and what is less goes on in a register: nothing waits for a second read of the same value.
                let (x, y) = (__ptr_read[T](p, from), __ptr_read[T](p, from + 1usize))
                let (z, w) = (__ptr_read[T](p, from + 2usize), __ptr_read[T](p, from + 3usize))
                let (second, fourth) = (y < x, w < z)
                let a = if second { y } else { x }
                let b = if fourth { w } else { z }
                let is_right = b < a
                let left = from + second.to_u8().to_usize()
                let right = from + 2usize + fourth.to_u8().to_usize()
                __ptr_write[T](p, i, if is_right { b } else { a })
                i = if is_right { right } else { left }
                continue
            }
            if from + 3usize < n {
                let a = from + (__place_at[T](p, from + 1usize) < __place_at[T](p, from)).to_u8().to_usize()
                let b = from + 2usize + (__place_at[T](p, from + 3usize) < __place_at[T](p, from + 2usize)).to_u8().to_usize()
                least = a + (b - a) * (__place_at[T](p, b) < __place_at[T](p, a)).to_u8().to_usize()
            } else {
                // Not a loop: that would become one for vectors, for two rounds at most.
                if from + 1usize < n {
                    least = from + (__place_at[T](p, from + 1usize) < __place_at[T](p, from)).to_u8().to_usize()
                }
                if from + 2usize < n && __place_at[T](p, from + 2usize) < __place_at[T](p, least) {
                    least = from + 2usize
                }
            }
            __ptr_copy_nonoverlapping[T](__ptr_offset[T](p, least), __ptr_offset[T](p, i), 1usize)
            i = least
        }
        self.raise(i, at, move val)
    }
}

impl [T: Clone] Clone for PriorityQueue[T] {
    fn clone(self) -> PriorityQueue[T] { PriorityQueue[T](all: self.all.clone()) }
}

impl [T: Show] Show for PriorityQueue[T] {
    fn show(self, inout buf: String) { self.all.show(&buf) }
}

impl [T: Debug] Debug for PriorityQueue[T] {
    fn debug(self, inout buf: String) { self.all.debug(&buf) }
}
