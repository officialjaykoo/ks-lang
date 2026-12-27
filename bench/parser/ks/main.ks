// The KS side of the parser race: `crates/ks_syntax` in KS, with the same functions and the same boxed tree.
//
//     parser dump LIST          tokens, tree and errors of each file that LIST names, one path on a line
//     parser bench LIST ROUNDS  the time of each phase, over all files, ROUNDS times

use ast
use dump
use lexer
use parser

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

fn print_line[T: Debug](io: Io, value: T, inout buf: String) {
    buf.clear()
    value.debug(&buf)
    buf.push('\n')
    io.print(buf.as_str())
}

fn dump_file(io: Io, path: Str, src: Str) {
    io.print(f"== {path}\n")
    var buf = String.new()
    let (tokens, lex_errors) = lexer.lex_all(src)
    for t in tokens { print_line(io, t, &buf) }
    for e in lex_errors { print_line(io, e, &buf) }
    let (module, errors) = parser.parse_all(src)
    for item in module.items { print_line(io, item, &buf) }
    for e in errors { print_line(io, e, &buf) }
}

fn drop_all(move module: ast.Module, move errors: List[parser.ParseError]) {}

fn bench(io: Io, files: List[(String, String)], rounds: usize) {
    var (lex_ns, parse_ns, free_ns) = (0u64, 0u64, 0u64)
    var (lex_allocs, parse_allocs) = (0usize, 0usize)
    var (token_count, item_count, error_count) = (0usize, 0usize, 0usize)
    for _ in 0..rounds {
        for f in files {
            let src = f.1.as_str()
            let a0 = alloc_count()
            let t0 = io.now()
            let (tokens, lex_errors) = lexer.lex_all(src)
            let t1 = io.now()
            let a1 = alloc_count()
            token_count += tokens.len()
            let t2 = io.now()
            let (module, errors) = parser.parse_tokens(src, move tokens, move lex_errors)
            let t3 = io.now()
            let a2 = alloc_count()
            item_count += module.items.len()
            error_count += errors.len()
            let t4 = io.now()
            drop_all(move module, move errors)
            let t5 = io.now()
            lex_ns += t1.since(t0).as_nanos()
            parse_ns += t3.since(t2).as_nanos()
            free_ns += t5.since(t4).as_nanos()
            lex_allocs += a1 - a0
            parse_allocs += a2 - a1
        }
    }
    io.println(f"lex_ns={lex_ns} parse_ns={parse_ns} free_ns={free_ns}")
    io.println(f"tokens={token_count} items={item_count} errors={error_count}")
    io.println(f"lex_allocs={lex_allocs} parse_allocs={parse_allocs}")
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    assert(args.len() >= 3)
    let files = match read_files(io, args[2].as_str()) {
        Ok(files) => files,
        Err(_) => {
            io.eprintln("cannot read the files")
            assert(false)
        }
    }
    if args[1].as_str() == "dump" {
        for f in files { dump_file(io, f.0.as_str(), f.1.as_str()) }
    } else {
        assert(args.len() >= 4)
        bench(io, files, args[3].try_parse_usize().unwrap())
    }
}
