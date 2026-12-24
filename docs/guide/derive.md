# `@derive`

Equality, order, hash, copy and formatting for your types.

`@derive` can write `Eq`, `Ord`, `Hash`, `Show`, `Debug` and `Copyable`. Type parameters get the bounds they need.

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

<!-- also: @derive, eq, copyable -->
