# Methods

`impl`: functions of a type, and what `self` can be.

- `self` reads.
- `inout self` changes the value in place. The call has no `&`: `p.translate(1, 2)`, but `p` must be a `var` or `inout`.
- `move self` uses the value up.
- Without `self` it is called on the type: `Point.new(2, 3)`.
- Arguments have no names: only fields do, as in `Point(x: 2, y: 3)`.

Type parameters of a method are inferred; `x.m[i64](v)` writes them out.

```pado
type Point {
    x: i64,
    y: i64,
}

impl Point {
    fn new(x: i64, y: i64) -> Point {
        Point(x: x, y: y)
    }

    fn sum(self) -> i64 {
        self.x + self.y
    }

    fn translate(inout self, dx: i64, dy: i64) {
        self.x += dx
        self.y += dy
    }

    fn into_sum(move self) -> i64 {
        self.x + self.y
    }
}

@test
fn test_methods() {
    var p = Point.new(2, 3)
    p.translate(4, 5)
    assert(p.sum() == 14)

    let total = p.into_sum()
    assert(total == 14)
}
```

<!-- also: impl, self, constructor -->
