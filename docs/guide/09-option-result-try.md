# 9. `Option`, `Result`, and `?`

KS-Lang has no `null` and no exceptions. Absence is `Option[T]` and recoverable errors are `Result[T, E]`. Both are ordinary generic enums in the built-in prelude, and their variants (`Some`, `None`, `Ok`, `Err`) are the only enum variants allowed unqualified.

## Methods and postfix `?`

`o.take()` moves the value out of an `Option` you may change and leaves `None`; `o.replace(x)` puts `x` in and returns what was there.

Use postfix `?` to propagate `None` (inside a function returning `Option`) or `Err(e)` (inside a function returning `Result` with the same error type `E`).

```ks
fn safe_div(a: i64, b: i64) -> Option[i64] {
    if b == 0 {
        None
    } else {
        Some(a / b)
    }
}

fn div_then_add(a: i64, b: i64, c: i64) -> Option[i64] {
    let q = safe_div(a, b)?
    Some(q + c)
}

fn checked_sub(a: i64, b: i64) -> Result[i64, i64] {
    if b > a {
        Err(b - a)
    } else {
        Ok(a - b)
    }
}

fn sub_twice(a: i64, b: i64, c: i64) -> Result[i64, i64] {
    let x = checked_sub(a, b)?
    let y = checked_sub(x, c)?
    Ok(y)
}

@test
fn test_option_result_and_try() {
    assert(div_then_add(20, 4, 3).unwrap() == 8)
    assert(div_then_add(20, 0, 3).is_none())
    assert(div_then_add(20, 0, 3).unwrap_or(99) == 99)

    assert(sub_twice(10, 3, 2).unwrap() == 5)
    let bad = sub_twice(10, 15, 1)
    assert(bad.is_err())
    assert(bad.err().unwrap() == 5)
}
```
