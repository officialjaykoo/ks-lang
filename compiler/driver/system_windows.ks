// `System` for Windows, with its own API and UCRT.

use code.target.SystemKind
use driver.system.FileInfo
use driver.system.System
use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn getenv(name: *u8) -> *u8
extern "C" fn _putenv(text: *u8) -> i32
extern "C" fn GetFileAttributesA(path: *u8) -> u32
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

// `MOVEFILE_REPLACE_EXISTING`, `FILE_ATTRIBUTE_DIRECTORY`, and the size of a `WIN32_FIND_DATAA`.
comptime let REPLACES: u32 = 1
// `_O_WRONLY | _O_CREAT | _O_TRUNC | _O_BINARY`.
comptime let FOR_OUTPUT: i32 = 0x8301
comptime let IS_FOLDER: u32 = 16
// `FILE_ATTRIBUTE_REPARSE_POINT`.
comptime let IS_LINK: u32 = 1024
comptime let FOUND: usize = 320

// What a program prints goes into a file, and its errors too with `takes_errors`.
fn run_into_file(os: Windows, program: Str, args: List[String], path: Str, takes_errors: bool) -> Option[i32] {
    let name = CString.from_str(path)
    // SAFETY: the two numbers of the C runtime for printing get back what they had.
    unsafe {
        let file = _open(name.as_ptr(), FOR_OUTPUT, 384)
        if file < 0 { return None }
        let _ = fflush(Ptr[u8].null())
        let (out, errors) = (_dup(1), _dup(2))
        let _ = _dup2(file, 1)
        if takes_errors { let _ = _dup2(file, 2) }
        let code = os.run(program, args)
        let _ = _dup2(out, 1)
        let _ = _dup2(errors, 2)
        let _ = _close(out)
        let _ = _close(errors)
        let _ = _close(file)
        code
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

// What is in a folder: the files with 0 for `wanted`, or with `IS_FOLDER` the folders that are no links to others.
fn entries(folder: Str, wanted: u32) -> List[FileInfo] {
    var made = List[FileInfo].new()
    let pattern = CString.from_str(f"{folder}\\*".to_string().as_str())
    let found = List[u32].filled(FOUND / 4, 0)
    // SAFETY: the system writes no more than such a record, whose name ends with a 0, and the search is closed once.
    unsafe {
        let data = found.as_ptr().cast[u8]()
        let search = FindFirstFileA(pattern.as_ptr(), data)
        if search.addr() == 0xFFFF_FFFF_FFFF_FFFF { return made }
        loop {
            let flags = found[checked 0]
            if flags & IS_FOLDER == wanted && (wanted == 0 || flags & IS_LINK == 0) {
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

pub type Windows {
    pub tag: u8,
}

impl System for Windows {
    fn kind(self) -> SystemKind { SystemKind.Windows }

    fn ending(self) -> Str { ".exe" }

    fn linked(self) -> Str { "-lsynchronization -lws2_32 -Wl,--no-insert-timestamp" }

    fn linkers(self) -> Str { "clang" }

    // `lib`, next to a released `ksc`.
    fn own_libraries(self) -> Option[String] {
        let path = self.own_path()
        var end = 0usize
        for (i, byte) in path.as_bytes().iter().enumerate() { if byte == 92 { end = i } }
        let folder = f"{path.as_str()[checked ..end]}\\lib".to_string()
        if entries(folder.as_str(), 0).iter().any(fn(file) => file.name.as_str() == "crt2.o") { Some(folder) } else { None }
    }

    fn exit_text(self, code: i32) -> String {
        if code < 0 { f"exit code: 0x{code.wrapping_to_u32():08x}".to_string() } else { f"exit code: {code}".to_string() }
    }

    fn inside(self, folder: Str, name: Str) -> String {
        f"{folder}\\{name}".to_string()
    }

    fn program_in(self, folder: Str, name: Str) -> String {
        f"{folder}\\{name}.exe".to_string()
    }

    fn temporary_folder(self) -> String {
        self.variable("TEMP").unwrap_or(".".to_string())
    }

    fn cache_folder(self) -> Option[String] {
        let found = self.variable("LOCALAPPDATA")?
        if found.is_empty() { None } else { Some(found) }
    }

    fn variable(self, name: Str) -> Option[String] {
        let text = CString.from_str(name)
        // SAFETY: C strings, copied before anything can change them.
        unsafe {
            let found = getenv(text.as_ptr())
            if found.is_null() { None } else { Some(cstr_to_string(found)) }
        }
    }

    fn run(self, program: Str, args: List[String]) -> Option[i32] {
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

    fn run_into(self, program: Str, args: List[String], path: Str) -> Option[i32] { run_into_file(self, program, args, path, true) }

    fn run_for_output(self, program: Str, args: List[String], path: Str) -> Option[i32] { run_into_file(self, program, args, path, false) }

    fn find_program(self, name: Str) -> Option[String] {
        let all = self.variable("PATH")?
        for part in all.split(";") {
            let folder = part.replaced("\"", "")
            // Only from a drive or a server on.
            if !folder.contains(":") && !folder.starts_with("\\\\") { continue }
            let path = self.program_in(folder.as_str(), name)
            let text = CString.from_str(path.as_str())
            // Without a file it has all bits.
            if unsafe { GetFileAttributesA(text.as_ptr()) } & IS_FOLDER == 0 { return Some(path) }
        }
        None
    }

    // The C runtime keeps the variables for `getenv` and those of the system the same.
    fn unset(self, name: Str) {
        let text = CString.from_str(f"{name}=".to_string().as_str())
        unsafe { let _ = _putenv(text.as_ptr()) }
    }

    fn process(self) -> i32 {
        unsafe { _getpid() }
    }

    // Errors are written as they are, without another end for each line.
    fn start(self) {
        unsafe { let _ = _setmode(2, 0x8000) }
    }

    fn own_path(self) -> String {
        var made = List[u8].filled(4096, 0)
        // SAFETY: the list has room for so many bytes, and its last one stays 0.
        unsafe {
            let _ = GetModuleFileNameA(Ptr[u8].null(), made.as_ptr(), 4095)
            cstr_to_string(made.as_ptr())
        }
    }

    fn full_path(self, path: Str) -> String {
        let text = CString.from_str(path)
        var made = List[u8].filled(4096, 0)
        // SAFETY: the list has room for so many bytes, and its last one stays 0.
        unsafe { if _fullpath(made.as_ptr(), text.as_ptr(), 4095).is_null() { path.to_string() } else { cstr_to_string(made.as_ptr()) } }
    }

    fn make_folder(self, path: Str) {
        let text = CString.from_str(path)
        unsafe { let _ = _mkdir(text.as_ptr()) }
    }

    fn remove_folder(self, path: Str) {
        let text = CString.from_str(path)
        unsafe { let _ = _rmdir(text.as_ptr()) }
    }

    fn touch(self, path: Str) {
        let text = CString.from_str(path)
        unsafe { let _ = _utime(text.as_ptr(), Ptr[u8].null()) }
    }

    fn remove(self, path: Str) {
        let text = CString.from_str(path)
        unsafe { let _ = DeleteFileA(text.as_ptr()) }
    }

    fn rename(self, from: Str, to: Str) -> bool {
        let (one, two) = (CString.from_str(from), CString.from_str(to))
        unsafe { MoveFileExA(one.as_ptr(), two.as_ptr(), REPLACES) != 0 }
    }

    fn files_in(self, folder: Str) -> List[FileInfo] { entries(folder, 0) }

    fn folders_in(self, folder: Str) -> List[String] {
        var made = List[String].new()
        for of in entries(folder, IS_FOLDER).into_iter() { if of.name.as_str() != "." && of.name.as_str() != ".." { made.push(of.name.clone()) } }
        made
    }

    fn exit(self, code: i32) {
        unsafe {
            let _ = fflush(Ptr[u8].null())
            _exit(code)
        }
    }
}
