// The same as `files_windows.ks` for every system but Windows. `files_linux.ks` has what differs between those.

extern "C" fn fopen(path: *u8, mode: *u8) -> *u8
extern "C" fn creat(path: *u8, mode: u32) -> i32
extern "C" fn pread(file: i32, to: *u8, room: usize, pos: i64) -> isize
extern "C" fn pwrite(file: i32, from: *u8, count: usize, pos: i64) -> isize
extern "C" fn access(path: *u8, mode: i32) -> i32
extern "C" fn mkdir(path: *u8, mode: u32) -> i32
extern "C" fn rmdir(path: *u8) -> i32
extern "C" fn unlink(path: *u8) -> i32
extern "C" fn rename(from: *u8, to: *u8) -> i32
extern "C" fn getentropy(to: *u8, count: usize) -> i32
extern "C" fn fileno(file: *u8) -> i32
extern "C" fn opendir(path: *u8) -> *u8
extern "C" fn readdir(dir: *u8) -> *u8
extern "C" fn closedir(dir: *u8) -> i32

@cold
fn __file_error() -> IoError { if __io_errno() == 17i32 { IoError.AlreadyExists } else { __io_error() } }

fn __file_check(status: i32) -> Result[(), IoError] { if status == 0i32 { Ok(()) } else { Err(__file_error()) } }

/// A text with a 0 in it is no name: C would take what is before it.
fn __path_c(text: Str) -> Result[CString, IoError] {
    let n = text.byte_len()
    if __bytes_find(__str_raw_ptr(text), 0usize, n, 0u8) < n { Err(IoError.Failed) } else { Ok(CString.from_str(text)) }
}

fn __io_fopen(path: Str, mode: Str) -> Result[*u8, IoError] {
    let (name, how) = (__path_c(path)?, CString.from_str(mode))
    let file = unsafe { fopen(name.as_ptr(), how.as_ptr()) }
    if file.is_null() { Err(__io_error()) } else { Ok(file) }
}

/// `how` is 0 to read, 1 for a new file or an empty one, 2 to change one, and 3 to add to the end of one. The numbers of `open` differ
/// between systems, and the letters of `fopen` do not.
fn __file_open(path: Str, how: u32) -> Result[File, IoError] {
    let stream = __io_fopen(path, if how == 0u32 { "rbe" } else if how == 1u32 { "w+be" } else if how == 2u32 { "r+be" } else { "abe" })?
    let file = __file_again(unsafe { fileno(stream) }, 0i32)
    let _ = unsafe { fclose(stream) }
    if file < 0i32 { Err(__file_error()) } else { Ok(File(handle: file.wrapping_to_usize(), pos: if how == 3u32 { !0u64 } else { 0u64 })) }
}

fn __file_read(file: usize, to: *u8, room: usize, pos: u64) -> Result[usize, IoError] {
    loop {
        let n = unsafe { pread(file.wrapping_to_i32(), to, room, pos.wrapping_to_i64()) }
        if n >= 0isize { return Ok(n.wrapping_to_usize()) }
        if __io_errno() != 4i32 { return Err(__file_error()) }
    }
}

fn __file_write(file: usize, from: *u8, count: usize, pos: u64) -> Result[usize, IoError] {
    loop {
        let n = if pos == !0u64 { __io_write_fd(file.wrapping_to_i32(), from, count) } else { unsafe { pwrite(file.wrapping_to_i32(), from, count, pos.wrapping_to_i64()) }.to_i64() }
        if n >= 0 { return Ok(n.wrapping_to_usize()) }
        if __io_errno() != 4i32 { return Err(__file_error()) }
    }
}

fn __file_close(file: usize) { let _ = unsafe { close(file.wrapping_to_i32()) } }

fn __exists(path: Str) -> bool {
    match __path_c(path) {
        Ok(name) => unsafe { access(name.as_ptr(), 0i32) } == 0i32,
        Err(_) => false,
    }
}

fn __make_dir(path: Str) -> Result[(), IoError] {
    let name = __path_c(path)?
    __file_check(unsafe { mkdir(name.as_ptr(), 511u32) })
}

fn __remove_dir(path: Str) -> Result[(), IoError] {
    let name = __path_c(path)?
    __file_check(unsafe { rmdir(name.as_ptr()) })
}

fn __remove_file(path: Str) -> Result[(), IoError] {
    let name = __path_c(path)?
    __file_check(unsafe { unlink(name.as_ptr()) })
}

fn __rename(from: Str, to: Str) -> Result[(), IoError] {
    let (old, new) = (__path_c(from)?, __path_c(to)?)
    __file_check(unsafe { rename(old.as_ptr(), new.as_ptr()) })
}

/// The bytes of a C string.
fn __c_bytes(at: *u8) -> Slice[u8] {
    var n = 0usize
    while __ptr_read[u8](at, n) != 0u8 { n += 1usize }
    __slice_from_raw[u8](at, n)
}

/// A link is no folder here, whatever it leads to: that could be a folder around it.
fn __read_dir(path: Str) -> Result[List[DirEntry], IoError] {
    let name = __path_c(path)?
    let dir = unsafe { opendir(name.as_ptr()) }
    if dir.is_null() { return Err(__file_error()) }
    var all = List[DirEntry].new()
    loop {
        // At the end there is no error.
        __io_set_errno(0i32)
        let entry = unsafe { readdir(dir) }
        if entry.is_null() { break }
        let raw = __c_bytes(__ptr_offset[u8](entry, __entry_name()))
        // Not the folder itself and the one above.
        if raw == ".".as_bytes() || raw == "..".as_bytes() { continue }
        var made = List[u8].with_capacity(raw.len())
        made.extend_from_slice(raw)
        let whole = String(buf: move made)
        let is_dir = match __entry_is_dir(entry) {
            Some(known) => known,
            None => match __stat_with(Path.joined(path, whole.as_str()).as_str(), false) {
                Ok(stat) => stat.is_dir,
                Err(_) => false,
            },
        }
        all.push(DirEntry(name: __io_arg(whole.as_str()), is_dir: is_dir))
    }
    let is_done = __io_errno() == 0i32
    let _ = unsafe { closedir(dir) }
    if is_done { Ok(all) } else { Err(IoError.Failed) }
}

// If `raw` is not UTF-8, with U+FFFD for each byte that is not ASCII.
@cold fn __io_arg(raw: Str) -> String {
    let n = __str_len(raw)
    let p = __str_raw_ptr(raw)
    if __is_utf8_valid(p.addr(), n) {
        return String.from_str(raw)
    }
    var out = String.new()
    for i in 0usize..n {
        let b = __ptr_read[u8](p, i)
        out.push(if b < 0x80u8 { b.to_char() } else { 0xFFFDu32.try_to_char().unwrap() })
    }
    out
}

fn __collect_args() -> List[String] {
    let n = __io_argc()
    var out = List[String].with_capacity(n)
    var i: usize = 0usize
    while i < n {
        out.push(__io_arg(__io_argv_at(i)))
        i += 1usize
    }
    out
}

fn __env_var(name: Str) -> Option[String] {
    let key = CString.from_str(name)
    let found = unsafe { getenv(key.as_ptr()) }
    if found.is_null() { None } else { Some(unsafe { cstr_to_string(found) }) }
}

fn __utc_now() -> DateTime {
    var now: Array[i64, 2] = [0, 0]
    let _ = unsafe { clock_gettime(0i32, ptr_of(&now).cast[i64]()) }
    DateTime(secs: now[0], nanos: now[1].wrapping_to_u32())
}

/// Fills it with what nobody can guess. It cannot fail on a system that works.
fn __fill_random(to: *u8, count: usize) {
    var at = 0usize
    while at < count {
        // It gives at most this much at once.
        let n = if count - at > 256usize { 256usize } else { count - at }
        if unsafe { getentropy(__ptr_offset[u8](to, at), n) } != 0i32 { __abort("the system has no random numbers") }
        at += n
    }
}

fn __path_separates(b: u8) -> bool { b == 47u8 }

fn __path_separator() -> char { '/' }

fn __path_prefix(p: Slice[u8]) -> usize { 0usize }

fn __path_is_absolute(p: Slice[u8]) -> bool { p.len() > 0usize && p[0usize] == 47u8 }
