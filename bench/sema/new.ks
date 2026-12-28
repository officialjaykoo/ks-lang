// The KS side of `run.py compare`, which puts this next to the sources of `compiler/`: all errors of each program, and
// what is not checked yet, in the form of `rust/src/main.rs`.
//
//     new dump PACK
//     new types LIST    LIST is the output of `sema-rust types`. All go into one pool, and each line comes back with the
//                       id in front. The last line is the number of ids
//     new heads PACK LIST   LIST is the output of `sema-rust heads`. The same lines, with the types of `compiler/check/heads.ks`, or
//                       `open` behind the tab for what waits for a later job
//     new hir PACK LIST   LIST is the output of `sema-rust hir`. The same lines, with the bodies that KS has checked
//     new access PACK LIST   LIST is the output of `sema-rust access`. The same lines, with the access lists of these bodies
//     new edits PACK    PACK has programs and changes of them: `ROOT` starts one, and `ROOT|FILE` is the new text of a file. After each
//                       change the program is checked again and from the start, and both have to say the same
//     new whole PACK    all that the check of each program finds: the errors, and the bodies of functions and instances
//     new time FILE     milliseconds of seven checks of this program, without the time to read it
//     new std PACK      the time to read and to enter std
//
// A program without errors of the loader also has a line `area` for each part of its files, with `done` or `open`, the
// kind, the file, and where it starts and ends. A function has two, for its head and its body. Std is one more.

use access_text
use check
use check.access.Builder
use check.Bodies
use check.BodyState
use check.coherence
use check.copies
use check.decls
use base.errors.Report
use hir_text
use check.hir
use check.program
use check.program.Checked
use check.abilities.Answer
use check.heads.Heads
use check.heads.Sources
use check.heads.State
use inputs.read_files
use parse.loader
use check.lookup
use check.moves.Moves
use base.names
use base.names.Names
use check.signatures
use parse.std_files
use parse.std_files.StdFile
use parse.tree
use parse.tree.NodeKind
use tree_text
use type_text.Reader
use check.types
use check.types.Kind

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

// Whether all errors that Rust has in the head of a part are checked. Whoever builds a check of the kind says so here. Heads
// with type parameters wait for the uses in bodies.
fn is_done(h: Heads, s: Sources, of_bodies: Bodies, m: loader.Module, part: tree.Part, id: u32) -> bool {
    let row = h.decls.rows[checked id.to_usize()]
    if row.owner == tree.NONE && row.kind != NodeKind.Impl && row.flags & decls.WRONG != 0 { return true }
    if h.attribute(s, id, names.DERIVE) != tree.NONE {
        if (row.kind == NodeKind.Type || row.kind == NodeKind.Enum) && (of_bodies.states[checked id.to_usize()] == BodyState.Open || of_bodies.states[checked id.to_usize()] == BodyState.Unchecked) { return false }
    }
    if row.kind == NodeKind.Use || h.is_uncallable(s, id) { return true }
    if row.kind == NodeKind.Impl && m.file.tree.generics(part, m.file.tree.declaration(part)).1 > 0 {
        if row.flags & decls.WRONG != 0 { return true }
        // Only the bodies in it show what is wrong with its bounds.
        return row.flags & decls.OPEN == 0 && h.has_plain_params(s, id) && (h.all_declared || !has_bounds(m.file.tree, part)) && (row.flags & decls.UNFIT != 0 || h.first_generic(s, id) != tree.NONE || (!has_bounds(m.file.tree, part) && !is_bound(h, s, id)))
    }
    if row.kind == NodeKind.Impl { return row.flags & decls.OPEN == 0 && !has_bounds(m.file.tree, part) && !is_bound(h, s, id) }
    if row.owner != tree.NONE {
        let of = h.decls.rows[checked row.owner.to_usize()]
        if of.kind == NodeKind.Trait { return of.flags & decls.WRONG != 0 || ((row.kind != NodeKind.Fn || (row.flags & decls.OPEN == 0 && !has_requires(m.file.tree, part)))) }
        if (of.flags | row.flags) & decls.OPEN != 0 { return false }
        if h.is_by_bounds(s, id) { return of.flags & decls.UNFIT != 0 || is_done_by_bounds(h, s, of_bodies, m, part, id) }
        // Bodies with type parameters are checked in wrong impls too.
        let above = h.spot(s, row.owner)
        if s.file(above.which).tree.generics(above.part, above.decl).1 > 0 || (row.kind == NodeKind.Fn && is_generic(m.file.tree, part)) { return false }
        if of.flags & decls.LEFT_OUT != 0 { return true }
        if row.kind == NodeKind.AssocType && h.state(id) == State.Wrong && !has_checked_method(h, s, row.owner) { return false }
    }
    if row.kind == NodeKind.Trait { return true }
    if row.kind == NodeKind.ComptimeLet || row.kind == NodeKind.ComptimeBlock { return row.flags & decls.WRONG != 0 || h.state(id) == State.Right || h.state(id) == State.NoViews || h.state(id) == State.Wrong }
    if row.kind != NodeKind.AssocType && row.kind != NodeKind.Type && row.kind != NodeKind.Enum && row.kind != NodeKind.Fn && row.kind != NodeKind.ExternFn { return false }
    if row.flags & decls.WRONG != 0 { return true }
    if h.is_by_bounds(s, id) { return is_done_by_bounds(h, s, of_bodies, m, part, id) }
    // The condition is checked with the body.
    if row.kind == NodeKind.Fn && has_requires(m.file.tree, part) && body_state(h, s, of_bodies, id) == "open" { return false }
    let state = h.state(id)
    h.is_alone(s, id) && (state == State.Right || state == State.Wrong)
}

// The same for a part with type parameters.
fn is_done_by_bounds(h: Heads, s: Sources, of_bodies: Bodies, m: loader.Module, part: tree.Part, id: u32) -> bool {
    let state = h.state(id)
    if !h.all_declared || (state != State.Right && state != State.NoViews && state != State.Wrong) { return false }
    if h.decls.rows[checked id.to_usize()].flags & decls.OPEN != 0 { return false }
    if h.decls.rows[checked id.to_usize()].kind != NodeKind.Fn { return !h.lent.contains(id) && (state == State.Wrong || !has_view_use(h, s, id) || h.says_lent(id)) && (state != State.Wrong || !has_whole_use(h, id)) }
    !has_requires(m.file.tree, part) || body_state(h, s, of_bodies, id) != "open"
}

// Whether something is used with an argument that only lends. Rust says what is wrong with that at the declaration.
fn has_view_use(h: Heads, s: Sources, id: u32) -> bool {
    let is_fn = h.decls.rows[checked id.to_usize()].kind == NodeKind.Fn
    for i in 0..h.pool.len() {
        let item = h.pool.item(i.wrapping_to_u32())
        if item.kind != Kind.Declared && item.kind != Kind.FnItem { continue }
        // A function that is used so may use any type so.
        if item.a != id && (item.kind != Kind.FnItem || is_fn || h.decls.module(h.decls.rows[checked item.a.to_usize()]) == decls.STD) { continue }
        for arg in h.pool.list(item) { if is_lent(h, s, arg) { return true } }
    }
    false
}

// Whether a type is used with arguments that have no type parameter in them. Rust says what is wrong with each of these too.
fn has_whole_use(h: Heads, id: u32) -> bool {
    for i in 0..h.pool.len() {
        let item = h.pool.item(i.wrapping_to_u32())
        if item.kind == Kind.Declared && item.a == id && !h.has_param(i.wrapping_to_u32()) { return true }
    }
    false
}

// Rust asks for the associated types of an impl when it checks a method, but not for one whose signature is not that of the
// trait. This is not known here, as the types of the trait depend on them.
fn has_checked_method(h: Heads, s: Sources, id: u32) -> bool {
    for member in id + 1..id + 1 + h.spot(s, id).part.members {
        let row = h.decls.rows[checked member.to_usize()]
        if row.kind == NodeKind.Fn && row.flags & (decls.WRONG | decls.OPEN) == 0 && h.is_alone(s, member) { return true }
    }
    false
}

fn is_lent(h: Heads, s: Sources, ty: u32) -> bool {
    let item = h.pool.item(ty)
    if item.kind == Kind.Slice || item.kind == Kind.SliceMut || item.kind == Kind.LetPlace || item.kind == Kind.InoutPlace || item.kind == Kind.FnType || ty == types.STR { return true }
    if item.kind == Kind.Array { return is_lent(h, s, item.a) }
    if item.kind != Kind.Declared && item.kind != Kind.Tuple { return false }
    if item.kind == Kind.Declared {
        // One that is not known yet may lend too.
        if h.lang(s, item.a).1 || h.state(item.a) == State.Open { return true }
        if ty.to_usize() < h.second_class.len() && h.second_class[checked ty.to_usize()] == Answer.Yes { return true }
    }
    h.pool.list(item).iter().any(fn(part) => is_lent(h, s, part))
}

fn is_generic(t: tree.Tree, part: tree.Part) -> bool {
    if t.generics(part, t.declaration(part)).1 > 0 { return true }
    let (from, count) = t.inside(part, t.declaration(part))
    for p in 0..count {
        let kind = t.node(part, t.number(part, from + p)).kind
        if kind == NodeKind.ComptimeParam || kind == NodeKind.ComptimeSelfParam { return true }
    }
    false
}

fn has_requires(t: tree.Tree, part: tree.Part) -> bool {
    t.number(part, t.declaration(part).b + 2) != tree.NONE
}

// Whether a type parameter has a bound, or may only be a value.
fn has_bounds(t: tree.Tree, part: tree.Part) -> bool {
    let (from, count) = t.generics(part, t.declaration(part))
    for g in 0..count {
        let generic = t.node(part, t.number(part, from + g))
        if generic.kind != NodeKind.Generic || t.number(part, generic.b) > 0 { return true }
    }
    false
}

// Whether the type of an impl without bounds asks for some. With type parameters that is checked with the bodies.
fn is_bound(h: Heads, s: Sources, id: u32) -> bool {
    let at = h.spot(s, id)
    if s.file(at.which).tree.generics(at.part, at.decl).1 == 0 || h.of(id).is_empty() { return false }
    let item = h.pool.item(h.of(id)[checked 0])
    if item.kind != Kind.Declared { return false }
    let lang = h.lang(s, item.a).0
    let of = h.spot(s, item.a)
    lang == names.MUTEX || lang == names.RW_LOCK || has_bounds(s.file(of.which).tree, of.part)
}

// Whether a member is wrong, or what it is in: then nobody checks it.
fn is_skipped(h: Heads, s: Sources, id: u32) -> bool {
    let row = h.decls.rows[checked id.to_usize()]
    let of = h.decls.rows[checked row.owner.to_usize()]
    (row.flags | of.flags) & (decls.WRONG | decls.LEFT_OUT | decls.UNFIT) != 0 || (h.is_alone(s, id) && (h.state(id) == State.Wrong || h.state(row.owner) == State.Wrong))
}

// Whether all errors that Rust has in the body of a function are checked, but for those of later jobs: loans and the like.
fn body_state(h: Heads, s: Sources, of_bodies: Bodies, id: u32) -> Str {
    let state = of_bodies.states[checked id.to_usize()]
    let row = h.decls.rows[checked id.to_usize()]
    let is_by_bounds = h.is_by_bounds(s, id)
    if state == BodyState.Right || state == BodyState.Wrong { return "typed" }
    // Rust does not check it either.
    if state == BodyState.Unchecked && row.owner != tree.NONE && is_skipped(h, s, id) { return "done" }
    if row.owner == tree.NONE && row.flags & decls.WRONG != 0 { return "done" }
    if h.is_uncallable(s, id) { return "done" }
    if is_by_bounds && (!h.all_declared || h.state(id) == State.Wrong || (row.owner != tree.NONE && h.decls.rows[checked row.owner.to_usize()].flags & decls.UNFIT != 0)) { return "done" }
    if row.owner == tree.NONE && h.is_alone(s, id) && h.state(id) == State.Wrong { "done" } else { "open" }
}

fn push_areas(h: Heads, s: Sources, of_bodies: Bodies, m: loader.Module, first: u32, all: Names, inout buf: String) {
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
        push_area(if is_done(h, s, of_bodies, m, part, first + i.wrapping_to_u32()) { "done" } else { "open" }, kind_of(kind), path, start, head_end, &buf)
        if head_end < end { push_area(body_state(h, s, of_bodies, first + i.wrapping_to_u32()), "body", path, head_end, end, &buf) }
    }
}

fn types_back(io: Io, list: Str) {
    let text = io.read_file(list).unwrap()
    var all = Names.new()
    let std = load_std(io, &all)
    let program = loader.Program(modules: List.new(), errors: List.new())
    var reader = Reader.new(Heads.new(decls.enter(std, program)), move all)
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
    buf.write_format(f"{reader.heads.pool.len()}\n")
    // Again: nothing new.
    let count = reader.heads.pool.len()
    var i = 0usize
    for line in text.split("\n") {
        if line.starts_with("== ") || line.is_empty() { continue }
        assert(reader.read(line) == ids[checked i])
        i += 1
    }
    assert(reader.heads.pool.len() == count)
    io.print(buf.as_str())
}

fn is_right(state: State) -> bool {
    state == State.Right || state == State.NoViews || state == State.Needs
}

// `drop TYPE`, a tab, and whether something happens when a value of the type goes away.
fn push_drop(inout reader: Reader, s: Sources, line: Str, inout buf: String) {
    let end = line.find("\t").unwrap()
    buf.push_str(line[checked ..end + 1])
    let name = line[checked 5..end]
    // What the compiler makes for closures has no row.
    if name.contains("std::__") || name.contains("closure ") { return buf.push_str("open\n") }
    let ty = reader.read(name)
    let count = reader.heads.pool.len()
    let found = reader.heads.needs_drop(s, ty)
    if found == Answer.Yes { buf.push_str("yes\n") } else if found == Answer.No { buf.push_str("no\n") } else { buf.push_str("open\n") }
    // Asked again, nothing is made.
    if found != Answer.Unknown {
        let after = reader.heads.pool.len()
        assert(after >= count && reader.heads.needs_drop(s, ty) == found && reader.heads.pool.len() == after)
    }
}

// `of TRAIT.METHOD TYPE`, a tab, and the impl that the type has it from, with the types of the method.
fn push_method(inout reader: Reader, s: Sources, program: loader.Program, line: Str, inout buf: String) {
    let end = line.find("\t").unwrap()
    buf.push_str(line[checked ..end + 1])
    let name_end = line[checked 3..].find(" ").unwrap() + 3
    let trait_at = line.find("::").unwrap()
    let dot = line[checked trait_at..].find(".").unwrap() + trait_at
    let of = reader.trait_row(line[checked 3..dot])
    let ty = reader.read(line[checked name_end + 1..end])
    let (name, _) = reader.all.intern(line[checked ..name_end].as_bytes(), dot + 1)
    if of == tree.NONE { return buf.push_str("open\n") }
    let method = match lookup.of_trait(reader.heads, s, of, ty, name) {
        Some(method) => method,
        None => return buf.push_str(if reader.heads.pool.item(ty).kind == Kind.Closure { "open\n" } else { "none\n" }),
    }
    let imp = if method.imp == tree.NONE { of } else { method.imp }
    let module = reader.heads.decls.module(reader.heads.decls.rows[checked imp.to_usize()]).to_usize()
    let is_written = method.imp != tree.NONE && reader.heads.decls.rows[checked method.imp.to_usize()].kind == NodeKind.Impl
    var made = String.new()
    made.push_str(if module == 0 { "std" } else { program.modules[checked module - 1].name.as_str() })
    made.push_str(if is_written && reader.heads.decls.rows[checked method.row.to_usize()].owner == of { " default; " } else { " own; " })
    if line.ends_with("; ..") {
        buf.write_format(f"{made}..\n")
        return
    }
    var found = List[u32].new()
    if lookup.push_types(&reader.heads, s, method, ty, &found).is_err() { return buf.push_str("open\n") }
    buf.push_str(made.as_str())
    push_types(&reader, found, &buf)
}

fn push_types(inout reader: Reader, found: List[u32], inout buf: String) {
    for (i, id) in found.iter().enumerate() {
        if i > 0 { buf.push_str("; ") }
        // The HIR has `()` for the result `Never`.
        reader.push_text(if i == 0 && id == types.NEVER { types.UNIT } else { id }, &buf)
    }
    buf.push('\n')
}

// One line of `sema-rust heads`: `sig NAME` or `fields TYPE`, a tab and types.
fn push_head(inout reader: Reader, s: Sources, methods: Map[String, u32], line: Str, inout buf: String) {
    let end = line.find("\t").unwrap()
    buf.push_str(line[checked ..end + 1])
    let is_signature = line.starts_with("sig ")
    let name = line[checked if is_signature { 4 } else { 7 }..end]
    var found = List[u32].new()
    if is_signature {
        let row = match methods.get(name) {
            Some(row) => row,
            None => reader.row(name),
        }
        if row == tree.NONE { return buf.push_str("open\n") }
        let state = reader.heads.ask(s, row)
        if !is_right(state) { return buf.push_str("open\n") }
        for id in reader.heads.of(row) { found.push(id) }
    } else {
        let of = reader.read(name)
        let item = reader.heads.pool.item(of)
        // What the compiler makes for closures.
        if item.kind != Kind.Declared || item.a.to_usize() >= reader.heads.decls.rows.len() { return buf.push_str("open\n") }
        let state = reader.heads.ask(s, item.a)
        if !is_right(state) { return buf.push_str("open\n") }
        for i in 0..reader.heads.of(item.a).len() {
            let field = reader.heads.of(item.a)[checked i]
            match reader.heads.replaced(s, field, of) {
                Some(id) => found.push(id),
                None => return buf.push_str("open\n"),
            }
        }
    }
    push_types(&reader, found, &buf)
}

// `fn NAME`, a tab, and its body in the form of `hir_text.ks`.
fn push_body(inout reader: Reader, s: Sources, of_bodies: Bodies, methods: Map[String, u32], instances: Map[String, u32], line: Str, what: Listed, inout buf: String) {
    let end = line.find("\t").unwrap()
    buf.push_str(line[checked ..end + 1])
    let name = line[checked line.find(" ").unwrap() + 1..end]
    if !line.starts_with("fn ") {
        let number = instances.get(name).unwrap_or(tree.NONE)
        // Its body is made from the fields.
        if number == tree.NONE && name.starts_with("std::__soa_List__") && instances.has_key(name) { return buf.push_str("(columns)\n") }
        if number == tree.NONE { return buf.push_str(if instances.has_key(name) { "reached\topen\n" } else { "open\n" }) }
        push_text(&reader, s, of_bodies.bodies[checked number.to_usize()], what, &buf)
        return
    }
    let row = match methods.get(name) {
        Some(row) => row,
        None => if name.starts_with("of ") { tree.NONE } else { reader.row(name) },
    }
    let number = if row == tree.NONE { instances.get(name).unwrap_or(tree.NONE) } else { of_bodies.numbers[checked row.to_usize()] }
    if number == tree.NONE { return buf.push_str("open\n") }
    push_text(&reader, s, of_bodies.bodies[checked number.to_usize()], what, &buf)
}

fn push_text(inout reader: Reader, s: Sources, body: hir.Body, what: Listed, inout buf: String) {
    let at = reader.heads.spot(s, body.row)
    if what == Listed.Accesses {
        var builder = Builder.new()
        builder.build(&reader.heads, s, body, false)
        var moves = Moves.new()
        moves.read(builder.made, body, false)
        access_text.push(reader.all, s.file(at.which), at.part, builder.made, body, move moves, &buf)
        buf.push('\n')
        return
    }
    hir_text.push(reader, s.file(at.which), at.part, start_of(s, at.which), body, &buf)
    buf.push('\n')
}

// Rust counts the places in std from this number on at its first file, with a line break between two.
fn start_of(s: Sources, which: usize) -> u64 {
    if which >= s.std.len() { return 0 }
    var start = 1usize << 40usize
    for i in 0..which { start += s.std[checked i].file.src.byte_len() + 1 }
    start.to_u64()
}

// The names of the closures, as `Reader` has them.
fn name_closures(inout reader: Reader, s: Sources) {
    for i in 0..reader.heads.closures.places.len() {
        let (row, id) = reader.heads.closures.places[checked i]
        // It was in an earlier text of the program.
        if !reader.heads.closures.is_there(i.wrapping_to_u32()) {
            reader.closures.push(String.new())
            continue
        }
        let at = reader.heads.spot(s, row)
        let node = s.file(at.which).tree.node(at.part, id)
        let start = start_of(s, at.which) + s.file(at.which).span(at.part, node.first, node.last, reader.all).start.to_u64()
        let module = reader.heads.decls.module(reader.heads.decls.rows[checked row.to_usize()]).to_usize()
        let name = if module == 0 { "std" } else { s.program.modules[checked module - 1].name.as_str() }
        reader.closures.push(f"{name}@{start}".to_string())
    }
}

// The numbers of the bodies of all instances, by their names.
fn instances_of(reader: Reader, of_bodies: Bodies) -> Map[String, u32] {
    var found = Map[String, u32].new()
    for it in of_bodies.instances.list {
        if reader.heads.has_param(it.item) { continue }
        var name = String.new()
        reader.push_function(it.item, &name)
        let _ = found.insert(move name, it.number)
    }
    found
}

// The methods of impls with the names that they have in Rust: `module::Type__name`, with the module in front of the type
// again if it is not the root.
fn methods_of(inout h: Heads, s: Sources, all: Names) -> Map[String, u32] {
    var found = Map[String, u32].new()
    var inherent = Map[String, u32].new()
    for i in 0..h.decls.rows.len() {
        let row = h.decls.rows[checked i]
        if row.owner == tree.NONE || row.kind != NodeKind.Fn { continue }
        let owner = h.decls.rows[checked row.owner.to_usize()]
        if owner.kind != NodeKind.Impl { continue }
        let module = h.decls.module(row).to_usize()
        var name = String.new()
        name.push_str(if module == 0 { "std" } else { s.program.modules[checked module - 1].name.as_str() })
        name.push_str("::")
        if module > 1 {
            for c in s.program.modules[checked module - 1].name.chars() { name.push(if c == '.' { '_' } else { c }) }
            name.push_str("__")
        }
        name.write_format(f"{all.name(owner.name)}__{all.name(row.name)}")
        // One without a trait has it before those of traits. Two impls can have it for different traits: then it names none.
        let of_trait = h.trait_of(s, row.owner) != tree.NONE
        if of_trait && inherent.has_key(name.as_str()) { continue }
        if !of_trait { let _ = inherent.insert(name.copy(), 0) }
        let id = if of_trait && found.has_key(name.as_str()) { tree.NONE } else { i.wrapping_to_u32() }
        let _ = found.insert(move name, id)
    }
    found
}

// Those of traits: `of module::Trait.name type`.
fn push_methods_of_traits(inout reader: Reader, s: Sources, inout found: Map[String, u32]) {
    for id in 0..reader.heads.decls.rows.len().wrapping_to_u32() {
        let row = reader.heads.decls.rows[checked id.to_usize()]
        if row.kind != NodeKind.Fn || row.owner == tree.NONE || reader.heads.decls.module(row) == decls.STD || !reader.heads.is_alone(s, id) { continue }
        if reader.heads.decls.rows[checked row.owner.to_usize()].kind != NodeKind.Impl || reader.heads.of(row.owner).is_empty() { continue }
        let of = reader.heads.trait_of(s, row.owner)
        if of == tree.NONE { continue }
        let method = reader.heads.method_of(of, row.name)
        if method == tree.NONE { continue }
        reader.heads.pool.start()
        reader.heads.pool.push(reader.heads.of(row.owner)[checked 0])
        let item = reader.heads.pool.end(Kind.FnItem, method)
        var name = String.new()
        reader.push_function(item, &name)
        let _ = found.insert(move name, id)
    }
}

// What `sema-rust` lists about each program of a pack.
@derive(Copy, Eq)
enum Listed { Heads, Bodies, Accesses }

fn lists_back(io: Io, what: Listed, pack: Str, list: Str) {
    var texts = Map[String, String].new()
    for input in read_files(io, pack).unwrap().into_iter() { let _ = texts.insert(input.0.copy(), input.1.copy()) }
    var all = Names.new()
    let std = load_std(io, &all)
    let none = loader.Program(modules: List.new(), errors: List.new())
    var reader = Reader.new(Heads.new(decls.enter(std, none)), move all)
    var sources = Sources(std: std, program: none)
    var methods = Map[String, u32].new()
    var instances = Map[String, u32].new()
    var of_bodies = check.check(&reader.heads, sources, reader.all)
    var buf = String.new()
    let text = io.read_file(list).unwrap()
    for line in text.split("\n") {
        if line.is_empty() { continue }
        if line.starts_with("fn ") || line.starts_with("instance ") || line.starts_with("std ") {
            push_body(&reader, sources, of_bodies, methods, instances, line, what, &buf)
            continue
        }
        if line.starts_with("drop ") {
            push_drop(&reader, sources, line, &buf)
            continue
        }
        if line.starts_with("of ") {
            push_method(&reader, sources, sources.program, line, &buf)
            continue
        }
        if !line.starts_with("== ") {
            push_head(&reader, sources, methods, line, &buf)
            continue
        }
        io.print(buf.as_str())
        buf.clear()
        buf.write_format(f"{line}\n")
        let path = line[checked 3..]
        sources.program = loader.load(io, path, texts.get(path).unwrap().copy(), &reader.all)
        reader.heads = Heads.new(decls.enter(sources.std, sources.program))
        let of_impls = coherence.check(&reader.heads, sources)
        let _ = signatures.check(&reader.heads, sources, of_impls)
        reader.start_program()
        for (i, m) in sources.program.modules.iter().enumerate() { let _ = reader.modules.insert(m.name.copy(), i.wrapping_to_u32() + 1) }
        if what != Listed.Heads {
            copies.check(&reader.heads, sources)
            reader.heads.check(sources, reader.all)
            of_bodies = check.check(&reader.heads, sources, reader.all)
            reader.columns.clear()
            for id in 0..reader.heads.decls.rows.len().wrapping_to_u32() {
                if reader.heads.decls.rows[checked id.to_usize()].kind == NodeKind.Type && reader.heads.has_attribute(sources, id, names.SOA) { let _ = reader.columns.insert(id) }
            }
        }
        name_closures(&reader, sources)
        instances = instances_of(reader, of_bodies)
        methods = methods_of(&reader.heads, sources, reader.all)
        push_methods_of_traits(&reader, sources, &methods)
    }
    io.print(buf.as_str())
}

// All that a check found: the errors, and the bodies of functions and instances as text. Gives how many bodies there are.
fn push_checked(inout reader: Reader, inout made: Checked, s: Sources, inout buf: String) -> usize {
    for r in made.reports { push_error(s.program.modules[checked r.0].path.as_str(), r.1, &buf) }
    swap(&reader.heads, &made.heads)
    reader.start_program()
    name_closures(&reader, s)
    var count = 0usize
    for id in 0..reader.heads.decls.rows.len().wrapping_to_u32() {
        let number = made.bodies.numbers[checked id.to_usize()]
        buf.write_format(f"{id} {made.bodies.states[checked id.to_usize()]} ")
        if number == tree.NONE {
            buf.push('\n')
            continue
        }
        count += 1
        push_text(&reader, s, made.bodies.bodies[checked number.to_usize()], Listed.Bodies, &buf)
    }
    for it in made.bodies.instances.list {
        reader.push_function(it.item, &buf)
        buf.push(' ')
        if it.number == tree.NONE {
            buf.push('\n')
            continue
        }
        count += 1
        push_text(&reader, s, made.bodies.bodies[checked it.number.to_usize()], Listed.Bodies, &buf)
    }
    swap(&reader.heads, &made.heads)
    count
}

fn check_edits(io: Io, inputs: List[(String, String)]) {
    var all = Names.new()
    let std = load_std(io, &all)
    let none = loader.Program(modules: List.new(), errors: List.new())
    var reader = Reader.new(Heads.new(decls.enter(std, none)), Names.new())
    var sources = Sources(std: std, program: none)
    var last = Option[Checked].None
    for input in inputs {
        let start = match input.0.find("|") {
            None => {
                sources.program = loader.load(io, input.0.as_str(), input.1.copy(), &all)
                last = None
                if sources.program.errors.is_empty() { last = Some(program.check_program(sources, all)) }
                io.println(f"== {input.0}: {sources.program.errors.len()} errors in the files")
                continue
            }
            Some(at) => at,
        }
        var changed = Map[String, String].new()
        let _ = changed.insert(input.0.as_str()[checked start + 1..].to_string(), input.1.copy())
        var before = loader.Program(modules: List.new(), errors: List.new())
        swap(&before, &sources.program)
        let t0 = io.now()
        let (next, taken) = loader.load_again(io, input.0.as_str()[checked ..start], changed, &before, &all)
        sources.program = next
        if !sources.program.errors.is_empty() {
            loader.give_back(&before, &sources.program, taken)
            swap(&before, &sources.program)
            io.println("a wrong file")
            continue
        }
        var old = Option[Checked].None
        swap(&old, &last)
        let t1 = io.now()
        var again = match old {
            Some(checked_before) => program.check_again(move checked_before, move before, taken, sources, all),
            None => program.check_program(sources, all),
        }
        let t2 = io.now()
        var fresh = program.check_program(sources, all)
        let t3 = io.now()
        swap(&reader.all, &all)
        var (a, b) = (String.new(), String.new())
        let _ = push_checked(&reader, &again, sources, &a)
        let count = push_checked(&reader, &fresh, sources, &b)
        swap(&reader.all, &all)
        let times = f"load {t1.since(t0).as_nanos() / 1000} us, again {t2.since(t1).as_nanos() / 1000} us, from the start {t3.since(t2).as_nanos() / 1000} us".to_string()
        if a == b {
            io.println(f"same: {again.reports.len()} errors, {count} bodies, {again.taken} taken; {times}")
        } else {
            io.println(f"different: {again.reports.len()} and {fresh.reports.len()} errors; {times}")
            var rest = b.split("\n")
            for line in a.split("\n") {
                let other = rest.next().unwrap_or("nothing")
                if line == other { continue }
                // From a little before the place at which they part.
                var at = 0usize
                while at < line.byte_len() && at < other.byte_len() && line.as_bytes()[checked at] == other.as_bytes()[checked at] { at += 1 }
                at = if at > 300 { at - 300 } else { 0 }
                io.println(f"  again: {part_of(line, at)}\n  fresh: {part_of(other, at)}")
                break
            }
        }
        last = Some(again)
    }
}

fn part_of(line: Str, at: usize) -> Str {
    line[checked (if at < line.byte_len() { at } else { line.byte_len() })..(if line.byte_len() > at + 500 { at + 500 } else { line.byte_len() })]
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

fn times(io: Io, path: Str) {
    var all = Names.new()
    let std = load_std(io, &all)
    let text = match io.read_file(path) {
        Ok(text) => text,
        Err(_) => { assert(false) }
    }
    let sources = Sources(std: std, program: loader.load(io, path, move text, &all))
    assert(sources.program.errors.is_empty())
    for _ in 0..7 {
        let start = io.now()
        let made = program.check_program(sources, all)
        io.println(f"{io.now().since(start).as_nanos().to_f64() / 1000000.0}")
        assert(made.reports.is_empty())
    }
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    if args.len() == 4 && args[1].as_str() == "heads" { return lists_back(io, Listed.Heads, args[2].as_str(), args[3].as_str()) }
    if args.len() == 4 && args[1].as_str() == "hir" { return lists_back(io, Listed.Bodies, args[2].as_str(), args[3].as_str()) }
    if args.len() == 4 && args[1].as_str() == "access" { return lists_back(io, Listed.Accesses, args[2].as_str(), args[3].as_str()) }
    assert(args.len() == 3)
    if args[1].as_str() == "types" { return types_back(io, args[2].as_str()) }
    if args[1].as_str() == "time" { return times(io, args[2].as_str()) }
    if args[1].as_str() == "std" { return time_std(io) }
    let inputs = match read_files(io, args[2].as_str()) {
        Ok(inputs) => inputs,
        Err(_) => {
            io.eprintln("cannot read the programs")
            assert(false)
        }
    }
    if args[1].as_str() == "edits" { return check_edits(io, inputs) }
    let is_whole = args[1].as_str() == "whole"
    var all = Names.new()
    let std = load_std(io, &all)
    var buf = String.new()
    var sources = Sources(std: std, program: loader.Program(modules: List.new(), errors: List.new()))
    var reader = Reader.new(Heads.new(decls.enter(sources.std, sources.program)), Names.new())
    for input in inputs {
        buf.clear()
        buf.write_format(f"== {input.0}\n")
        sources.program = loader.load(io, input.0.as_str(), input.1.copy(), &all)
        for e in sources.program.errors { push_error(e.path.as_str(), e.report, &buf) }
        if is_whole && sources.program.errors.is_empty() {
            var made = program.check_program(sources, all)
            swap(&reader.all, &all)
            let _ = push_checked(&reader, &made, sources, &buf)
            swap(&reader.all, &all)
        } else if sources.program.errors.is_empty() {
            for m in sources.program.modules { buf.write_format(f"module\t{m.path}\n") }
            let made = program.check_program(sources, all)
            for r in made.reports {
                push_error(sources.program.modules[checked r.0].path.as_str(), r.1, &buf)
            }
            for (i, m) in sources.program.modules.iter().enumerate() {
                push_areas(made.heads, sources, made.bodies, m, made.heads.decls.files[checked sources.std.len() + i].first, all, &buf)
            }
            push_area("open", "std", "std", 0, 4294967295, &buf)
        }
        io.print(buf.as_str())
    }
}
