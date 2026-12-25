# Calling C

`extern "C" fn`, C strings, and linking a library.

A signature can have primitives, `*T`, `@c` structs, function pointers and `()`. For a list or string pass `.as_ptr()` and its length, or a `CString` where C expects a zero byte at the end.

```ks
use std.ffi.CString
use std.ffi.cstr_to_string
extern "C" fn strlen(s: *u8) -> usize
extern "C" fn abs(x: i32) -> i32

fn main() {
    let cs = CString.from_str("hello from ks")
    let len = unsafe { strlen(cs.as_ptr()) }
    assert(len == 13usize)

    let back = unsafe { cstr_to_string(cs.as_ptr()) }
    assert(back.as_str() == "hello from ks")

    let a = unsafe { abs(-99i32) }
    assert(a == 99i32)
}
```

To link a library, use `ksc build app.ks -L ./c_libs -l mylib`, or `@link("m")` before the `extern "C" fn`.

<!-- also: ffi, extern, link, cstring, library -->
