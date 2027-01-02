# Calling C

`extern "C" fn`, variadics, C globals, nullable pointers, and linking a library.

A signature can have primitives, `*T`, `Option[*T]`, `@c` structs and `@c @union` types by value, `extern "C" fn(..)` function pointers, `Option[extern "C" fn(..)]`, and `()`. Use `std.ffi.CLong`, `CULong`, and `CChar` for C `long`, `unsigned long`, and `char`.

For a list or string pass `.as_ptr()` and its length, or a `CString` where C expects a zero byte at the end. In `Option[*T]`, null is `None` (same size as a pointer); a null returned from C becomes `None`, while passing null to `Some(p)` in Pado stops the program.

Variadic C functions end with `...` and apply C default argument promotions (`f32 -> f64`, small integers -> `i32`). External C globals are declared with `extern "C" let name: T`; reading, writing, and `ptr_of(&name)` require `unsafe`.

```pado
use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn strlen(s: *u8) -> usize
extern "C" fn snprintf(buf: *u8, n: usize, fmt: *u8, ...) -> i32
extern "C" fn getenv(name: *u8) -> Option[*u8]

fn main() {
    let cs = CString.from_str("hello from pado")
    let len = unsafe { strlen(cs.as_ptr()) }
    assert(len == 13usize)
    assert(unsafe { cstr_to_string(cs.as_ptr()) }.as_str() == "hello from pado")

    // Variadic C call with default argument promotions (f32 -> f64, i8 -> i32).
    var buf = List[u8].filled(32, 0u8)
    let fmt = CString.from_str("%d %.1f")
    let written = unsafe { snprintf(buf.as_ptr(), 32usize, fmt.as_ptr(), 7i8, 2.5f32) }
    assert(written == 5i32)
    assert(unsafe { cstr_to_string(buf.as_ptr()) }.as_str() == "7 2.5")

    // Nullable pointer return: C NULL becomes None.
    let missing = CString.from_str("PADO_SURELY_MISSING_ENV_VAR_12345")
    assert(unsafe { getenv(missing.as_ptr()) }.is_none())
}
```

To link a library, use `pado build app.pa -L ./c_libs -l mylib`, or `@link("m")` before the `extern "C" fn`. To build C sources directly inside a package or generate bindings from a header, see [c-bind](c-bind.md).

<!-- also: ffi, extern, link, cstring, library, variadic, extern-global, CLong, CULong, CChar -->
