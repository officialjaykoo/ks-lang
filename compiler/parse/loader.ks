// A program: its root file and all files that it uses, each parsed once.
//
//     var names = Names.new()
//     let program = loader.load(io, "app/main.ks", io.read_file("app/main.ks")?, &names)
//
// `use a.b.c` names the file `a/b/c.ks` or `a/b/c/mod.ks` next to the root file, or else the item `c` of `a/b.ks` or
// `a/b/mod.ks`. Modules of std have no file.

use base.errors
use base.errors.Code
use base.errors.Report
use parse.files
use parse.files.File
use parse.lexer
use base.names.Names
use base.names.STD
use std.collections.Deque
use parse.tree
use parse.tree.NodeKind

// What the names of a `use` line found: a module by its number in `Program.modules`, or `tree.NONE` for a line that
// names std, or nothing.
@derive(Copy)
pub type UseTarget {
    pub module: u32,
    // All names are the module; else the last one is an item in it.
    pub is_whole: bool,
}

pub type Module {
    // `a.b`. That of the root is the name of its file.
    pub name: String,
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
    // Of all files. With one, nothing more can be said about the program.
    pub errors: List[LoadError],
}

type Found {
    name: String,
    path: String,
    src: String,
}

// Where the name of a file starts in its path.
fn name_at(path: Str) -> usize {
    var at = 0usize
    for (i, b) in path.as_bytes().iter().enumerate() {
        if b == 47u8 { at = i + 1 }
    }
    at
}

// The file of the module at `path`, which has no ending, and its text.
fn find_file(io: Io, folder: Str, path: Str) -> Option[(String, String)] {
    let ends = ["", "/mod"]
    for end in ends[..] {
        let file = f"{folder}{path}{end}.ks".to_string()
        match io.read_file(file.as_str()) {
            Ok(src) => return Some((file, src)),
            Err(_) => {}
        }
    }
    None
}

// The first `count` names, with `between` in between.
fn joined(file: File, part: tree.Part, use_line: tree.Node, count: u32, between: Str, names: Names) -> String {
    var out = String.new()
    for i in 0..count {
        if i > 0 { out.push_str(between) }
        out.push_str(names.name(file.tree.number(part, use_line.a + i)))
    }
    out
}

fn not_found(module: Str, path: Str, span: lexer.Span) -> Report {
    Report.hinted(
        Code.E0020, f"cannot find module `{module}`".to_string().as_str(),
        f"create `{path}.ks` relative to the root module".to_string().as_str(), span,
    )
}

// Never fails. `src` is the text of the file at `root`.
pub fn load(io: Io, root: Str, move src: String, inout names: Names) -> Program {
    let at = name_at(root)
    let folder = root[checked ..at]
    let file_name = root[checked at..]
    let root_name = match file_name.strip_suffix(".ks") {
        Some(name) => name,
        None => file_name,
    }
    // The number that each module has or will have: they are read in the order in which they are found.
    var known = Map[String, u32].new()
    let _ = known.insert(root_name.to_string(), 0)
    var waiting = Deque[Found].new()
    waiting.push_back(Found(name: root_name.to_string(), path: root.to_string(), src: src))
    var modules = List[Module].new()
    var errors = List[LoadError].new()
    loop {
        let next = match waiting.pop_front() {
            Some(next) => next,
            None => break,
        }
        var file = files.parse_file(move next.src, &names)
        var reports = List[Report].new()
        swap(&reports, &file.errors)
        var uses = List[UseTarget].new()
        var which = 0usize
        while which < file.tree.parts.len() {
            let part = file.tree.parts[checked which]
            which += 1 + part.members.to_usize()
            if file.tree.root_kind(part) != NodeKind.Use { continue }
            let item = file.tree.node(part, part.node_count - 1)
            let line = file.tree.node(part, item.a)
            if line.b == 0 || file.tree.number(part, line.a) == STD {
                uses.push(UseTarget(module: tree.NONE, is_whole: false))
                continue
            }
            // The whole path is a module, or all but its last name.
            var found_at = tree.NONE
            var count = line.b
            while count > 0 && count + 1 >= line.b && found_at == tree.NONE {
                let name = joined(file, part, line, count, ".", names)
                match known.get(name) {
                    Some(number) => { found_at = number }
                    None => {
                        let path = joined(file, part, line, count, "/", names)
                        match find_file(io, folder, path.as_str()) {
                            Some((found, text)) => {
                                found_at = known.len().wrapping_to_u32()
                                let _ = known.insert(name.copy(), found_at)
                                waiting.push_back(Found(name: name, path: found, src: text))
                            }
                            None => {}
                        }
                    }
                }
                count -= 1
            }
            uses.push(UseTarget(module: found_at, is_whole: count + 1 == line.b))
            if found_at == tree.NONE {
                let (name, path) = (joined(file, part, line, line.b, ".", names), joined(file, part, line, line.b, "/", names))
                reports.push(not_found(name.as_str(), path.as_str(), file.span(part, item.first, item.last, names)))
            }
        }
        reports.sort_by_key(fn(r) => r.span.start)
        for r in reports.into_iter() { errors.push(LoadError(path: next.path.copy(), report: r)) }
        modules.push(Module(name: next.name, path: next.path, file: file, uses: uses))
    }
    Program(modules: modules, errors: errors)
}
