# Parameters

`x: T`, `inout x: T`, `move x: T`, and copies.

There are no reference types and no lifetimes. How a parameter is passed is part of the function:

| Parameter | Call | Meaning |
|---|---|---|
| `x: T` | `f(x)` | read only; the caller keeps it |
| `inout x: T` | `f(&x)` | changed in place; `x` is a `var` |
| `move x: T` | `f(move x)` | given away; a value made in the call needs no `move` |

- An `inout` argument may not also be another argument of the same call.
- A `Copy` value needs no `move` and stays usable: `f(x)`. Of any other, `x.clone()` makes a copy to keep. A `var` that was moved can be assigned again.
- `Str` and `Slice[T]` can be returned if they come from a parameter that is not `move`.

```pado
@derive(Clone)
type Counter { n: i64 }

fn read_count(c: Counter) -> i64 {
    c.n
}

fn add_to(inout c: Counter, delta: i64) {
    c.n += delta
}

fn consume(move c: Counter) -> i64 {
    c.n
}

@test
fn test_conventions() {
    var c = Counter(n: 10)
    add_to(&c, 5)
    assert(read_count(c) == 15)

    // Explicit copy keeps `c` alive
    let copied = consume(c.clone())
    assert(copied == 15)
    assert(c.n == 15)

    // Moving consumes `c`; direct assignment re-initializes a `var`
    let taken = consume(move c)
    assert(taken == 15)
    c = Counter(n: 100)
    assert(c.n == 100)
}
```

<!-- also: function, functions, inout, borrow, reference, lifetime -->
