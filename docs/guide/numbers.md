# Numbers

Number types, literals, and conversion between them.

`let` makes a name that keeps its value, `var` one that can change.

- Integers: `i8`, `i16`, `i32`, `i64`, `i128`, `isize`, `u8`, `u16`, `u32`, `u64`, `u128`, `usize`. A literal takes its type from the context, as in `x + 12` and `12 + f(x)`, else it is `i64`.
- Floats: `f32`, `f64`. A literal is `f64` unless the context or a suffix (`1.5f32`) says otherwise.
- `bool`, `char` (one Unicode character, 4 bytes), and `()`, the type with one value.

Nothing converts by itself. The name of the method says what can happen:

- `.to_T()` loses nothing, or goes from an integer to a float.
- `.try_to_T()` returns an `Option[T]`: `None` if it does not fit.
- `.wrapping_to_T()` keeps the low bits.
- `.truncated_to_T()` goes from a float toward zero and stops at the limits.

`+`, `-` and `*` of integers wrap; in `pado test` that stops the test, and `wrapping_add` says that it is meant. The smallest number divided by -1 is itself, with remainder 0.

`abs`, `min`, `max` and `pow` are methods: `a.min(b)`. `a.try_add(b)`, `try_sub` and `try_mul` give `None` where the result does not fit. Floats also have `floor`, `ceil`, `round`, `sin`, `cos`, `exp` and `log`, and there is `sqrt(x)`: [`f64`](std/numbers.md).

There is no `i64.MAX`, and no `b'a'` (write `97u8`).

```pado
@test
fn test_primitives() {
    let a: i32 = -42
    let b: u8 = 200
    let c: f32 = 1.5
    let d: f64 = c.to_f64() + 2.5
    let ch: char = 'K'
    let ok: bool = true

    assert(a == -42i32)
    assert(b == 200u8)
    assert(d == 4.0)
    assert(ch == 'K')
    assert(ok)
}
```

```pado
@test
fn test_conversions() {
    assert(10u8.to_i64() == 10)
    assert(200.try_to_u8().unwrap() == 200u8)
    assert(300.try_to_u8().is_none())
    assert((-1).try_to_u8().is_none())
    assert(300.wrapping_to_u8() == 44u8)
    assert(999.0.truncated_to_u8() == 255u8)
    assert((-5.0).truncated_to_u8() == 0u8)
    assert(65u32.try_to_char().unwrap() == 'A')
}
```

<!-- also: checked_add, checked_sub, checked_mul, powi, powf, ln, sqrt, sin, cos, exp, log, floor, ceil, round, bool, char, cast, as, let, var, overflow, wrapping, conversion, convert, min, max, abs, pow, MIN, MAX, byte-literal, integer, float, popcount, popcnt -->
