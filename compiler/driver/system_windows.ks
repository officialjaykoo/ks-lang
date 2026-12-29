// What the compiler needs of Windows and std does not have: other programs, the variables around it, and how to end.

use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn getenv(name: *u8) -> *u8
extern "C" fn _spawnvp(mode: i32, program: *u8, args: **u8) -> isize
extern "C" fn _exit(code: i32) -> ()
extern "C" fn fflush(file: *u8) -> i32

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
    var all = List[*u8].new()
    for text in texts { all.push(text.as_ptr()) }
    // SAFETY: the list ends with a null, and all texts live until the program is done.
    unsafe {
        all.push(Ptr[u8].null())
        let _ = fflush(Ptr[u8].null())
        let code = _spawnvp(0, name.as_ptr(), all.as_ptr())
        if code == -1 { None } else { Some(code.wrapping_to_i32()) }
    }
}

// Ends the compiler at once, without freeing what the system frees anyway.
pub fn exit(code: i32) {
    unsafe {
        let _ = fflush(Ptr[u8].null())
        _exit(code)
    }
}
