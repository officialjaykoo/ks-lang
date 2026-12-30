// A project: a folder with `ks.toml` and its files in `src`. `docs/design/ks-packages.md` says what it is.
//
//     project.enter(os, io, &options)?       // for a command without a file: that of the project around this folder
//     project.enter_file(os, io, &options)?  // for one with a file: only the dependencies
//     project.make(os, io, args)?            // `ksc new`

use driver.manifest
use driver.manifest.Manifest
use driver.options.Command
use driver.options.Options
use driver.packages
use driver.system.System
use parse.loader.Extra

pub comptime let FILE: Str = "ks.toml"

@derive(Clone)
pub type Project {
    // The way there from this folder: empty, or with a `/` at the end.
    pub folder: String,
    pub manifest: Manifest,
}

// The project of the nearest `ks.toml` in a folder or above it. The name of the folder is empty for this one, or has a `/` at the end.
fn find[S: System + Sync](os: S, io: BlockingIo, own: Str, from: Str) -> Result[Option[Project], String] {
    let here = os.full_path(if from.is_empty() { "." } else { from })
    let depth = here.as_str().bytes().filter(fn(byte) => byte == 47 || byte == 92).count()
    var folder = from.to_string()
    for _ in 0..depth + 1 {
        match read(io, own, folder.as_str())? {
            Some(found) => return Ok(Some(found)),
            None => folder.push_str("../"),
        }
    }
    Ok(None)
}

// The project in a folder, if it is one.
pub fn read(io: BlockingIo, own: Str, folder: Str) -> Result[Option[Project], String] {
    let path = f"{folder}{FILE}".to_string()
    match io.read_file(path.as_str()) {
        Ok(text) => match manifest.read(text.as_str(), own) {
            Ok(found) => Ok(Some(Project(folder: folder.to_string(), manifest: found))),
            Err(of) => Err(f"{path}:{of.line}: {of.text}".to_string()),
        },
        Err(IoError.NotFound) => Ok(None),
        Err(_) => Err(f"cannot read `{path}`".to_string()),
    }
}

// The modules in a folder of `src` and in those inside of it. `name` is that of the folder in `use` lines, with a `.` at the end.
fn add_modules[S: System + Sync](os: S, folder: Str, name: Str, inout all: List[Extra]) -> Result[(), String] {
    for file in os.files_in(folder).into_iter() {
        let path = f"{folder}/{file.name}".to_string()
        let stem = match file.name.strip_suffix(".ks") {
            Some(stem) => stem,
            None => continue,
        }
        let module = if stem == "mod" && !name.is_empty() { name[checked ..name.byte_len() - 1].to_string() } else { f"{name}{stem}".to_string() }
        let is_right = !stem.is_empty() && module.as_str() != "mod" && module.as_str().bytes().all(fn(byte) => is_in_name(byte) || byte == 46) && !stem.contains(".")
        if !is_right { return Err(f"`{path}` has a name that no `use` can have: use letters, digits and `_`".to_string()) }
        for other in all { if other.name == module { return Err(f"`{other.path}` and `{path}` are both the module `{module}`".to_string()) } }
        all.push(Extra(name: module, path: path))
    }
    for inner in os.folders_in(folder).into_iter() {
        // Those of git and of editors.
        if inner.starts_with(".") { continue }
        add_modules(os, f"{folder}/{inner}".to_string().as_str(), f"{name}{inner}.".to_string().as_str(), &all)?
    }
    Ok(())
}

fn is_in_name(byte: u8) -> bool {
    (byte >= 48 && byte <= 57) || (byte >= 65 && byte <= 90) || (byte >= 97 && byte <= 122) || byte == 95
}

pub fn is_absolute(path: Str) -> bool { path.starts_with("/") || path.starts_with("\\") || path.contains(":") }

// Gives a command without a file those of the project.
pub fn enter[S: System + Sync](os: S, io: BlockingIo, own: Str, inout o: Options) -> Result[(), String] {
    let found = match find(os, io, own, "")? {
        Some(found) => found,
        None => return Err(f"missing input `.ks` file, and no `{FILE}` is in this folder or above it".to_string()),
    }
    let src = f"{found.folder}src".to_string()
    let is_there = fn(name: Str) => os.files_in(src.as_str()).iter().any(fn(file) => file.name.as_str() == name)
    let (has_main, has_lib) = (is_there("main.ks"), is_there("lib.ks"))
    let name = found.manifest.name.clone()
    if !has_main && !has_lib { return Err(f"the package `{name}` needs a `{src}/main.ks` for a program, or a `{src}/lib.ks` for a library".to_string()) }
    o.packages = packages.find(os, io, own, found.clone(), f"{src}/".to_string().as_str())?
    // `main` is only a start in the first module.
    let first = if has_main { "main" } else { "lib" }
    o.file = f"{src}/{first}.ks".to_string()
    if o.command == Command.Build || o.command == Command.Run {
        if !has_main { return Err(f"`{name}` is a library, as it has no `{src}/main.ks`: use `ksc check` and `ksc test`".to_string()) }
        if o.command == Command.Build && o.exe.is_empty() {
            let folder = f"{found.folder}build".to_string()
            os.make_folder(folder.as_str())
            o.exe = f"{folder}/{name}{os.ending()}".to_string()
        }
    } else {
        var all = List[Extra].new()
        add_modules(os, src.as_str(), "", &all)?
        all.sort_by(fn(a, b) => a.name < b.name)
        for of in all.into_iter() { if of.path != o.file { o.others.push(move of) } }
        o.tests_all = true
    }
    for dir in found.manifest.dirs { o.dirs.push(if is_absolute(dir.as_str()) { dir.clone() } else { f"{found.folder}{dir}".to_string() }) }
    Ok(())
}

// Gives a command with a file the dependencies of the project around that file.
pub fn enter_file[S: System + Sync](os: S, io: BlockingIo, own: Str, inout o: Options) -> Result[(), String] {
    var end = 0usize
    for (i, byte) in o.file.as_bytes().iter().enumerate() { if byte == 47 || byte == 92 { end = i + 1 } }
    let folder = o.file.as_str()[checked ..end].to_string()
    match find(os, io, own, folder.as_str())? {
        Some(found) => { o.packages = packages.find(os, io, own, move found, folder.as_str())? }
        None => {}
    }
    Ok(())
}

comptime let MAIN: Str = "fn main() {
    let io = BlockingIo.new()
    io.println(\"Hello\")
}
"

comptime let LIB: Str = "pub fn double(x: i64) -> i64 { x * 2 }

@test
fn doubles() {
    assert(double(4) == 8)
}
"

// `ksc new NAME [--lib]`
pub fn make[S: System + Sync](os: S, io: BlockingIo, args: List[String]) -> Result[(), String] {
    var (name, is_lib) = (String.new(), false)
    for (i, arg) in args.iter().enumerate() {
        if i < 2 { continue }
        if arg.as_str() == "--lib" { is_lib = true } else if arg.starts_with("-") { return Err(f"unknown flag `{arg}`".to_string()) } else if name.is_empty() { name = arg.clone() } else { return Err(f"unexpected extra input `{arg}`".to_string()) }
    }
    if name.is_empty() { return Err("missing name: `ksc new NAME`".to_string()) }
    if !manifest.is_name(name.as_str()) { return Err(manifest.not_a_name(name.as_str())) }
    if !os.files_in(name.as_str()).is_empty() || !os.folders_in(name.as_str()).is_empty() { return Err(f"the folder `{name}` is there and not empty".to_string()) }
    os.make_folder(name.as_str())
    os.make_folder(f"{name}/src".to_string().as_str())
    let texts = [
        (FILE, f"[package]\nname = \"{name}\"\n".to_string()), (".gitignore", "/build/\n".to_string()),
        (if is_lib { "src/lib.ks" } else { "src/main.ks" }, (if is_lib { LIB } else { MAIN }).to_string()),
    ]
    for of in texts[..] {
        let path = f"{name}/{of.0}".to_string()
        if io.write_file(path.as_str(), of.1.as_str()).is_err() { return Err(f"cannot write `{path}`".to_string()) }
    }
    let next = if is_lib { "test" } else { "run" }
    io.eprintln(f"made the package `{name}`; in its folder, use `ksc {next}`")
    Ok(())
}
