# `Map`, `Set` and `Deque`

The keys of a `Map` and the elements of a `Set` are `Hash + Eq`. The order in them is not fixed. With `String` keys, `get`, `contains_key`, `remove` and `contains` also take a `Str`.

The hash of a key has a seed that changes with every run, so nobody can prepare keys that all fall into the same slots. With integer keys that your own program makes, `Map[TrustedKey[u64], V]` and `Set[TrustedKey[u64]]` leave the seed out; a lookup then takes about 2 to 7 % less time. Do not use it for keys from outside (a request, a file, a user): someone who picks the keys can make each operation as slow as a search through the whole map.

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
    is Clone, Show, Debug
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
    is Clone, Show, Debug
TrustedKey[K]  // an integer as a key without the seed: faster, but never for keys from outside
    new(move key: K) -> TrustedKey[K]  // `m.get(TrustedKey.new(7u64))`
    get(self) -> K  // the integer
    is Eq, Hash, Show, Debug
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
    is Clone, Show, Debug, Index
```
