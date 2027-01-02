# Tuples

Several values of different types in one.

Read an element with `.0`, `.1`, or take the tuple apart with `let (a, b) = ...`. A tuple of up to 12 parts can be compared, sorted, copied, printed and used as a key of a `Map` if its parts can; the first part that differs decides the order.

```pado
@test
fn test_tuples() {
    var pair: (i64, bool) = (10, false)
    pair.0 = 42
    pair.1 = true
    let (n, flag) = pair
    assert(n == 42)
    assert(flag)
}
```

<!-- also: tuple -->
