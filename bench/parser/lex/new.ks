// The lexer and parser of `compiler/` for `run.py lex-compare`, `lex-race`, `part-compare` and `part-race`, which put
// this next to its sources.
//
//     new dump-lex LIST          tokens and lex errors of each file that LIST names, as `{:?}` of Rust writes them
//     new bench-lex LIST ROUNDS  the time over all files, ROUNDS times
//     new dump-parts FILE        parts of files: each is a letter and its text up to a 0 byte. `t` is a type, `p` a pattern,
//                                `e` and `E` an expression, `s` and `S` a statement, `r` the `requires` of a function
//     new bench-parts LIST ROUNDS  the time of files of types, patterns, expressions and statements, one below the other

use errors
use errors.ParseError
use expr_text
use lexer
use lexer.TokenKind
use names
use parser.Parser
use text
use tree_text

fn read_files(io: Io, list: Str) -> Result[List[(String, String)], IoError] {
    let names = io.read_file(list)?
    var files = List[(String, String)].new()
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

fn dump(io: Io, files: List[(String, String)]) {
    var all = names.Names.new()
    var buf = String.new()
    for f in files {
        let src = f.1.as_str()
        let tokens = lexer.lex(src, &all)
        buf.clear()
        buf.write_format(f"== {f.0}\n")
        for i in 0..tokens.list.len() { write_token(tokens, i, src, all, &buf) }
        for e in tokens.errors {
            buf.push_str("LexError { message: ")
            text.debug_str(e.message.as_str(), &buf)
            buf.write_format(f", span: Span {{ start: {e.span.start}, end: {e.span.end} }} }}\n")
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

fn bench(io: Io, files: List[(String, String)], rounds: usize) {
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

fn parse_kind(inout p: Parser, kind: u8) -> Result[u32, ParseError] {
    match kind {
        116 => p.parse_type(),
        112 => p.parse_pattern(),
        101 => p.parse_expr(),
        115 => p.parse_stmt(),
        _ => p.parse_requires(),
    }
}

fn dump_parts(io: Io, all_parts: Str) {
    var all = names.Names.new()
    var buf = String.new()
    var from = 0usize
    let bytes = all_parts.as_bytes()
    while from < bytes.len() {
        let end = from + bytes[checked from..].find_byte(0u8).unwrap()
        let src = all_parts[checked from + 1..end]
        let kind = bytes[checked from] | 32u8
        buf.clear()
        let tokens = lexer.lex(src, &all)
        var p = Parser.new(src.to_string(), move tokens)
        p.start_part()
        let parsed = parse_kind(&p, kind)
        p.end_part()
        if p.has_fstr {
            buf.push_str("has an f-string")
        } else {
            match parsed {
                Ok(id) => match kind {
                    115 => expr_text.push_stmt(p, all, id, &buf),
                    101 => expr_text.push_expr(p, all, id, &buf),
                    114 => expr_text.push_opt_expr(p, all, id, &buf),
                    _ => tree_text.push_node(p, all, id, &buf),
                }
                Err(e) => tree_text.push_report(errors.report(e, p.tokens, src, all), &buf),
            }
            buf.write_format(f" at {p.pos}")
            for e in p.errors {
                buf.push_str(" and ")
                tree_text.push_report(errors.report(e, p.tokens, src, all), &buf)
            }
        }
        buf.push('\n')
        io.print(buf.as_str())
        from = end + 1
    }
}

fn free_parser(move p: Parser) {}

fn bench_parts(io: Io, files: List[(String, String)], rounds: usize) {
    var all = names.Names.new()
    var (count, bad, nodes, allocs) = (0usize, 0usize, 0usize, 0usize)
    for (which, f) in files.iter().enumerate() {
        let (name, kind) = match which {
            0 => ("types", 116u8),
            1 => ("patterns", 112u8),
            2 => ("exprs", 101u8),
            _ => ("stmts", 115u8),
        }
        var (parse_ns, free_ns) = (0u64, 0u64)
        for _ in 0..rounds {
            // The parser takes text and tokens over, so each round gets new ones, which are not in the time.
            let tokens = lexer.lex(f.1.as_str(), &all)
            let src = f.1.copy()
            let a0 = alloc_count()
            let t0 = io.now()
            var p = Parser.new(move src, move tokens)
            while !p.at(TokenKind.Eof) {
                p.start_part()
                let parsed = parse_kind(&p, kind)
                if parsed.is_err() { bad += 1 }
                p.end_part()
                count += 1
                if !p.eat(TokenKind.Nl) { p.bump() }
            }
            let t1 = io.now()
            allocs += alloc_count() - a0
            nodes += p.tree.nodes.len()
            let t2 = io.now()
            free_parser(move p)
            let t3 = io.now()
            parse_ns += t1.since(t0).as_nanos()
            free_ns += t3.since(t2).as_nanos()
        }
        io.println(f"{name}_ns={parse_ns} {name}_free_ns={free_ns}")
    }
    io.println(f"count={count} bad={bad} nodes={nodes} allocs={allocs}")
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    assert(args.len() >= 3)
    if args[1].as_str() == "dump-parts" {
        match io.read_file(args[2].as_str()) {
            Ok(all) => dump_parts(io, all.as_str()),
            Err(_) => assert(false),
        }
        return
    }
    let files = match read_files(io, args[2].as_str()) {
        Ok(files) => files,
        Err(_) => {
            io.eprintln("cannot read the files")
            assert(false)
        }
    }
    if args[1].as_str() == "dump-lex" {
        dump(io, files)
    } else {
        assert(args.len() >= 4)
        let rounds = args[3].try_parse_usize().unwrap()
        if args[1].as_str() == "bench-parts" { bench_parts(io, files, rounds) } else { bench(io, files, rounds) }
    }
}
