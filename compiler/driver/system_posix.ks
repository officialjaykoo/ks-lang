// What `System` needs on every system but Windows. The numbers and records that are not the same everywhere are in `system_linux.ks`.

use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn getenv(name: *u8) -> *u8
extern "C" fn unsetenv(name: *u8) -> i32
extern "C" fn setenv(name: *u8, value: *u8, replaces: i32) -> i32
extern "C" fn access(path: *u8, mode: i32) -> i32
extern "C" fn _exit(code: i32) -> ()
extern "C" fn fflush(file: *u8) -> i32
extern "C" fn getpid() -> i32
extern "C" fn fork() -> i32
extern "C" fn execvp(program: *u8, args: **u8) -> i32
extern "C" fn waitpid(process: i32, status: *i32, how: i32) -> i32
extern "C" fn pipe(ends: *i32) -> i32
extern "C" fn read(file: i32, to: *u8, room: usize) -> isize
extern "C" fn write(file: i32, from: *u8, count: usize) -> isize
extern "C" fn creat(path: *u8, mode: u32) -> i32
extern "C" fn dup2(from: i32, to: i32) -> i32
extern "C" fn close(file: i32) -> i32
extern "C" fn fcntl(file: i32, what: i32, value: i32) -> i32
extern "C" fn getcwd(made: *u8, size: usize) -> *u8
extern "C" fn mkdir(path: *u8, mode: u32) -> i32
extern "C" fn rmdir(path: *u8) -> i32
extern "C" fn unlink(path: *u8) -> i32
extern "C" fn utime(path: *u8, times: *u8) -> i32
extern "C" fn rename(from: *u8, to: *u8) -> i32
extern "C" fn chmod(path: *u8, mode: u32) -> i32

// `F_SETFD` and `FD_CLOEXEC`.
comptime let SET_FLAGS: i32 = 2
comptime let ENDS_AT_START: i32 = 1
// `X_OK`.
comptime let CAN_RUN: i32 = 1
// The rights of a new file, 600 in octal, and of a new folder, 777.
comptime let OWN: u32 = 384
comptime let ALL: u32 = 511

pub fn variable(name: Str) -> Option[String] {
    let text = CString.from_str(name)
    // SAFETY: C strings, copied before anything can change them.
    unsafe {
        let found = getenv(text.as_ptr())
        if found.is_null() { None } else { Some(cstr_to_string(found)) }
    }
}

pub fn unset(name: Str) {
    let text = CString.from_str(name)
    unsafe { let _ = unsetenv(text.as_ptr()) }
}

pub fn set(name: Str, value: Str) {
    let (at, text) = (CString.from_str(name), CString.from_str(value))
    unsafe { let _ = setenv(at.as_ptr(), text.as_ptr(), 1) }
}

pub fn find_program(name: Str) -> Option[String] {
    let all = variable("PATH")?
    for folder in all.split(":") {
        if !folder.starts_with("/") { continue }
        let path = inside(folder, name)
        let text = CString.from_str(path.as_str())
        if unsafe { access(text.as_ptr(), CAN_RUN) } == 0 { return Some(path) }
    }
    None
}

pub fn process() -> i32 {
    unsafe { getpid() }
}

pub fn exit(code: i32) {
    unsafe {
        let _ = fflush(Ptr[u8].null())
        _exit(code)
    }
}

pub fn inside(folder: Str, name: Str) -> String {
    f"{folder}/{name}".to_string()
}

pub fn temporary_folder() -> String {
    let found = variable("TMPDIR").unwrap_or(String.new())
    if found.is_empty() { "/tmp".to_string() } else { found }
}

// Runs a program, and gives its exit code, or the number of the signal that ended it below 0. What it prints goes to the file `path`, if
// that is not empty, and its errors too with `takes_errors`.
pub fn run(program: Str, args: List[String], path: Str, takes_errors: bool) -> Option[i32] {
    let (name, file) = (CString.from_str(program), CString.from_str(path))
    var texts = List[CString].with_capacity(args.len())
    for arg in args { texts.push(CString.from_str(arg.as_str())) }
    var all = List[*u8].with_capacity(args.len() + 2)
    all.push(name.as_ptr())
    for text in texts { all.push(text.as_ptr()) }
    let ends = List[i32].filled(2, 0)
    let status = List[i32].filled(1, 0)
    // SAFETY: the list ends with a null, and all of it is there before the process has a copy, which only makes calls that are allowed in one.
    unsafe {
        all.push(Ptr[u8].null())
        let _ = fflush(Ptr[u8].null())
        // The copy says through a pipe that the program did not start. If it does, the system closes the pipe.
        if pipe(ends.as_ptr()) != 0 { return None }
        let (from, to) = (ends[checked 0], ends[checked 1])
        let _ = fcntl(from, SET_FLAGS, ENDS_AT_START)
        let _ = fcntl(to, SET_FLAGS, ENDS_AT_START)
        let copy = fork()
        if copy == 0 {
            if !path.is_empty() {
                let out = creat(file.as_ptr(), OWN)
                let _ = dup2(out, 1)
                if takes_errors { let _ = dup2(out, 2) }
                let _ = close(out)
            }
            let _ = execvp(name.as_ptr(), all.as_ptr())
            let _ = write(to, name.as_ptr(), 1)
            _exit(127)
        }
        let _ = close(to)
        let failed = copy < 0 || read(from, status.as_ptr().cast[u8](), 1) == 1
        let _ = close(from)
        if copy < 0 { return None }
        while waitpid(copy, status.as_ptr(), 0) < 0 {}
        if failed { return None }
        let of = status[checked 0]
        let signal = of & 127
        Some(if signal != 0 { 0 - signal } else { of >> 8 & 255 })
    }
}

pub fn exit_text(code: i32) -> String {
    if code >= 0 { return f"exit status: {code}".to_string() }
    let name = match 0 - code {
        4 => " (SIGILL)",
        5 => " (SIGTRAP)",
        6 => " (SIGABRT)",
        8 => " (SIGFPE)",
        9 => " (SIGKILL)",
        11 => " (SIGSEGV)",
        15 => " (SIGTERM)",
        _ => "",
    }
    f"signal: {0 - code}{name}".to_string()
}

pub fn full_path(path: Str) -> String {
    if path.starts_with("/") { return path.to_string() }
    let made = List[u8].filled(4096, 0)
    // SAFETY: the list has room for so many bytes.
    unsafe { if getcwd(made.as_ptr(), 4096).is_null() { path.to_string() } else { inside(cstr_to_string(made.as_ptr()).as_str(), path) } }
}

pub fn make_folder(path: Str) {
    let text = CString.from_str(path)
    unsafe { let _ = mkdir(text.as_ptr(), ALL) }
}

pub fn remove_folder(path: Str) {
    let text = CString.from_str(path)
    unsafe { let _ = rmdir(text.as_ptr()) }
}

pub fn touch(path: Str) {
    let text = CString.from_str(path)
    unsafe { let _ = utime(text.as_ptr(), Ptr[u8].null()) }
}

pub fn remove(path: Str) {
    let text = CString.from_str(path)
    unsafe { let _ = unlink(text.as_ptr()) }
}

pub fn move_file(from: Str, to: Str) -> bool {
    let (one, two) = (CString.from_str(from), CString.from_str(to))
    unsafe { rename(one.as_ptr(), two.as_ptr()) == 0 }
}

pub fn read_stdin(max_bytes: usize) -> List[u8] {
    let cap = if max_bytes > 65536 { 65536usize } else if max_bytes == 0 { 1usize } else { max_bytes }
    var buf = List[u8].filled(cap, 0)
    let n = unsafe { read(0, buf.as_ptr(), cap) }
    if n <= 0 { return List[u8].new() }
    buf.truncate(n.wrapping_to_usize())
    buf
}

pub fn write_stdout(data: Slice[u8]) -> bool {
    var at = 0usize
    while at < data.len() {
        let n = unsafe { write(1, data.as_ptr().offset(at.wrapping_to_isize()), data.len() - at) }
        if n <= 0 { return false }
        at += n.wrapping_to_usize()
    }
    true
}

pub fn set_readonly(path: Str) {
    let text = CString.from_str(path)
    unsafe { let _ = chmod(text.as_ptr(), 292) }
}
