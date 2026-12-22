# 15. Formatting, `@derive`, and Program Arguments

KS-Lang separates user-facing text (`Show`) from developer-facing inspection (`Debug`), lowers `f"..."` format strings at compile time into direct buffer writes, generates boilerplate trait implementations with `@derive(...)`, and exposes CLI arguments via `env.args()` and `io.args()`.

## `Show` and `Debug`

Both traits write directly into an `inout String` buffer so formatting never allocates temporary intermediate strings:

- `Show` (`fn show(self, inout buf: String)`): human-readable output (`"hi"` formats as `hi`).
- `Debug` (`fn debug(self, inout buf: String)`): unambiguous developer output (`"hi\n"` formats as `"hi\n"` with quotes and escapes).

Built-in implementations cover all primitives, `Str`, `String`, `Option[T]`, `Result[T, E]`, tuples, `Box[T]`, `List[T]`, `Bytes`, `Map[K, V]`, and `Set[T]`.

## Format Strings (`f"..."`)

Format strings are parsed and lowered at compile time—there is no runtime format-string parser. Call `.to_string()` to allocate a single `String`, or pass the f-string directly to `buf.write_format(f"...")` to append into an existing buffer with zero extra allocations.

`io.println(f"x = {x}")` (also `print`, `eprint` and `eprintln`) prints without allocating. Its placeholders are numbers, `bool`, `char`, `Str`, `String` and tuples of these. For other types write the allocation out: `io.println(f"{point}".to_string().as_str())`.

Supported format specifiers after `:`:

- `:?` — `Debug` formatting
- `:x` / `:X` / `:b` — lowercase hex, uppercase hex, binary (integers)
- `:.N` — fixed decimal precision (floats)
- `:[fill][<|>|^][0][width]` — alignment (`<` left, `>` right, `^` center), fill character, zero-padding, minimum width
- `{{` and `}}` — literal braces

```ks
@test
fn test_formatting() {
    let name = String.from_str("KS")
    let n = 255
    let pi = 3.14159

    let msg = f"{name}: dec={n}, hex={n:04X}, bin={10:b}, pi={pi:.2}".to_string()
    assert(msg.as_str() == "KS: dec=255, hex=00FF, bin=1010, pi=3.14")

    // Reuse an existing buffer with zero intermediate allocations
    var buf = String.with_capacity(64usize)
    buf.write_format(f"[{name:*^6}] ")
    let tup = (1, "ok")
    buf.write_format(f"tup={tup:?}")
    assert(buf.as_str() == "[**KS**] tup=(1, \"ok\")")
}
```

## `@derive(...)`

Attach `@derive(...)` to `type` structs or `enum` definitions to generate standard trait implementations automatically. Supported traits: `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `Copyable`. Generic type parameters automatically receive the required bounds.

```ks
@derive(Eq, Ord, Hash, Show, Debug, Copyable)
type Point {
    x: i64,
    y: i64,
}

@derive(Eq, Ord, Hash, Show, Debug, Copyable)
enum Shape {
    Dot,
    Circle(i64),
    Labeled(String),
}

@test
fn test_derive() {
    let a = Point(x: 1, y: 2)
    let b = a.copy()
    assert(a == b)
    assert(a.hash() == b.hash())
    assert(a < Point(x: 1, y: 5))
    assert(f"{a}".to_string().as_str() == "Point(x: 1, y: 2)")
    assert(f"{a:?}".to_string().as_str() == "Point { x: 1, y: 2 }")

    let s1 = Shape.Labeled(String.from_str("ring"))
    let s2 = s1.copy()
    assert(s1 == s2)
    assert(Shape.Dot < Shape.Circle(3))
    assert(f"{s1}".to_string().as_str() == "Labeled(ring)")
    assert(f"{s1:?}".to_string().as_str() == "Shape.Labeled(\"ring\")")
}
```

## Program Arguments (`env.args()` and `io.args()`)

Program arguments are returned as `List[String]` (with `args[0]` being the executable path). Both `env.args()` and `io.args()` (on `BlockingIo` / `trait Io`) are available:

```ks
@test
fn test_args_api() {
    let a = env.args()
    assert(a.len() >= 1usize)
}
```
