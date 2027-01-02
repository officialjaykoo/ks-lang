// A project: a folder with `ks.toml` and its files in `src`. `docs/design/ks-packages.md` says what it is.
//
//     project.enter(os, io, &options)?       // for a command without a file: that of the project around this folder
//     project.enter_file(os, io, &options)?  // for one with a file: only the dependencies
//     project.make(os, io, args)?            // `ksc new`
//     project.add(os, io, own, args)?        // `ksc add`

use driver.doc.is_word
use driver.fetch
use driver.format_code
use driver.format_code.FormatResult
use driver.lock
use driver.manifest
use driver.manifest.Manifest
use driver.options
use driver.options.Command
use driver.options.LibKind
use driver.options.Options
use driver.packages
use driver.system.System
use driver.package_versions
use driver.package_versions.Source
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
    for fname in [FILE, "pado.toml"][..] {
        let path = f"{folder}{fname}".to_string()
        match io.read_file(path.as_str()) {
            Ok(text) => match manifest.read(text.as_str(), own) {
                Ok(found) => return Ok(Some(Project(folder: folder.to_string(), manifest: found))),
                Err(of) => return Err(f"{path}:{of.line}: {of.text}".to_string()),
            },
            Err(IoError.NotFound) => {}
            Err(_) => return Err(f"cannot read `{path}`".to_string()),
        }
    }
    Ok(None)
}

// The modules in a folder of `src` and in those inside of it. `name` is that of the folder in `use` lines, with a `.` at the end.
pub fn add_modules[S: System + Sync](os: S, folder: Str, name: Str, inout all: List[Extra]) -> Result[(), String] {
    for file in os.files_in(folder).into_iter() {
        let path = f"{folder}/{file.name}".to_string()
        let stem = match file.name.strip_suffix(".ks") {
            Some(stem) => stem,
            None => match file.name.strip_suffix(".pa") {
                Some(stem) => stem,
                None => continue,
            },
        }
        let module = if stem == "mod" && !name.is_empty() { name[checked ..name.byte_len() - 1].to_string() } else { f"{name}{stem}".to_string() }
        let is_right = !stem.is_empty() && module.as_str() != "mod" && module.as_str().bytes().all(fn(byte) => is_word(byte) || byte == 46) && !stem.contains(".")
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

pub fn is_absolute(path: Str) -> bool { path.starts_with("/") || path.starts_with("\\") || path.contains(":") }

// Gives a command without a file those of the project.
pub fn enter[S: System + Sync](os: S, io: BlockingIo, own: Str, inout o: Options) -> Result[(), String] {
    let found = match find(os, io, own, "")? {
        Some(found) => found,
        None => return Err(f"missing input `.ks` file, and no `{FILE}` is in this folder or above it".to_string()),
    }
    let src = f"{found.folder}src".to_string()
    let is_there = fn(name: Str) => os.files_in(src.as_str()).iter().any(fn(file) => file.name.as_str() == name)
    let main_file = if is_there("main.ks") { "main.ks" } else if is_there("main.pa") { "main.pa" } else { "" }
    let lib_file = if is_there("lib.ks") { "lib.ks" } else if is_there("lib.pa") { "lib.pa" } else { "" }
    let (has_main, has_lib) = (!main_file.is_empty(), !lib_file.is_empty())
    let name = found.manifest.name.clone()
    if !has_main && !has_lib { return Err(f"the package `{name}` needs a `{src}/main.ks` for a program, or a `{src}/lib.ks` for a library".to_string()) }
    let lock_path = match io.read_file(f"{found.folder}{lock.FILE}".to_string().as_str()) {
        Ok(_) => f"{found.folder}{lock.FILE}".to_string(),
        Err(_) => f"{found.folder}pado.lock".to_string(),
    }
    var store = fetch.open(io, own, lock_path.as_str(), false)?
    o.packages = packages.find(os, io, own, found.clone(), f"{src}/".to_string().as_str(), &store, &o.c_packages)?
    // `main` is only a start in the first module; `--lib` prefers `lib.ks`.
    let first = if o.lib != LibKind.None && has_lib { lib_file } else if has_main { main_file } else { lib_file }
    o.file = f"{src}/{first}".to_string()
    if (o.command == Command.Build && o.lib == LibKind.None) || o.command == Command.Run {
        if !has_main { return Err(f"`{name}` is a library, as it has no `{src}/main.ks`: use `ksc build --lib`, `ksc check` or `ksc test`".to_string()) }
        if o.command == Command.Build && o.exe.is_empty() {
            let folder = f"{found.folder}build".to_string()
            os.make_folder(folder.as_str())
            o.exe = f"{folder}/{name}{os.ending()}".to_string()
        }
    } else {
        if o.command == Command.Build && o.lib != LibKind.None && o.exe.is_empty() {
            let folder = f"{found.folder}build".to_string()
            os.make_folder(folder.as_str())
            let is_win = !os.ending().is_empty()
            o.exe = if o.lib == LibKind.Static {
                f"{folder}/lib{name}.a".to_string()
            } else if is_win {
                f"{folder}/{name}.dll".to_string()
            } else {
                f"{folder}/lib{name}.so".to_string()
            }
        }
        var all = List[Extra].new()
        add_modules(os, src.as_str(), "", &all)?
        all.sort_by(fn(a, b) => a.name < b.name)
        for of in all.into_iter() { if of.path != o.file { o.others.push(move of) } }
        if o.command == Command.Test { o.tests_all = true }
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
        Some(found) => {
            let lock_path = match io.read_file(f"{found.folder}{lock.FILE}".to_string().as_str()) {
                Ok(_) => f"{found.folder}{lock.FILE}".to_string(),
                Err(_) => f"{found.folder}pado.lock".to_string(),
            }
            var store = fetch.open(io, own, lock_path.as_str(), false)?
            o.packages = packages.find(os, io, own, move found, folder.as_str(), &store, &o.c_packages)?
        }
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
        if arg.as_str() == "--lib" { is_lib = true } else if arg.starts_with("-") { return Err(options.unknown_flag_msg(arg.as_str(), ["--lib", "--help", "-h"][..])) } else if name.is_empty() { name = arg.clone() } else { return Err(f"unexpected extra input `{arg}`".to_string()) }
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
        let body = if of.0.ends_with(".ks") {
            match format_code.format_source(of.1.as_str()) {
                FormatResult.Ok(formatted) => formatted,
                _ => of.1.clone(),
            }
        } else {
            of.1.clone()
        }
        if io.write_file(path.as_str(), body.as_str()).is_err() { return Err(f"cannot write `{path}`".to_string()) }
    }
    let next = if is_lib { "test" } else { "run" }
    io.eprintln(f"made the package `{name}`; in its folder, use `ksc {next}`")
    Ok(())
}

// Over the old one in one step, so that no half of a file is ever there.
fn write_whole[S: System + Sync](os: S, io: BlockingIo, path: Str, text: Str) -> Result[(), String] {
    let own = f"{path}.{os.process()}.new".to_string()
    if io.write_file(own.as_str(), text).is_ok() && os.rename(own.as_str(), path) { return Ok(()) }
    os.remove(own.as_str())
    Err(f"cannot write `{path}`".to_string())
}

// `ksc add [REPO[@VERSION]]`
pub fn add[S: System + Sync](os: S, io: BlockingIo, own: Str, args: List[String]) -> Result[(), String] {
    var wanted = String.new()
    for (i, arg) in args.iter().enumerate() {
        if i < 2 { continue }
        if arg.starts_with("-") { return Err(options.unknown_flag_msg(arg.as_str(), ["--help", "-h"][..])) }
        if !wanted.is_empty() { return Err(f"unexpected extra input `{arg}`".to_string()) }
        wanted = arg.clone()
    }
    var root = match find(os, io, own, "")? {
        Some(found) => found,
        None => return Err(f"no `{FILE}` is in this folder or above it: `ksc new NAME` makes one".to_string()),
    }
    let (path, lock_path) = (f"{root.folder}{FILE}".to_string(), f"{root.folder}{lock.FILE}".to_string())
    var store = fetch.open(io, own, lock_path.as_str(), true)?
    var text = String.new()
    var said = String.new()
    var asked: Option[Source] = None
    if !wanted.is_empty() {
        // Also as a browser has it.
        let short = wanted.strip_prefix("https://").unwrap_or(wanted.as_str())
        let (first, version) = short.split_once("@").unwrap_or((short, ""))
        let front = first.strip_suffix("/").unwrap_or(move first)
        let repo = front.strip_suffix(".git").unwrap_or(move front)
        if !package_versions.is_source(repo) { return Err(f"`{wanted}` is no repository: it is `github.com/OWNER/NAME`. A folder is a line under `[dependencies]` in `{path}`, as `shapes = \"../shapes\"`".to_string()) }
        if !package_versions.is_repo(repo) { return Err(f"`{repo}` is no repository: it is `github.com/OWNER/NAME`".to_string()) }
        let number = version.strip_prefix("v").unwrap_or(version.clone())
        let of = if version.is_empty() { Source(repo: repo.to_string(), version: store.newest(os, io, repo)?) } else { package_versions.source(f"{repo}@{number}".to_string().as_str())? }
        let found = store.take(os, io, of)?
        // The name that it has here, or else its own.
        var name = found.manifest.name.clone()
        for d in root.manifest.dependencies {
            let is_same = match d.source {
                Some(source) => source.key() == of.key(),
                None => false,
            }
            if is_same {
                name = d.name.clone()
                break
            }
            if d.name == name { return Err(f"`{name}` is already another dependency: write a line for `{of.repo}@{of.version.text()}` with a name of your own into `{path}`, and run `ksc add`".to_string()) }
        }
        let from = f"{of.repo}@{of.version.text()}".to_string()
        let before = match io.read_file(path.as_str()) {
            Ok(before) => before,
            Err(_) => return Err(f"cannot read `{path}`".to_string()),
        }
        text = match manifest.with_dependency(before.as_str(), name.as_str(), from.as_str()) {
            Ok(text) => text,
            Err(of) => return Err(f"{path}:{of.line}: {of.text}".to_string()),
        }
        root.manifest = match manifest.read(text.as_str(), own) {
            Ok(found) => found,
            Err(of) => return Err(f"{path}:{of.line}: {of.text}".to_string()),
        }
        said = f"{name} = \"{from}\"".to_string()
        asked = Some(of)
    }
    // All is right before anything is written.
    var ignored_c = List[manifest.CPackage].new()
    let _ = packages.find(os, io, own, root.clone(), f"{root.folder}src/".to_string().as_str(), &store, &ignored_c)?
    let locked = store.lock_text()
    if locked.is_empty() { os.remove(lock_path.as_str()) } else { write_whole(os, io, lock_path.as_str(), locked.as_str())? }
    if !text.is_empty() { write_whole(os, io, path.as_str(), text.as_str())? }
    match asked {
        Some(of) => {
            io.eprintln(f"added {said}")
            match store.used(of) {
                Some(used) => if used.line.of.version != of.version { io.eprintln(f"note: {used.line.of.version.text()} is used, as another package needs it") },
                None => {}
            }
        }
        None => {}
    }
    Ok(())
}
