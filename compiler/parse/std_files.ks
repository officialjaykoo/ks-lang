// The files of the standard library, each read and parsed once. A program enters all of them: see `decls.ks`.

use base.names.Names
use parse.files
use parse.files.File

pub type StdFile {
    // The name of its module: `core`, or the `sync` of `use std.sync`.
    pub module: u32,
    // Its path in std, without `.ks`.
    pub name: String,
    pub file: File,
}

// Whether a file is for a system like `windows_x86` or `linux_arm`. `_linux` is for Linux on every CPU, and `_posix` for all but Windows.
fn is_for(name: Str, system: Str) -> bool {
    if name.ends_with("_posix") { return !system.starts_with("windows") }
    for other in ["windows", "linux", "linux_x86", "linux_arm"][..] { if name.ends_with(f"_{other}".to_string().as_str()) { return system.starts_with(other) } }
    true
}

// Std in `folder`, for tests: only on Windows, as std cannot list a folder on Linux.
pub fn load(io: Io, folder: Str, system: Str, inout names: Names) -> List[StdFile] {
    var paths = List[String].new()
    for of in io.read_dir(folder).unwrap().into_iter() {
        if !of.is_dir {
            if of.name.ends_with(".ks") { paths.push(of.name.clone()) }
            continue
        }
        for inner in io.read_dir(f"{folder}/{of.name}".to_string().as_str()).unwrap().into_iter() { if inner.name.ends_with(".ks") { paths.push(f"{of.name}/{inner.name}".to_string()) } }
    }
    parsed(paths, system, &names, fn(path: Str) -> String => io.read_file(f"{folder}/{path}".to_string().as_str()).unwrap())
}

// The files of `paths`, as `sync/locks.ks`, without those for other systems; `text` gives each one. The files can have errors.
pub fn parsed(paths: List[String], system: Str, inout names: Names, text: fn(Str) -> String) -> List[StdFile] {
    var sorted = List[String].with_capacity(paths.len())
    for path in paths { sorted.push(path.strip_suffix(".ks").unwrap_or(path.as_str()).to_string()) }
    sorted.sort()
    var all = List[StdFile].with_capacity(sorted.len())
    for name in sorted.into_iter() {
        if !is_for(name.as_str(), system) { continue }
        let file = files.parse_file(text(f"{name}.ks".to_string().as_str()), &names)
        // The name ends at the `/`.
        let (module, _) = names.intern(name.as_bytes(), 0)
        all.push(StdFile(module: module, name: move name, file: file))
    }
    all
}
