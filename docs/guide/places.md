# Returning a place

`-> let T` and `-> inout T`: return a part of a parameter, not a copy.

`-> let T` is read only; the caller can change `-> inout T`. Nothing is copied, and no closure is needed.

```pado
type Body { x: f64, hits: i64 }
type Scene { bodies: List[Body] }

impl Scene {
    fn body(self, i: usize) -> let Body { self.bodies[checked i] }
    fn body_mut(inout self, i: usize) -> inout Body { self.bodies[checked i] }
}

fn reset(inout b: Body) {
    b.hits = 0
}

@test
fn test_places() {
    var s = Scene(bodies: List[Body].new())
    s.bodies.push(Body(x: 1.5, hits: 3))

    s.body_mut(0usize).hits += 1
    assert(s.body(0usize).hits == 4)

    reset(&s.body_mut(0usize))
    let hits = s.body(0usize).hits
    assert(hits == 0)
}
```

- The body must end in a place that belongs to a parameter. A local or a new value is an error (E0024).
- The result lasts for the expression it appears in. `let b = s.body(0usize)` is an error for a type that is not `Copy` (E0011); write `s.body(0usize).clone()`.
- The result borrows from the arguments, so `f(&s.body_mut(0usize), s.body(0usize).hits)` is an error (E0041). Read the value first.

<!-- also: getter -->
