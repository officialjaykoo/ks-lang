# 10. Modules

One `.ks` file is one module. `ksc build`, `ksc run`, and `ksc test` take a root `.ks` file and resolve `use` declarations relative to that root file's directory (`use math` looks for `math.ks` or `math/mod.ks`; `use geo.shapes` looks for `geo/shapes.ks`).

## Visibility

Everything — functions, `type` structs, `enum`s, `trait`s, and inherent methods — is **private by default**. Mark items with `pub` to export them (`E0021` on private access).

Save this as `math.ks`:

```ks file=math.ks
fn internal_scale(x: i64) -> i64 {
    x * 2
}

pub fn add_scaled(a: i64, b: i64) -> i64 {
    internal_scale(a) + internal_scale(b)
}

pub type Vec2 {
    x: i64,
    y: i64,
}

impl Vec2 {
    pub fn dot(self, other: Vec2) -> i64 {
        self.x * other.x + self.y * other.y
    }
}
```

And import it from `main.ks`:

```ks file=main.ks
use math;
use math.Vec2;

@test
fn test_modules() {
    assert(math.add_scaled(3, 4) == 14);
    let a = math.Vec2(x: 2, y: 3);
    let b = Vec2(x: 4, y: 5);
    assert(a.dot(b) == 23)
}
```
