// `System` for Windows, with its own API and UCRT.

use code.target.SystemKind
use driver.system.FileInfo
use driver.system.System
use std.ffi.CString
use std.io.Command
use std.io.Path

extern "C" fn _putenv(text: *u8) -> i32
extern "C" fn _exit(code: i32) -> ()
extern "C" fn fflush(file: *u8) -> i32
extern "C" fn _getpid() -> i32
extern "C" fn _wfullpath(made: *u16, path: *u16, size: usize) -> *u16
extern "C" fn _setmode(file: i32, mode: i32) -> i32
extern "C" fn _wopen(path: *u16, flags: i32, mode: i32) -> i32
extern "C" fn _dup(file: i32) -> i32
extern "C" fn _dup2(from: i32, to: i32) -> i32
extern "C" fn _close(file: i32) -> i32
extern "C" fn MoveFileExW(from: *u16, to: *u16, flags: u32) -> i32
extern "C" fn _wutime(path: *u16, times: *u8) -> i32
extern "C" fn GetModuleFileNameW(module: *u8, path: *u16, size: u32) -> u32
extern "C" fn FindFirstFileW(pattern: *u16, found: *u8) -> usize
extern "C" fn FindNextFileW(search: usize, found: *u8) -> i32
extern "C" fn FindClose(search: usize) -> i32
extern "C" fn _read(file: i32, to: *u8, count: u32) -> i32
extern "C" fn _write(file: i32, from: *u8, count: u32) -> i32
extern "C" fn SetFileAttributesW(path: *u16, attrs: u32) -> i32
extern "C" fn WideCharToMultiByte(code_page: u32, flags: u32, from: *u16, count: i32, to: *u8, room: i32, other: *u8, used: *i32) -> i32

// `_O_WRONLY | _O_CREAT | _O_TRUNC | _O_BINARY`.
comptime let FOR_OUTPUT: i32 = 0x8301
// `FILE_ATTRIBUTE_DIRECTORY` and `FILE_ATTRIBUTE_REPARSE_POINT`, the size of a `WIN32_FIND_DATAW`, and the most units of a path.
comptime let IS_FOLDER: u32 = 16
comptime let IS_LINK: u32 = 1024
comptime let FOUND: usize = 592
comptime let LONGEST: usize = 32768

// What the functions with a `w` or `W` take: UTF-16 with a 0 at its end.
fn wide(text: Str) -> List[u16] {
    var made = List[u16].with_capacity(text.byte_len() + 1)
    for c in text.chars() {
        let n = c.to_u32()
        if n < 0x1_0000 {
            made.push(n.wrapping_to_u16())
        } else {
            made.push((0xD7C0 + (n >> 10)).wrapping_to_u16())
            made.push((0xDC00 + (n & 1023)).wrapping_to_u16())
        }
    }
    made.push(0)
    made
}

// The text of the units in front of a 0, of which there is one.
fn text_of(units: *u16) -> String {
    // SAFETY: with -1 it reads up to the 0. The first call gives the size, and the second writes no more.
    unsafe {
        let size = WideCharToMultiByte(65001, 0, units, -1, Ptr[u8].null(), 0, Ptr[u8].null(), Ptr[i32].null())
        var made = List[u8].filled(size.wrapping_to_usize(), 0)
        let _ = WideCharToMultiByte(65001, 0, units, -1, made.as_ptr(), size, Ptr[u8].null(), Ptr[i32].null())
        let _ = made.pop()
        String.try_from_utf8(Bytes.from_slice(made[..])).unwrap_or(String.new())
    }
}

// What a program prints goes into a file, and its errors too with `takes_errors`. It gets the numbers 1 and 2 of the C library as its own.
fn run_into_file(os: Windows, program: Str, args: List[String], path: Str, takes_errors: bool) -> Option[i32] {
    let name = wide(path)
    // SAFETY: the two numbers of the C runtime for printing get back what they had.
    unsafe {
        let file = _wopen(name.as_ptr(), FOR_OUTPUT, 384)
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

// What is in a folder: the files with 0 for `wanted`, or with `IS_FOLDER` the folders that are no links to others. `io.read_dir` says nothing of
// links, and the size and time of a file would be one more call for each.
fn entries(folder: Str, wanted: u32) -> List[FileInfo] {
    var made = List[FileInfo].new()
    let pattern = wide(f"{folder}\\*".to_string().as_str())
    let found = List[u32].filled(FOUND / 4, 0)
    // SAFETY: the system writes no more than such a record, whose name ends with a 0, and the search is closed once.
    unsafe {
        let data = found.as_ptr().cast[u8]()
        let search = FindFirstFileW(pattern.as_ptr(), data)
        if search == 0xFFFF_FFFF_FFFF_FFFF { return made }
        loop {
            let flags = found[checked 0]
            if flags & IS_FOLDER == wanted && (wanted == 0 || flags & IS_LINK == 0) {
                let written = found[checked 6].to_u64() << 32 | found[checked 5].to_u64()
                let size = found[checked 7].to_u64() << 32 | found[checked 8].to_u64()
                made.push(FileInfo(name: text_of(data.offset(44).cast[u16]()), size: size, written: written))
            }
            if FindNextFileW(search, data) == 0 { break }
        }
        let _ = FindClose(search)
    }
    made
}

pub type Windows {
    pub io: BlockingIo,
}

impl System for Windows {
    fn kind(self) -> SystemKind { SystemKind.Windows }

    fn ending(self) -> Str { ".exe" }

    fn linked(self) -> Str { "-lsynchronization -lws2_32 -Wl,--no-insert-timestamp" }

    fn linkers(self) -> Str { "clang" }

    // `ld` takes paths in the code page of the system.
    fn can_link(self, path: Str) -> bool { path.as_bytes().iter().all(fn(byte) => byte < 128) }

    // `lib`, next to a released `ksc`.
    fn own_libraries(self) -> Option[String] {
        let path = self.own_path()
        let folder = self.inside(Path.parent(path.as_str())?, "lib")
        if self.io.exists(self.inside(folder.as_str(), "crt2.o").as_str()) { Some(folder) } else { None }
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

    fn variable(self, name: Str) -> Option[String] { self.io.env_var(name) }

    fn run(self, program: Str, args: List[String]) -> Option[i32] {
        var command = Command.new(program)
        for arg in args { command.add_arg(arg.as_str()) }
        self.io.run(command).ok()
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
            match self.io.stat(path.as_str()) {
                Ok(of) => if !of.is_dir { return Some(path) },
                Err(_) => {}
            }
        }
        None
    }

    // This also takes it away from those of the system, which `variable` reads and other programs get.
    fn unset(self, name: Str) {
        let text = CString.from_str(f"{name}=".to_string().as_str())
        unsafe { let _ = _putenv(text.as_ptr()) }
    }

    fn set(self, name: Str, value: Str) {
        let text = CString.from_str(f"{name}={value}".to_string().as_str())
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
        let made = List[u16].filled(LONGEST, 0)
        // SAFETY: the list has room for so many units, and its last one stays 0.
        unsafe {
            let _ = GetModuleFileNameW(Ptr[u8].null(), made.as_ptr(), LONGEST.wrapping_to_u32() - 1)
        }
        text_of(made.as_ptr())
    }

    fn full_path(self, path: Str) -> String {
        let text = wide(path)
        let made = List[u16].filled(LONGEST, 0)
        // SAFETY: the list has room for so many units, and its last one stays 0.
        if unsafe { _wfullpath(made.as_ptr(), text.as_ptr(), LONGEST - 1) }.is_null() { path.to_string() } else { text_of(made.as_ptr()) }
    }

    fn make_folder(self, path: Str) { let _ = self.io.create_dir(path) }

    fn remove_folder(self, path: Str) { let _ = self.io.remove_dir(path) }

    fn touch(self, path: Str) {
        let text = wide(path)
        unsafe { let _ = _wutime(text.as_ptr(), Ptr[u8].null()) }
    }

    fn remove(self, path: Str) { let _ = self.io.remove_file(path) }

    fn rename(self, from: Str, to: Str) -> bool {
        if self.io.rename(from, to).is_ok() { return true }
        // To another drive: `MOVEFILE_REPLACE_EXISTING` and `MOVEFILE_COPY_ALLOWED`.
        let (old, new) = (wide(from), wide(to))
        unsafe { MoveFileExW(old.as_ptr(), new.as_ptr(), 3) != 0 }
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

    fn set_binary_stdio(self) {
        unsafe {
            let _ = _setmode(0, 0x8000)
            let _ = _setmode(1, 0x8000)
        }
    }

    fn read_stdin(self, max_bytes: usize) -> List[u8] {
        let cap = if max_bytes > 65536 { 65536usize } else if max_bytes == 0 { 1usize } else { max_bytes }
        var buf = List[u8].filled(cap, 0)
        let n = unsafe { _read(0, buf.as_ptr(), cap.wrapping_to_u32()) }
        if n <= 0 { return List[u8].new() }
        buf.truncate(n.wrapping_to_usize())
        buf
    }

    fn write_stdout(self, data: Slice[u8]) -> bool {
        var at = 0usize
        while at < data.len() {
            let left = data.len() - at
            let chunk = if left > 65536 { 65536u32 } else { left.wrapping_to_u32() }
            let n = unsafe { _write(1, data.as_ptr().offset(at.wrapping_to_isize()), chunk) }
            if n <= 0 { return false }
            at += n.wrapping_to_usize()
        }
        true
    }

    fn set_readonly(self, path: Str) {
        let text = wide(path)
        unsafe { let _ = SetFileAttributesW(text.as_ptr(), 1) }
    }
}
