// A list whose index is a type of its own. The compiler knows `t[id]`: it is the element of the list in the table at the number in the id,
// with the same proofs and the same stop as for `xs[i]`.

/// A number of its own type, for the index of a `Table`. `@derive(Id)` gives it to a `type` with one field, a `u8`, `u16`, `u32`, `u64` or `usize`.
@lang(Id) pub trait Id {
    /// The number as an index.
    fn index(self) -> usize
}

/// The id with the number `n`, which has to fit. The compiler makes the body, as that of `index`.
fn __id_from[I: Id](n: usize) -> I { __abort("no body") }

/// The id for a new element. The largest number is no id, so that a program can use it for "none".
fn __id_at[I: Id](n: usize) -> I {
    let size = __mem_size_of[I]()
    if size < 8usize && n >= (1usize << (size * 8usize)) - 1usize { __id_too_large() }
    __id_from[I](n)
}

@cold
fn __id_too_large() {
    __abort("a `Table` has no id left: the number in its id type is too small")
}

@lang(Table) pub type Table[I: Id, T] {
    rows: List[T],
}

impl [I: Id, T] Table[I, T] {
    pub fn new() -> Table[I, T] { Table[I, T](rows: List[T].new()) }

    pub fn with_capacity(cap: usize) -> Table[I, T] { Table[I, T](rows: List[T].with_capacity(cap)) }

    /// The elements of a list, in their order, without new memory.
    pub fn from_list(move all: List[T]) -> Table[I, T] {
        if all.len > 0usize {
            // Fails if the last one has no id.
            let _ = __id_at[I](all.len - 1usize)
        }
        Table[I, T](rows: all)
    }

    /// The id of the new element.
    pub fn push(inout self, move val: T) -> I {
        let id = __id_at[I](self.rows.len)
        self.rows.push(move val)
        id
    }

    pub fn len(self) -> usize { self.rows.len }

    pub fn is_empty(self) -> bool { self.rows.len == 0usize }

    pub fn get(self, id: I) -> Option[__Lent[T]] { self.rows.get(id.index()) }

    /// The ids of the elements that are there now. The table can change meanwhile.
    pub fn ids(self) -> TableIds[I] { TableIds[I](at: 0usize, end: self.rows.len) }

    pub fn iter(self) -> SliceIter[T] { self.rows.iter() }

    /// All elements, by plain numbers.
    pub fn as_slice(self) -> Slice[T] { self.rows.as_slice() }

    pub fn as_slice_mut(inout self) -> SliceMut[T] { self.rows.as_slice_mut() }

    /// Drops the elements behind the first `len`. Their ids then name nothing, or later the new ones there.
    pub fn truncate(inout self, len: usize) { self.rows.truncate(len) }

    pub fn clear(inout self) { self.rows.clear() }
}

impl [I: Id, T: Clone] Clone for Table[I, T] {
    fn clone(self) -> Table[I, T] { Table[I, T](rows: self.rows.clone()) }
}

impl [I: Id, T: Debug] Debug for Table[I, T] {
    fn debug(self, inout buf: String) { self.rows.debug(&buf) }
}

pub type TableIds[I: Id] {
    at: usize,
    end: usize,
}

impl [I: Id] Iter for TableIds[I] {
    type Item = I
    fn next(inout self) -> Option[I] {
        if self.at >= self.end {
            return None
        }
        self.at += 1usize
        __some_within(__id_from[I](self.at - 1usize), 1usize, self.end)
    }
}
