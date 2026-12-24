// What `std/io.ks` needs of the C library: UCRT.

extern "C" fn _errno() -> *i32
extern "C" fn _fseeki64(file: *u8, by: i64, from: i32) -> i32
extern "C" fn _ftelli64(file: *u8) -> i64
extern "C" fn __acrt_iob_func(index: u32) -> *u8
extern "C" fn _lock_file(file: *u8)
extern "C" fn _unlock_file(file: *u8)
extern "C" fn _fgetc_nolock(file: *u8) -> i32

fn __io_errno() -> i32 { unsafe { _errno().read() } }

/// The size of `file`, which is at its start then, or a number that is not above 0 if it has none.
fn __io_file_size(file: *u8) -> i64 {
    if unsafe { _fseeki64(file, 0, 2i32) } != 0i32 {
        return 0
    }
    let size = unsafe { _ftelli64(file) }
    if unsafe { _fseeki64(file, 0, 0i32) } == 0i32 { size } else { 0 }
}

/// One lock for a whole line: a lock for each byte takes longer than the byte.
fn __io_lock_stdin() -> *u8 {
    let file = unsafe { __acrt_iob_func(0u32) }
    unsafe { _lock_file(file) }
    file
}

fn __io_unlock_stdin(file: *u8) { unsafe { _unlock_file(file) } }

fn __io_next_byte(file: *u8) -> i32 { unsafe { _fgetc_nolock(file) } }

fn __io_stdin_failed(file: *u8) -> bool { unsafe { ferror(file) } != 0i32 }
