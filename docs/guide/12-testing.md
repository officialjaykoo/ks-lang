# 12. Testing

KS-Lang has built-in test support via `@test`, `assert(cond: bool)`, and `ksc test`.

- `@test` functions take no parameters, have no generic parameters, and return `()`.
- `assert(cond)` aborts immediately (`panic=abort`) if `cond` is `false`.
- `ksc test <file.ks>` builds a test runner executable and runs every `@test` function in the root module.

```ks
fn factorial(n: i64) -> i64 {
    let mut acc = 1;
    let mut i = 2;
    while i <= n {
        acc *= i;
        i += 1;
    }
    acc
}

@test
fn test_factorial_base() {
    assert(factorial(0) == 1);
    assert(factorial(1) == 1)
}

@test
fn test_factorial_five() {
    assert(factorial(5) == 120)
}
```
