// What `std/core/io.ks` needs of the C library: UCRT.

extern "C" fn _errno() -> *i32
extern "C" fn _fseeki64(file: *u8, by: i64, from: i32) -> i32
extern "C" fn _ftelli64(file: *u8) -> i64
extern "C" fn _read(file: i32, to: *u8, room: u32) -> i32
extern "C" fn _filelengthi64(file: i32) -> i64
extern "C" fn _telli64(file: i32) -> i64
extern "C" fn _write(file: i32, from: *u8, count: u32) -> i32
extern "C" fn _isatty(file: i32) -> i32
extern "C" fn _lock_file(file: *u8)
extern "C" fn _unlock_file(file: *u8)
extern "C" fn setvbuf(file: *u8, buf: *u8, how: i32, size: usize) -> i32

extern "C" fn LoadLibraryExW(name: *u16, file: *u8, flags: u32) -> *u8

/// A library of the system, or a file with its whole path. The folder of the program and the current one are not looked at, where anybody may
/// have put a file with this name. 0 if there is none.
fn __library_open(name: Str) -> usize {
    let wide = match __wide(name) { Ok(wide) => wide, Err(_) => return 0usize }
    unsafe { LoadLibraryExW(wide.as_ptr(), Ptr[u8].null(), 0x800u32) }.addr()
}

fn __library_find(library: usize, name: CString) -> usize { unsafe { GetProcAddress(Ptr[u8].from_addr(library), name.as_ptr()) }.addr() }

fn __io_errno() -> i32 { unsafe { _errno().read() } }

/// The size of `file`, which is at its start then, or a number that is not above 0 if it has none.
fn __io_file_size(file: *u8) -> i64 {
    if unsafe { _fseeki64(file, 0, 2i32) } != 0i32 {
        return 0
    }
    let size = unsafe { _ftelli64(file) }
    if unsafe { _fseeki64(file, 0, 0i32) } == 0i32 { size } else { 0 }
}

fn __io_read_fd(file: i32, to: *u8, room: usize) -> i64 { unsafe { _read(file, to, room.wrapping_to_u32()) }.to_i64() }

/// How many bytes a file as standard input has left. 0 if it is no file: a pipe has no size.
fn __io_stdin_left() -> usize {
    let size = unsafe { _filelengthi64(0i32) }
    let at = if size > 0 { unsafe { _telli64(0i32) } } else { -1 }
    if at >= 0 && at < size && size < 0x10000000000 { (size - at).wrapping_to_usize() } else { 0usize }
}

fn __io_write_fd(file: i32, from: *u8, count: usize) -> i64 { unsafe { _write(file, from, count.wrapping_to_u32()) }.to_i64() }

/// Whether standard output is a console.
fn __io_is_console() -> bool { unsafe { _isatty(1i32) } != 0i32 }

/// 64 KB instead of 4: a system call takes longer than a copy of so much. What is in the old buffer goes out first.
fn __io_widen(file: *u8) { let _ = unsafe { setvbuf(file, Ptr[u8].null(), 0i32, 65536usize) } }

fn __io_lock(file: *u8) { unsafe { _lock_file(file) } }

fn __io_unlock(file: *u8) { unsafe { _unlock_file(file) } }
