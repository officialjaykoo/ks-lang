# Testing

`@test`, `assert` and `pado test`.

`pado test file.pa` runs every `@test` function of that file. Such a function has no parameters and returns nothing. `assert(false)` stops the program. Overflow of `+ - *` stops a test, while it wraps in a normal build without `--check-overflow`.

```pado
fn factorial(n: i64) -> i64 {
    var acc = 1
    var i = 2
    while i <= n {
        acc *= i
        i += 1
    }
    acc
}

@test
fn test_factorial_base() {
    assert(factorial(0) == 1)
    assert(factorial(1) == 1)
}

@test
fn test_factorial_five() {
    assert(factorial(5) == 120)
}
```

<!-- also: test, @test -->
