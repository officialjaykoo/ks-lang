# Building C sources and `pado bind`

Build C files with `[c]` in `pado.toml` and generate bindings with `pado bind`.

## C sources in `pado.toml`

Add a `[c]` table to `pado.toml` (in the root package or any dependency). All paths must stay inside the package folder, and `flags` accepts only harmless dialect and warning flags:

```toml
[package]
name = "myapp"

[c]
sources = ["c/math.c"]
include = ["c"]
defines = ["SCALE=3"]
flags = ["-std=c11", "-Wall"]
```

`pado` compiles C sources with its embedded Clang to LLVM IR for the same target, CPU, and optimization level as Pado, caches results by content hash (including all included headers), and merges small C IR into the Pado module so small C functions inline into Pado callers. Every `extern "C" fn` declared in Pado is checked against C definitions in the package (argument count, kind, width, sign, and `@c` struct layout); any mismatch is a compile error showing both sides.

## Generating bindings with `pado bind`

```text
pado bind c/mylib.h -o src/mylib.pa -I c -D MYLIB_API=1
```

`pado bind` translates declarations from the header and its local/`-I` headers (never system headers): functions, `@c` structs and `@c @union`s (with sizes and field offsets verified by the compiler), opaque types, enums, evaluated macro constants (integers, floats, strings, and pointer-cast constants), and doc comments. Pointer return types become `Option[*T]` unless annotated nonnull; parameters stay `*T`. Items that cannot be translated (function-like macros, bit fields, `va_list`, `static inline` functions) are listed in a comment and on stderr.

```pado
use std.ffi.CLong
use std.ffi.CULong

@test
fn test_platform_c_types() {
    let a = CLong.from_i64(42)
    let b = CULong.from_u64(100)
    assert(a.as_i64() == 42 && b.as_u64() == 100)
}
```

<!-- also: bind, c, header, bindings, clang -->
