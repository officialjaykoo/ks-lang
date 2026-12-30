// What `std/core/io.ks` needs of macOS.

extern "C" fn __error() -> *i32

fn __io_errno() -> i32 { unsafe { __error().read() } }

/// How much of `count` bytes one call may read or write: with 2 GiB or more it fails.
fn __io_most(count: usize) -> usize { if count < 0x40000000usize { count } else { 0x40000000usize } }
