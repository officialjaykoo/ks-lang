//! KS-Lang syntax migration tool (`ks-migrate --step 1a [--root <dir>] [--check]`).
//!
//! Rewrites old-syntax KS source to new syntax one step at a time using `ks_syntax`'s
//! exact legacy lexer/parser, and verifies every rewritten snippet with the new parser.
//! Any snippet that fails to parse or verify is reported instead of guessed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ks_syntax::MigrateEdit;

struct Report {
    files_changed: usize,
    snippets_changed: usize,
    unconverted: Vec<String>,
    test_file_edits: Vec<(String, usize)>,
}

impl Report {
    fn new() -> Self {
        Self {
            files_changed: 0,
            snippets_changed: 0,
            unconverted: Vec::new(),
            test_file_edits: Vec::new(),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut step: Option<String> = None;
    let mut root = PathBuf::from(".");
    let mut check_only = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--step" => {
                i += 1;
                if i < args.len() {
                    step = Some(args[i].clone());
                } else {
                    eprintln!("error: --step requires a value (e.g. --step 1a)");
                    return ExitCode::FAILURE;
                }
            }
            "--root" => {
                i += 1;
                if i < args.len() {
                    root = PathBuf::from(&args[i]);
                } else {
                    eprintln!("error: --root requires a directory path");
                    return ExitCode::FAILURE;
                }
            }
            "--check" => check_only = true,
            "-h" | "--help" => {
                println!("Usage: ks-migrate --step 1a [--root <dir>] [--check]");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("error: unknown argument `{other}`");
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    let Some(step) = step else {
        eprintln!("error: missing --step <step> (currently supported: 1a)");
        return ExitCode::FAILURE;
    };

    if step != "1a" {
        eprintln!("error: unsupported migration step `{step}` (currently supported: 1a)");
        return ExitCode::FAILURE;
    }

    let mut report = Report::new();
    let mut ks_files = Vec::new();
    let mut md_files = Vec::new();
    let mut rs_test_files = Vec::new();

    collect_repo_files(&root, &root, &mut ks_files, &mut md_files, &mut rs_test_files);
    ks_files.sort();
    md_files.sort();
    rs_test_files.sort();

    for path in &ks_files {
        migrate_ks_file(path, check_only, &mut report);
    }
    for path in &md_files {
        migrate_md_file(path, check_only, &mut report);
    }
    for path in &rs_test_files {
        migrate_rs_test_file(path, check_only, &mut report);
    }

    println!(
        "ks-migrate --step 1a complete: {} files modified, {} snippets/files converted, {} unconverted spots.",
        report.files_changed,
        report.snippets_changed,
        report.unconverted.len()
    );

    if !report.test_file_edits.is_empty() {
        report
            .test_file_edits
            .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        println!("Most-touched test files:");
        for (name, count) in report.test_file_edits.iter().take(10) {
            println!("  {name}: {count} snippet(s)");
        }
    }

    if !report.unconverted.is_empty() {
        println!("Unconverted spots (skipped without guessing):");
        for msg in &report.unconverted {
            println!("  - {msg}");
        }
    }

    ExitCode::SUCCESS
}

fn collect_repo_files(
    root: &Path,
    dir: &Path,
    ks_files: &mut Vec<PathBuf>,
    md_files: &mut Vec<PathBuf>,
    rs_test_files: &mut Vec<PathBuf>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap_or(&path);
        let rel_str = rel.to_string_lossy().replace('\\', "/");

        if path.is_dir() {
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if matches!(name_s.as_ref(), ".git" | "target" | "rust_safe" | "rust_best" | "results")
            {
                continue;
            }
            if rel_str == "docs/history" {
                continue;
            }
            collect_repo_files(root, &path, ks_files, md_files, rs_test_files);
        } else if path.is_file() {
            if path.extension().and_then(|e| e.to_str()) == Some("ks") {
                ks_files.push(path);
            } else if rel_str.starts_with("docs/")
                && path.extension().and_then(|e| e.to_str()) == Some("md")
                && !matches!(
                    rel_str.as_str(),
                    "docs/SPEC.md" | "docs/MIGRATION.md" | "docs/DECISIONS.md" | "docs/HISTORY.md"
                )
            {
                md_files.push(path);
            } else if rel_str.starts_with("crates/ksc/tests/")
                && path.extension().and_then(|e| e.to_str()) == Some("rs")
            {
                rs_test_files.push(path);
            }
        }
    }
}

fn apply_edits(src: &str, mut edits: Vec<MigrateEdit>) -> String {
    edits.sort_by(|a, b| b.start.cmp(&a.start).then_with(|| b.end.cmp(&a.end)));
    edits.dedup();
    let mut out = src.to_string();
    for e in edits {
        out.replace_range(e.start..e.end, e.replacement);
    }
    out
}

/// Migrates a single KS source string for Step 1a.
/// Returns `Ok(Some(new_src))` if changed, `Ok(None)` if already valid with no edits needed,
/// or `Err(reason)` if it could not be parsed or verified.
fn migrate_ks_source_step1a(src: &str) -> Result<Option<String>, String> {
    let edits = ks_syntax::collect_step1a_edits(src)
        .map_err(|e| format!("legacy parse failed ({} at {}..{}): {}", e.code, e.span.start, e.span.end, e.message))?;
    if edits.is_empty() {
        ks_syntax::parse(src)
            .map_err(|e| format!("verification parse failed ({} at {}..{}): {}", e.code, e.span.start, e.span.end, e.message))?;
        return Ok(None);
    }
    let out = apply_edits(src, edits);
    ks_syntax::parse(&out)
        .map_err(|e| format!("post-migration verify failed ({} at {}..{}): {}", e.code, e.span.start, e.span.end, e.message))?;
    Ok(Some(out))
}

fn migrate_ks_file(path: &Path, check_only: bool, report: &mut Report) {
    let Ok(src) = fs::read_to_string(path) else {
        report
            .unconverted
            .push(format!("{}: failed to read file", path.display()));
        return;
    };
    match migrate_ks_source_step1a(&src) {
        Ok(Some(new_src)) => {
            if !check_only {
                if let Err(e) = fs::write(path, new_src) {
                    report
                        .unconverted
                        .push(format!("{}: failed to write: {e}", path.display()));
                    return;
                }
            }
            report.files_changed += 1;
            report.snippets_changed += 1;
        }
        Ok(None) => {}
        Err(reason) => {
            report
                .unconverted
                .push(format!("{}: {reason}", path.display()));
        }
    }
}

/// Migrates a markdown code block that may contain `// file: <name>` multi-file markers.
fn migrate_md_block_step1a(block: &str) -> Result<Option<String>, String> {
    let has_file_markers = block
        .lines()
        .any(|l| l.trim().starts_with("// file:"));
    if !has_file_markers {
        return migrate_ks_source_step1a(block);
    }

    let mut sections: Vec<(Option<String>, String)> = Vec::new();
    let mut cur_header: Option<String> = None;
    let mut cur_body = String::new();
    for line in block.split_inclusive('\n') {
        if line.trim().starts_with("// file:") {
            if cur_header.is_some() || !cur_body.is_empty() {
                sections.push((cur_header.take(), std::mem::take(&mut cur_body)));
            }
            cur_header = Some(line.to_string());
        } else {
            cur_body.push_str(line);
        }
    }
    if cur_header.is_some() || !cur_body.is_empty() {
        sections.push((cur_header, cur_body));
    }

    let mut any_changed = false;
    let mut out = String::with_capacity(block.len() + 32);
    for (hdr, body) in sections {
        if let Some(h) = hdr {
            out.push_str(&h);
        }
        if body.trim().is_empty() {
            out.push_str(&body);
            continue;
        }
        match migrate_ks_source_step1a(&body)? {
            Some(new_body) => {
                any_changed = true;
                out.push_str(&new_body);
            }
            None => out.push_str(&body),
        }
    }
    if any_changed {
        Ok(Some(out))
    } else {
        Ok(None)
    }
}

fn migrate_md_file(path: &Path, check_only: bool, report: &mut Report) {
    let Ok(src) = fs::read_to_string(path) else {
        report
            .unconverted
            .push(format!("{}: failed to read file", path.display()));
        return;
    };
    let mut out = String::with_capacity(src.len() + 64);
    let mut in_block = false;
    let mut block_tag = String::new();
    let mut block_start_line = 0usize;
    let mut block_buf = String::new();
    let mut file_changed = false;

    for (idx, line) in src.split_inclusive('\n').enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();
        if !in_block {
            if let Some(tag) = trimmed.strip_prefix("```") {
                let tag = tag.trim();
                let lang = tag.split_whitespace().next().unwrap_or("");
                let is_intentional_syntax_bad = lang == "bad"
                    && path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| matches!(n, "E0001.md" | "E0002.md"));
                if matches!(lang, "ks" | "good" | "bad") && !is_intentional_syntax_bad {
                    in_block = true;
                    block_tag = tag.to_string();
                    block_start_line = line_no;
                    block_buf.clear();
                    out.push_str(line);
                    continue;
                }
            }
            out.push_str(line);
        } else if trimmed == "```" {
            match migrate_md_block_step1a(&block_buf) {
                Ok(Some(new_block)) => {
                    out.push_str(&new_block);
                    file_changed = true;
                    report.snippets_changed += 1;
                }
                Ok(None) => {
                    out.push_str(&block_buf);
                }
                Err(reason) => {
                    out.push_str(&block_buf);
                    report.unconverted.push(format!(
                        "{}:{} (```{block_tag}): {reason}",
                        path.display(),
                        block_start_line
                    ));
                }
            }
            out.push_str(line);
            in_block = false;
        } else {
            block_buf.push_str(line);
        }
    }
    if in_block {
        out.push_str(&block_buf);
    }

    if file_changed {
        if !check_only {
            if let Err(e) = fs::write(path, out) {
                report
                    .unconverted
                    .push(format!("{}: failed to write: {e}", path.display()));
                return;
            }
        }
        report.files_changed += 1;
    }
}

fn looks_like_ks_snippet(s: &str) -> bool {
    // Reject C snippets, LLVM IR snippets, or plain data/output strings.
    if s.contains("#include") || s.contains("define ") || s.contains("declare ") {
        return false;
    }
    let has_item = s.lines().any(|line| {
        let t = line.trim_start();
        t.starts_with("fn ")
            || t.starts_with("pub fn ")
            || t.starts_with("unsafe fn ")
            || t.starts_with("pub unsafe fn ")
            || t.starts_with("extern \"C\" fn ")
            || t.starts_with("type ")
            || t.starts_with("pub type ")
            || t.starts_with("enum ")
            || t.starts_with("pub enum ")
            || t.starts_with("trait ")
            || t.starts_with("pub trait ")
            || t.starts_with("impl ")
            || t.starts_with("impl[")
            || t.starts_with("use ")
            || t.starts_with("comptime ")
            || t.starts_with("@test")
            || t.starts_with("@soa")
            || t.starts_with("@c")
            || t.starts_with("@derive")
            || t.starts_with("@relaxed")
            || t.starts_with("@align")
            || t.starts_with("@export")
            || t.starts_with("@link")
    });
    has_item
}

fn line_number_at(src: &str, byte_offset: usize) -> usize {
    src[..byte_offset.min(src.len())]
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
        + 1
}

#[derive(Debug)]
struct RustStringLit {
    content_start: usize,
    content_end: usize,
    is_raw: bool,
}

/// Scans Rust source for string literals (`r#*"..."#*` and `"..."`), skipping comments and char literals.
fn scan_rust_string_literals(src: &str) -> Vec<RustStringLit> {
    let b = src.as_bytes();
    let n = b.len();
    let mut i = 0usize;
    let mut out = Vec::new();

    while i < n {
        // Line comment
        if i + 1 < n && b[i] == b'/' && b[i + 1] == b'/' {
            i += 2;
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Nested block comment
        if i + 1 < n && b[i] == b'/' && b[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < n && depth > 0 {
                if i + 1 < n && b[i] == b'/' && b[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if i + 1 < n && b[i] == b'*' && b[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Raw string literal: r"...", r#"..."#, br#"..."#
        if (b[i] == b'r' || (b[i] == b'b' && i + 1 < n && b[i + 1] == b'r'))
            && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
        {
            let mut j = if b[i] == b'b' { i + 2 } else { i + 1 };
            let mut hashes = 0usize;
            while j < n && b[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < n && b[j] == b'"' {
                let content_start = j + 1;
                let mut k = content_start;
                let mut found_end = None;
                while k < n {
                    if b[k] == b'"' {
                        let mut h = 0usize;
                        while h < hashes && k + 1 + h < n && b[k + 1 + h] == b'#' {
                            h += 1;
                        }
                        if h == hashes {
                            found_end = Some((k, k + 1 + hashes));
                            break;
                        }
                    }
                    k += 1;
                }
                if let Some((content_end, next_i)) = found_end {
                    if b[i] != b'b' {
                        out.push(RustStringLit {
                            content_start,
                            content_end,
                            is_raw: true,
                        });
                    }
                    i = next_i;
                    continue;
                }
            }
        }
        // Normal string literal: "..."
        if b[i] == b'"' {
            let content_start = i + 1;
            let mut k = content_start;
            while k < n {
                if b[k] == b'\\' {
                    k += 2;
                    continue;
                }
                if b[k] == b'"' {
                    out.push(RustStringLit {
                        content_start,
                        content_end: k,
                        is_raw: false,
                    });
                    k += 1;
                    break;
                }
                k += 1;
            }
            i = k;
            continue;
        }
        // Char literal or lifetime: skip `'x'` / `'\n'`
        if b[i] == b'\'' {
            if i + 2 < n && b[i + 1] == b'\\' {
                if i + 3 < n && b[i + 3] == b'\'' {
                    i += 4;
                    continue;
                }
            } else if i + 2 < n && b[i + 2] == b'\'' {
                i += 3;
                continue;
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    out
}

fn unescape_rust_str(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                '\'' => out.push('\''),
                _ => return None,
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

fn escape_rust_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out
}

fn migrate_rs_test_file(path: &Path, check_only: bool, report: &mut Report) {
    let Ok(src) = fs::read_to_string(path) else {
        report
            .unconverted
            .push(format!("{}: failed to read file", path.display()));
        return;
    };

    let lits = scan_rust_string_literals(&src);
    let mut replacements: Vec<(usize, usize, String)> = Vec::new();

    for lit in lits {
        let raw_content = &src[lit.content_start..lit.content_end];
        if lit.is_raw {
            if !looks_like_ks_snippet(raw_content) {
                continue;
            }
            match migrate_ks_source_step1a(raw_content) {
                Ok(Some(new_ks)) => {
                    replacements.push((lit.content_start, lit.content_end, new_ks));
                }
                Ok(None) => {}
                Err(reason) => {
                    let line = line_number_at(&src, lit.content_start);
                    report.unconverted.push(format!(
                        "{}:{line} (raw string): {reason}",
                        path.display()
                    ));
                }
            }
        } else {
            if !raw_content.contains("\\n") && !raw_content.contains("fn ") {
                continue;
            }
            let Some(unescaped) = unescape_rust_str(raw_content) else {
                continue;
            };
            if !looks_like_ks_snippet(&unescaped) {
                continue;
            }
            match migrate_ks_source_step1a(&unescaped) {
                Ok(Some(new_ks)) => {
                    replacements.push((lit.content_start, lit.content_end, escape_rust_str(&new_ks)));
                }
                Ok(None) => {}
                Err(reason) => {
                    let line = line_number_at(&src, lit.content_start);
                    report.unconverted.push(format!(
                        "{}:{line} (string literal): {reason}",
                        path.display()
                    ));
                }
            }
        }
    }

    if !replacements.is_empty() {
        let count = replacements.len();
        replacements.sort_by(|a, b| b.0.cmp(&a.0));
        let mut out = src;
        for (s, e, rep) in replacements {
            out.replace_range(s..e, &rep);
        }
        if !check_only {
            if let Err(e) = fs::write(path, out) {
                report
                    .unconverted
                    .push(format!("{}: failed to write: {e}", path.display()));
                return;
            }
        }
        report.files_changed += 1;
        report.snippets_changed += count;
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            report.test_file_edits.push((name.to_string(), count));
        }
    }
}
