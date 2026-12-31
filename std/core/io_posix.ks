// What `std/core/io.ks` needs of the C library on every system but Windows. `io_linux.ks` has the rest.

extern "C" fn fseeko(file: *u8, by: i64, from: i32) -> i32
extern "C" fn ftello(file: *u8) -> i64
extern "C" fn read(file: i32, to: *u8, room: usize) -> isize
extern "C" fn lseek(file: i32, by: i64, from: i32) -> i64
extern "C" fn write(file: i32, from: *u8, count: usize) -> isize
extern "C" fn flockfile(file: *u8)
extern "C" fn funlockfile(file: *u8)

extern "C" fn dlopen(name: *u8, how: i32) -> *u8
extern "C" fn dlsym(library: *u8, name: *u8) -> *u8

/// 0 if there is none.
fn __library_open(name: Str) -> usize {
    let name = match __path_c(name) { Ok(name) => name, Err(_) => return 0usize }
    // `RTLD_NOW`: a library that lacks something is found out here, and not at a call.
    unsafe { dlopen(name.as_ptr(), 2i32) }.addr()
}

fn __library_find(library: usize, name: CString) -> usize { unsafe { dlsym(Ptr[u8].from_addr(library), name.as_ptr()) }.addr() }

/// The size of `file`, which is at its start then, or a number that is not above 0 if it has none.
fn __io_file_size(file: *u8) -> i64 {
    if unsafe { fseeko(file, 0, 2i32) } != 0i32 {
        return 0
    }
    let size = unsafe { ftello(file) }
    if unsafe { fseeko(file, 0, 0i32) } == 0i32 { size } else { 0 }
}

fn __io_read_fd(file: i32, to: *u8, room: usize) -> i64 { unsafe { read(file, to, room) }.to_i64() }

/// How many bytes a file as standard input has left. 0 if it is no file: `lseek` fails for a pipe.
fn __io_stdin_left() -> usize {
    let at = unsafe { lseek(0i32, 0, 1i32) }
    if at < 0 {
        return 0usize
    }
    let size = unsafe { lseek(0i32, 0, 2i32) }
    let _ = unsafe { lseek(0i32, at, 0i32) }
    if at < size && size < 0x10000000000 { (size - at).wrapping_to_usize() } else { 0usize }
}

fn __io_write_fd(file: i32, from: *u8, count: usize) -> i64 { unsafe { write(file, from, count) }.to_i64() }

/// The buffer of `stdout` is right for a terminal too.
fn __io_is_console() -> bool { false }

/// The buffer is right as it is, and there is no safe time to change it.
fn __io_widen(file: *u8) {}

fn __io_lock(file: *u8) { unsafe { flockfile(file) } }

fn __io_unlock(file: *u8) { unsafe { funlockfile(file) } }
