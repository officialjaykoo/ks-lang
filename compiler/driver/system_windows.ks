// What the compiler needs of Windows and std does not have: other programs, the variables around it, and how to end.

use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn getenv(name: *u8) -> *u8
extern "C" fn _spawnvp(mode: i32, program: *u8, args: **u8) -> isize
extern "C" fn _exit(code: i32) -> ()
extern "C" fn fflush(file: *u8) -> i32
extern "C" fn _getpid() -> i32
extern "C" fn _fullpath(made: *u8, path: *u8, size: usize) -> *u8
extern "C" fn _setmode(file: i32, mode: i32) -> i32
extern "C" fn _open(path: *u8, flags: i32, mode: i32) -> i32
extern "C" fn _dup(file: i32) -> i32
extern "C" fn _dup2(from: i32, to: i32) -> i32
extern "C" fn _close(file: i32) -> i32
extern "C" fn _mkdir(path: *u8) -> i32
extern "C" fn _rmdir(path: *u8) -> i32
extern "C" fn _utime(path: *u8, times: *u8) -> i32
extern "C" fn DeleteFileA(path: *u8) -> i32
extern "C" fn MoveFileExA(from: *u8, to: *u8, flags: u32) -> i32
extern "C" fn GetModuleFileNameA(module: *u8, path: *u8, size: u32) -> u32
extern "C" fn FindFirstFileA(pattern: *u8, found: *u8) -> *u8
extern "C" fn FindNextFileA(search: *u8, found: *u8) -> i32
extern "C" fn FindClose(search: *u8) -> i32

pub type FileInfo {
    pub name: String,
    pub size: u64,
    pub written: u64,
}

// `MOVEFILE_REPLACE_EXISTING`, `FILE_ATTRIBUTE_DIRECTORY`, and the size of a `WIN32_FIND_DATAA`.
comptime let REPLACES: u32 = 1
// `_O_WRONLY | _O_CREAT | _O_TRUNC | _O_BINARY`.
comptime let FOR_OUTPUT: i32 = 0x8301
comptime let IS_FOLDER: u32 = 16
comptime let FOUND: usize = 320

// What the names of programs end with, and what the linker is told beside the objects.
pub comptime let ENDING: Str = ".exe"
pub comptime let LINKED: Array[Str, 3] = ["-lsynchronization", "-lws2_32", "-Wl,--no-insert-timestamp"]

// The path of something in a folder.
pub fn inside(folder: Str, name: Str) -> String {
    f"{folder}\\{name}".to_string()
}

pub fn program_in(folder: Str, name: Str) -> String {
    f"{folder}\\{name}{ENDING}".to_string()
}

pub fn temporary_folder() -> String {
    variable("TEMP").unwrap_or(".".to_string())
}

// Where programs of this user keep what they can make again.
pub fn cache_folder() -> Option[String] {
    let found = variable("LOCALAPPDATA")?
    if found.is_empty() { None } else { Some(found) }
}

// The variable of the environment, or nothing if it is not there.
pub fn variable(name: Str) -> Option[String] {
    let text = CString.from_str(name)
    // SAFETY: C strings, copied before anything can change them.
    unsafe {
        let found = getenv(text.as_ptr())
        if found.is_null() { None } else { Some(cstr_to_string(found)) }
    }
}

// An argument as the C runtime of the other program reads it again.
fn quoted(arg: Str) -> String {
    var made = "\"".to_string()
    var slashes = 0usize
    for c in arg.chars() {
        if c == '\\' {
            slashes += 1
            continue
        }
        for _ in 0..if c == '"' { slashes * 2 + 1 } else { slashes } { made.push('\\') }
        slashes = 0
        made.push(c)
    }
    for _ in 0..slashes * 2 { made.push('\\') }
    made.push('"')
    made
}

// Runs a program with these arguments, waits for it, and gives its exit code, or nothing if it did not start.
pub fn run(program: Str, args: List[String]) -> Option[i32] {
    let name = CString.from_str(program)
    var texts = List[CString].new()
    let first = quoted(program)
    texts.push(CString.from_str(first.as_str()))
    for arg in args {
        let text = quoted(arg.as_str())
        texts.push(CString.from_str(text.as_str()))
    }
    var all = List[*u8].with_capacity(texts.len())
    for text in texts { all.push(text.as_ptr()) }
    // SAFETY: the list ends with a null, and all texts live until the program is done.
    unsafe {
        all.push(Ptr[u8].null())
        let _ = fflush(Ptr[u8].null())
        let code = _spawnvp(0, name.as_ptr(), all.as_ptr())
        if code == -1 { None } else { Some(code.wrapping_to_i32()) }
    }
}

// The same, with all that it prints in a file.
pub fn run_into(program: Str, args: List[String], path: Str) -> Option[i32] {
    let name = CString.from_str(path)
    // SAFETY: the two numbers of the C runtime for printing get back what they had.
    unsafe {
        let file = _open(name.as_ptr(), FOR_OUTPUT, 384)
        if file < 0 { return None }
        let _ = fflush(Ptr[u8].null())
        let (out, errors) = (_dup(1), _dup(2))
        let _ = _dup2(file, 1)
        let _ = _dup2(file, 2)
        let code = run(program, args)
        let _ = _dup2(out, 1)
        let _ = _dup2(errors, 2)
        let _ = _close(out)
        let _ = _close(errors)
        let _ = _close(file)
        code
    }
}

pub fn process() -> i32 {
    unsafe { _getpid() }
}

// Errors are written as they are, without another end for each line.
pub fn plain_errors() {
    unsafe { let _ = _setmode(2, 0x8000) }
}

// The file of this program.
pub fn own_path() -> String {
    var made = List[u8].filled(4096, 0)
    // SAFETY: the list has room for so many bytes, and its last one stays 0.
    unsafe {
        let _ = GetModuleFileNameA(Ptr[u8].null(), made.as_ptr(), 4095)
        cstr_to_string(made.as_ptr())
    }
}

// The path from the root on, or the same one if the system does not know.
pub fn full_path(path: Str) -> String {
    let text = CString.from_str(path)
    var made = List[u8].filled(4096, 0)
    // SAFETY: the list has room for so many bytes, and its last one stays 0.
    unsafe { if _fullpath(made.as_ptr(), text.as_ptr(), 4095).is_null() { path.to_string() } else { cstr_to_string(made.as_ptr()) } }
}

// With the last `\` or `/`.
pub fn folder_of(path: Str) -> String {
    var end = 0usize
    for (i, byte) in path.as_bytes().iter().enumerate() { if byte == 47 || byte == 92 { end = i + 1 } }
    path[checked ..end].to_string()
}

// The next five do nothing if the system does not let them.

pub fn make_folder(path: Str) {
    let text = CString.from_str(path)
    unsafe { let _ = _mkdir(text.as_ptr()) }
}

pub fn remove_folder(path: Str) {
    let text = CString.from_str(path)
    unsafe { let _ = _rmdir(text.as_ptr()) }
}

// The file was used now.
pub fn touch(path: Str) {
    let text = CString.from_str(path)
    unsafe { let _ = _utime(text.as_ptr(), Ptr[u8].null()) }
}

pub fn remove(path: Str) {
    let text = CString.from_str(path)
    unsafe { let _ = DeleteFileA(text.as_ptr()) }
}

// Also over another file. Says if it did.
pub fn rename(from: Str, to: Str) -> bool {
    let (one, two) = (CString.from_str(from), CString.from_str(to))
    unsafe { MoveFileExA(one.as_ptr(), two.as_ptr(), REPLACES) != 0 }
}

pub fn files_in(folder: Str) -> List[FileInfo] {
    var made = List[FileInfo].new()
    let pattern = CString.from_str(f"{folder}\\*".to_string().as_str())
    let found = List[u32].filled(FOUND / 4, 0)
    // SAFETY: the system writes no more than such a record, whose name ends with a 0, and the search is closed once.
    unsafe {
        let data = found.as_ptr().cast[u8]()
        let search = FindFirstFileA(pattern.as_ptr(), data)
        if search.addr() == 0xFFFF_FFFF_FFFF_FFFF { return made }
        loop {
            if found[checked 0] & IS_FOLDER == 0 {
                let written = found[checked 6].to_u64() << 32 | found[checked 5].to_u64()
                let size = found[checked 7].to_u64() << 32 | found[checked 8].to_u64()
                made.push(FileInfo(name: cstr_to_string(data.offset(44)), size: size, written: written))
            }
            if FindNextFileA(search, data) == 0 { break }
        }
        let _ = FindClose(search)
    }
    made
}

// Ends the compiler at once, without freeing what the system frees anyway.
pub fn exit(code: i32) {
    unsafe {
        let _ = fflush(Ptr[u8].null())
        _exit(code)
    }
}
