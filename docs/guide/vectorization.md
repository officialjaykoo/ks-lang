# Fast loops

Which loops use vector instructions: `for`, `vector for` or `Simd`.

Three ways, from the simplest on:

1. **A plain `for` with proven indices.** The compiler vectorizes it when it can, but does not promise it. Sums of floats stay scalar, because their order counts; `@fast_math` on the function allows another order.
2. **`vector for`** is vectorized or does not compile. For loops that write one element per step: [vector-for](vector-for.md).
3. **`Simd[T, N]`** for the rest: reductions, stepping by `N`, shuffles, early exits. See [simd](simd.md).

Ready ways for common loops: [fast-sums](fast-sums.md), [first-match](first-match.md), [byte-classes](byte-classes.md), [inverse-roots](inverse-roots.md), [matrices](matrices.md). Many structs: [soa](soa.md).

`pado build --why-slow` lists what is left of checks and loops that were not vectorized.

```pado
@fast_math
fn sum(xs: Slice[f64]) -> f64 {
    var sum = 0.0
    for x in xs {
        sum += x
    }
    sum
}

@test
fn test_sum() {
    let xs: Array[f64, 3] = [1.0, 2.0, 3.5]
    assert(sum(xs[..]) == 6.5)
}
```

<!-- also: vectorize, autovectorization, fast-math, speed, performance -->
