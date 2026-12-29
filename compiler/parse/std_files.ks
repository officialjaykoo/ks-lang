// The files of the standard library, each read and parsed once. A program enters all of them: see `decls.ks`.

use base.names.Names
use parse.files
use parse.files.File

// Without `.ks`, in the order of Rust's `build.rs`. The first name is the module, as `use std.sync` has it. `Io` cannot
// list a folder, so a new file has to be put here too; `bench/sema/run.py` checks that.
comptime let FILES: Array[Str, 45] = [
    "cell", "collections/deque", "core/alloc", "core/box", "core/bytes_simd", "core/bytes_string", "core/cancel", "core/cells",
    "core/core", "core/fmt", "core/io", "core/io_other", "core/io_windows", "core/iter", "core/iter_containers",
    "core/jobs", "core/list", "core/locks", "core/map_set", "core/sort", "core/sort_radix", "core/sort_stable", "core/sort_unstable",
    "core/sort_vq", "core/tasks", "core/tasks_other", "core/tasks_windows", "core/text", "ffi", "io/evented",
    "io/iocp_windows", "matmul", "mem/pool", "mem/region", "net/net", "net/net_other", "net/net_windows", "rc", "sync/arc",
    "sync/atomics", "sync/channels", "sync/locks", "task", "thread", "time",
]

pub type StdFile {
    // The name of its module: `core`, or the `sync` of `use std.sync`.
    pub module: u32,
    pub file: File,
}

// The name of a file in the list that `load` gives.
pub fn name(number: usize, is_windows: bool) -> String {
    let other = if is_windows { "_other" } else { "_windows" }
    var at = 0usize
    for name in FILES[..] {
        if name.ends_with(other) { continue }
        if at == number { return name.to_string() }
        at += 1
    }
    String.new()
}

// Std in `folder`.
pub fn load(io: Io, folder: Str, is_windows: bool, inout names: Names) -> List[StdFile] {
    parsed(is_windows, &names, fn(name: Str) -> String => io.read_file(f"{folder}/{name}".to_string().as_str()).unwrap())
}

// Std without the files for the other platform; `text` gives each one, as `sync/locks.ks`. An error in std stops the compiler.
pub fn parsed(is_windows: bool, inout names: Names, text: fn(Str) -> String) -> List[StdFile] {
    let other = if is_windows { "_other" } else { "_windows" }
    var all = List[StdFile].with_capacity(FILES[..].len())
    for name in FILES[..] {
        if name.ends_with(other) { continue }
        let src = text(f"{name}.ks".to_string().as_str())
        let file = files.parse_file(move src, &names)
        assert(file.errors.is_empty())
        // The name ends at the `/`.
        let (module, _) = names.intern(name.as_bytes(), 0)
        all.push(StdFile(module: module, file: file))
    }
    all
}
