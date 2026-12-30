# Maps and sets

`Map` and `Set`: look up by key; count things.

Keys are `Hash + Eq`: numbers, strings, tuples and arrays of these, and types with `@derive(Eq, Hash)`. Floats are not. There is no `map[key]`. The fastest key for each case: [counting](counting.md). Methods: [`Map`](std/maps.md), [`Set`](std/maps.md). With an order: [`SortedMap`](std/maps.md), [`SortedSet`](std/maps.md); the smallest first: [`PriorityQueue`](std/maps.md).

```ks
@test
fn test_maps_and_sets() {
    var counts = Map[String, i64].new()
    let _ = counts.insert("a".to_string(), 1)
    for word in "a b a".split(" ") {
        counts.update(word.to_string(), 0, fn(n) => n + 1)
    }
    assert(counts.get("a").unwrap() == 3)

    var a = Set[i64].new()
    assert(a.insert(1) && a.insert(2))
    assert(!a.insert(2))
    var b = Set[i64].new()
    let _ = b.insert(2)
    let both: Set[i64] = a.intersection(b).collect()
    assert(both.len() == 1usize && both.contains(2))
}
```

<!-- also: hashmap, dict, hash, HashMap, HashSet, BTreeMap, BTreeSet, BinaryHeap, sorted-map, priority-queue -->
