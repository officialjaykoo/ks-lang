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

A project can use other packages, from GitHub or from a folder:

```toml
[package]
name = "app"

[dependencies]
json = "github.com/officialjaykoo/ks-json@0.1.0"
shapes = "../shapes"
```

`ksc add github.com/OWNER/NAME` writes such a line with the newest version, and `ksc add github.com/OWNER/NAME@1.2.0` with that one. A version is a git tag `v1.2.0`, and `ksc` uses the installed `git` to get it. After an edit by hand, run `ksc add` alone. It also writes `ks.lock`, which says exactly what was fetched: commit it, and every machine builds the same. A build never takes a newer version by itself.

A version `1.2.0` means at least 1.2.0 and below 2. If several packages need `json`, all get the highest version that one of them asks for. To publish a package, push its folder with `ks.toml` and `src/lib.ks` as a repository, and a tag.

Then `use shapes` is `../shapes/src/lib.ks`, and `use shapes.round.Circle` is `Circle` in `../shapes/src/round.ks`. Only what is `pub` can be used, and nothing from a folder `internal`. A method that another package gives to a type of std is not there for you: only its own types and traits bring methods.

<!-- also: use, pub, import, module, package, project, ks.toml, ks.lock, ksc add, dependency, version, git, internal -->
