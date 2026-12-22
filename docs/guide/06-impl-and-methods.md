# 6. Impl and Methods

Attach associated constructors and methods to a `type` or `enum` with `impl`.

Method receivers mirror parameter conventions:
- `self` — read-only
- `inout self` — mutates in place; called as `p.translate(1, 2)` with **no `&`** (the receiver must still be a `var` or `inout` parameter)
- `move self` — consumes the receiver

Type parameters of a method, of a trait method and of an associated function are inferred from the arguments and the expected type, as for functions; `x.m[i64](v)` writes them out.

```ks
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
