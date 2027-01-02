# `comptime` parameters

Functions and types with a constant as a parameter.

The function is compiled once for each value, so an `if` on such a parameter costs nothing.

- `[comptime N: usize]` is inferred from the arguments, as from an `Array[T, N]`.
- `comptime flag: bool` is a normal argument whose value the compiler must know.
- `compile_error("...")` is an error only if its branch is taken.

```pado
type Ring[T, comptime N: usize] {
    data: Array[T, N],
}

impl[T, comptime N: usize] Ring[T, N] {
    pub fn capacity(self) -> usize {
        N
    }
}

fn dot[comptime N: usize](a: Array[i64, N], b: Array[i64, N]) -> i64 {
    var s = 0
    for i in 0..N {
        s += a[i] * b[i]
    }
    s
}

fn apply_mode(comptime mul: bool, comptime k: i64, x: i64) -> i64 {
    if k == 0 {
        compile_error("k must not be zero")
    }
    if mul {
        x * k
    } else {
        x + k
    }
}

@test
fn test_comptime_specialization() {
    let r = Ring[i64, 4](data: [1, 2, 3, 4])
    assert(r.capacity() == 4usize)

    let a: Array[i64, 3] = [2, 3, 4]
    let b: Array[i64, 3] = [10, 20, 30]
    assert(dot(a, b) == 200)

    assert(apply_mode(true, 4, 7) == 28)
    assert(apply_mode(false, 4, 7) == 11)
}
```

<!-- also: specialization -->
