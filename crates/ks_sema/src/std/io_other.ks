// What `std/io.ks` needs of the C library: glibc and musl on 64 bits.

extern "C" fn __errno_location() -> *i32
extern "C" fn fseeko(file: *u8, by: i64, from: i32) -> i32
extern "C" fn ftello(file: *u8) -> i64
extern "C" fn getchar() -> i32

fn __io_errno() -> i32 { unsafe { __errno_location().read() } }

/// The size of `file`, which is at its start then, or a number that is not above 0 if it has none.
fn __io_file_size(file: *u8) -> i64 {
    if unsafe { fseeko(file, 0, 2i32) } != 0i32 {
        return 0
    }
    let size = unsafe { ftello(file) }
    if unsafe { fseeko(file, 0, 0i32) } == 0i32 { size } else { 0 }
}

/// `stdin` is a variable of the C library here, which this file cannot name. `getchar` takes the
/// lock itself, and only if there are other threads. The null pointer stands for the stream.
fn __io_lock_stdin() -> *u8 {
    unsafe { __errno_location().write(0i32) }
    Ptr[u8].null()
}

fn __io_unlock_stdin(file: *u8) {}

fn __io_next_byte(file: *u8) -> i32 { unsafe { getchar() } }

/// `getchar` sets `errno` if it fails, and not at the end.
fn __io_stdin_failed(file: *u8) -> bool { __io_errno() != 0i32 }
