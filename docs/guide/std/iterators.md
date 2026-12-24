# Iterators

These are methods of what `iter()`, `into_iter()`, `keys()`, `chars()`, `split()` and the like return, and of your own types that are `Iter`.

```text
built in: any Iter
    map(f: fn(Item) -> B)  // gives `f(x)`
    filter(f: fn(Item) -> bool)  // gives those for which `f` is true
    enumerate()  // gives `(index, x)`
    zip(other: Iter)  // gives `(x, y)`, until one ends
    take(n: usize)  // the first `n`
    skip(n: usize)  // all but the first `n`
    chain(other: Iter)  // then those of `other`
    fold(init: B, f: fn(B, Item) -> B) -> B  // one value from all
    sum() -> Item  // of numbers
    count() -> usize  // how many
    any(f: fn(Item) -> bool) -> bool  // true for one
    all(f: fn(Item) -> bool) -> bool  // true for all
    find(f: fn(Item) -> bool) -> Option[Item]  // the first for which `f` is true
    collect() -> C  // [A] into the type asked for: `let ys: List[i64] = ...`; also `Set`, `Map`, `String`
SliceIter[T]  // from `iter()` of a list or slice
    rev(move self) -> SliceRevIter[T]  // from the end
    is Iter
ListIntoIter[T]  // from `into_iter()` of a list
    rev(move self) -> ListIntoIter[T]  // from the end
    is Iter
SoaIter[T]  // from `iter()` of a `@soa` list
    rev(move self) -> SoaRevIter[T]  // from the end; of a `@soa` list
    is Iter
```

```ks
@test
fn test_iterators() {
    let a = List[i64].filled(3, 2)
    let b: List[i64] = a.iter().map(fn(x) => x + 1).chain(a.iter()).skip(1usize).take(3usize).collect()
    assert(b.iter().filter(fn(x) => x == 3).count() == 2 && b.iter().sum() == 8)
    assert(b.iter().zip(a.iter()).fold(0, fn(s, p) => s + p.0 * p.1) == 16)
    assert(b.iter().any(fn(x) => x == 2) && !b.iter().all(fn(x) => x == 2))
    assert(b.iter().find(fn(x) => x < 3).unwrap() == 2)
    for (i, x) in b.iter().enumerate() {
        assert(x == (if i < 2 { 3 } else { 2 }))
    }
}
```
