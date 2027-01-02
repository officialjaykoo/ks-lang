# Parallel sums

`par for ... reduce(+: 0)`: one value from all steps.

It is **6x** faster than a `Mutex` around the sum (6 threads, short steps).

The operator is `+`, `*`, `min`, `max` or a `fn(T, T) -> T`, and `T` is `Copy`: also a tuple, as for the best value with its index. The start value counts once.

The steps are grouped differently in each run, so the operator must be associative. Sums of floats are not quite: their last digits can differ between runs.

```pado
fn main() {
    var xs = List[i64].with_capacity(1000usize)
    for i in 1..1001 {
        xs.push(i)
    }

    let total = par for x in xs.as_slice() reduce(+: 0) {
        x
    }
    let hi = par for x in xs reduce(max: 0) {
        x
    }
    let fact = par for i in 1..11 reduce(fn(a: i64, b: i64) -> i64 { a * b }: 1) {
        i
    }

    assert(total == 500500)
    assert(hi == 1000)
    assert(fact == 3628800)
}
```

<!-- also: reduce, reduction -->
