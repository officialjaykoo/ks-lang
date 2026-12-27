// The lexer of `compiler/` for `run.py lex-compare` and `lex-race`, which put it next to its sources.
//
//     new dump-lex LIST          tokens and lex errors of each file that LIST names, as `{:?}` of Rust writes them
//     new bench-lex LIST ROUNDS  the time over all files, ROUNDS times

use lexer
use lexer.Token
use lexer.TokenKind
use names
use text

fn read_files(io: Io, list: Str) -> Result[List[(String, String)], IoError] {
    let names = io.read_file(list)?
    var files = List[(String, String)].new()
    for path in names.lines() {
        files.push((path.to_string(), io.read_file(path)?))
    }
    Ok(files)
}

fn write_suffix(suffix: u32, all: names.Names, inout buf: String) {
    if suffix == names.NO_NAME { buf.push_str(", None)") } else { buf.write_format(f", Some(\"{all.name(suffix)}\"))") }
}

fn write_token(tokens: lexer.Tokens, i: usize, src: Str, all: names.Names, inout buf: String) {
    let t = tokens.list[checked i]
    let at = t.value.to_usize()
    buf.push_str("Token { kind: ")
    match t.kind {
        TokenKind.Ident => buf.write_format(f"Ident(\"{all.name(t.value)}\")"),
        TokenKind.IntLit => {
            let lit = tokens.ints[checked at]
            buf.write_format(f"IntLit({lit.value}")
            write_suffix(lit.suffix, all, &buf)
        }
        TokenKind.FloatLit => {
            let lit = tokens.floats[checked at]
            buf.push_str("FloatLit(")
            text.debug_f64(lit.value, &buf)
            write_suffix(lit.suffix, all, &buf)
        }
        TokenKind.CharLit => {
            buf.push_str("CharLit(")
            text.debug_char(tokens.chars[checked at].value, &buf)
            buf.push(')')
        }
        TokenKind.StrLit => write_str("StrLit(", tokens.str_text(tokens.strs[checked at], src), &buf),
        TokenKind.FStrLit => write_str("FStrLit(", tokens.str_text(tokens.strs[checked at], src), &buf),
        _ => t.kind.show(&buf),
    }
    buf.write_format(f", span: Span {{ start: {t.start}, end: {tokens.end(i, src, all)} }} }}\n")
}

fn write_str(kind: Str, value: Str, inout buf: String) {
    buf.push_str(kind)
    text.debug_str(value, &buf)
    buf.push(')')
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
    if args[1].as_str() == "dump-lex" {
        dump(io, files)
    } else {
        assert(args.len() >= 4)
        bench(io, files, args[3].try_parse_usize().unwrap())
    }
}
