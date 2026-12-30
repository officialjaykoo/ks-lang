# Modules

Several files: `use` and `pub`.

One `.ks` file is one module. `use math` looks for `math.ks` or `math/mod.ks`, and `use geo.shapes` for `geo/shapes.ks`, from the directory of the file given to `ksc`. All is private to its file without `pub` (E0021), also each field of a type. A type with a private field can only be created in its own file. A file has a name once: two `use` lines, or a `use` line and a declaration, cannot have the same one (E0007); your own names come before those of std.

`math.ks`:

```ks file=math.ks
fn internal_scale(x: i64) -> i64 {
    x * 2
}

pub fn add_scaled(a: i64, b: i64) -> i64 {
    internal_scale(a) + internal_scale(b)
}

pub type Vec2 {
    pub x: i64,
    pub y: i64,
}

impl Vec2 {
    pub fn dot(self, other: Vec2) -> i64 {
        self.x * other.x + self.y * other.y
    }
}
```

`main.ks`:

```ks file=main.ks
use math
use math.Vec2

@test
fn test_modules() {
    assert(math.add_scaled(3, 4) == 14)
    let a = math.Vec2(x: 2, y: 3)
    let b = Vec2(x: 4, y: 5)
    assert(a.dot(b) == 23)
}
```

## Projects

`ksc new app` makes a folder with `ks.toml` and `src/main.ks`, and `ksc new shapes --lib` one with `src/lib.ks`. In such a folder `ksc build`, `run`, `test`, `check` and `fix` need no file. The program is `build/app`.

A project can use other packages, which are folders for now:

```toml
[package]
name = "app"

[dependencies]
shapes = "../shapes"
```

Then `use shapes` is `../shapes/src/lib.ks`, and `use shapes.round.Circle` is `Circle` in `../shapes/src/round.ks`. Only what is `pub` can be used, and nothing from a folder `internal`. A method that another package gives to a type of std is not there for you: only its own types and traits bring methods.

<!-- also: use, pub, import, module, package, project, ks.toml, dependency, internal -->
