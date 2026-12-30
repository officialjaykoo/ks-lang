// What `files.ks`, `path.ks` and a few methods of `Io` need of Windows. Its functions with a `W` take UTF-16.

extern "C" fn _wfopen(path: *u16, mode: *u16) -> *u8
extern "C" fn GetLastError() -> u32
extern "C" fn MultiByteToWideChar(code_page: u32, flags: u32, from: *u8, count: i32, to: *u16, room: i32) -> i32
extern "C" fn WideCharToMultiByte(code_page: u32, flags: u32, from: *u16, count: i32, to: *u8, room: i32, other: *u8, used: *i32) -> i32
extern "C" fn CreateFileW(path: *u16, access: u32, share: u32, security: *u8, how: u32, flags: u32, like: *u8) -> usize
extern "C" fn ReadFile(file: usize, to: *u8, room: u32, n: *u32, op: *u8) -> i32
extern "C" fn WriteFile(file: usize, from: *u8, count: u32, n: *u32, op: *u8) -> i32
extern "C" fn GetFileInformationByHandle(file: usize, info: *u8) -> i32
extern "C" fn GetFileAttributesExW(path: *u16, level: i32, info: *u8) -> i32
extern "C" fn GetFileAttributesW(path: *u16) -> u32
extern "C" fn CreateDirectoryW(path: *u16, security: *u8) -> i32
extern "C" fn RemoveDirectoryW(path: *u16) -> i32
extern "C" fn DeleteFileW(path: *u16) -> i32
extern "C" fn MoveFileExW(from: *u16, to: *u16, flags: u32) -> i32
extern "C" fn FindFirstFileW(pattern: *u16, found: *u8) -> usize
extern "C" fn FindNextFileW(search: usize, found: *u8) -> i32
extern "C" fn FindClose(search: usize) -> i32
extern "C" fn GetCommandLineW() -> *u16
extern "C" fn GetEnvironmentVariableW(name: *u16, to: *u16, room: u32) -> u32
extern "C" fn GetSystemTimePreciseAsFileTime(time: *u64)
extern "C" fn SystemFunction036(to: *u8, count: u32) -> u8

/// What went wrong in the last call of this thread.
@cold
fn __file_error() -> IoError {
    match unsafe { GetLastError() } {
        2u32 => IoError.NotFound,
        3u32 => IoError.NotFound,
        5u32 => IoError.PermissionDenied,
        // Another program has it open, and does not share it.
        32u32 => IoError.PermissionDenied,
        80u32 => IoError.AlreadyExists,
        183u32 => IoError.AlreadyExists,
        _ => IoError.Failed,
    }
}

fn __file_check(status: i32) -> Result[(), IoError] { if status != 0i32 { Ok(()) } else { Err(__file_error()) } }

/// UTF-16 with a 0 at its end. A text with a 0 in it is no name: the system would take what is before it.
fn __wide(text: Str) -> Result[List[u16], IoError] {
    let n = text.byte_len()
    if n > 0x3FFF_FFFFusize || __bytes_find(__str_raw_ptr(text), 0usize, n, 0u8) < n { return Err(IoError.Failed) }
    var made = List[u16].with_capacity(n + 1usize)
    if n > 0usize {
        let count = n.wrapping_to_i32()
        // 65001 is UTF-8, and 8 makes anything else an error. That is text of the C library, in the code page of the system.
        var got = unsafe { MultiByteToWideChar(65001u32, 8u32, __str_raw_ptr(text), count, made.ptr, count) }
        if got == 0i32 { got = unsafe { MultiByteToWideChar(0u32, 0u32, __str_raw_ptr(text), count, made.ptr, count) } }
        if got <= 0i32 { return Err(__file_error()) }
        made.len = got.wrapping_to_usize()
    }
    made.push(0u16)
    Ok(made)
}

/// The text of `n` units. One that is no UTF-16, which names of files can be, gets a U+FFFD there.
fn __text_of_wide(from: *u16, n: usize) -> String {
    var made = List[u8].with_capacity(3usize * n)
    if n > 0usize {
        let got = unsafe { WideCharToMultiByte(65001u32, 0u32, from, n.wrapping_to_i32(), made.ptr, (3usize * n).wrapping_to_i32(), Ptr[u8].null(), Ptr[i32].null()) }
        made.len = got.wrapping_to_usize()
    }
    String(buf: move made)
}

fn __io_fopen(path: Str, mode: Str) -> Result[*u8, IoError] {
    let (name, how) = (__wide(path)?, __wide(mode)?)
    let file = unsafe { _wfopen(name.ptr, how.ptr) }
    if file.is_null() { Err(__io_error()) } else { Ok(file) }
}

/// `how` is 0 to read, 1 for a new file or an empty one, 2 to change one, and 3 to add to the end of one.
fn __file_open(path: Str, how: u32) -> Result[File, IoError] {
    let name = __wide(path)?
    let access = if how == 0u32 { 0x8000_0000u32 } else if how == 3u32 { 4u32 } else { 0xC000_0000u32 }
    let what = if how == 1u32 { 2u32 } else if how == 3u32 { 4u32 } else { 3u32 }
    let handle = unsafe { CreateFileW(name.ptr, access, 7u32, Ptr[u8].null(), what, 0x80u32, Ptr[u8].null()) }
    if handle == !0usize { Err(__file_error()) } else { Ok(File(handle: handle, pos: if how == 3u32 { !0u64 } else { 0u64 })) }
}

/// An `OVERLAPPED` that only says where in the file. All bits set is its end, for a write.
fn __file_place(pos: u64) -> Array[u64, 4] { [0u64, 0u64, pos, 0u64] }

fn __file_len(n: usize) -> u32 { if n > 0x4000_0000usize { 0x4000_0000u32 } else { n.wrapping_to_u32() } }

fn __file_read(file: usize, to: *u8, room: usize, pos: u64) -> Result[usize, IoError] {
    var place = __file_place(pos)
    var n = 0u32
    if unsafe { ReadFile(file, to, __file_len(room), ptr_of(&n), ptr_of(&place).cast[u8]()) } == 0i32 {
        let code = unsafe { GetLastError() }
        // The end of the file, or of a pipe that the other side has closed.
        if code != 38u32 && code != 109u32 { return Err(__file_error()) }
        return Ok(0usize)
    }
    Ok(n.to_usize())
}

fn __file_write(file: usize, from: *u8, count: usize, pos: u64) -> Result[usize, IoError] {
    var place = __file_place(pos)
    var n = 0u32
    __file_check(unsafe { WriteFile(file, from, __file_len(count), ptr_of(&n), ptr_of(&place).cast[u8]()) })?
    Ok(n.to_usize())
}

fn __file_close(file: usize) { let _ = unsafe { CloseHandle(__at(file)) } }

/// The system counts steps of 100 nanoseconds since 1601.
fn __date_of_ticks(ticks: u64) -> DateTime {
    let since = ticks.wrapping_to_i64() - 116444736000000000
    let secs = (if since >= 0 { since } else { since - 9999999 }) / 10000000
    DateTime(secs: secs, nanos: ((since - secs * 10000000) * 100).wrapping_to_u32())
}

/// `low` and `high` are the places of two halves.
fn __two_halves(info: *u32, low: usize, high: usize) -> u64 { __ptr_read[u32](info, low).to_u64() | (__ptr_read[u32](info, high).to_u64() << 32u64) }

fn __file_stat(file: usize) -> Result[FileStat, IoError] {
    var info: Array[u32, 14] = Array.filled(0u32)
    __file_check(unsafe { GetFileInformationByHandle(file, ptr_of(&info).cast[u8]()) })?
    let at = ptr_of(&info).cast[u32]()
    Ok(FileStat(size: __two_halves(at, 9usize, 8usize), is_dir: info[0] & 16u32 != 0u32, modified: __date_of_ticks(__two_halves(at, 5usize, 6usize))))
}

fn __stat(path: Str) -> Result[FileStat, IoError] {
    let name = __wide(path)?
    var info: Array[u32, 10] = Array.filled(0u32)
    __file_check(unsafe { GetFileAttributesExW(name.ptr, 0i32, ptr_of(&info).cast[u8]()) })?
    let at = ptr_of(&info).cast[u32]()
    Ok(FileStat(size: __two_halves(at, 8usize, 7usize), is_dir: info[0] & 16u32 != 0u32, modified: __date_of_ticks(__two_halves(at, 5usize, 6usize))))
}

fn __exists(path: Str) -> bool {
    match __wide(path) {
        Ok(name) => unsafe { GetFileAttributesW(name.ptr) } != !0u32,
        Err(_) => false,
    }
}

fn __make_dir(path: Str) -> Result[(), IoError] {
    let name = __wide(path)?
    __file_check(unsafe { CreateDirectoryW(name.ptr, Ptr[u8].null()) })
}

fn __remove_dir(path: Str) -> Result[(), IoError] {
    let name = __wide(path)?
    __file_check(unsafe { RemoveDirectoryW(name.ptr) })
}

fn __remove_file(path: Str) -> Result[(), IoError] {
    let name = __wide(path)?
    __file_check(unsafe { DeleteFileW(name.ptr) })
}

fn __rename(from: Str, to: Str) -> Result[(), IoError] {
    let (old, new) = (__wide(from)?, __wide(to)?)
    // 1: a file that is there is replaced, as everywhere else.
    __file_check(unsafe { MoveFileExW(old.ptr, new.ptr, 1u32) })
}

fn __read_dir(path: Str) -> Result[List[DirEntry], IoError] {
    let pattern = Path.joined(path, "*")
    let name = __wide(pattern.as_str())?
    // A `WIN32_FIND_DATAW`: the flags at 0, and the name at 44.
    var found: Array[u64, 74] = Array.filled(0u64)
    let data = ptr_of(&found).cast[u8]()
    let search = unsafe { FindFirstFileW(name.ptr, data) }
    if search == !0usize { return Err(__file_error()) }
    var all = List[DirEntry].new()
    loop {
        let text = __ptr_offset[u8](data, 44usize).cast[u16]()
        var n = 0usize
        while n < 260usize && __ptr_read[u16](text, n) != 0u16 { n += 1usize }
        // Not the folder itself and the one above.
        let is_dot = n > 0usize && __ptr_read[u16](text, 0usize) == 46u16 && (n == 1usize || (n == 2usize && __ptr_read[u16](text, 1usize) == 46u16))
        if !is_dot { all.push(DirEntry(name: __text_of_wide(text, n), is_dir: __ptr_read[u32](data.cast[u32](), 0usize) & 16u32 != 0u32)) }
        if unsafe { FindNextFileW(search, data) } == 0i32 { break }
    }
    // 18: there are no more.
    let is_done = unsafe { GetLastError() } == 18u32
    let _ = unsafe { FindClose(search) }
    if is_done { Ok(all) } else { Err(IoError.Failed) }
}

/// The arguments of this program. The C library has them only in the code page of the system, which lacks most characters, so this takes the
/// line apart by the rules of that library: a `"` starts and ends a part in which spaces belong to the argument, and there `""` is one `"`.
/// Only in front of a `"` a `\` is special: two of them are one, and `\"` is a `"` of the argument. The name of the program knows no `\"`.
fn __collect_args() -> List[String] {
    let line = unsafe { GetCommandLineW() }
    var out = List[String].new()
    var one = List[u16].new()
    var at = 0usize
    loop {
        let is_program = out.is_empty()
        while !is_program && __is_wide_space(__ptr_read[u16](line, at)) { at += 1usize }
        if !is_program && __ptr_read[u16](line, at) == 0u16 { return out }
        one.clear()
        var is_quoted = false
        loop {
            let c = __ptr_read[u16](line, at)
            if c == 0u16 || (!is_quoted && __is_wide_space(c)) { break }
            at += 1usize
            if c == 34u16 {
                if is_quoted && !is_program && __ptr_read[u16](line, at) == 34u16 {
                    one.push(c)
                    at += 1usize
                } else {
                    is_quoted = !is_quoted
                }
            } else if c == 92u16 && !is_program {
                var count = 1usize
                while __ptr_read[u16](line, at) == 92u16 {
                    count += 1usize
                    at += 1usize
                }
                let is_special = __ptr_read[u16](line, at) == 34u16
                for _ in 0usize..(if is_special { count / 2usize } else { count }) { one.push(c) }
                if is_special && count % 2usize == 1usize {
                    one.push(34u16)
                    at += 1usize
                }
            } else {
                one.push(c)
            }
        }
        out.push(__text_of_wide(one.ptr, one.len))
    }
}

fn __is_wide_space(c: u16) -> bool { c == 32u16 || c == 9u16 }

fn __env_var(name: Str) -> Option[String] {
    let key = match __wide(name) {
        Ok(key) => key,
        Err(_) => return None,
    }
    var made = List[u16].with_capacity(256usize)
    loop {
        // An empty one gives 0 as well, but no error.
        let n = unsafe { __env_read(key.ptr, made.ptr, made.cap.wrapping_to_u32()) }
        if n < 0 { return None }
        let count = n.wrapping_to_usize()
        if count < made.cap { return Some(__text_of_wide(made.ptr, count)) }
        // It is the room that it needs then.
        made.reserve(count + 1usize)
    }
}

/// -1 if there is no such variable.
fn __env_read(name: *u16, to: *u16, room: u32) -> i64 {
    unsafe { SetLastError(0u32) }
    let n = unsafe { GetEnvironmentVariableW(name, to, room) }
    if n == 0u32 && unsafe { GetLastError() } == 203u32 { -1 } else { n.to_i64() }
}

extern "C" fn SetLastError(code: u32)

fn __utc_now() -> DateTime {
    var ticks = 0u64
    unsafe { GetSystemTimePreciseAsFileTime(ptr_of(&ticks)) }
    __date_of_ticks(ticks)
}

/// Fills it with what nobody can guess. It cannot fail on a system that works.
fn __fill_random(to: *u8, count: usize) {
    var at = 0usize
    while at < count {
        let n = __file_len(count - at)
        if unsafe { SystemFunction036(__ptr_offset[u8](to, at), n) } == 0u8 { __abort("the system has no random numbers") }
        at += n.to_usize()
    }
}

fn __path_separates(b: u8) -> bool { b == 47u8 || b == 92u8 }

fn __path_separator() -> char { '\\' }

/// How long `C:` or `\\server\share` in front is.
fn __path_prefix(p: Slice[u8]) -> usize {
    if p.len() >= 2usize && p[1usize] == 58u8 && ((p[0usize] | 32u8) >= 97u8 && (p[0usize] | 32u8) <= 122u8) { return 2usize }
    if p.len() < 3usize || !__path_separates(p[0usize]) || !__path_separates(p[1usize]) || __path_separates(p[2usize]) { return 0usize }
    var (at, names) = (2usize, 0usize)
    while at < p.len() {
        if __path_separates(p[at]) {
            names += 1usize
            if names == 2usize { break }
        }
        at += 1usize
    }
    at
}

/// `\a` depends on the current drive.
fn __path_is_absolute(p: Slice[u8]) -> bool {
    let n = __path_prefix(p)
    n > 2usize || (n == 2usize && p.len() > 2usize && __path_separates(p[2usize]))
}
