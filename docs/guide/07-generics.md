# 7. Generics

Generics use square brackets (`[T]`) rather than angle brackets (`<T>`), so type arguments never collide with `<` comparisons. All generics are monomorphized at compile time with zero runtime cost.

The body of a generic function may use only what its bounds promise: `a < b` needs `[T: Ord]`, `x.copy()` needs `[T: Copyable]`. This is checked when the function is defined, whatever types it is used with.

## Generic functions, structs, enums, and `impl` blocks

Type arguments are inferred when possible and can always be written explicitly (`id[i64](42)`, `Boxed[i64].new(10)`, `Either[i64, bool].Right(true)`).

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
