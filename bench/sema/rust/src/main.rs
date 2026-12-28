//! The Rust side of `bench/sema/run.py compare`: all errors of each program, as text.
//!
//!     sema-rust dump PACK   a `.pack` has a path and a text for each program, and a 0 byte behind both
//!     sema-rust types PACK  all types of the programs without errors, a line for each: see `types.rs`
//!
//!     sema-rust heads PACK  the signatures and field types of the same programs: see `types.rs`
//!
//!     sema-rust hir PACK    the bodies of their functions: see `hir_text.rs`
//!
//!     sema-rust access PACK   their access lists: see `check/access_text.rs`
//!
//! The text is the root file; what it uses is read from the disk. For each program there is a line `== path`, then
//! `module` and the path for each file if all of them load, then for each error `error`, its file, where it starts,
//! and all of it. The fields have tabs in between. The file of an error in std is `std`, and its place is that in
//! the text of all of std, one file behind the other as `crates/ks_sema/build.rs` puts them.

use std::collections::HashMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

mod hir_text;
mod types;

use ks_syntax::{Fix, ParseError, Span};

fn push_error(out: &mut String, path: &str, code: &'static str, message: String, hint: Option<String>, span: Option<Span>, fixes: Vec<Fix>) {
    let span = span.unwrap_or(Span::new(0, 0));
    let start = span.start;
    // The form in which the parsers are compared too.
    let e = ParseError { code, message, hint, span, fixes };
    writeln!(out, "error\t{path}\t{start}\t{e:?}").expect("a string takes all");
}

fn errors_of(path: &str, src: &str) -> String {
    let mut out = format!("== {path}\n");
    let slashes = |p: &str| p.replace('\\', "/");
    let texts = HashMap::from([(PathBuf::from(path), src.to_string())]);
    let loaded = match ks_sema::load_program_with_overrides(Path::new(path), &texts) {
        Ok(loaded) => loaded,
        Err(errors) => {
            for e in errors {
                push_error(&mut out, &slashes(&e.file_path), e.code, e.message, e.hint, e.span, e.fixes);
            }
            return out;
        }
    };
    let paths: Vec<String> = loaded.iter().map(|f| slashes(&f.path.to_string_lossy())).collect();
    for p in &paths {
        writeln!(out, "module\t{p}").expect("a string takes all");
    }
    let (modules, _) = ks_sema::into_source_modules(loaded);
    if let Err(failure) = ks_sema::check_modules_by_bounds(&modules) {
        for e in failure.errors {
            let Some(i) = e.mod_idx else {
                let place = |s: Span| Span::new(s.start.saturating_sub(ks_sema::STD_START), s.end.saturating_sub(ks_sema::STD_START));
                let mut fixes = e.fixes;
                fixes.iter_mut().flat_map(|f| &mut f.edits).for_each(|edit| edit.span = place(edit.span));
                push_error(&mut out, "std", e.code, e.message, e.hint, Some(place(e.span)), fixes);
                continue;
            };
            push_error(&mut out, &paths[i], e.code, e.message, e.hint, Some(e.span), e.fixes);
        }
    }
    out
}

fn types_of(path: &str, src: &str) -> String {
    lines_of(path, src, ks_sema::check_modules, |hir, names| {
        let types = types::Types::of(hir, names);
        types.check();
        types.texts
    })
}

fn heads_of(path: &str, src: &str) -> String {
    lines_of(path, src, ks_sema::check_modules, |hir, names| types::Types::of(hir, names).heads())
}

fn hir_of(path: &str, src: &str) -> String {
    lines_of(path, src, ks_sema::check_modules, |hir, names| hir_text::Functions::of(hir, &types::Types::of(hir, names).by_place()).lines())
}

fn accesses_of(path: &str, src: &str) -> String {
    lines_of(path, src, ks_sema::check_modules_with_accesses, |hir, names| hir_text::Functions::of(hir, &types::Types::of(hir, names).by_place()).lines())
}

/// What `lines` says about the program, if it has no error.
type Check = fn(&[ks_sema::SourceModule]) -> Result<ks_sema::HirModule, ks_sema::Failure>;

fn lines_of(path: &str, src: &str, check: Check, lines: impl Fn(&ks_sema::HirModule, &[&str]) -> Vec<String>) -> String {
    let texts = HashMap::from([(PathBuf::from(path), src.to_string())]);
    let Ok(loaded) = ks_sema::load_program_with_overrides(Path::new(path), &texts) else { return String::new() };
    let (modules, _) = ks_sema::into_source_modules(loaded);
    let Ok(hir) = check(&modules) else { return String::new() };
    let names: Vec<&str> = modules.iter().map(|m| m.name.as_str()).collect();
    format!("== {path}\n{}", lines(&hir, &names).iter().map(|t| format!("{t}\n")).collect::<String>())
}

/// Milliseconds of seven checks of the program at `path`, without the time to read it.
fn times_of(path: &str) {
    for _ in 0..7 {
        let program = ks_sema::load_program_with_overrides(std::path::Path::new(path), &std::collections::HashMap::new()).ok().expect("a program");
        let (modules, _) = ks_sema::into_source_modules(program);
        let start = std::time::Instant::now();
        let found = ks_sema::check_modules(&modules);
        println!("{}", start.elapsed().as_secs_f64() * 1e3);
        assert!(found.is_ok());
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "time" {
        return times_of(&args[2]);
    }
    let command = match args.get(1).map(String::as_str) {
        Some("dump") if args.len() == 3 => errors_of,
        Some("types") if args.len() == 3 => types_of,
        Some("heads") if args.len() == 3 => heads_of,
        Some("hir") if args.len() == 3 => hir_of,
        Some("access") if args.len() == 3 => accesses_of,
        _ => panic!("sema-rust dump|types|heads|hir|access PACK"),
    };
    let pack = std::fs::read_to_string(&args[2]).expect("a pack");
    let fields: Vec<&str> = pack.split('\0').collect();
    let programs: Vec<(&str, &str)> = fields.chunks_exact(2).map(|p| (p[0], p[1])).collect();
    let mut seen = std::collections::HashSet::new();
    for text in ks_sema::parallel::map(programs.len(), 1, |i| command(programs[i].0, programs[i].1)) {
        // The bodies of std are the same in each program: once is enough.
        for line in text.lines() {
            let is_std = line.starts_with("std ");
            if !is_std || seen.insert(line.split('\t').next().expect("the name").to_string()) {
                println!("{line}");
            }
        }
    }
}
