// `System` for Linux on x86-64 and on ARM, with glibc.

use code.llvm
use code.target.SystemKind
use driver.system.FileInfo
use driver.system.System
use driver.system_posix
use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn readlink(path: *u8, made: *u8, size: usize) -> isize
extern "C" fn opendir(path: *u8) -> *u8
extern "C" fn readdir(folder: *u8) -> *u8
extern "C" fn closedir(folder: *u8) -> i32
extern "C" fn stat(path: *u8, made: *u8) -> i32
extern "C" fn lstat(path: *u8, made: *u8) -> i32
extern "C" fn setrlimit(what: i32, limit: *u64) -> i32
extern "C" fn getrlimit(what: i32, limit: *u64) -> i32
extern "C" fn pthread_attr_init(attr: *u8) -> i32
extern "C" fn pthread_attr_setstacksize(attr: *u8, size: usize) -> i32
extern "C" fn pthread_setattr_default_np(attr: *u8) -> i32

// `RLIMIT_STACK`.
comptime let STACK: i32 = 3
// Some passes of LLVM are recursive, and so is the compiler. On Windows the linker is told the same: see `base_cases.cpp`.
comptime let STACK_SIZE: u64 = 67108864
// Where the name is in a `dirent`, the size of a `stat`, and where that has the mode, the size of the file, and when it was written. On ARM a
// `stat` has 128 bytes, and only the mode is at another place.
comptime let NAME: isize = 19
comptime let STAT: usize = 144
comptime let MODE: isize = 6
comptime let MODE_ON_ARM: isize = 4
comptime let SIZE: usize = 6
comptime let WRITTEN: usize = 11
// `S_IFMT`, `S_IFREG` and `S_IFDIR`.
comptime let KIND: u32 = 0xF000
comptime let IS_FILE: u32 = 0x8000
comptime let IS_FOLDER: u32 = 0x4000

// What is of one kind in a folder. A link counts as what it leads to if that is a file, and never as a folder: that could be one around it.
fn entries(folder: Str, wanted: u32) -> List[FileInfo] {
    var made = List[FileInfo].new()
    let path = CString.from_str(folder)
    let found = List[u64].filled(STAT / 8, 0)
    let at = if llvm.is_on_arm() { MODE_ON_ARM } else { MODE }
    // SAFETY: the system writes no more than such a record, a name ends with a 0, and the folder is closed once.
    unsafe {
        let search = opendir(path.as_ptr())
        if search.is_null() { return made }
        loop {
            let entry = readdir(search)
            if entry.is_null() { break }
            let name = cstr_to_string(entry.offset(NAME))
            let whole = CString.from_str(system_posix.inside(folder, name.as_str()).as_str())
            let to = found.as_ptr().cast[u8]()
            if (if wanted == IS_FOLDER { lstat(whole.as_ptr(), to) } else { stat(whole.as_ptr(), to) }) != 0 { continue }
            let mode = found.as_ptr().cast[u32]().offset(at).read()
            if mode & KIND == wanted { made.push(FileInfo(name: name, size: found[checked SIZE], written: found[checked WRITTEN])) }
        }
        let _ = closedir(search)
    }
    made
}

pub type Linux {
    pub tag: u8,
}

impl System for Linux {
    fn kind(self) -> SystemKind { if llvm.is_on_arm() { SystemKind.LinuxArm } else { SystemKind.Linux } }

    fn ending(self) -> Str { "" }

    // `-lm` for `fma` and others that LLVM calls.
    fn linked(self) -> Str { "-lpthread -lm -ldl" }

    fn linkers(self) -> Str { "clang gcc cc" }

    fn can_link(self, path: Str) -> bool { true }

    fn own_libraries(self) -> Option[String] { None }

    // A large stack for this thread, which the system lets grow up to the limit, and for those that come.
    fn start(self) {
        let limit = List[u64].filled(2, 0)
        let attr = List[u64].filled(16, 0)
        // SAFETY: a limit has two numbers, and there is more room than a `pthread_attr_t` needs.
        unsafe {
            if getrlimit(STACK, limit.as_ptr()) == 0 && limit[checked 0] < STACK_SIZE {
                let most = limit[checked 1]
                limit.as_ptr().write(if most < STACK_SIZE { most } else { STACK_SIZE })
                let _ = setrlimit(STACK, limit.as_ptr())
            }
            let at = attr.as_ptr().cast[u8]()
            let _ = pthread_attr_init(at)
            let _ = pthread_attr_setstacksize(at, STACK_SIZE.wrapping_to_usize())
            let _ = pthread_setattr_default_np(at)
        }
    }

    fn exit(self, code: i32) { system_posix.exit(code) }

    fn variable(self, name: Str) -> Option[String] { system_posix.variable(name) }

    fn unset(self, name: Str) { system_posix.unset(name) }

    fn set(self, name: Str, value: Str) { system_posix.set(name, value) }

    fn process(self) -> i32 { system_posix.process() }

    fn own_path(self) -> String {
        let path = CString.from_str("/proc/self/exe")
        let made = List[u8].filled(4096, 0)
        // SAFETY: the list has room for so many bytes, and its last one stays 0.
        unsafe {
            let _ = readlink(path.as_ptr(), made.as_ptr(), 4095)
            cstr_to_string(made.as_ptr())
        }
    }

    fn run(self, program: Str, args: List[String]) -> Option[i32] { system_posix.run(program, args, "", false) }

    fn run_into(self, program: Str, args: List[String], path: Str) -> Option[i32] { system_posix.run(program, args, path, true) }

    fn run_for_output(self, program: Str, args: List[String], path: Str) -> Option[i32] { system_posix.run(program, args, path, false) }

    fn find_program(self, name: Str) -> Option[String] { system_posix.find_program(name) }

    fn exit_text(self, code: i32) -> String { system_posix.exit_text(code) }

    fn inside(self, folder: Str, name: Str) -> String { system_posix.inside(folder, name) }

    fn program_in(self, folder: Str, name: Str) -> String { system_posix.inside(folder, name) }

    fn temporary_folder(self) -> String { system_posix.temporary_folder() }

    fn cache_folder(self) -> Option[String] {
        let own = system_posix.variable("XDG_CACHE_HOME").unwrap_or(String.new())
        if !own.is_empty() { return Some(own) }
        let home = system_posix.variable("HOME")?
        if home.is_empty() { return None }
        let made = system_posix.inside(home.as_str(), ".cache")
        system_posix.make_folder(made.as_str())
        Some(made)
    }

    fn full_path(self, path: Str) -> String { system_posix.full_path(path) }

    fn files_in(self, folder: Str) -> List[FileInfo] { entries(folder, IS_FILE) }

    fn folders_in(self, folder: Str) -> List[String] {
        var made = List[String].new()
        for of in entries(folder, IS_FOLDER).into_iter() { if of.name.as_str() != "." && of.name.as_str() != ".." { made.push(of.name.clone()) } }
        made
    }

    fn make_folder(self, path: Str) { system_posix.make_folder(path) }

    fn remove_folder(self, path: Str) { system_posix.remove_folder(path) }

    fn touch(self, path: Str) { system_posix.touch(path) }

    fn remove(self, path: Str) { system_posix.remove(path) }

    fn rename(self, from: Str, to: Str) -> bool { system_posix.move_file(from, to) }

    fn set_binary_stdio(self) {}

    fn read_stdin(self, max_bytes: usize) -> List[u8] { system_posix.read_stdin(max_bytes) }

    fn write_stdout(self, data: Slice[u8]) -> bool { system_posix.write_stdout(data) }

    fn set_readonly(self, path: Str) { system_posix.set_readonly(path) }
}
