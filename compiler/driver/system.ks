// What the compiler needs of the system it runs on: other programs, the variables around it, folders, and how to end.
//
// Each system has a file with a type that has this trait, and a file next to `ksc.ks` that starts the compiler with it. On Windows std has much of it.
// On Linux std cannot start programs or list folders yet, so there these files call C.

use code.target.SystemKind

pub type FileInfo {
    pub name: String,
    pub size: u64,
    // When it was written, in a unit of the system.
    pub written: u64,
}

pub trait System {
    // What it makes programs for: those for itself.
    fn kind(self) -> SystemKind

    // What the names of programs end with, and what the linker is told behind the objects, with spaces in between.
    fn ending(self) -> Str
    fn linked(self) -> Str
    // The C compilers that can link, with spaces in between, from the first to look for.
    fn linkers(self) -> Str
    // Whether they can write a program with this path.
    fn can_link(self, path: Str) -> bool
    // The folder with the C library for the linker inside of `ksc`. Without one a C compiler links.
    fn own_libraries(self) -> Option[String]

    // Before anything else.
    fn start(self)
    // Ends the compiler at once, without freeing what the system frees anyway.
    fn exit(self, code: i32)

    // The variable of the environment, or nothing if it is not there.
    fn variable(self, name: Str) -> Option[String]
    // Takes it away, also for the programs that are started from now on. No other thread may run.
    fn unset(self, name: Str)
    // Sets it, for the same.
    fn set(self, name: Str, value: Str)
    // The number of this process, and the file of its program.
    fn process(self) -> i32
    fn own_path(self) -> String

    // Runs a program with these arguments, waits for it, and gives its exit code, or nothing if it did not start.
    fn run(self, program: Str, args: List[String]) -> Option[i32]
    // The same, with all that it prints in a file.
    fn run_into(self, program: Str, args: List[String], path: Str) -> Option[i32]
    // The same, but its errors are shown and are not in the file.
    fn run_for_output(self, program: Str, args: List[String], path: Str) -> Option[i32]
    // Where a program is, by the folders in `PATH`. A search by the system may look into this folder first, which can be a foreign one.
    fn find_program(self, name: Str) -> Option[String]
    // How the system names an exit code that is not 0.
    fn exit_text(self, code: i32) -> String

    // The path of something in a folder, and of a program.
    fn inside(self, folder: Str, name: Str) -> String
    fn program_in(self, folder: Str, name: Str) -> String
    fn temporary_folder(self) -> String
    // Where programs of this user keep what they can make again.
    fn cache_folder(self) -> Option[String]
    // The path from the root on, or the same one if the system does not know.
    fn full_path(self, path: Str) -> String
    // The files in a folder, without other folders.
    fn files_in(self, folder: Str) -> List[FileInfo]
    // The names of the folders in a folder, without links to others.
    fn folders_in(self, folder: Str) -> List[String]

    // These do nothing if the system does not let them.
    fn make_folder(self, path: Str)
    fn remove_folder(self, path: Str)
    // The file was used now.
    fn touch(self, path: Str)
    fn remove(self, path: Str)
    // Also over another file. Says if it did.
    fn rename(self, from: Str, to: Str) -> bool

    // Binary stdin and stdout without CRLF translation, for `ksc fmt --stdin` and `ksc lsp`.
    fn set_binary_stdio(self)
    fn read_stdin(self, max_bytes: usize) -> List[u8]
    fn write_stdout(self, data: Slice[u8]) -> bool
    fn set_readonly(self, path: Str)
}
