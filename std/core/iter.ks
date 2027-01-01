@lang(Iter) pub trait Iter {
    type Item
    fn next(inout self) -> Option[Item]
}

// Second-class mutable element handle yielded by `iter_mut()`.
@lang(MutElem, second_class) pub type MutElem[T] {
    ptr: *T,
}

impl [T] MutElem[T] {
    pub fn set(self, move val: T) {
        __ptr_drop_in_place[T](self.ptr, 0usize)
        __ptr_write[T](self.ptr, 0usize, move val)
    }
}

impl [T] MutElem[T] {
    pub fn get(self) -> __Lent[T] {
        __lend[T](self.ptr, 0usize)
    }
}

// Second-class borrowed slice iterator.
@lang(SliceIter, second_class) pub type SliceIter[T] {
    ptr: *T,
    idx: usize,
    len: usize,
}

impl [T] SliceIter[T] {
    pub fn rev(move self) -> SliceRevIter[T] {
        SliceRevIter[T](ptr: self.ptr, start: self.idx, end: self.len)
    }

    /// The first element and then every `n`th one. That of any other iterator goes through those between.
    pub fn step_by(move self, n: usize) -> SliceStepIter[T] {
        if n == 0usize {
            __abort("`step_by(0)`")
        }
        SliceStepIter[T](iter: self, step: n)
    }
}

pub type SliceStepIter[T] {
    iter: SliceIter[T],
    step: usize,
}

impl [T] Iter for SliceStepIter[T] {
    type Item = __Lent[T]
    fn next(inout self) -> Option[__Lent[T]] {
        let (i, len) = (self.iter.idx, self.iter.len)
        if i >= len {
            return None
        }
        self.iter.idx = if len - i > self.step { i + self.step } else { len }
        Some(__lend[T](self.iter.ptr, i))
    }
}

// Borrowing iterators yield `__Lent[T]`: a `Copy` element itself, any other element in place.
impl [T] Iter for SliceIter[T] {
    type Item = __Lent[T]
    fn next(inout self) -> Option[__Lent[T]] {
        if self.idx >= self.len {
            return None
        }
        let x: __Lent[T] = __lend[T](self.ptr, self.idx)
        self.idx += 1usize
        Some(x)
    }
}

// Second-class reverse slice iterator.
@lang(SliceRevIter, second_class) pub type SliceRevIter[T] {
    ptr: *T,
    start: usize,
    end: usize,
}

impl [T] Iter for SliceRevIter[T] {
    type Item = __Lent[T]
    fn next(inout self) -> Option[__Lent[T]] {
        if self.end <= self.start {
            return None
        }
        self.end -= 1usize
        Some(__lend[T](self.ptr, self.end))
    }
}

// Iterators of an `@soa` list of `Copy` elements. An element has no address of its own, so each is
// put together from its columns; columns that are not used cost nothing once this is inlined.
@lang(SoaIter, second_class) pub type SoaIter[T] {
    list: *List[T],
    idx: usize,
}

impl [T] SoaIter[T] {
    pub fn rev(move self) -> SoaRevIter[T] {
        SoaRevIter[T](list: self.list, start: self.idx, end: __place_at[List[T]](self.list, 0usize).len())
    }
}

impl [T] Iter for SoaIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        let x = __soa_get[T](__place_at[List[T]](self.list, 0usize), self.idx)
        self.idx += 1usize
        x
    }
}

@lang(SoaRevIter, second_class) pub type SoaRevIter[T] {
    list: *List[T],
    start: usize,
    end: usize,
}

impl [T] Iter for SoaRevIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        if self.end <= self.start {
            return None
        }
        self.end -= 1usize
        __soa_get[T](__place_at[List[T]](self.list, 0usize), self.end)
    }
}

// `iter`, `get`, `first` and `last` of an `@soa` list.
fn __soa_iter[T](xs: List[T]) -> SoaIter[T] {
    SoaIter[T](list: Ptr[List[T]].from_addr(__sync_addr_of[List[T]](xs)), idx: 0usize)
}

fn __soa_get[T](xs: List[T], i: usize) -> Option[T] {
    if i < xs.len() { Some(xs[i]) } else { None }
}

fn __soa_first[T](xs: List[T]) -> Option[T] {
    __soa_get[T](xs, 0usize)
}

fn __soa_last[T](xs: List[T]) -> Option[T] {
    if xs.len() == 0usize { None } else { Some(xs[xs.len() - 1usize]) }
}

// Second-class mutable slice iterator yielding `MutElem[T]`.
@lang(SliceMutIter, second_class) pub type SliceMutIter[T] {
    ptr: *T,
    idx: usize,
    len: usize,
}

impl [T] Iter for SliceMutIter[T] {
    type Item = MutElem[T]
    fn next(inout self) -> Option[MutElem[T]] {
        if self.idx >= self.len {
            return None
        }
        let ep = __ptr_offset[T](self.ptr, self.idx)
        self.idx += 1usize
        Some(MutElem[T](ptr: ep))
    }
}

// First-class owning list iterator; drops any unconsumed elements on `Drop`.
pub type ListIntoIter[T] {
    ptr: *T,
    start: usize,
    end: usize,
    cap: usize,
    reversed: bool,
}

unsafe impl [T: Sendable] Sendable for ListIntoIter[T] {}
unsafe impl [T: Sync] Sync for ListIntoIter[T] {}

impl [T] ListIntoIter[T] {
    pub fn rev(move self) -> ListIntoIter[T] {
        let out = ListIntoIter[T](
            ptr: self.ptr,
            start: self.start,
            end: self.end,
            cap: self.cap,
            reversed: !self.reversed,
        )
        __mem_forget[ListIntoIter[T]](move self)
        out
    }
}

impl [T] Iter for ListIntoIter[T] {
    type Item = T
    fn next(inout self) -> Option[T] {
        if self.start >= self.end {
            return None
        }
        if self.reversed {
            self.end -= 1usize
            Some(__ptr_read[T](self.ptr, self.end))
        } else {
            let v = __ptr_read[T](self.ptr, self.start)
            self.start += 1usize
            Some(v)
        }
    }
}

impl [T] Drop for ListIntoIter[T] {
    fn drop(inout self) {
        if self.cap > 0usize {
            var i = self.start
            while i < self.end {
                __ptr_drop_in_place[T](self.ptr, i)
                i += 1usize
            }
            __ptr_dealloc[T](self.ptr, self.cap)
            self.ptr = Ptr[T].null()
            self.start = 0usize
            self.end = 0usize
            self.cap = 0usize
        }
    }
}

// --- Zero-cost monomorphized iterator adapters ---

@lang(MapAdapter) pub type MapAdapter[I, F, B] {
    iter: I,
    f: F,
}

impl [I: Iter, F, B] Iter for MapAdapter[I, F, B] {
    type Item = B
    fn next(inout self) -> Option[B] {
        match self.iter.next() {
            Some(x) => Some(self.f(x)),
            None => None,
        }
    }
}

@lang(FilterAdapter) pub type FilterAdapter[I, F] {
    iter: I,
    pred: F,
}

impl [I: Iter, F] Iter for FilterAdapter[I, F] {
    type Item = I.Item
    fn next(inout self) -> Option[I.Item] {
        loop {
            match self.iter.next() {
                Some(x) => {
                    if self.pred(x) {
                        return Some(x)
                    }
                }
                None => return None,
            }
        }
    }
}

@lang(EnumerateAdapter) pub type EnumerateAdapter[I] {
    iter: I,
    idx: usize,
}

impl [I: Iter] Iter for EnumerateAdapter[I] {
    type Item = (usize, I.Item)
    fn next(inout self) -> Option[(usize, I.Item)] {
        match self.iter.next() {
            Some(x) => {
                let i = self.idx
                self.idx += 1usize
                Some((i, x))
            }
            None => None,
        }
    }
}

@lang(ZipAdapter) pub type ZipAdapter[A, B] {
    a: A,
    b: B,
}

impl [A: Iter, B: Iter] Iter for ZipAdapter[A, B] {
    type Item = (A.Item, B.Item)
    fn next(inout self) -> Option[(A.Item, B.Item)] {
        match self.a.next() {
            Some(x) => match self.b.next() {
                Some(y) => Some((x, y)),
                None => None,
            },
            None => None,
        }
    }
}

@lang(TakeAdapter) pub type TakeAdapter[I] {
    iter: I,
    remaining: usize,
}

impl [I: Iter] Iter for TakeAdapter[I] {
    type Item = I.Item
    fn next(inout self) -> Option[I.Item] {
        if self.remaining == 0usize {
            return None
        }
        self.remaining -= 1usize
        self.iter.next()
    }
}

@lang(SkipAdapter) pub type SkipAdapter[I] {
    iter: I,
    to_skip: usize,
}

impl [I: Iter] Iter for SkipAdapter[I] {
    type Item = I.Item
    fn next(inout self) -> Option[I.Item] {
        while self.to_skip > 0usize {
            self.to_skip -= 1usize
            match self.iter.next() {
                Some(_) => {}
                None => return None,
            }
        }
        self.iter.next()
    }
}

@lang(ChainAdapter) pub type ChainAdapter[A, B] {
    a: A,
    b: B,
    a_done: bool,
}

impl [A: Iter, B: Iter] Iter for ChainAdapter[A, B] {
    type Item = A.Item
    fn next(inout self) -> Option[A.Item] {
        if !self.a_done {
            match self.a.next() {
                Some(x) => return Some(x),
                None => {
                    self.a_done = true
                }
            }
        }
        self.b.next()
    }
}

// The next four have no `@lang`: only the compiler in KS knows them.

pub type FilterMapAdapter[I, F, B] {
    iter: I,
    f: F,
}

impl [I: Iter, F, B] Iter for FilterMapAdapter[I, F, B] {
    type Item = B
    fn next(inout self) -> Option[B] {
        loop {
            match self.iter.next() {
                Some(x) => {
                    let made: Option[B] = self.f(x)
                    if made.is_some() {
                        return made
                    }
                }
                None => return None,
            }
        }
    }
}

pub type TakeWhileAdapter[I, F] {
    iter: I,
    pred: F,
    is_over: bool,
}

impl [I: Iter, F] Iter for TakeWhileAdapter[I, F] {
    type Item = I.Item
    fn next(inout self) -> Option[I.Item] {
        if self.is_over {
            return None
        }
        match self.iter.next() {
            Some(x) => {
                if self.pred(x) {
                    return Some(x)
                }
                self.is_over = true
                None
            }
            None => None,
        }
    }
}

pub type StepByAdapter[I] {
    iter: I,
    step: usize,
    // How many it leaves out before the next one.
    skip: usize,
}

impl [I: Iter] Iter for StepByAdapter[I] {
    type Item = I.Item
    fn next(inout self) -> Option[I.Item] {
        if self.step == 0usize {
            __abort("`step_by(0)`")
        }
        for _ in 0usize..self.skip {
            match self.iter.next() {
                Some(_) => {}
                None => return None,
            }
        }
        self.skip = self.step - 1usize
        self.iter.next()
    }
}

fn __iter_min[I: Iter, I.Item: Ord](move it: I) -> Option[I.Item] {
    // In an `Option` also an element that stays in its container can be replaced by another.
    var best = it.next()
    for x in it {
        let is_better = match best {
            Some(b) => x < b,
            None => false,
        }
        if is_better {
            best = Some(x)
        }
    }
    best
}

fn __iter_max[I: Iter, I.Item: Ord](move it: I) -> Option[I.Item] {
    // In an `Option` also an element that stays in its container can be replaced by another.
    var best = it.next()
    for x in it {
        let is_better = match best {
            Some(b) => b < x,
            None => false,
        }
        if is_better {
            best = Some(x)
        }
    }
    best
}

fn __iter_position[I: Iter, F](move it: I, move pred: F) -> Option[usize] {
    var i = 0usize
    for x in it {
        if pred(x) {
            return Some(i)
        }
        i += 1usize
    }
    None
}

// --- Zero-cost monomorphized iterator consumers ---

fn __iter_fold[I: Iter, B, F](move it: I, move init: B, move f: F) -> B {
    var acc = init
    for x in it {
        acc = f(acc, x)
    }
    acc
}

fn __iter_count[I: Iter](move it: I) -> usize {
    var n: usize = 0usize
    for _ in it {
        n += 1usize
    }
    n
}

fn __iter_any[I: Iter, F](move it: I, move pred: F) -> bool {
    for x in it {
        if pred(x) {
            return true
        }
    }
    false
}

fn __iter_all[I: Iter, F](move it: I, move pred: F) -> bool {
    for x in it {
        if !pred(x) {
            return false
        }
    }
    true
}

fn __iter_find[I: Iter, F](move it: I, move pred: F) -> Option[I.Item] {
    for x in it {
        if pred(x) {
            return Some(x)
        }
    }
    None
}

fn __iter_sum_i64[I: Iter](move it: I) -> i64 {
    var s: i64 = 0
    for x in it {
        s += x
    }
    s
}

fn __iter_sum_i32[I: Iter](move it: I) -> i32 {
    var s: i32 = 0i32
    for x in it {
        s += x
    }
    s
}

fn __iter_sum_u64[I: Iter](move it: I) -> u64 {
    var s: u64 = 0u64
    for x in it {
        s += x
    }
    s
}

fn __iter_sum_usize[I: Iter](move it: I) -> usize {
    var s: usize = 0usize
    for x in it {
        s += x
    }
    s
}

fn __iter_sum_f64[I: Iter](move it: I) -> f64 {
    var s: f64 = 0.0
    for x in it {
        s += x
    }
    s
}

fn __iter_sum_f32[I: Iter](move it: I) -> f32 {
    var s: f32 = 0.0
    for x in it {
        s += x
    }
    s
}

fn __iter_collect_list[I: Iter, T](move it: I) -> List[T] {
    var out = List[T].new()
    for x in it {
        out.push(move x)
    }
    out
}

fn __iter_collect_set[I: Iter, T: Hash + Eq](move it: I) -> Set[T] {
    var out = Set[T].new()
    for x in it {
        let _ = out.insert(move x)
    }
    out
}

fn __iter_collect_map[I: Iter, K: Hash + Eq, V](move it: I) -> Map[K, V] {
    var out = Map[K, V].new()
    for (k, v) in it {
        let _ = out.insert(move k, move v)
    }
    out
}

fn __iter_collect_string[I: Iter](move it: I) -> String {
    var out = String.new()
    for c in it {
        out.push(c)
    }
    out
}
