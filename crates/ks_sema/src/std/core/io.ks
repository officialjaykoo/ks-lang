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

// --- Standard output and error ---

/// The most bytes that a console gets at once: it may not take all of a longer text.
fn __io_console_size() -> usize { 4096usize }

@noinline
fn __io_print(text: Str) { __io_put(__str_raw_ptr(text), text.byte_len()) }

/// A line gets its end before it is written if it is short: that is faster than two calls, and a console gets it in one piece.
@noinline
fn __io_println(text: Str) {
    let (from, count) = (__str_raw_ptr(text), text.byte_len())
    if count < 256usize {
        var line: Array[u8, 256] = Array.filled(0u8)
        let to = ptr_of(&line).cast[u8]()
        __ptr_copy_nonoverlapping[u8](from, to, count)
        __ptr_write[u8](to, count, 10u8)
        __io_put(to, count + 1usize)
        return
    }
    // No other thread may write between a line and its end.
    let out = __io_stdout()
    __io_lock(out)
    __io_put(from, count)
    __io_put(__str_raw_ptr("\n"), 1usize)
    __io_unlock(out)
}

fn __io_put(from: *u8, count: usize) {
    let out = __io_stdout()
    if count <= __io_console_size() && __io_is_console() {
        // It has no buffer, and `fwrite` makes two system calls.
        __io_lock(out)
        let _ = unsafe { fflush(out) }
        let _ = __io_write_fd(1i32, from, count)
        __io_unlock(out)
        return
    }
    if __atomic_load[u32](__sched_state() + 568usize, 0i32) == 0u32 { __io_first(out) }
    let _ = unsafe { fwrite(from, 1usize, count, out) }
}

/// The first text for a file or pipe. The buffer that a C library begins with can be small.
@cold
fn __io_first(out: *u8) {
    if __atomic_cmpxchg[u32](__sched_state() + 568usize, 0u32, 1u32, 0i32, 0i32).0 { __io_widen(out) }
}

@noinline
fn __io_eprint(text: Str) {
    var from = __str_raw_ptr(text)
    var left = text.byte_len()
    while left > 0usize {
        let part = if left < 0x40000000usize { left } else { 0x40000000usize }
        let n = __io_write_fd(2i32, from, part)
        if n <= 0 {
            return
        }
        from = __ptr_offset[u8](from, n.wrapping_to_usize())
        left -= n.wrapping_to_usize()
    }
}

// --- Standard input ---
// One buffer for the whole program, in memory that is there from the start: `pos` and `len` (the
// bytes from `pos` to `len` are not read yet), a lock at byte 64, and the bytes at 128. It is not the
// `stdin` of C, whose buffer cannot be searched, and whose `fread` waits until all of it is full.

/// Must be what `__io_stdin_buf` gives in the compiler.
fn __io_stdin_size() -> usize { 65536usize }

fn __io_stdin_lock() -> *usize {
    let input = __io_stdin_buf()
    __mutex_lock(input + 64usize)
    Ptr[usize].from_addr(input)
}

fn __io_stdin_unlock(input: *usize) { __mutex_unlock(input.addr() + 64usize) }

fn __io_stdin_bytes(input: *usize) -> *u8 { __ptr_offset[u8](input.cast[u8](), 128usize) }

/// What is there, at most `room` bytes, or 0 at the end of the input.
fn __io_stdin_read(to: *u8, room: usize) -> Result[usize, IoError] {
    // `read` of Windows and of Linux both take at least this much.
    let most = if room < 0x40000000usize { room } else { 0x40000000usize }
    loop {
        let n = __io_read_fd(0i32, to, most)
        if n >= 0 {
            return Ok(n.wrapping_to_usize())
        }
        // 4 is `EINTR`: a signal came before there was anything to read.
        if __io_errno() != 4i32 {
            return Err(__io_error())
        }
    }
}

/// Puts the next line in `line`, without its end, which is a line feed or a carriage return and a
/// line feed. `false` if the input was at its end already.
fn __io_read_line(inout line: List[u8]) -> Result[bool, IoError] {
    line.clear()
    let input = __io_stdin_lock()
    let bytes = __io_stdin_bytes(input)
    var pos = __ptr_read[usize](input, 0usize)
    var len = __ptr_read[usize](input, 1usize)
    var found: Result[bool, IoError] = Ok(true)
    loop {
        if pos == len {
            pos = 0usize
            len = 0usize
            match __io_stdin_read(bytes, __io_stdin_size()) {
                Ok(n) => { len = n }
                Err(e) => { found = Err(e) }
            }
            if len == 0usize {
                if found.is_ok() {
                    found = Ok(line.len > 0usize)
                }
                break
            }
        }
        let end = __bytes_find(bytes, pos, len, 10u8)
        line.extend_from_slice(__slice_from_raw[u8](__ptr_offset[u8](bytes, pos), end - pos))
        if end < len {
            pos = end + 1usize
            if line.len > 0usize && __ptr_read[u8](line.ptr, line.len - 1usize) == 13u8 {
                line.len -= 1usize
            }
            break
        }
        pos = len
    }
    __ptr_write[usize](input, 0usize, pos)
    __ptr_write[usize](input, 1usize, len)
    __io_stdin_unlock(input)
    found
}

/// The next bytes, at most as many as `to` has room for. What is in the buffer goes first. If there is nothing, a
/// large `to` is filled by the system itself, and a small one through the buffer, so that not each call is one of the system.
fn __io_read_some(to: SliceMut[u8]) -> Result[usize, IoError] {
    let room = to.len()
    if room == 0usize { return Ok(0usize) }
    let input = __io_stdin_lock()
    let bytes = __io_stdin_bytes(input)
    var pos = __ptr_read[usize](input, 0usize)
    var len = __ptr_read[usize](input, 1usize)
    if pos == len {
        let is_large = room >= __io_stdin_size()
        let got = if is_large { __io_stdin_read(to.as_ptr(), room) } else { __io_stdin_read(bytes, __io_stdin_size()) }
        pos = 0usize
        len = if is_large { 0usize } else { got.unwrap_or(0usize) }
        if is_large || got.is_err() {
            __ptr_write[usize](input, 0usize, 0usize)
            __ptr_write[usize](input, 1usize, 0usize)
            __io_stdin_unlock(input)
            return got
        }
    }
    let count = if len - pos < room { len - pos } else { room }
    __ptr_copy_nonoverlapping[u8](__ptr_offset[u8](bytes, pos), to.as_ptr(), count)
    __ptr_write[usize](input, 0usize, pos + count)
    __ptr_write[usize](input, 1usize, len)
    __io_stdin_unlock(input)
    Ok(count)
}

/// Fills `block` with whole lines. The start of a line behind them goes back into the buffer.
fn __io_read_lines(inout block: List[u8]) -> Result[bool, IoError] {
    block.clear()
    // 64 bytes more: a program may put some behind the block, to load words over its end, and that must not make it grow each time.
    if block.cap < __io_stdin_size() { block.reserve(8usize * __io_stdin_size() + 64usize) }
    let input = __io_stdin_lock()
    let bytes = __io_stdin_bytes(input)
    let pos = __ptr_read[usize](input, 0usize)
    // All that is there fits.
    block.extend_from_slice(__slice_from_raw[u8](__ptr_offset[u8](bytes, pos), __ptr_read[usize](input, 1usize) - pos))
    __ptr_write[usize](input, 0usize, 0usize)
    __ptr_write[usize](input, 1usize, 0usize)
    var found: Result[bool, IoError] = Ok(true)
    // Behind the last line end before `seen`.
    var end = 0usize
    var seen = 0usize
    loop {
        var at = block.len
        while at > seen && __ptr_read[u8](block.ptr, at - 1usize) != 10u8 { at -= 1usize }
        if at > seen { end = at }
        seen = block.len
        // What is behind it must fit in the buffer.
        if end > 0usize && seen - end <= __io_stdin_size() { break }
        if seen + 64usize >= block.cap { block.reserve(block.cap) }
        match __io_stdin_read(__ptr_offset[u8](block.ptr, seen), block.cap - seen - 64usize) {
            Ok(0usize) => {
                end = seen
                found = Ok(seen > 0usize)
                break
            }
            Ok(n) => { block.len += n }
            Err(e) => {
                found = Err(e)
                break
            }
        }
    }
    if found.is_ok() {
        __ptr_copy_nonoverlapping[u8](__ptr_offset[u8](block.ptr, end), bytes, seen - end)
        __ptr_write[usize](input, 1usize, seen - end)
        block.len = end
    }
    __io_stdin_unlock(input)
    found
}

/// Everything that is not read yet.
fn __io_read_all() -> Result[List[u8], IoError] {
    let input = __io_stdin_lock()
    let bytes = __io_stdin_bytes(input)
    let pos = __ptr_read[usize](input, 0usize)
    let there = __ptr_read[usize](input, 1usize) - pos
    __ptr_write[usize](input, 0usize, 0usize)
    __ptr_write[usize](input, 1usize, 0usize)
    // One byte more shows the end of a file.
    var out = List[u8].with_capacity(there + __io_stdin_left() + 1usize)
    out.extend_from_slice(__slice_from_raw[u8](__ptr_offset[u8](bytes, pos), there))
    var failed: Option[IoError] = None
    loop {
        if out.len == out.cap {
            out.reserve(if out.cap < __io_stdin_size() { __io_stdin_size() } else { out.cap })
        }
        match __io_stdin_read(__ptr_offset[u8](out.ptr, out.len), out.cap - out.len) {
            Ok(0usize) => { break }
            Ok(n) => { out.len += n }
            Err(e) => {
                failed = Some(e)
                break
            }
        }
    }
    __io_stdin_unlock(input)
    match failed {
        Some(e) => Err(e),
        None => Ok(move out),
    }
}
