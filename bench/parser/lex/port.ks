// The lexer of `ks/` alone for `run.py lex-race`, which puts this file next to a copy of its sources.
//
//     port bench-lex LIST ROUNDS  the time over all files, ROUNDS times

// `lexer` needs the `impl Debug` in `dump`.
use dump
use lexer

fn read_files(io: Io, list: Str) -> Result[List[String], IoError] {
    let names = io.read_file(list)?
    var files = List[String].new()
    for path in names.lines() { files.push(io.read_file(path)?) }
    Ok(files)
}

fn sum_ends(tokens: List[lexer.Token]) -> usize {
    var sum = 0usize
    for t in tokens { sum += t.span.end }
    sum
}

fn free(move tokens: List[lexer.Token], move errors: List[lexer.LexError]) {}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    assert(args.len() >= 4)
    let files = match read_files(io, args[2].as_str()) {
        Ok(files) => files,
        Err(_) => {
            io.eprintln("cannot read the files")
            assert(false)
        }
    }
    var (lex_ns, ends_ns, free_ns) = (0u64, 0u64, 0u64)
    var (lex_allocs, tokens_count, error_count, ends) = (0usize, 0usize, 0usize, 0usize)
    for _ in 0..args[3].try_parse_usize().unwrap() {
        for src in files {
            let a1 = alloc_count()
            let t1 = io.now()
            let (tokens, errors) = lexer.lex_all(src.as_str())
            let t2 = io.now()
            lex_allocs += alloc_count() - a1
            tokens_count += tokens.len()
            error_count += errors.len()
            let t3 = io.now()
            ends += sum_ends(tokens)
            let t4 = io.now()
            free(move tokens, move errors)
            let t5 = io.now()
            lex_ns += t2.since(t1).as_nanos()
            ends_ns += t4.since(t3).as_nanos()
            free_ns += t5.since(t4).as_nanos()
        }
    }
    io.println(f"lex_ns={lex_ns} ends_ns={ends_ns} free_ns={free_ns}")
    io.println(f"tokens={tokens_count} errors={error_count} ends={ends} lex_allocs={lex_allocs}")
}
