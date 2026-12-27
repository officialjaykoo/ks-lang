// The KS side of `run.py compare`, which puts this next to the sources of `compiler/`: all errors of each program, and
// what is not checked yet, in the form of `rust/src/main.rs`.
//
//     new dump PACK
//     new types LIST    LIST is the output of `sema-rust types`. All go into one pool, and each line comes back with the
//                       id in front. The last line is the number of ids
//     new std PACK      the time to read and to enter std
//
// A program without errors of the loader also has a line `area` for each part of its files, with `done` or `open`, the
// kind, the file, and where it starts and ends. A function has two, for its head and its body. Std is one more.

use decls
use errors.Report
use inputs.read_files
use loader
use names.Names
use std_files
use std_files.StdFile
use tree
use tree.NodeKind
use tree_text
use type_text.Reader

// From the folder in which `run.py` starts this.
comptime let STD: Str = "crates/ks_sema/src/std"

fn load_std(io: Io, inout all: Names) -> List[StdFile] {
    std_files.load(io, STD, io.args()[checked 0].ends_with(".exe"), &all)
}

fn push_error(path: Str, report: Report, inout buf: String) {
    buf.write_format(f"error\t{path}\t{report.span.start}\t")
    tree_text.push_report(report, &buf)
    buf.push('\n')
}

fn push_area(state: Str, kind: Str, path: Str, start: u32, end: u32, inout buf: String) {
    buf.write_format(f"area\t{state}\t{kind}\t{path}\t{start}\t{end}\n")
}

fn kind_of(kind: NodeKind) -> Str {
    match kind {
        NodeKind.Use => "use",
        NodeKind.Type => "type",
        NodeKind.Enum => "type",
        NodeKind.Trait => "trait",
        NodeKind.Impl => "impl",
        NodeKind.AssocType => "associated type",
        NodeKind.ComptimeLet => "comptime",
        NodeKind.ComptimeBlock => "comptime",
        _ => "function",
    }
}

fn push_areas(m: loader.Module, all: Names, inout buf: String) {
    let path = m.path.as_str()
    let count = m.file.tree.parts.len()
    for i in 0..count {
        let part = m.file.tree.parts[checked i]
        let start = m.file.tokens.list[checked part.token.to_usize()].start
        // Up to the next part, so that there is nothing in between.
        let end = if i + 1 < count {
            m.file.tokens.list[checked m.file.tree.parts[checked i + 1].token.to_usize()].start
        } else {
            m.file.src.byte_len().wrapping_to_u32()
        }
        let kind = m.file.tree.root_kind(part)
        var head_end = end
        if kind == NodeKind.Fn {
            let root = m.file.tree.node(part, part.node_count - 1)
            let decl = if root.kind == NodeKind.Item { m.file.tree.node(part, root.a) } else { root }
            let body = m.file.tree.number(part, decl.b + 3)
            if body != tree.NONE {
                let block = m.file.tree.node(part, body)
                head_end = m.file.span(part, block.first, block.last, all).start
            }
        }
        // Whoever builds a check of the kind says `done` here. Those of attributes are not there yet.
        let is_done = kind == NodeKind.Use && m.file.tree.number(part, m.file.tree.node(part, part.node_count - 1).b + 1) == 0
        push_area(if is_done { "done" } else { "open" }, kind_of(kind), path, start, head_end, &buf)
        if head_end < end { push_area("open", "body", path, head_end, end, &buf) }
    }
}

fn types_back(io: Io, list: Str) {
    let text = io.read_file(list).unwrap()
    var all = Names.new()
    let std = load_std(io, &all)
    let program = loader.Program(modules: List.new(), errors: List.new())
    var reader = Reader.new(decls.enter(std, program), move all)
    var ids = List[u32].new()
    var buf = String.new()
    for line in text.split("\n") {
        if line.starts_with("== ") {
            buf.write_format(f"{line}\n")
        } else if !line.is_empty() {
            let id = reader.read(line)
            ids.push(id)
            buf.write_format(f"{id}\t")
            reader.push_text(id, &buf)
            buf.push('\n')
        }
    }
    buf.write_format(f"{reader.pool.len()}\n")
    // Again: nothing new.
    let count = reader.pool.len()
    var i = 0usize
    for line in text.split("\n") {
        if line.starts_with("== ") || line.is_empty() { continue }
        assert(reader.read(line) == ids[checked i])
        i += 1
    }
    assert(reader.pool.len() == count)
    io.print(buf.as_str())
}

fn time_std(io: Io) {
    var all = Names.new()
    let start = io.now()
    let std = load_std(io, &all)
    let read = io.now()
    let program = loader.Program(modules: List.new(), errors: List.new())
    let found = decls.enter(std, program)
    let end = io.now()
    io.println(f"{std.len()} files, {found.rows.len()} rows; read {read.since(start).as_nanos() / 1000} us, enter {end.since(read).as_nanos() / 1000} us")
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    assert(args.len() == 3)
    if args[1].as_str() == "types" { return types_back(io, args[2].as_str()) }
    if args[1].as_str() == "std" { return time_std(io) }
    let inputs = match read_files(io, args[2].as_str()) {
        Ok(inputs) => inputs,
        Err(_) => {
            io.eprintln("cannot read the programs")
            assert(false)
        }
    }
    var all = Names.new()
    let std = load_std(io, &all)
    var buf = String.new()
    for input in inputs {
        buf.clear()
        buf.write_format(f"== {input.0}\n")
        let program = loader.load(io, input.0.as_str(), input.1.copy(), &all)
        for e in program.errors { push_error(e.path.as_str(), e.report, &buf) }
        if program.errors.is_empty() {
            for m in program.modules { buf.write_format(f"module\t{m.path}\n") }
            for (module, report) in decls.enter(std, program).reports(program, all).into_iter() {
                push_error(program.modules[checked module].path.as_str(), report, &buf)
            }
            for m in program.modules { push_areas(m, all, &buf) }
            push_area("open", "std", "std", 0, 4294967295, &buf)
        }
        io.print(buf.as_str())
    }
}
