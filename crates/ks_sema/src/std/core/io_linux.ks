// What `std/core/io.ks` needs of glibc or musl.

extern "C" fn __errno_location() -> *i32

fn __io_errno() -> i32 { unsafe { __errno_location().read() } }

fn __io_set_errno(code: i32) { unsafe { __errno_location().write(code) } }
