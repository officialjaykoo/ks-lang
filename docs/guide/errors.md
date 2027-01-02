# Errors

`Option`, `Result` and `?`.

There is no `null` and there are no exceptions. `x?` gives the value, or returns the `None` or `Err(e)` from the function, which must return an `Option`, or a `Result` with the same error type. Methods: [`Option`](std/option.md), [`Result`](std/option.md).

```pado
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

<!-- also: exception, null, try, optional, result, unwrap -->
