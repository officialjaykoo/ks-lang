// `System` for Linux on x86-64 and on ARM, with glibc.

use code.llvm
use code.target.SystemKind
use driver.system.FileInfo
use driver.system.System
use driver.system_posix
use driver.system_posix.Places
use driver.system_posix.STACK_SIZE
use std.ffi.CString
use std.ffi.cstr_to_string

extern "C" fn readlink(path: *u8, made: *u8, size: usize) -> isize
extern "C" fn pthread_attr_init(attr: *u8) -> i32
extern "C" fn pthread_attr_setstacksize(attr: *u8, size: usize) -> i32
extern "C" fn pthread_setattr_default_np(attr: *u8) -> i32

comptime let ON_X86: Places = Places(name: 19, mode: 6, size: 6, written: 11)
comptime let ON_ARM: Places = Places(name: 19, mode: 4, size: 6, written: 11)

pub type Linux {
    pub tag: u8,
}

impl System for Linux {
    fn kind(self) -> SystemKind { if llvm.is_on_arm() { SystemKind.LinuxArm } else { SystemKind.Linux } }

    fn ending(self) -> Str { "" }

    // `-lm` for `fma` and others that LLVM calls.
    fn linked(self) -> Str { "-lpthread -lm" }

    // A large stack for this thread, which the system lets grow up to the limit, and for those that come.
    fn start(self) {
        system_posix.raise_stack()
        let attr = List[u64].filled(16, 0)
        // SAFETY: there is more room than a `pthread_attr_t` needs.
        unsafe {
            let at = attr.as_ptr().cast[u8]()
            let _ = pthread_attr_init(at)
            let _ = pthread_attr_setstacksize(at, STACK_SIZE.wrapping_to_usize())
            let _ = pthread_setattr_default_np(at)
        }
    }

    fn exit(self, code: i32) { system_posix.exit(code) }

    fn variable(self, name: Str) -> Option[String] { system_posix.variable(name) }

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
        let made = system_posix.inside(home.as_str(), ".cache")
        system_posix.make_folder(made.as_str())
        Some(made)
    }

    fn full_path(self, path: Str) -> String { system_posix.full_path(path) }

    fn files_in(self, folder: Str) -> List[FileInfo] {
        system_posix.files_in(folder, if self.kind() == SystemKind.LinuxArm { ON_ARM } else { ON_X86 })
    }

    fn make_folder(self, path: Str) { system_posix.make_folder(path) }

    fn remove_folder(self, path: Str) { system_posix.remove_folder(path) }

    fn touch(self, path: Str) { system_posix.touch(path) }

    fn remove(self, path: Str) { system_posix.remove(path) }

    fn rename(self, from: Str, to: Str) -> bool { system_posix.move_file(from, to) }
}
