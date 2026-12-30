// What `System` needs on every system but Windows. The numbers and records that are not the same everywhere are in
// `system_linux.ks` and `system_macos.ks`.

use driver.system.FileInfo
use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn getenv(name: *u8) -> *u8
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
extern "C" fn opendir(path: *u8) -> *u8
extern "C" fn readdir(folder: *u8) -> *u8
extern "C" fn closedir(folder: *u8) -> i32
extern "C" fn stat(path: *u8, made: *u8) -> i32
extern "C" fn setrlimit(what: i32, limit: *u64) -> i32
extern "C" fn getrlimit(what: i32, limit: *u64) -> i32
extern "C" fn rename(from: *u8, to: *u8) -> i32

// `F_SETFD` and `FD_CLOEXEC`.
comptime let SET_FLAGS: i32 = 2
comptime let ENDS_AT_START: i32 = 1
// The rights of a new file, 600 in octal, and of a new folder, 777.
comptime let OWN: u32 = 384
comptime let ALL: u32 = 511
// `S_IFMT` and `S_IFREG`.
comptime let KIND: u32 = 0xF000
comptime let IS_FILE: u32 = 0x8000
// `RLIMIT_STACK`.
comptime let STACK: i32 = 3
// Some passes of LLVM are recursive, and so is the compiler. On Windows the linker is told the same: see `base_cases.cpp`.
pub comptime let STACK_SIZE: u64 = 67108864

// Where the name is in a `dirent`, and in a `stat` the mode, as a number of 32 bits, the size of the file, and when it was written, as ones of 64.
@derive(Copy)
pub type Places {
    pub name: isize,
    pub mode: isize,
    pub size: usize,
    pub written: usize,
}

// More than a `stat` has on any system, in numbers of 64 bits.
comptime let STAT: usize = 32

// Lets the stack of this thread grow up to `STACK_SIZE`, if the system allows so much.
pub fn raise_stack() {
    let limit = List[u64].filled(2, 0)
    // SAFETY: a limit has two numbers.
    unsafe {
        if getrlimit(STACK, limit.as_ptr()) == 0 && limit[checked 0] < STACK_SIZE {
            let most = limit[checked 1]
            limit.as_ptr().write(if most < STACK_SIZE { most } else { STACK_SIZE })
            let _ = setrlimit(STACK, limit.as_ptr())
        }
    }
}

pub fn files_in(folder: Str, places: Places) -> List[FileInfo] {
    var made = List[FileInfo].new()
    let path = CString.from_str(folder)
    let found = List[u64].filled(STAT, 0)
    // SAFETY: the system writes no more than such a record, a name ends with a 0, and the folder is closed once.
    unsafe {
        let search = opendir(path.as_ptr())
        if search.is_null() { return made }
        loop {
            let entry = readdir(search)
            if entry.is_null() { break }
            let name = cstr_to_string(entry.offset(places.name))
            let whole = CString.from_str(inside(folder, name.as_str()).as_str())
            if stat(whole.as_ptr(), found.as_ptr().cast[u8]()) != 0 { continue }
            let mode = found.as_ptr().cast[u32]().offset(places.mode).read()
            if mode & KIND == IS_FILE { made.push(FileInfo(name: name, size: found[checked places.size], written: found[checked places.written])) }
        }
        let _ = closedir(search)
    }
    made
}

pub fn variable(name: Str) -> Option[String] {
    let text = CString.from_str(name)
    // SAFETY: C strings, copied before anything can change them.
    unsafe {
        let found = getenv(text.as_ptr())
        if found.is_null() { None } else { Some(cstr_to_string(found)) }
    }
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

// Runs a program, and gives its exit code, or the number of the signal that ended it below 0. All that it prints goes to the file `path`, if
// that is not empty.
pub fn run(program: Str, args: List[String], path: Str) -> Option[i32] {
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
                let _ = dup2(out, 2)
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
