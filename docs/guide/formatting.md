# Formatting

`f"{x:.2}"`: numbers, width, debug output.

- `io.println(f"x = {x}")` prints without allocating. It takes numbers, `bool`, `char`, `Str`, `String` and tuples of these. For other types: `io.println(f"{point}".to_string().as_str())`.
- `f"...".to_string()` allocates a `String`; `buf.write_format(f"...")` adds to one.

After a `:` in the braces:

- `?`: debug output, with quotes, and escapes for quotes and control characters
- `x`, `X`, `b`: hex and binary
- `.N`: digits after the point
- `[fill][<|>|^][0][width]`: left, right or centered, up to a width
- `{{` and `}}` are braces.

`{x}` of a float is the shortest text that reads back as the same number: `0.1 + 0.2` gives `0.30000000000000004`, and `3.0` gives `3`. Write `{x:.2}` for a fixed number of digits.

`{x}` uses the trait `Show`, `{x:?}` uses `Debug`: [derive](derive.md) writes them for your types.

```pado
@test
fn test_formatting() {
    let name = String.from_str("Pado")
    let n = 255
    let pi = 3.14159

    let msg = f"{name}: dec={n}, hex={n:04X}, bin={10:b}, pi={pi:.2}".to_string()
    assert(msg.as_str() == "Pado: dec=255, hex=00FF, bin=1010, pi=3.14")

    // Reuse an existing buffer with zero intermediate allocations
    var buf = String.with_capacity(64usize)
    buf.write_format(f"[{name:*^10}] ")
    let tup = (1, "ok")
    buf.write_format(f"tup={tup:?}")
    assert(buf.as_str() == "[***Pado***] tup=(1, \"ok\")")
}
```

<!-- also: format, fstring, printf, show, debug, Display -->
