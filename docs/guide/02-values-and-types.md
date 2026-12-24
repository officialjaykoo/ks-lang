# 2. Values and Types

`let` creates an immutable binding; `var` creates a mutable binding.

## Primitives

KS-Lang provides fixed-width integers, pointer-sized integers, IEEE floats, `bool`, `char` (4-byte Unicode scalar), and unit `()`:

- Signed integers: `i8`, `i16`, `i32`, `i64`, `i128`, `isize`
- Unsigned integers: `u8`, `u16`, `u32`, `u64`, `u128`, `usize`
- Floats: `f32`, `f64`
- Other: `bool`, `char`, `()`

Integer literals take their type from context (defaulting to `i64`), and float literals accept optional `f32`/`f64` suffixes (`1.5f32`, `2.5_f64`) while inferring from context (defaulting to `f64`) when omitted.

```ks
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

## Explicit numeric conversions

There are no implicit numeric conversions. The method name states the conversion's cost and failure mode:

- `.to_T()` — lossless conversion (int-to-float allowed)
- `.try_to_T()` — checked conversion returning `Option[T]` (`None` if out of range or invalid Unicode scalar)
- `.wrapping_to_T()` — bit truncation / wrapping
- `.truncated_to_T()` — saturating float-to-int conversion

```ks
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

## Tuples

Tuples group heterogeneous values: `(A, B)`. Access elements with `.0`, `.1`, or destructure with `let (a, b) = ...`.

```ks
@test
fn test_tuples() {
    var pair: (i64, bool) = (10, false)
    pair.0 = 42
    pair.1 = true
    let (n, flag) = pair
    assert(n == 42)
    assert(flag)
}
```

## Fixed-size arrays

Fixed-size arrays are written `Array[T, N]` (using brackets rather than `[T; N]`). Fill an array with `Array.filled(x)`. The length is `a.len()`, and `a[..]` is a `Slice` with more methods.

An index has to be proven to be in range when the program is compiled; if it cannot, that is an error ([E0046](../errors/E0046.md)), not a check at run time. `a[checked i]` asks for the check. The same holds for lists and slices: [chapter 22](22-proofs-and-checked.md).

```ks
@test
fn test_arrays() {
    let xs: Array[i64, 3] = [10, 20, 30]
    var ys: Array[i64, 4] = Array.filled(1)
    ys[2] = 99
    assert(xs[0] + xs[2] == 40)
    assert(ys[0] + ys[2] == 100)
}
```
