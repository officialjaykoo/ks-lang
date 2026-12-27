// The lexer and parser of `compiler/` for `run.py file-compare`, `lex-compare` and `lex-race`, which put this next to its
// sources.
//
//     new dump LIST              tokens, tree and errors of each file that LIST names, as `{:?}` of Rust writes them
//     new dump-lex LIST          only the tokens, and the errors of the lexer
//     new bench LIST ROUNDS      the time over all files, ROUNDS times
//     new bench-lex LIST ROUNDS  that of the lexer alone

use errors
use files
use item_text
use lexer
use names
use text
use tree
use tree_text
use tree_text.Shown

// Those that `list` names, a path on each line, or that a `.pack` has: a path and a text, with a 0 byte behind each.
fn read_files(io: Io, list: Str) -> Result[List[(String, String)], IoError] {
    let names = io.read_file(list)?
    var files = List[(String, String)].new()
    if list.ends_with(".pack") {
        var path = ""
        var is_path = true
        for piece in names.split("\0") {
            if is_path { path = piece } else { files.push((path.to_string(), piece.to_string())) }
            is_path = !is_path
        }
        return Ok(files)
    }
    for path in names.lines() {
        files.push((path.to_string(), io.read_file(path)?))
    }
    Ok(files)
}

fn write_token(tokens: lexer.Tokens, i: usize, src: Str, all: names.Names, inout buf: String) {
    buf.push_str("Token { kind: ")
    errors.push_token(tokens, i, src, all, &buf)
    buf.write_format(f", span: Span {{ start: {tokens.list[checked i].start}, end: {tokens.end(i, src, all)} }} }}\n")
}

fn dump_tokens(path: Str, tokens: lexer.Tokens, src: Str, all: names.Names, inout buf: String) {
    buf.write_format(f"== {path}\n")
    for i in 0..tokens.list.len() { write_token(tokens, i, src, all, &buf) }
    for e in tokens.errors {
        buf.push_str("LexError { message: ")
        text.debug_str(e.message.as_str(), &buf)
        buf.write_format(f", span: Span {{ start: {e.span.start}, end: {e.span.end} }} }}\n")
    }
}

fn dump(io: Io, inputs: List[(String, String)], has_tree: bool) {
    var all = names.Names.new()
    var buf = String.new()
    for f in inputs {
        buf.clear()
        if !has_tree {
            let tokens = lexer.lex(f.1.as_str(), &all)
            dump_tokens(f.0.as_str(), tokens, f.1.as_str(), all, &buf)
            io.print(buf.as_str())
            continue
        }
        let file = files.parse_file(f.1.copy(), &all)
        dump_tokens(f.0.as_str(), file.tokens, f.1.as_str(), all, &buf)
        let count = file.tree.parts.len()
        var shown = Shown(file: file, part: tree.Part(token: 0, nodes: 0, node_count: 0, extra: 0, extra_count: 0, inner: 0, members: 0, close: 0))
        var which = 0usize
        while which < count { which = item_text.push_item(&shown, all, which, &buf) }
        for e in shown.file.errors {
            tree_text.push_report(e, &buf)
            buf.push('\n')
        }
        io.print(buf.as_str())
    }
}

// The end of each token, which the lexer leaves for later.
fn sum_ends(tokens: lexer.Tokens, src: Str, all: names.Names) -> usize {
    var sum = 0usize
    for i in 0..tokens.list.len() { sum += tokens.end(i, src, all).to_usize() }
    sum
}

fn free(move tokens: lexer.Tokens) {}
fn free_names(move all: names.Names) {}

fn bench_lex(io: Io, files: List[(String, String)], rounds: usize) {
    var (lex_ns, ends_ns, free_ns) = (0u64, 0u64, 0u64)
    var (lex_allocs, tokens_count, error_count, ends) = (0usize, 0usize, 0usize, 0usize)
    for _ in 0..rounds {
        let a0 = alloc_count()
        let t0 = io.now()
        var all = names.Names.new()
        lex_ns += io.now().since(t0).as_nanos()
        lex_allocs += alloc_count() - a0
        for f in files {
            let src = f.1.as_str()
            let a1 = alloc_count()
            let t1 = io.now()
            let tokens = lexer.lex(src, &all)
            let t2 = io.now()
            lex_allocs += alloc_count() - a1
            tokens_count += tokens.list.len()
            error_count += tokens.errors.len()
            let t3 = io.now()
            ends += sum_ends(tokens, src, all)
            let t4 = io.now()
            free(move tokens)
            let t5 = io.now()
            lex_ns += t2.since(t1).as_nanos()
            ends_ns += t4.since(t3).as_nanos()
            free_ns += t5.since(t4).as_nanos()
        }
        let t6 = io.now()
        free_names(move all)
        free_ns += io.now().since(t6).as_nanos()
    }
    io.println(f"lex_ns={lex_ns} ends_ns={ends_ns} free_ns={free_ns}")
    io.println(f"tokens={tokens_count} errors={error_count} ends={ends} lex_allocs={lex_allocs}")
}

fn free_file(move file: files.File) {}

fn bench(io: Io, inputs: List[(String, String)], rounds: usize) {
    var (lex_ns, parse_ns, free_ns) = (0u64, 0u64, 0u64)
    var (lex_allocs, parse_allocs, tokens_count, items, nodes, error_count) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize)
    for _ in 0..rounds {
        let t0 = io.now()
        var all = names.Names.new()
        lex_ns += io.now().since(t0).as_nanos()
        for f in inputs {
            let a0 = alloc_count()
            let t1 = io.now()
            let tokens = lexer.lex(f.1.as_str(), &all)
            let t2 = io.now()
            let a1 = alloc_count()
            let src = f.1.copy()
            tokens_count += tokens.list.len()
            let a2 = alloc_count()
            let t3 = io.now()
            let file = files.parse_tokens(move src, move tokens, &all)
            let t4 = io.now()
            parse_allocs += alloc_count() - a2
            lex_allocs += a1 - a0
            // All parts without the members of others.
            items += file.tree.parts.len()
            for part in file.tree.parts { items -= part.members.to_usize() }
            nodes += file.tree.nodes.len()
            error_count += file.errors.len()
            let t5 = io.now()
            free_file(move file)
            free_ns += io.now().since(t5).as_nanos()
            lex_ns += t2.since(t1).as_nanos()
            parse_ns += t4.since(t3).as_nanos()
        }
        let t6 = io.now()
        free_names(move all)
        free_ns += io.now().since(t6).as_nanos()
    }
    io.println(f"lex_ns={lex_ns} parse_ns={parse_ns} free_ns={free_ns}")
    io.println(f"tokens={tokens_count} errors={error_count} items={items} nodes={nodes}")
    io.println(f"lex_allocs={lex_allocs} parse_allocs={parse_allocs}")
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    assert(args.len() >= 3)
    let inputs = match read_files(io, args[2].as_str()) {
        Ok(inputs) => inputs,
        Err(_) => {
            io.eprintln("cannot read the files")
            assert(false)
        }
    }
    let command = args[1].as_str()
    if command.starts_with("dump") {
        dump(io, inputs, command == "dump")
        return
    }
    assert(args.len() >= 4)
    let rounds = args[3].try_parse_usize().unwrap()
    if command == "bench" { bench(io, inputs, rounds) } else { bench_lex(io, inputs, rounds) }
}
