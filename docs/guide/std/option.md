# `Option` and `Result`

See [errors](../errors.md).

```text
enum Option[T]: Some(T), None  // a value or nothing
Option[T]
    is_some(self) -> bool  // `match` gives the value
    is_none(self) -> bool  // the opposite
    unwrap(move self) -> T  // stops the program at `None`
    unwrap_or(move self, move default: T) -> T  // `default` is always evaluated
    unwrap_or_else(move self, f: fn() -> T) -> T  // `f` only runs for `None`
    map[B](move self, f: fn(T) -> B) -> Option[B]  // `Some(f(v))`; `None` stays
    ok_or[E](move self, move err: E) -> Result[T, E]  // `Err(err)` for `None`, for a function whose `?` needs a `Result`
    take(inout self) -> Option[T]  // leaves `None`
    replace(inout self, move val: T) -> Option[T]  // puts a value in, returns the old one
    is Show, Debug, Encode, Decode
enum Result[T, E]: Ok(T), Err(E)  // a value or an error
Result[T, E]
    is_ok(self) -> bool  // `match` gives the value, `?` returns the error
    is_err(self) -> bool  // the opposite
    unwrap(move self) -> T  // stops the program at `Err`
    unwrap_or(move self, move default: T) -> T  // `default` is always evaluated
    unwrap_or_else(move self, f: fn(E) -> T) -> T  // `f(e)` for `Err(e)`
    map[B](move self, f: fn(T) -> B) -> Result[B, E]  // `Ok(f(v))`; an error stays
    map_err[B](move self, f: fn(E) -> B) -> Result[T, B]  // `Err(f(e))`: another error, for a function whose `?` needs that
    ok(move self) -> Option[T]  // drops the error
    err(move self) -> Option[E]  // drops the value
    is Show, Debug
```

```pado
enum Wrong { NoNumber, TooLarge(i64) }

fn small(text: Str) -> Result[i64, Wrong] {
    let n = i64.try_parse(text.as_bytes()).ok_or(Wrong.NoNumber)?
    if n > 100 { Err(Wrong.TooLarge(n)) } else { Ok(n) }
}

@test
fn test_option_and_result() {
    assert(small("7").map(fn(n) => n * 2).unwrap() == 14 && small("x").is_err())
    assert(small("500").map_err(fn(e) => 1).err().unwrap() == 1)
    assert(small("500").unwrap_or_else(fn(e) => -1) == -1)
    assert(Some(3).map(fn(n) => n + 1).unwrap_or_else(fn() => 0) == 4)
}
```
