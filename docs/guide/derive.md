# `@derive`

Equality, order, hash, copy and formatting for your types.

`@derive` can write `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `Clone` and `Copy`, and for a `type` with one unsigned number `Id`, which makes it the index of a `Table`: [ids](ids.md). `Encode` and `Decode` take a value to a format such as JSON and back: [data](data.md). Type parameters get the bounds they need.

Without `Copy`, `let b = a` moves `a`, also for a type of plain numbers. `@derive(Copy)` lets it copy; all fields have to be `Copy` (E0063). It includes `Clone`, which gives `a.clone()` to a type that owns something. The text of `Debug` can change in a later version: do not parse it.

```pado
@derive(Eq, Ord, Hash, Show, Debug, Clone)
type Point {
    x: i64,
    y: i64,
}

@derive(Eq, Ord, Hash, Show, Debug, Clone)
enum Shape {
    Dot,
    Circle(i64),
    Labeled(String),
}

@test
fn test_derive() {
    let a = Point(x: 1, y: 2)
    let b = a.clone()
    assert(a == b)
    assert(a.hash() == b.hash())
    assert(a < Point(x: 1, y: 5))
    assert(f"{a}".to_string().as_str() == "Point(x: 1, y: 2)")
    assert(f"{a:?}".to_string().as_str() == "Point { x: 1, y: 2 }")

    let s1 = Shape.Labeled(String.from_str("ring"))
    let s2 = s1.clone()
    assert(s1 == s2)
    assert(Shape.Dot < Shape.Circle(3))
    assert(f"{s1}".to_string().as_str() == "Labeled(ring)")
    assert(f"{s1:?}".to_string().as_str() == "Shape.Labeled(\"ring\")")
}
```

```pado
@derive(Copy, Eq)
type Cell { row: i64, col: i64 }

@test
fn test_copy() {
    let a = Cell(row: 1, col: 2)
    let b = a
    assert(a == b)
}
```

<!-- also: @derive, eq, clone, copy, move -->
