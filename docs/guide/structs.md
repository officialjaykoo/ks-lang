# Structs

`type`: named fields.

A value is made like a call, with the names of the fields.

```pado
type Point {
    x: f64,
    y: f64,
}

@test
fn test_struct() {
    var p = Point(x: 3.0, y: 4.0)
    p.x += 1.0
    assert(p.x == 4.0)
    assert(p.y == 4.0)
}
```

<!-- also: type, struct, class, record -->
