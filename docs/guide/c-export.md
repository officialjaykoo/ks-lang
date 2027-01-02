# Structs, unions, and functions for C

`@c`, `@union`, and `@export`.

`@c` gives a struct the layout it has in C; `@c` types can be passed and returned by value in C signatures, callbacks, and `@export` functions. Adding `@union` places all fields at offset 0: writing a field is safe, and reading a field requires `unsafe`. `@export("name")` lets C call a Pado function by that symbol name.

```pado
@c
type Vec2 {
    x: f64,
    y: f64,
}

@c
@union
type Bits32 {
    i: u32,
    f: f32,
}

@export("pado_vec2_dot")
fn vec2_dot(a: Vec2, b: Vec2) -> f64 {
    a.x * b.x + a.y * b.y
}

fn main() {
    let d = vec2_dot(Vec2(x: 3.0, y: 4.0), Vec2(x: 2.0, y: 5.0))
    assert(d == 26.0)

    var b = Bits32(f: 1.0f32)
    assert(unsafe { b.i } == 0x3f80_0000u32)
    b.i = 0x4000_0000u32
    assert(unsafe { b.f } == 2.0f32)
}
```

<!-- also: @c, @union, @export, layout -->
