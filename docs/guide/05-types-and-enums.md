# 5. Types and Enums

## Structs (`type`)

Structs are declared with `type` and constructed with call syntax and named fields (`Point(x: 1, y: 2)`). This avoids the `if x == S { ... }` brace ambiguity and keeps the grammar LL(1).

```ks
type Point {
    x: f64,
    y: f64,
}

@test
fn test_struct() {
    let mut p = Point(x: 3.0, y: 4.0);
    p.x += 1.0;
    assert(p.x == 4.0);
    assert(p.y == 4.0)
}
```

## Enums (`enum`) and qualified variants

Enums are tagged unions whose variants can carry named or positional data.

**Difference from Rust:** User-defined enum variants are **always qualified** with their enum name (`Shape.Circle(r: 5)`, `Shape.Empty`) in both expressions and `match` patterns. Only the four prelude variants (`Some`, `None`, `Ok`, `Err`) may be written unqualified.

```ks
enum Shape {
    Circle(r: i64),
    Rect(w: i64, h: i64),
    Empty,
}

fn area_score(s: Shape) -> i64 {
    match s {
        Shape.Circle(r) => 3 * r * r,
        Shape.Rect(w, h) => w * h,
        Shape.Empty => 0,
    }
}

@test
fn test_enum() {
    let c = Shape.Circle(r: 5);
    let r = Shape.Rect(w: 3, h: 4);
    let e = Shape.Empty;
    assert(area_score(c) == 75);
    assert(area_score(r) == 12);
    assert(area_score(e) == 0)
}
```
