// What `std/core/io.ks` needs of glibc or musl.

extern "C" fn __errno_location() -> *i32

fn __io_errno() -> i32 { unsafe { __errno_location().read() } }

/// How much of `count` bytes one call may read or write: the system takes what it wants of them.
fn __io_most(count: usize) -> usize { count }
