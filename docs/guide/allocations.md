# Counting allocations

`alloc_count()`: test that code does not allocate.

It counts in `ksc test`, and in other programs with `--count-allocs`. In the signatures of `ksc doc`, `[A]` marks what allocates.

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
