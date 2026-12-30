// `System` for macOS 14.4 or newer, on Apple silicon.

use code.target.SystemKind
use driver.system.FileInfo
use driver.system.System
use driver.system_posix
use driver.system_posix.Places
use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn _NSGetExecutablePath(made: *u8, size: *u32) -> i32
extern "C" fn realpath(path: *u8, made: *u8) -> *u8

comptime let PLACES: Places = Places(name: 21, mode: 1, size: 12, written: 6)

pub type MacOs {
    pub tag: u8,
}

impl System for MacOs {
    fn kind(self) -> SystemKind { SystemKind.MacArm }

    fn ending(self) -> Str { "" }

    // The C library has threads and `fma`. Without the version a program would only run on this one and newer ones.
    fn linked(self) -> Str { "-mmacosx-version-min=14.4" }

    // A large stack for this thread, and for those that come: std asks for the same limit.
    fn start(self) { system_posix.raise_stack() }

    fn exit(self, code: i32) { system_posix.exit(code) }

    fn variable(self, name: Str) -> Option[String] { system_posix.variable(name) }

    fn process(self) -> i32 { system_posix.process() }

    fn own_path(self) -> String {
        let (made, whole) = (List[u8].filled(4096, 0), List[u8].filled(4096, 0))
        let size = List[u32].filled(1, 4095)
        // SAFETY: the lists have room for the longest path, 1024 bytes, and the last byte stays 0.
        unsafe {
            let _ = _NSGetExecutablePath(made.as_ptr(), size.as_ptr())
            if realpath(made.as_ptr(), whole.as_ptr()).is_null() { cstr_to_string(made.as_ptr()) } else { cstr_to_string(whole.as_ptr()) }
        }
    }

    fn run(self, program: Str, args: List[String]) -> Option[i32] { system_posix.run(program, args, "") }

    fn run_into(self, program: Str, args: List[String], path: Str) -> Option[i32] { system_posix.run(program, args, path) }

    fn exit_text(self, code: i32) -> String { system_posix.exit_text(code) }

    fn inside(self, folder: Str, name: Str) -> String { system_posix.inside(folder, name) }

    fn program_in(self, folder: Str, name: Str) -> String { system_posix.inside(folder, name) }

    fn temporary_folder(self) -> String { system_posix.temporary_folder() }

    fn cache_folder(self) -> Option[String] {
        let own = system_posix.variable("XDG_CACHE_HOME").unwrap_or(String.new())
        if !own.is_empty() { return Some(own) }
        let home = system_posix.variable("HOME")?
        if home.is_empty() { return None }
        Some(system_posix.inside(home.as_str(), "Library/Caches"))
    }

    fn full_path(self, path: Str) -> String { system_posix.full_path(path) }

    fn files_in(self, folder: Str) -> List[FileInfo] {
        system_posix.files_in(folder, PLACES)
    }

    fn make_folder(self, path: Str) { system_posix.make_folder(path) }

    fn remove_folder(self, path: Str) { system_posix.remove_folder(path) }

    fn touch(self, path: Str) { system_posix.touch(path) }

    fn remove(self, path: Str) { system_posix.remove(path) }

    fn rename(self, from: Str, to: Str) -> bool { system_posix.move_file(from, to) }
}
