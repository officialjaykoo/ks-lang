# `Map`, `Set`, `SortedMap`, `SortedSet`, `PriorityQueue`, `Deque` and `Table`

The keys of a `Map` and the elements of a `Set` are `Hash + Eq`. The order in them is not fixed. With `String` keys, `get`, `contains_key`, `remove` and `contains` also take a `Str`.

The hash of a key has a seed that changes with every run, so nobody can prepare keys that all fall into the same slots. With integer keys that your own program makes, `Map[TrustedKey[u64], V]` and `Set[TrustedKey[u64]]` leave the seed out; a lookup then takes about 2 to 7 % less time. Do not use it for keys from outside (a request, a file, a user): someone who picks the keys can make each operation as slow as a search through the whole map.

`SortedMap` and `SortedSet` keep their keys in order (`Ord`: numbers, strings, tuples of these). Each operation takes O(log n) steps, so take them for the smallest and largest key, a range, or all in order, and `Map` for the rest. `PriorityQueue` only knows its smallest value, and that is faster than a `SortedSet`. For the largest first, put in the negative number or a type with its own `Ord`. These three, `Deque` and `Table` are in `std.collections`: `use std.collections.SortedMap`.

```text
Map[K, V]  // values by key
    new() -> Map[K, V]  // empty
    with_capacity(min_cap: usize) -> Map[K, V]  // [A] room for that many
    len(self) -> usize  // the number of keys
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // slots; it grows before all are used
    get(self, key: K) -> Option[lent V]  // the value of `key`; a `Str` works for a `String` key
    contains_key(self, key: K) -> bool  // `key` is there; takes a `Str` too
    insert(inout self, move key: K, move val: V) -> Option[V]  // [G] sets a value, returns the old one
    update(inout self, move key: K, move default: V, f: fn(V) -> V)  // [G] sets `f(old value)`, or `f(default)` for a new key
    get_or_insert(inout self, move key: K, move default: V) -> inout V  // [G] the value in place, to change: `m.get_or_insert(k, 0) += 1`, `m.get_or_insert(k, List[i64].new()).push(x)`; a new key gets `default` first
    retain(inout self, pred: fn(K, V) -> bool)  // keeps those for which `pred` is true
    remove(inout self, key: K) -> Option[V]  // takes the value out
    clear(inout self)  // empties it, keeps the memory
    reserve(inout self, additional: usize)  // [G] makes room for that many more
    iter(self) -> MapIter[K, V]  // gives `(lent K, lent V)`
    iter_mut(inout self) -> MapIterMut[K, V]  // gives `(lent K, MutElem[V])`
    keys(self) -> MapKeys[K, V]  // gives `lent K`
    values(self) -> MapValues[K, V]  // gives `lent V`
    into_iter(move self) -> MapIntoIter[K, V]  // gives `(K, V)`
    is Clone, Show, Debug, Encode, Decode
Set[T]  // values without order, each once
    new() -> Set[T]  // empty
    with_capacity(cap: usize) -> Set[T]  // [A] room for that many
    len(self) -> usize  // the number of elements
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // slots
    contains(self, val: T) -> bool  // it is there
    insert(inout self, move val: T) -> bool  // [G] `false` if it was there
    retain(inout self, pred: fn(T) -> bool)  // keeps those for which `pred` is true
    remove(inout self, val: T) -> bool  // `false` if it was not there
    clear(inout self)  // empties it, keeps the memory
    reserve(inout self, additional: usize)  // [G] makes room for that many more
    union(self, other: Set[T]) -> UnionIter[T]  // gives those in one or both
    intersection(self, other: Set[T]) -> IntersectionIter[T]  // gives those in both
    difference(self, other: Set[T]) -> DifferenceIter[T]  // gives those only in `self`
    iter(self) -> SetIter[T]  // gives `lent T`
    into_iter(move self) -> SetIntoIter[T]  // gives `T`
    is Clone, Show, Debug, Encode, Decode
TrustedKey[K]  // an integer as a key without the seed: faster, but never for keys from outside
    new(move key: K) -> TrustedKey[K]  // `m.get(TrustedKey.new(7u64))`
    get(self) -> K  // the integer
    is Eq, Hash, Show, Debug
SortedMap[K, V]  // values by key, in the order of the keys (a B-tree)
    new() -> SortedMap[K, V]  // empty
    len(self) -> usize  // the number of keys
    is_empty(self) -> bool  // `len() == 0`
    [K: Ord, V] get(self, key: K) -> Option[lent V]  // the value of `key`
    [K: Ord, V] contains_key(self, key: K) -> bool  // `key` is there
    [K: Ord, V] insert(inout self, move key: K, move val: V) -> Option[V]  // [G] sets a value, returns the old one
    [K: Ord, V] get_or_insert(inout self, move key: K, move default: V) -> inout V  // [G] the value in place, as for `Map`
    [K: Ord, V] remove(inout self, key: K) -> Option[V]  // takes the value out
    [K: Ord, V] range(self, low: K, high: K) -> SortedIter[K, V]  // gives the keys from `low` on that are below `high`, as `iter`
    [K: Ord, V] range_from(self, low: K) -> SortedIter[K, V]  // the same from `low` to the last one
    first(self) -> Option[(lent K, lent V)]  // the smallest key and its value
    last(self) -> Option[(lent K, lent V)]  // the largest key and its value
    pop_first(inout self) -> Option[(K, V)]  // takes the smallest key and its value out
    pop_last(inout self) -> Option[(K, V)]  // takes the largest key and its value out
    clear(inout self)  // empties it, and frees the memory
    iter(self) -> SortedIter[K, V]  // gives `(lent K, lent V)` in order
    iter_mut(inout self) -> SortedIterMut[K, V]  // gives `(lent K, MutElem[V])` in order
    keys(self) -> SortedKeys[K, V]  // gives `lent K` in order
    values(self) -> SortedValues[K, V]  // gives `lent V` in the order of the keys
    into_iter(move self) -> SortedIntoIter[K, V]  // gives `(K, V)` in order
    is Clone, Show, Debug, Encode, Decode
SortedIter[K, V]  // from `iter()` or `range()` of a `SortedMap`
    rev(move self) -> SortedRevIter[K, V]  // from the last one on
    is Iter
SortedSet[T]  // values in order, each once
    new() -> SortedSet[T]  // empty
    len(self) -> usize  // the number of elements
    is_empty(self) -> bool  // `len() == 0`
    [T: Ord] contains(self, val: T) -> bool  // it is there
    [T: Ord] insert(inout self, move val: T) -> bool  // [G] `false` if it was there
    [T: Ord] remove(inout self, val: T) -> bool  // `false` if it was not there
    [T: Ord] range(self, low: T, high: T) -> SortedSetIter[T]  // gives those from `low` on that are below `high`
    [T: Ord] range_from(self, low: T) -> SortedSetIter[T]  // the same from `low` to the last one
    first(self) -> Option[lent T]  // the smallest one
    last(self) -> Option[lent T]  // the largest one
    pop_first(inout self) -> Option[T]  // takes the smallest one out
    pop_last(inout self) -> Option[T]  // takes the largest one out
    clear(inout self)  // empties it, and frees the memory
    iter(self) -> SortedSetIter[T]  // gives `lent T` in order
    into_iter(move self) -> SortedSetIntoIter[T]  // gives `T` in order
    is Clone, Show, Debug, Encode, Decode
SortedSetIter[T]  // from `iter()` or `range()` of a `SortedSet`
    rev(move self) -> SortedSetRevIter[T]  // from the last one on
    is Iter
PriorityQueue[T]  // gives the smallest value first (a heap)
    new() -> PriorityQueue[T]  // empty
    with_capacity(cap: usize) -> PriorityQueue[T]  // [A] room for that many
    [T: Ord] from_list(move all: List[T]) -> PriorityQueue[T]  // the elements of a list, in O(n) and without new memory
    len(self) -> usize  // the number of values
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // the values there is room for
    reserve(inout self, additional: usize)  // [G] makes room for that many more
    [T: Ord] push(inout self, move val: T)  // [G] adds a value
    [T: Ord] pop_first(inout self) -> Option[T]  // takes the smallest one out
    first(self) -> Option[lent T]  // the smallest one
    iter(self) -> SliceIter[T]  // gives `lent T`, in no useful order
    clear(inout self)  // empties it, keeps the memory
    is Clone, Show, Debug, Encode, Decode
Deque[T]  // a list with two ends
    new() -> Deque[T]  // empty
    with_capacity(cap: usize) -> Deque[T]  // [A] room for that many
    len(self) -> usize  // the number of elements
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // the elements there is room for
    push_back(inout self, move val: T)  // [G] adds at the end
    push_front(inout self, move val: T)  // [G] adds at the start
    pop_front(inout self) -> Option[T]  // takes the first one
    pop_back(inout self) -> Option[T]  // takes the last one
    front(self) -> Option[lent T]  // the first one
    back(self) -> Option[lent T]  // the last one
    get(self, i: usize) -> Option[lent T]  // `None` out of range
    value(self, i: usize) -> let T requires i < self.len()  // the element in place, to read
    value_mut(inout self, i: usize) -> inout T requires i < self.len()  // the element in place: `q.value_mut(i) += 1`
    clear(inout self)  // empties it, keeps the memory
    reserve(inout self, additional: usize)  // [G] makes room for that many more
    iter(self) -> DequeIter[T]  // gives `lent T`
    is Clone, Show, Debug, Index, Encode, Decode
Table[I, T]  // a list whose index is an id, `t[checked id]`. `I` is a type with `@derive(Id)`
    new() -> Table[I, T]  // empty
    with_capacity(cap: usize) -> Table[I, T]  // [A] room for that many
    from_list(move all: List[T]) -> Table[I, T]  // the elements of a list, without new memory
    push(inout self, move val: T) -> I  // [G] adds an element and returns its id
    len(self) -> usize  // the number of elements
    is_empty(self) -> bool  // `len() == 0`
    get(self, id: I) -> Option[lent T]  // `None` out of range
    ids(self) -> TableIds[I]  // the ids of all elements
    iter(self) -> SliceIter[T]  // gives `lent T`
    as_slice(self) -> Slice[T]  // all elements, with plain numbers
    as_slice_mut(inout self) -> SliceMut[T]  // the same, to change them
    truncate(inout self, len: usize)  // drops the elements behind the first `len`
    clear(inout self)  // empties it, keeps the memory
    is Clone, Debug, Encode, Decode
```

```pado
use std.collections.PriorityQueue
use std.collections.SortedMap

@test
fn test_in_order() {
    var prices = SortedMap[i64, String].new()
    prices.insert(30, "tea".to_string())
    prices.insert(10, "water".to_string())
    prices.insert(20, "milk".to_string())
    let keys: List[i64] = prices.keys().collect()
    assert(keys[..] == [10, 20, 30][..])
    for (price, name) in prices.range(15, 30) { assert(price == 20 && name.as_str() == "milk") }

    // The next step of a search: (distance, node).
    var next = PriorityQueue[(i64, usize)].new()
    next.push((7, 1usize))
    next.push((3, 2usize))
    assert(next.pop_first().unwrap() == (3, 2usize) && next.len() == 1)
}
```
