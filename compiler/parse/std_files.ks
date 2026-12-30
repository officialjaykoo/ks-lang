// The files of the standard library, each read and parsed once. A program enters all of them: see `decls.ks`.

use base.names.Names
use parse.files
use parse.files.File

// Without `.ks`, in the order of Rust's `build.rs`. The first name is the module, as `use std.sync` has it. `Io` cannot
// list a folder, so a new file has to be put here too; `bench/sema/run.py` checks that.
comptime let FILES: Array[Str, 62] = [
    "cell", "collections/deque", "collections/priority_queue", "collections/sorted_map", "core/alloc", "core/box", "core/bytes_simd", "core/bytes_string", "core/cancel", "core/cells",
    "core/core", "core/fmt", "core/io", "core/io_linux", "core/io_posix", "core/io_windows", "core/iter", "core/iter_containers",
    "core/jobs", "core/list", "core/locks", "core/map_set", "core/numbers", "core/sort", "core/sort_radix", "core/sort_stable", "core/sort_unstable",
    "core/sort_vq", "core/tasks", "core/tasks_linux", "core/tasks_linux_arm", "core/tasks_linux_x86", "core/tasks_posix", "core/tasks_windows", "core/text", "ffi", "io/command", "io/command_posix", "io/command_windows", "io/evented", "io/files", "io/files_posix", "io/files_windows",
    "io/iocp_windows", "io/path", "io/ready_posix", "matmul", "mem/pool", "mem/region", "net/net", "net/net_linux", "net/net_posix", "net/net_windows", "random", "rc", "sync/arc",
    "sync/atomics", "sync/channels", "sync/locks", "task", "thread", "time",
]

pub type StdFile {
    // The name of its module: `core`, or the `sync` of `use std.sync`.
    pub module: u32,
    pub file: File,
}

// Whether a file is for a system like `windows_x86` or `linux_arm`. `_linux` is for Linux on every CPU, and `_posix` for all but Windows.
fn is_for(name: Str, system: Str) -> bool {
    if name.ends_with("_posix") { return !system.starts_with("windows") }
    for other in ["windows", "linux", "linux_x86", "linux_arm"][..] { if name.ends_with(f"_{other}".to_string().as_str()) { return system.starts_with(other) } }
    true
}

// The name of a file in the list that `load` gives.
pub fn name(number: usize, system: Str) -> String {
    var at = 0usize
    for name in FILES[..] {
        if !is_for(name, system) { continue }
        if at == number { return name.to_string() }
        at += 1
    }
    String.new()
}

// Std in `folder`.
pub fn load(io: Io, folder: Str, system: Str, inout names: Names) -> List[StdFile] {
    parsed(system, &names, fn(name: Str) -> String => io.read_file(f"{folder}/{name}".to_string().as_str()).unwrap())
}

// Std without the files for other systems; `text` gives each one, as `sync/locks.ks`. An error in std stops the compiler.
pub fn parsed(system: Str, inout names: Names, text: fn(Str) -> String) -> List[StdFile] {
    var all = List[StdFile].with_capacity(FILES[..].len())
    for name in FILES[..] {
        if !is_for(name, system) { continue }
        let src = text(f"{name}.ks".to_string().as_str())
        let file = files.parse_file(move src, &names)
        assert(file.errors.is_empty())
        // The name ends at the `/`.
        let (module, _) = names.intern(name.as_bytes(), 0)
        all.push(StdFile(module: module, file: file))
    }
    all
}
