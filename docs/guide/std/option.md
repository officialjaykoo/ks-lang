# `Option` and `Result`

See [errors](../errors.md).

```text
enum Option[T]: Some(T), None  // a value or nothing
Option[T]
    is_some(self) -> bool  // `match` gives the value
    is_none(self) -> bool  // the opposite
    unwrap(move self) -> T  // stops the program at `None`
    unwrap_or(move self, move default: T) -> T  // `default` is always evaluated
    take(inout self) -> Option[T]  // leaves `None`
    replace(inout self, move val: T) -> Option[T]  // puts a value in, returns the old one
    is Show, Debug
enum Result[T, E]: Ok(T), Err(E)  // a value or an error
Result[T, E]
    is_ok(self) -> bool  // `match` gives the value, `?` returns the error
    is_err(self) -> bool  // the opposite
    unwrap(move self) -> T  // stops the program at `Err`
    unwrap_or(move self, move default: T) -> T  // `default` is always evaluated
    ok(move self) -> Option[T]  // drops the error
    err(move self) -> Option[E]  // drops the value
    is Show, Debug
```
