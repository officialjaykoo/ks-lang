//! The Rust side of the parser race: the unchanged sources of `crates/ks_syntax`.
//!
//!     parser-rust dump LIST          tokens, tree and errors of each file that LIST names, one path on a line
//!     parser-rust bench LIST ROUNDS  the time of each phase, over all files, ROUNDS times
//!     parser-rust dump-lex LIST, parser-rust bench-lex LIST ROUNDS  the same for the lexer alone
//!     parser-rust cut LIST               parts of the files: each is a letter, its text and a 0 byte. `t` is a type, `p` a pattern,
//!                                        `s` a statement, `S` one that is in no other, `e` an expression, `E` one that
//!                                        is in a statement and in no other expression, `r` the `requires` of a function
//!     parser-rust dump-parts FILE        parses each of them alone
//!     parser-rust bench-parts LIST ROUNDS  the time of files of types, patterns, expressions and statements, one below the other
//!
//! The sources are modules here and not a dependency, to stop between the lexer and the parser, which
//! the crate does not offer: `lexer::lex_all` gives the parser the tokens that are already there.
#![allow(dead_code, unused_imports)]

#[path = "../../../../crates/ks_syntax/src/ast.rs"]
mod ast;
#[path = "../../../../crates/ks_syntax/src/attrs.rs"]
mod attrs;
#[path = "../../../../crates/ks_syntax/src/diag.rs"]
mod diag;
#[path = "../../../../crates/ks_syntax/src/parser/mod.rs"]
mod parser;
#[path = "../../../../crates/ks_syntax/src/lexer.rs"]
mod real_lexer;

mod lexer {
    pub(crate) use crate::real_lexer::*;

    type Lexed = (Vec<Token>, Vec<LexError>);

    thread_local! {
        static READY: std::cell::Cell<Option<Lexed>> = const { std::cell::Cell::new(None) };
    }

    /// The next `lex_all` gives this.
    pub(crate) fn prepare(lexed: Lexed) {
        READY.set(Some(lexed));
    }

    pub(crate) fn lex_all(src: &str) -> Lexed {
        READY.take().unwrap_or_else(|| crate::real_lexer::lex_all(src))
    }
}

pub(crate) use lexer::Span;

use std::hint::black_box;
use std::io::Write;
use std::time::{Duration, Instant};

#[cfg(all(feature = "mimalloc", not(feature = "count")))]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(feature = "count")]
mod count {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    pub struct Counting;
    pub static CALLS: AtomicU64 = AtomicU64::new(0);

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            CALLS.fetch_add(1, Relaxed);
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            unsafe { System.dealloc(p, l) }
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            CALLS.fetch_add(1, Relaxed);
            unsafe { System.realloc(p, l, n) }
        }
    }

    #[global_allocator]
    static ALLOC: Counting = Counting;
}

fn alloc_count() -> u64 {
    #[cfg(feature = "count")]
    return count::CALLS.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "count"))]
    0
}

fn dump_lex(path: &str, src: &str, out: &mut impl Write) -> std::io::Result<()> {
    writeln!(out, "== {path}")?;
    let (tokens, lex_errors) = lexer::lex_all(src);
    for t in &tokens {
        writeln!(out, "{t:?}")?;
    }
    for e in &lex_errors {
        writeln!(out, "{e:?}")?;
    }
    Ok(())
}

fn dump(path: &str, src: &str, out: &mut impl Write) -> std::io::Result<()> {
    dump_lex(path, src, out)?;
    let (module, errors) = parser::parse_all(src);
    for item in &module.items {
        writeln!(out, "{item:?}")?;
    }
    for e in &errors {
        writeln!(out, "{e:?}")?;
    }
    Ok(())
}

fn bench(files: &[(String, String)], rounds: usize) {
    let (mut lex, mut parse, mut free) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let (mut lex_allocs, mut parse_allocs) = (0, 0);
    let (mut tokens, mut items, mut errors) = (0, 0, 0);
    for _ in 0..rounds {
        for (_, src) in files {
            let a0 = alloc_count();
            let t0 = Instant::now();
            let lexed = black_box(lexer::lex_all(black_box(src)));
            let t1 = Instant::now();
            let a1 = alloc_count();
            tokens += lexed.0.len();
            lexer::prepare(lexed);
            let t2 = Instant::now();
            let parsed = black_box(parser::parse_all(src));
            let t3 = Instant::now();
            let a2 = alloc_count();
            items += parsed.0.items.len();
            errors += parsed.1.len();
            let t4 = Instant::now();
            drop(parsed);
            let t5 = Instant::now();
            lex += t1 - t0;
            parse += t3 - t2;
            free += t5 - t4;
            lex_allocs += a1 - a0;
            parse_allocs += a2 - a1;
        }
    }
    println!("lex_ns={} parse_ns={} free_ns={}", lex.as_nanos(), parse.as_nanos(), free.as_nanos());
    println!("tokens={tokens} items={items} errors={errors}");
    println!("lex_allocs={lex_allocs} parse_allocs={parse_allocs}");
}

fn bench_lex(files: &[(String, String)], rounds: usize) {
    let (mut lex, mut walk, mut free) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let (mut lex_allocs, mut tokens, mut errors, mut ends) = (0, 0, 0, 0);
    for _ in 0..rounds {
        for (_, src) in files {
            let a0 = alloc_count();
            let t0 = Instant::now();
            let lexed = black_box(lexer::lex_all(black_box(src)));
            let t1 = Instant::now();
            lex_allocs += alloc_count() - a0;
            tokens += lexed.0.len();
            errors += lexed.1.len();
            let t2 = Instant::now();
            ends += black_box(lexed.0.iter().map(|t| t.span.end).sum::<usize>());
            let t3 = Instant::now();
            drop(lexed);
            let t4 = Instant::now();
            lex += t1 - t0;
            walk += t3 - t2;
            free += t4 - t3;
        }
    }
    println!("lex_ns={} ends_ns={} free_ns={}", lex.as_nanos(), walk.as_nanos(), free.as_nanos());
    println!("tokens={tokens} errors={errors} ends={ends} lex_allocs={lex_allocs}");
}

/// The places of all types, patterns, expressions and statements in the `{:?}` of a tree. A visitor for all nodes would be much longer.
fn cut(debug: &str, src: &str, out: &mut impl Write) -> std::io::Result<()> {
    let b = debug.as_bytes();
    // Each open `{`: what it is, and the last span that ended directly in it.
    let mut open: Vec<(u8, usize, usize)> = Vec::new();
    let number = |at: usize| debug[at..].bytes().take_while(u8::is_ascii_digit).fold(0, |n, d| n * 10 + (d - b'0') as usize);
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'\'' => {
                i += if b[i + 1] == b'\\' { 3 } else { 2 };
                while b[i] != b'\'' {
                    i += 1;
                }
            }
            b'{' => {
                let before = &debug[..i];
                let kind = if before.ends_with("TypeExpr ") {
                    b't'
                } else if before.ends_with(" Pattern ") || before.ends_with("(Pattern ") || before.ends_with("[Pattern ") {
                    b'p'
                } else if before.ends_with("span: Span ") {
                    b'='
                } else if debug[i..].starts_with("{ kind: Requires(") {
                    b'r'
                } else if before.ends_with("Stmt ") {
                    b'S'
                } else if before.ends_with("Expr ") {
                    b'E'
                } else {
                    b'-'
                };
                open.push((kind, 0, 0));
                if kind == b'=' {
                    let start = i + "{ start: ".len();
                    let end = start + debug[start..].find("end: ").unwrap() + 5;
                    let n = open.len();
                    if n > 1 {
                        open[n - 2].1 = number(start);
                        open[n - 2].2 = number(end);
                    }
                }
            }
            b'}' => {
                let (kind, start, end) = open.pop().unwrap();
                let is_in = |k: u8| open.iter().any(|o| o.0.eq_ignore_ascii_case(&k));
                let shown = match kind {
                    b'S' if is_in(b'S') || is_in(b'E') => b's',
                    b'E' if is_in(b'E') || !is_in(b'S') => b'e',
                    kind => kind,
                };
                if !matches!(kind, b'-' | b'=') && let Some(text) = src.get(start..end) {
                    out.write_all(&[shown])?;
                    if kind == b'r' {
                        out.write_all(b"requires ")?;
                    }
                    out.write_all(text.as_bytes())?;
                    out.write_all(&[0])?;
                }
            }
            _ => {}
        }
        i += 1;
    }
    Ok(())
}

fn dump_parts(all: &str, out: &mut impl Write) -> std::io::Result<()> {
    for part in all.split_terminator('\0') {
        let mut p = parser::Parser::for_expr(lexer::lex_all(&part[1..]).0);
        p.src = &part[1..];
        p.recovers = true;
        let said = match part.as_bytes()[0] {
            b't' => p.parse_type_expr().map(|t| format!("{t:?}")),
            b'p' => p.parse_pattern().map(|t| format!("{t:?}")),
            b'e' | b'E' => p.parse_expr().map(|t| format!("{t:?}")),
            b's' | b'S' => p.parse_stmt().map(|t| format!("{t:?}")),
            _ => p.parse_requires().map(|t| format!("{t:?}")),
        };
        write!(out, "{} at {}", said.unwrap_or_else(|e| format!("{e:?}")), p.pos)?;
        for e in &p.errors {
            write!(out, " and {e:?}")?;
        }
        writeln!(out)?;
    }
    Ok(())
}

fn bench_parts(files: &[(String, String)], rounds: usize) {
    let (mut count, mut bad, mut allocs) = (0, 0, 0);
    for (name, (_, src)) in ["types", "patterns", "exprs", "stmts"].iter().zip(files) {
        let (mut parse, mut free) = (Duration::ZERO, Duration::ZERO);
        for _ in 0..rounds {
            let tokens = lexer::lex_all(src).0;
            let mut p = parser::Parser::for_expr(tokens);
            p.src = src;
            p.recovers = true;
            let (mut types, mut patterns, mut exprs, mut stmts) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            let a0 = alloc_count();
            let t0 = Instant::now();
            while p.peek().kind != lexer::TokenKind::Eof {
                match *name {
                    "types" => types.push(p.parse_type_expr()),
                    "patterns" => patterns.push(p.parse_pattern()),
                    "exprs" => exprs.push(p.parse_expr()),
                    _ => stmts.push(p.parse_stmt()),
                }
                p.bump();
            }
            let t1 = Instant::now();
            allocs += alloc_count() - a0;
            count += types.len() + patterns.len() + exprs.len() + stmts.len();
            bad += types.iter().filter(|t| t.is_err()).count() + patterns.iter().filter(|t| t.is_err()).count();
            bad += exprs.iter().filter(|t| t.is_err()).count() + stmts.iter().filter(|t| t.is_err()).count();
            let parsed = black_box((types, patterns, exprs, stmts));
            let t2 = Instant::now();
            drop(parsed);
            drop(p);
            let t3 = Instant::now();
            parse += t1 - t0;
            free += t3 - t2;
        }
        println!("{name}_ns={} {name}_free_ns={}", parse.as_nanos(), free.as_nanos());
    }
    println!("count={count} bad={bad} allocs={allocs}");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "dump-parts" {
        let all = std::fs::read_to_string(&args[2]).expect("cannot read the parts");
        dump_parts(&all, &mut std::io::BufWriter::new(std::io::stdout().lock())).unwrap();
        return;
    }
    let list = std::fs::read_to_string(&args[2]).expect("cannot read the list");
    let files: Vec<(String, String)> = list
        .lines()
        .map(|p| (p.to_string(), std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}"))))
        .collect();
    match args[1].as_str() {
        "dump" | "dump-lex" => {
            let write = if args[1] == "dump" { dump } else { dump_lex };
            let mut out = std::io::BufWriter::new(std::io::stdout().lock());
            for (path, src) in &files {
                write(path, src, &mut out).unwrap();
            }
        }
        "cut" => {
            let mut out = std::io::BufWriter::new(std::io::stdout().lock());
            for (_, src) in &files {
                for item in &parser::parse_all(src).0.items {
                    cut(&format!("{item:?}"), src, &mut out).unwrap();
                }
            }
        }
        "bench-parts" => bench_parts(&files, args[3].parse().unwrap()),
        "bench" => bench(&files, args[3].parse().unwrap()),
        "bench-lex" => bench_lex(&files, args[3].parse().unwrap()),
        "sizes" => {
            use std::mem::size_of;
            println!("Token {} Expr {} Stmt {} TypeExpr {} Item {} ParseError {}", size_of::<lexer::Token>(), size_of::<ast::Expr>(), size_of::<ast::Stmt>(), size_of::<ast::TypeExpr>(), size_of::<ast::Item>(), size_of::<parser::ParseError>());
        }
        other => panic!("unknown command {other}"),
    }
}
