# `List`, arrays and slices

`xs[i]` and `xs[a..b]` need a proof or `checked`: [proofs](../proofs.md). `xs[a..b]` is a `Slice`; a part to write to is `xs.as_slice_mut()[a..b]`.

```text
List[T]  // a growable array
    new() -> List[T]  // empty
    with_capacity(cap: usize) -> List[T]  // [A] empty, with room for `cap`
    [T: Clone] filled(len: usize, val: T) -> List[T]  // [A] `len` copies of `val`
    len(self) -> usize  // the number of elements
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // the elements there is room for
    push(inout self, move val: T)  // [G] adds at the end
    pop(inout self) -> Option[T]  // takes the last one
    get(self, idx: usize) -> Option[lent T]  // `None` out of range
    first(self) -> Option[lent T]  // the first one
    last(self) -> Option[lent T]  // the last one
    set(inout self, idx: usize, move val: T) requires idx < self.len()  // like `xs[idx] = val`
    swap(inout self, i: usize, j: usize) requires i < self.len() && j < self.len()  // swaps two elements
    insert(inout self, idx: usize, move val: T) requires idx <= self.len()  // [G] moves the elements after it: O(n)
    remove(inout self, idx: usize) -> T requires idx < self.len()  // moves the elements after it: O(n)
    swap_remove(inout self, idx: usize) -> T requires idx < self.len()  // the last one takes its place: O(1)
    [T: Clone] extend_from_slice(inout self, other: Slice[T])  // [G] adds copies of all of `other`
    extend(inout self, move other: List[T])  // [G] moves all elements of `other` to the end; for those of an iterator, a loop with `push`
    [T: Eq] contains(self, val: T) -> bool  // an element is equal to `val`; numbers many at a time
    [T: Eq] index_of(self, val: T) -> Option[usize]  // where the first of them is; for a condition, `xs.iter().position(f)`
    [T: Eq] dedup(inout self)  // of equal elements in a row only the first stays; after a sort, each value once
    retain(inout self, pred: fn(T) -> bool)  // keeps those for which `pred` is true
    truncate(inout self, new_len: usize)  // drops the elements from `new_len` on
    clear(inout self)  // drops all, keeps the memory
    reserve(inout self, additional: usize)  // [G] makes room for that many more
    shrink(inout self)  // [A] gives unused memory back
    reverse(inout self)  // in place
    [T: Ord] sort(inout self)  // [A] stable
    [T: Ord] sort_unstable(inout self)  // equal ones in any order; [A] only for very long lists of numbers
    sort_by(inout self, cmp: fn(T, T) -> bool)  // [A] stable; `cmp(a, b)`: `a` comes before `b`
    sort_unstable_by(inout self, cmp: fn(T, T) -> bool)  // equal ones in any order
    sort_by_key[K: Ord](inout self, key: fn(T) -> K)  // [A] stable
    [T: Ord] binary_search(self, target: T) -> Result[usize, usize]  // sorted list: `Ok(where it is)` or `Err(where it belongs)`
    [T = Str or String] joined(self, sep: Str) -> String  // [A] one text of all, with `sep` between them
    iter(self) -> SliceIter[T]  // `for x in xs` does the same
    iter_mut(inout self) -> SliceMutIter[T]  // gives `MutElem[T]`
    into_iter(move self) -> ListIntoIter[T]  // gives the elements themselves
    as_slice(self) -> Slice[T]  // like `xs[..]`
    as_slice_mut(inout self) -> SliceMut[T]  // a view to write to
    as_ptr(self) -> *T  // for `unsafe` code
    prefetch(self, i: usize)  // starts to load element `i` into the cache; never stops, whatever `i` is, so it needs no proof. For random access to more memory than the caches hold, some elements ahead; for an array `a`, `a[..].prefetch(i)`
    is Clone, Show, Debug, Index, Encode, Decode
Slice[T], SliceMut[T]  // views of a list or array: to read, to write to
    len(self) -> usize  // the number of elements
    is_empty(self) -> bool  // `len() == 0`
    iter(self) -> SliceIter[T]  // `for x in s` does the same
    as_ptr(self) -> *T  // for `unsafe` code
    prefetch(self, i: usize)  // as for `List`
Slice[T]
    [T = u8] find_byte(self, b: u8) -> Option[usize]  // the index of the first `b`; 32 bytes at a time
    [T: Eq] contains(self, val: T) -> bool  // as for `List`
    [T: Eq] index_of(self, val: T) -> Option[usize]  // as for `List`
    is Eq, Ord
Slice[u8]
    is Encode
SliceMut[T]
    [T: Copy] copy_from_slice(self, other: Slice[T]) requires other.len() == self.len()  // copies all of `other` here, as in `xs.as_slice_mut()[a..b].copy_from_slice(ys[c..d])`; for a length from data, `assert` that they are equal
    [T: Copy] copy_within(self, from: usize, to: usize, count: usize) requires from + count <= self.len() && to + count <= self.len()  // copies `count` elements to another place in the same view, also if the two overlap: `bytes.as_slice_mut().copy_within(from, to, n)`; `copy_within(checked from, checked to, n)` if they come from data
    [T: Copy] fill(self, val: T)  // sets all elements to `val`
    as_slice(self) -> Slice[T]  // to read only
    swap(inout self, i: usize, j: usize) requires i < self.len() && j < self.len()  // swaps two elements; needs a `var`, as the sorts do
    split_at_mut(self, mid: usize) -> (SliceMut[T], SliceMut[T]) requires mid <= self.len()  // two parts to write to at once
    reverse(self)  // the last element first; bytes 32 at a time
    [T = u8] map_bytes(self, table: Array[u8, 256])  // `table[b]` in place of each byte `b`; from 256 bytes on 32 at a time, fastest if the table changes few of the blocks `16 * k..16 * k + 16`, as one for letters does
    [T = u8] reverse_map_bytes(self, table: Array[u8, 256])  // `map_bytes` and `reverse` in one pass, faster than both
    iter_mut(inout self) -> SliceMutIter[T]  // gives `MutElem[T]`
    [T: Ord] sort(inout self)  // [A] all sorts as for `List`
    [T: Ord] sort_unstable(inout self)  // [A] as for `List`
    sort_by(inout self, cmp: fn(T, T) -> bool)  // [A] as for `List`
    sort_unstable_by(inout self, cmp: fn(T, T) -> bool)  // as for `List`
    sort_by_key[K: Ord](inout self, key: fn(T) -> K)  // [A] as for `List`
built in: Slice[T], SliceMut[T]
    clone(self) -> Self  // one more view of the same elements; `extend_from_slice` copies elements
MutElem[T]  // an element from `iter_mut()`
    get(self) -> lent T  // the element
    set(self, move val: T)  // replaces it
built in: Array[T, N]  // a fixed number of elements
    filled(val: T) -> Array[T, N]  // `let a: Array[i64, 8] = Array.filled(0)`
    len(self) -> usize  // `N`; `a[..]` is a `Slice` with its other methods
    is_empty(self) -> bool  // `N == 0`
Array[T, N]
    is Clone, Eq, Ord, Hash, Show, Debug, Encode, Decode
built in: List[T], SliceMut[T] and Array[T, N] in `par for`
    chunks_mut(inout self, size: usize)  // in `par for`: parts of `size` elements, one for each iteration
    split_at_offsets_mut(inout self, offsets: Slice[usize])  // in `par for`: parts `offsets[i]..offsets[i + 1]`
```

```pado
@test
fn test_search() {
    var xs = List[i64].new()
    xs.push(3)
    xs.extend([3, 1, 2][..].iter().collect())
    assert(xs.contains(2) && xs.index_of(1).unwrap() == 2 && xs[..].index_of(9).is_none())
    xs.dedup()
    assert(xs[..] == [3, 1, 2][..])
}
```
