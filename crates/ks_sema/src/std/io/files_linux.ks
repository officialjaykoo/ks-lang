// What `files_posix.ks` and `command_posix.ks` need of Linux.

extern "C" fn statx(dir: i32, path: *u8, flags: i32, wanted: u32, made: *u8) -> i32
extern "C" fn pipe2(ends: *i32, flags: i32) -> i32

/// The same file with another number that is at least `least`, which other programs do not inherit (`F_DUPFD_CLOEXEC`).
fn __file_again(file: i32, least: i32) -> i32 { unsafe { fcntl(file, 1030i32, least) } }

/// Where it is read and where it is written. Other programs inherit neither (`O_CLOEXEC`).
fn __file_pipe() -> Result[(i32, i32), IoError] {
    var ends: Array[i32, 2] = [0i32, 0i32]
    __file_check(unsafe { pipe2(ptr_of(&ends).cast[i32](), 0x80000i32) })?
    Ok((ends[0], ends[1]))
}

/// A `statx` is the same on every CPU, which a `stat` is not.
fn __stat_from(dir: i32, path: *u8, flags: i32) -> Result[FileStat, IoError] {
    var info: Array[u64, 32] = Array.filled(0u64)
    // `STATX_BASIC_STATS`.
    __file_check(unsafe { statx(dir, path, flags, 0x7FFu32, ptr_of(&info).cast[u8]()) })?
    // The kind is in the half at byte 28, the size at 40, and the time of the last change at 112, whose nanoseconds have 32 bits.
    let kind = (info[3] >> 32u64) & 0xF000u64
    Ok(FileStat(size: info[5], is_dir: kind == 0x4000u64, modified: DateTime(secs: info[14].wrapping_to_i64(), nanos: info[15].wrapping_to_u32())))
}

/// `AT_EMPTY_PATH`: the file itself.
fn __file_stat(file: usize) -> Result[FileStat, IoError] {
    let nothing = CString.from_str("")
    __stat_from(file.wrapping_to_i32(), nothing.as_ptr(), 0x1000i32)
}

/// Of what a link leads to, or with `AT_SYMLINK_NOFOLLOW` of the link. -100: from the current folder.
fn __stat_with(path: Str, follows: bool) -> Result[FileStat, IoError] {
    let name = __path_c(path)?
    __stat_from(-100i32, name.as_ptr(), if follows { 0i32 } else { 0x100i32 })
}

fn __stat(path: Str) -> Result[FileStat, IoError] { __stat_with(path, true) }

/// Where a `dirent` has its name. The byte in front is the kind.
fn __entry_name() -> usize { 19usize }

/// `None` if the file system does not say it here.
fn __entry_is_dir(entry: *u8) -> Option[bool] {
    let kind = __ptr_read[u8](entry, 18usize)
    if kind == 0u8 { None } else { Some(kind == 4u8) }
}

/// The variables that this program has got, each `NAME=value` with a 0 behind it.
fn __env_start() -> Result[List[u8], IoError] { __io_read_file("/proc/self/environ") }
