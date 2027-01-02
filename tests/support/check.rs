//! What `pado check` says of a small program. A test file takes it with `#[path = "support/check.rs"] mod support;`.

use std::sync::atomic::{AtomicUsize, Ordering};

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Wrong {
    pub code: String,
    pub message: String,
    pub hint: Option<String>,
    /// Where it is, in bytes.
    pub span: std::ops::Range<usize>,
}

/// The first error of the program, or none. An access without a proof (E0046, E0048) counts only if `with_proofs`: most programs here are about
/// other rules, and index as they like.
pub fn check_file(path: &std::path::Path, with_proofs: bool) -> Result<(), Wrong> {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pado")).args(["check", "--hints=off", "--error-format=json"]).arg(path).output().unwrap();
    let text = String::from_utf8(out.stderr).unwrap() + &String::from_utf8(out.stdout).unwrap();
    let errors: Vec<Wrong> = text
        .lines()
        .filter(|line| line.starts_with(r#"{"severity":"error""#))
        .map(|line| Wrong { code: field(line, "code").unwrap(), message: field(line, "message").unwrap(), hint: field(line, "hint"), span: number(line, "start")..number(line, "end") })
        .collect();
    assert_eq!(out.status.success(), errors.is_empty(), "{text}");
    match errors.into_iter().find(|e| with_proofs || !["E0046", "E0048"].contains(&e.code.as_str())) {
        Some(first) => Err(first),
        None => Ok(()),
    }
}

fn write_and_check(src: &str, with_proofs: bool) -> Result<(), Wrong> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!("pado_check_{}_{}.pa", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&path, src).unwrap();
    let found = check_file(&path, with_proofs);
    let _ = std::fs::remove_file(&path);
    found
}

pub fn check(src: &str) -> Result<(), Wrong> {
    write_and_check(src, false)
}

#[allow(dead_code)]
pub fn check_with_proofs(src: &str) -> Result<(), Wrong> {
    write_and_check(src, true)
}

/// The first number with this name, which is that of the error itself.
fn number(line: &str, name: &str) -> usize {
    let text = line.split_once("\"span\":").unwrap().1.split_once(&format!("\"{name}\":")).unwrap().1;
    text[..text.find(|c: char| !c.is_ascii_digit()).unwrap()].parse().unwrap()
}

/// The text of a field of a line of JSON, or none for `null`.
fn field(line: &str, name: &str) -> Option<String> {
    let text = line.split_once(&format!("\"{name}\":"))?.1.strip_prefix('"')?;
    let mut made = String::new();
    let mut chars = text.chars();
    loop {
        match chars.next()? {
            '"' => return Some(made),
            '\\' => match chars.next()? {
                'n' => made.push('\n'),
                't' => made.push('\t'),
                'r' => made.push('\r'),
                'u' => {
                    let code: String = chars.by_ref().take(4).collect();
                    made.push(char::from_u32(u32::from_str_radix(&code, 16).unwrap()).unwrap());
                }
                c => made.push(c),
            },
            c => made.push(c),
        }
    }
}
