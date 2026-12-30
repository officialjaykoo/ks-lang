# Counting allocations

`alloc_count()`: test that code does not allocate.

It counts in `ksc test`, and in other programs with `--count-allocs`. In the signatures of `ksc doc`, `[A]` marks what allocates.

The ways to need less memory: `with_capacity(n)` if the length is known (3x to 5x faster from 16 numbers on), and one list or text for all rounds of a loop, with `clear()`. `ksc check` finds both: [hints](hints.md).

```ks
@test
fn test_no_allocation() {
    var xs = List[i64].with_capacity(100)
    let before = alloc_count()
    for i in 0..100 {
        xs.push(i)
    }
    assert(alloc_count() == before)
}
```

<!-- also: allocation, alloc, malloc, memory -->
