# 6. Impl and Methods

Attach associated constructors and methods to a `type` or `enum` with `impl`.

Method receivers mirror parameter conventions:
- `self` — read-only
- `inout self` — mutates in place; called as `p.translate(1, 2)` with **no `&`** (the receiver must still be a `var` or `inout` parameter)
- `sink self` — consumes the receiver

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
        self.x += dx;
        self.y += dy;
    }

    fn into_sum(sink self) -> i64 {
        self.x + self.y
    }
}

@test
fn test_methods() {
    let mut p = Point.new(2, 3);
    p.translate(4, 5);
    assert(p.sum() == 14);

    let total = p.into_sum();
    assert(total == 14)
}
```
