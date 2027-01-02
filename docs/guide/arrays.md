# Arrays

`Array[T, N]`: a fixed number of elements, not on the heap.

Fill one with `Array.filled(x)`. `a[..]` is a view with more methods: [`Slice`](std/lists.md). `N` is a literal or a constant: [comptime](comptime.md). A `for` needs the view too: `for x in a[..]`. An array passed as `a: Array[T, N]` is not copied. An index needs a proof or `checked`: [proofs](proofs.md).

```pado
@test
fn test_arrays() {
    let xs: Array[i64, 3] = [10, 20, 30]
    var ys: Array[i64, 4] = Array.filled(1)
    ys[2] = 99
    assert(xs[0] + xs[2] == 40)
    assert(ys[0] + ys[2] == 100)
}
```

<!-- also: matrix, array -->
