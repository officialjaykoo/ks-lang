// A program: its root file and all files that it uses, each parsed once.
//
//     var names = Names.new()
//     let program = loader.load(io, "app/main.ks", io.read_file("app/main.ks")?, &names)
//
// `use a.b.c` names the file `a/b/c.ks` or `a/b/c/mod.ks` next to the root file, or else the item `c` of `a/b.ks` or
// `a/b/mod.ks`. Modules of std have no file.
//
// All packages of a program are in it. If a dependency has the name `a`, then `use a.b.c` looks for `b.c` in the folder of that package, and
// `use a` is its `lib.ks`.

use base.errors
use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.names.Names
use base.names.STD
use parse.files
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use std.collections.Deque

// The module that stands for a whole package.
comptime let LIB: Str = "lib"

// A module that is loaded even if no `use` names it: its name, as `a.b`, and its file.
@derive(Clone)
pub type Extra {
    pub name: String,
    pub path: String,
}

// Another package that a package names in its `ks.toml`.
@derive(Clone)
pub type Dependency {
    // What it is called there.
    pub name: String,
    // Its number in `Program.packages`.
    pub package: u32,
}

@derive(Clone)
pub type Package {
    // No two have the same.
    pub name: String,
    // Where its modules are, with a `/` at the end. The first package has its own next to the root file.
    pub folder: String,
    pub dependencies: List[Dependency],
}

// What the names of a `use` line found: a module by its number in `Program.modules`, or `tree.NONE` for a line that
// names std, or nothing.
@derive(Copy)
pub type UseTarget {
    pub module: u32,
    // All names are the module; else the last one is an item in it.
    pub is_whole: bool,
}

pub type Module {
    // `a.b`, with the package in front of it if that is not the first one. That of the root is the name of its file.
    pub name: String,
    // Its number in `Program.packages`, and 0 if there are none.
    pub package: u32,
    pub path: String,
    pub file: File,
    // For each `use` line, in the order of the parts.
    pub uses: List[UseTarget],
}

// An error of the parser, or about a file that is not there.
pub type LoadError {
    pub path: String,
    pub report: Report,
}

pub type Program {
    // The root first, the others in the order in which they are found.
    pub modules: List[Module],
    // That of the root first. Empty if it has no dependencies.
    pub packages: List[Package],
    // Of all files. With one, nothing more can be said about the program.
    pub errors: List[LoadError],
}

type Found {
    name: String,
    package: u32,
    path: String,
    src: String,
    // The number of the file in the program before, if it is still the same one: then there is no text. Or `tree.NONE`.
    old: u32,
}

// Where files come from that are not read again: see `load_again`.
type Known {
    changed: Map[String, String],
    // Of the program before: by path, the number of the file.
    before: Map[String, u32],
}

// Where the name of a file starts in its path. Windows has two characters for it.
fn name_at(path: Str) -> usize {
    var at = 0usize
    for (i, b) in path.as_bytes().iter().enumerate() {
        if b == 47u8 || b == 92u8 { at = i + 1 }
    }
    at
}

// The text of the file, or its number in the program before.
fn find_text(io: Io, known: Known, file: String) -> Option[(String, u32)] {
    match known.changed.get(file) {
        Some(src) => return Some((src.clone(), tree.NONE)),
        None => {}
    }
    match known.before.get(file) {
        Some(number) => return Some((String.new(), number)),
        None => {}
    }
    match io.read_file(file.as_str()) {
        Ok(src) => Some((src, tree.NONE)),
        Err(_) => None,
    }
}

// The file of the module at `path`, which has no ending, and its text.
fn find_file(io: Io, known: Known, folder: Str, path: Str) -> Option[(String, String, u32)] {
    let ends = [".ks", "/mod.ks", ".pa", "/mod.pa"]
    for end in ends[..] {
        let file = f"{folder}{path}{end}".to_string()
        match find_text(io, known, file) {
            Some(found) => return Some((file, found.0, found.1)),
            None => {}
        }
    }
    None
}

// The names from `first` to `end`, with `between` in between.
fn joined(file: File, part: tree.Part, use_line: tree.Node, first: u32, end: u32, between: Str, names: Names) -> String {
    var out = String.new()
    for i in first..end {
        if i > first { out.push_str(between) }
        out.push_str(names.name(file.tree.number(part, use_line.a + i)))
    }
    out
}

fn not_found(module: Str, path: Str, span: errors.Span) -> Report {
    Report.hinted(
        Code.E0020, f"cannot find module `{module}`".to_string().as_str(),
        f"create `{path}.ks` relative to the root module".to_string().as_str(), span,
    )
}

// The name of the module that a package itself calls `local`.
fn full_name(packages: List[Package], package: u32, move local: String) -> String {
    if package == 0 { return local }
    let of = packages[checked package.to_usize()].name.as_str()
    if local.as_str() == LIB { of.to_string() } else { f"{of}.{local}".to_string() }
}

// By which a module is known: a module of the first package can have the name of another package that it does not know.
fn key(package: u32, name: Str) -> String {
    if package == 0 { name.to_string() } else { f"{package}/{name}".to_string() }
}

// Whether the file is in a folder `internal` of its package.
fn is_internal(packages: List[Package], package: u32, path: Str) -> bool {
    if package == 0 { return false }
    match path.strip_prefix(packages[checked package.to_usize()].folder.as_str()) {
        Some(rest) => rest.starts_with("internal/") || rest.contains("/internal/"),
        None => false,
    }
}

// Never fails. `src` is the text of the file at `root`.
pub fn load(io: Io, root: Str, move src: String, inout names: Names) -> Program {
    var changed = Map[String, String].new()
    let _ = changed.insert(root.to_string(), move src)
    var before = Program(modules: List.new(), packages: List.new(), errors: List.new())
    load_again(io, root, changed, &before, &names).0
}

// The program after changes: `changed` has the new texts by path, and all other files of `before` are as they were. These move from there
// to the new program. Also gives the number in `before` of each module whose file is such a one, or else `tree.NONE`.
pub fn load_again(io: Io, root: Str, changed: Map[String, String], inout before: Program, inout names: Names) -> (Program, List[u32]) {
    load_with(io, root, before.packages.clone(), List.new(), changed, &before, &names)
}

// The same with the packages of the program, and with more modules of the first one, which come right behind the root.
pub fn load_with(io: Io, root: Str, packages: List[Package], others: List[Extra], changed: Map[String, String], inout before: Program, inout names: Names) -> (Program, List[u32]) {
    var known_files = Known(changed: changed.clone(), before: Map.new())
    for (i, m) in before.modules.iter().enumerate() { let _ = known_files.before.insert(m.path.clone(), i.wrapping_to_u32()) }
    var taken = List[u32].new()
    let at = name_at(root)
    let folder = root[checked ..at]
    let file_name = root[checked at..]
    let root_name = match file_name.strip_suffix(".ks") {
        Some(name) => name,
        None => file_name.strip_suffix(".pa").unwrap_or(file_name),
    }
    // The number that each module has or will have: they are read in the order in which they are found.
    var known = Map[String, u32].new()
    let _ = known.insert(root_name.to_string(), 0)
    var waiting = Deque[Found].new()
    let root_path = root.to_string()
    waiting.push_back(match known_files.changed.get(root_path) {
        Some(src) => Found(name: root_name.to_string(), package: 0, path: root.to_string(), src: src.clone(), old: tree.NONE),
        None => Found(name: root_name.to_string(), package: 0, path: root.to_string(), src: String.new(), old: 0),
    })
    var modules = List[Module].new()
    var errors = List[LoadError].new()
    // The numbers of those that only their own package can use.
    var internals = Set[u32].new()
    for other in others {
        let (src, old) = match find_text(io, known_files, other.path) {
            Some(found) => found,
            None => {
                errors.push(LoadError(path: other.path.clone(), report: Report.new(Code.E0020, f"cannot read {other.path}".to_string().as_str(), None, Span(start: 0, end: 0))))
                continue
            }
        }
        let _ = known.insert(other.name.clone(), known.len().wrapping_to_u32())
        waiting.push_back(Found(name: other.name.clone(), package: 0, path: other.path.clone(), src: src, old: old))
    }
    loop {
        var next = match waiting.pop_front() {
            Some(next) => next,
            None => break,
        }
        var file = if next.old == tree.NONE {
            var src = String.new()
            swap(&src, &next.src)
            files.parse_file(move src, &names)
        } else {
            var same = files.empty()
            swap(&same, &before.modules[checked next.old.to_usize()].file)
            same
        }
        taken.push(next.old)
        var reports = List[Report].new()
        swap(&reports, &file.errors)
        var uses = List[UseTarget].new()
        // An unchanged file uses the same ones, so nobody has to look for the others that its lines could name.
        if next.old != tree.NONE {
            for i in 0..before.modules[checked next.old.to_usize()].uses.len() {
                var target = before.modules[checked next.old.to_usize()].uses[checked i]
                if target.module != tree.NONE {
                    let name = before.modules[checked target.module.to_usize()].name.clone()
                    let package = before.modules[checked target.module.to_usize()].package
                    let known_as = key(package, name.as_str())
                    match known.get(known_as) {
                        Some(number) => { target.module = number }
                        None => {
                            let path = before.modules[checked target.module.to_usize()].path.clone()
                            let text = known_files.changed.get(path)
                            let old = if text.is_none() { target.module } else { tree.NONE }
                            let src = match text {
                                Some(src) => src.clone(),
                                None => String.new(),
                            }
                            target.module = known.len().wrapping_to_u32()
                            let _ = known.insert(move known_as, target.module)
                            if is_internal(packages, package, path.as_str()) { let _ = internals.insert(target.module) }
                            waiting.push_back(Found(name: name, package: package, path: path, src: src, old: old))
                        }
                    }
                }
                uses.push(move target)
            }
        }
        var which = 0usize
        while next.old == tree.NONE && which < file.tree.parts.len() {
            let part = file.tree.parts[checked which]
            which += 1 + part.members.to_usize()
            if file.tree.root_kind(part) != NodeKind.Use { continue }
            let item = file.tree.node(part, part.node_count - 1)
            let line = file.tree.node(part, item.a)
            if line.b == 0 || file.tree.number(part, line.a) == STD {
                uses.push(UseTarget(module: tree.NONE, is_whole: false))
                continue
            }
            // The package, and how many names stand for it.
            var (package, first) = (next.package, 0u32)
            if !packages.is_empty() {
                for of in packages[checked next.package.to_usize()].dependencies[..] {
                    if of.name.as_str() == names.name(file.tree.number(part, line.a)) {
                        package = of.package
                        first = 1
                    }
                }
            }
            let of_package = if package == 0 { folder } else { packages[checked package.to_usize()].folder.as_str() }
            // The whole path is a module, or all but its last name.
            var found_at = tree.NONE
            var count = line.b
            while count > 0 && count + 1 >= line.b && found_at == tree.NONE {
                let is_lib = first == count
                let name = full_name(packages, package, if is_lib { LIB.to_string() } else { joined(file, part, line, first, count, ".", names) })
                let known_as = key(package, name.as_str())
                match known.get(known_as) {
                    Some(number) => { found_at = number }
                    None => {
                        let path = if is_lib { LIB.to_string() } else { joined(file, part, line, first, count, "/", names) }
                        match find_file(io, known_files, of_package, path.as_str()) {
                            Some((found, text, old)) => {
                                found_at = known.len().wrapping_to_u32()
                                let _ = known.insert(move known_as, found_at)
                                if is_internal(packages, package, found.as_str()) { let _ = internals.insert(found_at) }
                                waiting.push_back(Found(name: name, package: package, path: found, src: text, old: old))
                            }
                            None => {}
                        }
                    }
                }
                count -= 1
            }
            uses.push(UseTarget(module: found_at, is_whole: count + 1 == line.b))
            if found_at == tree.NONE {
                let span = file.span(part, item.first, item.last, names)
                let name = joined(file, part, line, 0, line.b, ".", names)
                if first == 0 {
                    let path = joined(file, part, line, 0, line.b, "/", names)
                    reports.push(not_found(name.as_str(), path.as_str(), span))
                } else {
                    let path = if line.b == 1 { LIB.to_string() } else { joined(file, part, line, 1, line.b, "/", names) }
                    reports.push(Report.hinted(Code.E0020, f"cannot find module `{name}`".to_string().as_str(), f"the package has no `{of_package}{path}.ks`".to_string().as_str(), span))
                }
            } else if package != next.package && internals.contains(found_at) {
                let (name, of) = (joined(file, part, line, 0, line.b, ".", names), packages[checked package.to_usize()].name.as_str())
                let text = f"`{name}` is in a folder `internal`: only the package `{of}` can use it".to_string()
                reports.push(Report.hinted(Code.E0021, text.as_str(), "use a module of the package that is in no such folder", file.span(part, item.first, item.last, names)))
            }
        }
        reports.sort_by_key(fn(r) => r.span.start)
        for r in reports.into_iter() { errors.push(LoadError(path: next.path.clone(), report: r)) }
        modules.push(Module(name: next.name, package: next.package, path: next.path, file: file, uses: uses))
    }
    (Program(modules: modules, packages: packages.clone(), errors: errors), taken)
}

// Puts the files back that `load_again` took.
pub fn give_back(inout before: Program, inout program: Program, taken: List[u32]) {
    for (i, old) in taken.iter().enumerate() {
        if old != tree.NONE { swap(&before.modules[checked old.to_usize()].file, &program.modules[checked i].file) }
    }
}
