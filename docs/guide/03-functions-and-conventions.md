# 3. Functions and Parameter Conventions

KS-Lang uses **mutable value semantics** (Hylo-style) instead of Rust's references and lifetimes:

- **No lifetimes, no `&T` / `&mut T` types.** References are second-class: the compiler tracks what each view borrows from. `Str` and `Slice[T]` can be returned if they borrow from a `let` or `inout` parameter.
- **Three parameter conventions:**
  - `x: T` (default `let`) — read-only
  - `inout x: T` — exclusive in-place mutation; call sites must write `&x`
  - `move x: T` — takes ownership; call sites must write `move x` when passing a local variable
- **Exclusivity:** an `inout` argument may not alias any other argument in the same call. This lets the compiler emit `noalias` without a lifetime system.
- **Explicit copies:** there is no `Clone`. Use `.copy()` when you want to keep a value after moving it. A moved `var` can be re-initialized by direct assignment.

```ks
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
    let copied = consume(c.copy())
    assert(copied == 15)
    assert(c.n == 15)

    // Moving consumes `c`; direct assignment re-initializes a `var`
    let taken = consume(move c)
    assert(taken == 15)
    c = Counter(n: 100)
    assert(c.n == 100)
}
```

### Difference from Rust

| Concept | Rust | KS-Lang |
|---|---|---|
| Mutating parameter | `fn f(x: &mut T)` | `fn f(inout x: T)` |
| Call site for mutation | `f(&mut x)` | `f(&x)` |
| Call site for move | `f(x)` (implicit) | `f(move x)` (explicit for `move`) |
| Deep copy | `x.clone()` | `x.copy()` |
| Lifetimes `'a` | Required for stored/returned refs | None (the compiler tracks views) |
