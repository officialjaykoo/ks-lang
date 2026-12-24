# Tuples

Several values of different types in one.

Read an element with `.0`, `.1`, or take the tuple apart with `let (a, b) = ...`.

```ks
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
