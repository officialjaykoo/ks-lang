# Structs and functions for C

`@c` and `@export`.

`@c` gives a struct the layout it has in C. `@export("name")` lets C call the function.

```ks
@c
type Vec2 {
    x: f64,
    y: f64,
}

@export("ks_vec2_dot")
fn vec2_dot(a: *Vec2, b: *Vec2) -> f64 {
    let va = unsafe { a.read() }
    let vb = unsafe { b.read() }
    va.x * vb.x + va.y * vb.y
}

fn main() {
    var a = Vec2(x: 3.0, y: 4.0)
    var b = Vec2(x: 2.0, y: 5.0)
    let d = vec2_dot(ptr_of(&a), ptr_of(&b))
    assert(d == 26.0)
}
```

<!-- also: @c, @export, layout -->
