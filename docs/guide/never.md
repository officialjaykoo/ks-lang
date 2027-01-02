# Functions that never return

The return type `Never`.

The compiler checks that the end of such a function cannot be reached. A call to it, like `assert(false)`, fits where any type is expected.

```pado
fn fail(io: Io, code: i64) -> Never {
    io.println(f"error {code}".to_string().as_str())
    assert(false)
}

fn first(io: Io, v: Option[i64]) -> i64 {
    match v {
        Some(x) => x,
        None => fail(io, 1),
    }
}

@test
fn test_never() {
    assert(first(BlockingIo.new(), Some(3)) == 3)
}
```

<!-- also: panic, abort, exit -->
