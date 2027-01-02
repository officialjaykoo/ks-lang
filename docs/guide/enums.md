# Enums

`enum`: one of several variants, with or without data.

Variants are always written with the name of their enum, also in a `match`. Only `Some`, `None`, `Ok` and `Err` stand alone.

```pado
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
    let c = Shape.Circle(r: 5)
    let r = Shape.Rect(w: 3, h: 4)
    let e = Shape.Empty
    assert(area_score(c) == 75)
    assert(area_score(r) == 12)
    assert(area_score(e) == 0)
}
```

<!-- also: variant, union -->
