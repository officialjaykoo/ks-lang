# How to read signatures

What `[A]`, `[G]`, `lent`, `requires` and `is` mean in `pado doc`.

Nothing in std needs a `use`.

- A method without `self` is called on the type: `List[i64].new()`, `i64.try_parse(s)`.
- **`[A]`** allocates. **`[G]`** allocates only when it runs out of room. Anything else does not allocate.
- `inout self` needs a `var`. `move self` uses the value up. An `inout` argument is written `&x`, a `move` argument `move x`, or `x` if it is `Copy`.
- `lent T` is the element where it is: a copy if `T` is `Copy`, else a view. Write `.clone()` to keep it.
- `requires` has to be proven at the call, or checked with `checked`: `xs.remove(checked i)`. See [proofs](proofs.md).
- `[T: Ord]` in front of a method: only for such a `T`. `is` lists the traits of a type. `is Clone` means `x.clone()`, which is `[A]` for a type that owns memory; for `Rc` and `Arc` it only counts one more owner.
- `Self` is the type itself; `V` is the number type of an atomic.

```pado
@test
fn test_calls() {
    var xs = List[i64].with_capacity(4)
    xs.push(5)
    xs.insert(0, 3)
    let i = xs.binary_search(5).unwrap()
    assert(xs.remove(checked i) == 5)
    assert(xs.get(0).unwrap() == 3)
}
```

<!-- also: signature, legend -->
