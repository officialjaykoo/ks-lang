# Closures

`fn(x) => ...`, what they capture, and how to store one.

- `fn(x) => x * 2`, or `fn(x) { ... }`.
- Variables from outside can be read. `fn[&n](...)` can change `n`, and `fn[move n](...)` takes it, or copies it if it is `Copy`.
- A parameter of type `fn(A) -> R` costs nothing: the function is compiled for each closure.
- A closure passed to another function cannot store a view of its parameters in a variable from outside. Store a copy (`s.to_string()`), or use a `for` loop.
- To store or return a closure, put it in a `Box[fn(A) -> R]` and `move` what it captures.

```pado
fn apply(f: fn(i64) -> i64, x: i64) -> i64 {
    f(x)
}

fn make_offset(delta: i64) -> Box[fn(i64) -> i64] {
    let d = Box.new(delta)
    Box.new(fn[move d](x: i64) -> i64 => x + d.value())
}

@test
fn test_closures() {
    let scale = 3
    assert(apply(fn(x) => x * scale, 7) == 21)

    var total = 0
    let add_to_total = fn[&total](x: i64) {
        total += x
    }
    add_to_total(4)
    add_to_total(6)
    assert(total == 10)

    let plus5 = make_offset(5)
    assert(plus5(12) == 17)
}
```

<!-- also: closure, lambda, capture, callback -->
