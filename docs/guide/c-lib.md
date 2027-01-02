# Building C libraries

`pado build --lib` and `--lib=static`.

`pado build --lib` compiles a file or package without `main` into a shared library (`.dll` with a `.dll.a` import library on Windows, `.so` on Linux), and `--lib=static` builds a static archive (`.a`). Every `@export pub fn` is exported and everything else stays hidden. A matching C/C++ header (`.h`) with include guard, `extern "C"`, structs, unions, fieldless enums, function pointers, and `///` doc comments is written next to the library. Types that C cannot represent (`String`, `List`, non-`@c` structs, payload enums) are refused at compile time.

```text
pado build --lib mymath.pa -o mymath.dll        # Windows: mymath.dll, mymath.dll.a, mymath.h
pado build --lib mymath.pa -o libmymath.so      # Linux:   libmymath.so, libmymath.h
pado build --lib=static mymath.pa -o libmymath.a
```

No start-up call is needed: `std` initializes lazily on first use from any host thread, and the thread pool starts only when `par for` or `task_group` runs. A runtime stop (`assert`, bounds check, out of memory) ends the host program; check inputs at the C boundary and return error codes when callers should recover.

```pado
/// A 2D point passed by value across C.
@c
@derive(Copy)
pub type Point {
    pub x: i32,
    pub y: i32,
}

/// Operation tag.
@derive(Copy, Eq)
pub enum Op {
    Add,
    Mul,
}

/// Evaluates `p` with `op`.
@export
pub fn eval_point(p: Point, op: Op) -> i64 {
    match op {
        Op.Add => p.x.to_i64() + p.y.to_i64(),
        Op.Mul => p.x.to_i64() * p.y.to_i64(),
    }
}

fn main() {
    assert(eval_point(Point(x: 6, y: 7), Op.Add) == 13)
    assert(eval_point(Point(x: 6, y: 7), Op.Mul) == 42)
}
```

<!-- also: --lib, shared library, static library, dll, so, c header, ctypes -->
