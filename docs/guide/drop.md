# Cleaning up

`Drop`, `defer` and `errdefer`.

- Values that own memory free it at the end of their block, the last one made first. For your own cleanup, implement `Drop`; never call `.drop()`.
- A value that was moved is not dropped, also if it was moved only on some paths.
- `defer { ... }` runs whenever its block is left: at the end, by `return`, `?`, `break` or `continue`. The last one runs first.
- `errdefer { ... }` runs only if the function returns an `Err`.

```pado
type Guard {
    id: i64,
}

impl Drop for Guard {
    fn drop(inout self) {
        let _ = self.id
    }
}

fn step(inout log: List[i64], fail: bool) -> Result[i64, i64] {
    let g = Guard(id: 1)
    defer { log.push(1) }
    errdefer { log.push(10) }
    if fail {
        return Err(1)
    }
    Ok(g.id)
}

@test
fn test_drop_and_defer() {
    var log = List[i64].new()
    assert(step(&log, false).unwrap() == 1)
    assert(log.len() == 1)
    assert(step(&log, true).is_err())
    assert(log.len() == 3)
}
```

<!-- also: defer, errdefer, destructor, raii -->
