// The files and the standard input of `BlockingIo`, through C streams.

extern "C" fn fopen(path: *u8, mode: *u8) -> *u8
extern "C" fn fread(buf: *u8, size: usize, count: usize, file: *u8) -> usize
extern "C" fn fwrite(buf: *u8, size: usize, count: usize, file: *u8) -> usize
extern "C" fn ferror(file: *u8) -> i32
extern "C" fn fclose(file: *u8) -> i32

/// What went wrong in the last C call of this thread.
@cold
fn __io_error() -> IoError {
    match __io_errno() {
        1 => IoError.PermissionDenied,
        2 => IoError.NotFound,
        13 => IoError.PermissionDenied,
        _ => IoError.Failed,
    }
}

fn __io_open(path: Str, mode: Str) -> Result[*u8, IoError] {
    let (name, how) = (CString.from_str(path), CString.from_str(mode))
    // C would open what is before the NUL.
    for b in path.as_bytes() {
        if b == 0u8 {
            return Err(IoError.Failed)
        }
    }
    let file = unsafe { fopen(name.as_ptr(), how.as_ptr()) }
    if file.is_null() { Err(__io_error()) } else { Ok(file) }
}

fn __io_read_file(path: Str) -> Result[List[u8], IoError] {
    let file = __io_open(path, "rb")?
    // One byte more shows the end of the file. What has no size, like a pipe, is read until it ends.
    // Some systems report the largest number for a directory.
    let size = __io_file_size(file)
    var buf = List[u8].with_capacity(if size > 0 && size < 0x10000000000 { size.wrapping_to_usize() + 1usize } else { 4096usize })
    loop {
        let room = buf.cap - buf.len
        let n = unsafe { fread(__ptr_offset[u8](buf.ptr, buf.len), 1usize, room, file) }
        buf.len += n
        if n < room {
            break
        }
        buf.reserve(buf.cap)
    }
    let result: Result[List[u8], IoError] = if unsafe { ferror(file) } != 0i32 { Err(__io_error()) } else { Ok(move buf) }
    let _ = unsafe { fclose(file) }
    result
}

fn __io_write_file(path: Str, data: Slice[u8]) -> Result[(), IoError] {
    let file = __io_open(path, "wb")?
    let n = data.len()
    let written = unsafe { fwrite(__slice_raw_ptr[u8](data), 1usize, n, file) }
    let result: Result[(), IoError] = if written < n { Err(__io_error()) } else { Ok(()) }
    // This writes what the stream has kept back, so it can fail too.
    if unsafe { fclose(file) } != 0i32 && result.is_ok() {
        return Err(__io_error())
    }
    result
}

/// Up to the next line feed, which is left out, or the end of the input. `None` if the input was
/// at its end already.
fn __io_read_line() -> Result[Option[List[u8]], IoError] {
    var buf = List[u8].with_capacity(128usize)
    let file = __io_lock_stdin()
    var c = __io_next_byte(file)
    while c >= 0i32 && c != 10i32 {
        buf.push(c.wrapping_to_u8())
        c = __io_next_byte(file)
    }
    let result: Result[Option[List[u8]], IoError] = if c < 0i32 && __io_stdin_failed(file) {
        Err(__io_error())
    } else if c < 0i32 && buf.is_empty() {
        Ok(None)
    } else {
        Ok(Some(move buf))
    }
    __io_unlock_stdin(file)
    result
}
