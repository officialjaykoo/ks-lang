# Generics

`[T]`: functions and types for any type, and bounds.

Each use is compiled for its types, so generics cost nothing at run time. Type arguments are inferred, or written out: `id[i64](42)`.

The body may use only what the bounds promise: `a < b` needs `[T: Ord]`, `x.copy()` needs `[T: Copyable]`. With `[T: Q]`, `x.go()` is always the `go` of `Q`, also if the type has a `go` of its own.

```ks
type Boxed[T] {
    val: T,
}

impl[T: Copy] Boxed[T] {
    fn new(v: T) -> Boxed[T] {
        Boxed(val: v)
    }

    fn get(self) -> T {
        self.val
    }

    fn set(inout self, v: T) {
        self.val = v
    }
}

enum Either[L, R] {
    Left(L),
    Right(R),
}

fn id[T: Copy](x: T) -> T {
    x
}

fn swap[A: Copy, B: Copy](p: (A, B)) -> (B, A) {
    let (a, b) = p
    (b, a)
}

@test
fn test_generics() {
    assert(id(42) == 42)
    assert(id[i64](99) == 99)

    var b = Boxed[i64].new(10)
    b.set(25)
    assert(b.get() == 25)

    let (x, y) = swap((1, true))
    assert(x)
    assert(y == 1)

    let e = Either[i64, bool].Left(7)
    let v = match e {
        Either.Left(n) => n,
        Either.Right(_) => 0,
    }
    assert(v == 7)
}
```

<!-- also: template, bound -->
