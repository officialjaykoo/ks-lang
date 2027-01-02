use std::path::PathBuf;
use std::process::Command;

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pado_s4_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Minimal strict JSON value parser (no external crate) so the test genuinely
/// validates JSON syntax and extracts structured fields and byte offsets.
#[derive(Debug, PartialEq)]
enum JsonVal {
    Null,
    Bool(bool),
    Num(i64),
    Str(String),
    Arr(Vec<JsonVal>),
    Obj(Vec<(String, JsonVal)>),
}

impl JsonVal {
    fn get(&self, key: &str) -> Option<&JsonVal> {
        let JsonVal::Obj(entries) = self else {
            return None;
        };
        entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            JsonVal::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_num(&self) -> Option<i64> {
        match self {
            JsonVal::Num(n) => Some(*n),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[JsonVal]> {
        match self {
            JsonVal::Arr(a) => Some(a),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn parse_val(&mut self) -> Result<JsonVal, String> {
        self.skip_ws();
        if self.i >= self.b.len() {
            return Err("unexpected EOF".into());
        }
        match self.b[self.i] {
            b'{' => self.parse_obj(),
            b'[' => self.parse_arr(),
            b'"' => self.parse_str().map(JsonVal::Str),
            b'n' => {
                if self.b[self.i..].starts_with(b"null") {
                    self.i += 4;
                    Ok(JsonVal::Null)
                } else {
                    Err("expected null".into())
                }
            }
            b't' => {
                if self.b[self.i..].starts_with(b"true") {
                    self.i += 4;
                    Ok(JsonVal::Bool(true))
                } else {
                    Err("expected true".into())
                }
            }
            b'f' => {
                if self.b[self.i..].starts_with(b"false") {
                    self.i += 5;
                    Ok(JsonVal::Bool(false))
                } else {
                    Err("expected false".into())
                }
            }
            b'-' | b'0'..=b'9' => self.parse_num(),
            c => Err(format!("unexpected byte `{}` at {}", c as char, self.i)),
        }
    }
    fn parse_str(&mut self) -> Result<String, String> {
        if self.b.get(self.i) != Some(&b'"') {
            return Err("expected `\"`".into());
        }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            if c == b'"' {
                return Ok(out);
            }
            if c == b'\\' {
                let esc = *self.b.get(self.i).ok_or("unterminated escape")?;
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = std::str::from_utf8(
                            self.b.get(self.i..self.i + 4).ok_or("short \\u escape")?,
                        )
                        .map_err(|_| "bad utf8")?;
                        let code = u32::from_str_radix(hex, 16).map_err(|_| "bad hex")?;
                        self.i += 4;
                        out.push(char::from_u32(code).ok_or("bad unicode scalar")?);
                    }
                    other => return Err(format!("bad escape `\\{}`", other as char)),
                }
            } else {
                let start = self.i - 1;
                let s = std::str::from_utf8(&self.b[start..]).map_err(|_| "bad utf8")?;
                let ch = s.chars().next().unwrap();
                out.push(ch);
                self.i = start + ch.len_utf8();
            }
        }
        Err("unterminated string".into())
    }
    fn parse_num(&mut self) -> Result<JsonVal, String> {
        let start = self.i;
        if self.b[self.i] == b'-' {
            self.i += 1;
        }
        while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
            self.i += 1;
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad num")?;
        let n = s.parse::<i64>().map_err(|_| format!("invalid int `{s}`"))?;
        Ok(JsonVal::Num(n))
    }
    fn parse_arr(&mut self) -> Result<JsonVal, String> {
        self.i += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.b.get(self.i) == Some(&b']') {
            self.i += 1;
            return Ok(JsonVal::Arr(items));
        }
        loop {
            items.push(self.parse_val()?);
            self.skip_ws();
            match self.b.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(JsonVal::Arr(items));
                }
                _ => return Err("expected `,` or `]`".into()),
            }
        }
    }
    fn parse_obj(&mut self) -> Result<JsonVal, String> {
        self.i += 1; // '{'
        let mut entries = Vec::new();
        self.skip_ws();
        if self.b.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(JsonVal::Obj(entries));
        }
        loop {
            self.skip_ws();
            let k = self.parse_str()?;
            self.skip_ws();
            if self.b.get(self.i) != Some(&b':') {
                return Err("expected `:`".into());
            }
            self.i += 1;
            let v = self.parse_val()?;
            entries.push((k, v));
            self.skip_ws();
            match self.b.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(JsonVal::Obj(entries));
                }
                _ => return Err("expected `,` or `}`".into()),
            }
        }
    }
}

fn parse_json(s: &str) -> Result<JsonVal, String> {
    let mut p = JsonParser {
        b: s.as_bytes(),
        i: 0,
    };
    let v = p.parse_val()?;
    p.skip_ws();
    if p.i != p.b.len() {
        return Err(format!("trailing bytes at {}", p.i));
    }
    Ok(v)
}

#[test]
fn e0009_human_json_and_apply_fix_roundtrip() {
    let dir = test_dir("diag_json_e0009");
    let pado_file = dir.join("missing_move.pa");
    let exe = dir.join(if cfg!(windows) {
        "missing_move.exe"
    } else {
        "missing_move"
    });

    // Missing `move` on line 6 (`buckets.push(b0)` -> `buckets.push(move b0)`).
    let broken_src = "\
fn main() {
    var buckets = List[List[i64]].new()
    var b0 = List[i64].new()
    b0.push(10)
    b0.push(20)
    buckets.push(b0)
    assert(buckets[0usize][checked 1usize] == 20)
}
";
    std::fs::write(&pado_file, broken_src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");

    // (a) Default human output preserves E0009 and its existing help text.
    let out_human = Command::new(pado)
        .args([
            "build",
            pado_file.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build (human)");
    assert!(!out_human.status.success(), "expected E0009 compile failure");
    let human_stderr = String::from_utf8_lossy(&out_human.stderr);
    assert!(
        human_stderr.contains("E0009")
            && human_stderr.contains("prefix the argument with `move` (or pass `x.clone()`)"),
        "expected E0009 and existing help text in human output:\n{human_stderr}"
    );

    // (b) --error-format=json emits one valid JSON object per line with code, span, and fix.
    let out_json = Command::new(pado)
        .args([
            "build",
            "--error-format=json",
            pado_file.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --error-format=json");
    assert!(!out_json.status.success(), "expected E0009 compile failure");
    assert!(
        String::from_utf8_lossy(&out_json.stdout).trim().is_empty(),
        "expected empty stdout for --error-format=json"
    );

    let json_stderr = String::from_utf8_lossy(&out_json.stderr);
    let lines: Vec<&str> = json_stderr.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(
        lines.len(),
        1,
        "expected exactly one JSON diagnostic line on stderr:\n{json_stderr}"
    );

    let diag = parse_json(lines[0]).unwrap_or_else(|e| {
        panic!("invalid JSON diagnostic `{e}`:\n{}", lines[0]);
    });
    assert_eq!(diag.get("severity").and_then(JsonVal::as_str), Some("error"));
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0009"));
    assert!(
        diag.get("file")
            .and_then(JsonVal::as_str)
            .is_some_and(|f| f.ends_with("missing_move.pa")),
        "expected file path in JSON diagnostic:\n{}",
        lines[0]
    );

    let span = diag.get("span").expect("span field");
    assert_eq!(span.get("line_start").and_then(JsonVal::as_num), Some(6));
    assert_eq!(span.get("col_start").and_then(JsonVal::as_num), Some(18));
    assert_eq!(span.get("line_end").and_then(JsonVal::as_num), Some(6));
    assert_eq!(span.get("col_end").and_then(JsonVal::as_num), Some(20));

    let related = diag
        .get("related")
        .and_then(JsonVal::as_arr)
        .expect("related array must always be present");
    assert!(related.is_empty(), "expected empty related array for E0009:\n{}", lines[0]);

    let fixes = diag
        .get("fixes")
        .and_then(JsonVal::as_arr)
        .expect("fixes array");
    assert_eq!(fixes.len(), 1, "expected 1 fix in JSON:\n{}", lines[0]);
    assert_eq!(
        fixes[0].get("applicability").and_then(JsonVal::as_str),
        Some("machine-applicable")
    );
    let edits = fixes[0]
        .get("edits")
        .and_then(JsonVal::as_arr)
        .expect("edits array");
    assert_eq!(edits.len(), 1);
    let edit_span = edits[0].get("span").expect("edit span");
    let edit_start = edit_span.get("start").and_then(JsonVal::as_num).unwrap() as usize;
    let edit_end = edit_span.get("end").and_then(JsonVal::as_num).unwrap() as usize;
    let replacement = edits[0]
        .get("replacement")
        .and_then(JsonVal::as_str)
        .unwrap();
    assert_eq!(replacement, "move ");
    assert_eq!(edit_start, edit_end, "expected pure insertion span");

    // (c) Applying the fix's byte-span edit to the source text and recompiling succeeds and runs.
    let mut fixed_src = broken_src.to_string();
    fixed_src.replace_range(edit_start..edit_end, replacement);
    assert!(
        fixed_src.contains("buckets.push(move b0)"),
        "expected fixed source to contain `buckets.push(move b0)`, got:\n{fixed_src}"
    );
    std::fs::write(&pado_file, &fixed_src).unwrap();

    let out_fixed = Command::new(pado)
        .args([
            "build",
            pado_file.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build on fixed source");
    assert!(
        out_fixed.status.success(),
        "expected fixed source to compile cleanly:\nstderr: {}",
        String::from_utf8_lossy(&out_fixed.stderr)
    );

    let run = Command::new(&exe).output().expect("run fixed executable");
    assert!(
        run.status.success(),
        "fixed executable failed:\nstderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pado_check_valid_and_matches_build_json_for_e0009() {
    let dir = test_dir("pado_check_json");
    let valid_file = dir.join("valid.pa");
    let bad_file = dir.join("bad_move.pa");
    let exe = dir.join(if cfg!(windows) { "bad.exe" } else { "bad" });

    let valid_src = "\
fn main() {
    var xs = List[i64].new()
    xs.push(42)
    assert(xs[0usize] == 42)
}
";
    let bad_src = "\
fn main() {
    var buckets = List[List[i64]].new()
    var b0 = List[i64].new()
    b0.push(10)
    buckets.push(b0)
    assert(buckets[0usize][0usize] == 10)
}
";
    std::fs::write(&valid_file, valid_src).unwrap();
    std::fs::write(&bad_file, bad_src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");

    // 1. Valid file exits 0 with empty stdout and stderr.
    let ok = Command::new(pado)
        .args(["check", "--error-format=json", valid_file.to_str().unwrap()])
        .output()
        .expect("run pado check on valid file");
    assert!(
        ok.status.success(),
        "expected pado check to succeed:\nstderr: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    assert!(
        ok.stdout.is_empty() && ok.stderr.is_empty(),
        "expected no output for valid pado check, got stdout=`{}` stderr=`{}`",
        String::from_utf8_lossy(&ok.stdout),
        String::from_utf8_lossy(&ok.stderr)
    );

    // 2. E0009 file emits the exact same JSON diagnostic as `pado build --error-format=json`.
    let check_bad = Command::new(pado)
        .args(["check", "--error-format=json", bad_file.to_str().unwrap()])
        .output()
        .expect("run pado check on bad file");
    assert!(!check_bad.status.success(), "expected pado check to fail");

    let build_bad = Command::new(pado)
        .args([
            "build",
            "--error-format=json",
            bad_file.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build on bad file");
    assert!(!build_bad.status.success(), "expected pado build to fail");

    assert_eq!(
        String::from_utf8_lossy(&check_bad.stderr),
        String::from_utf8_lossy(&build_bad.stderr),
        "pado check and pado build JSON diagnostics should match"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

fn check_json_single(name: &str, src: &str) -> (JsonVal, String, String) {
    let dir = test_dir(name);
    let file = dir.join(format!("{name}.pa"));
    std::fs::write(&file, src).unwrap();
    let pado = env!("CARGO_BIN_EXE_pado");
    let out_json = Command::new(pado)
        .args(["check", "--error-format=json", file.to_str().unwrap()])
        .output()
        .expect("run pado check --error-format=json");
    assert!(!out_json.status.success(), "expected compile failure for {name}");
    let json_stderr = String::from_utf8_lossy(&out_json.stderr).into_owned();
    let lines: Vec<&str> = json_stderr.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "expected 1 JSON line for {name}:\n{json_stderr}");
    let diag = parse_json(lines[0]).unwrap_or_else(|e| panic!("invalid JSON `{e}`:\n{}", lines[0]));
    let out_human = Command::new(pado)
        .args(["check", file.to_str().unwrap()])
        .output()
        .expect("run pado check");
    let human_stderr = String::from_utf8_lossy(&out_human.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    (diag, json_stderr, human_stderr)
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            while let Some(nc) = chars.next() {
                if nc == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[test]
fn related_json_move() {
    let src = "\
fn take(move s: List[i64]) {}
fn main() {
    let a = List[i64].new()
    take(move a)
    let _ = a.len()
}
";
    let (diag, raw, _) = check_json_single("rel_move", src);
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0011"), "{raw}");
    let span = diag.get("span").unwrap();
    assert_eq!(span.get("line_start").and_then(JsonVal::as_num), Some(5), "{raw}");
    let rel = diag.get("related").and_then(JsonVal::as_arr).expect("related array");
    assert_eq!(rel.len(), 1, "expected 1 related place:\n{raw}");
    assert_eq!(rel[0].get("label").and_then(JsonVal::as_str), Some("value moved here"), "{raw}");
    assert_eq!(
        rel[0].get("span").and_then(|s| s.get("line_start")).and_then(JsonVal::as_num),
        Some(4),
        "{raw}"
    );
}

#[test]
fn related_json_move_in_branch() {
    let src = "\
fn take(move s: List[i64]) {}
fn work(flag: bool) {
    let a = List[i64].new()
    if flag {
        take(move a)
    } else {
        take(move a)
    }
    let _ = a.len()
}
fn main() { work(true) }
";
    let (diag, raw, _) = check_json_single("rel_branch", src);
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0011"), "{raw}");
    let span = diag.get("span").unwrap();
    assert_eq!(span.get("line_start").and_then(JsonVal::as_num), Some(9), "{raw}");
    let rel = diag.get("related").and_then(JsonVal::as_arr).expect("related array");
    assert_eq!(rel.len(), 2, "expected 2 branch move places:\n{raw}");
    let mut lines: Vec<i64> = rel
        .iter()
        .map(|r| {
            assert_eq!(r.get("label").and_then(JsonVal::as_str), Some("value moved here"), "{raw}");
            r.get("span").and_then(|s| s.get("line_start")).and_then(JsonVal::as_num).unwrap()
        })
        .collect();
    lines.sort();
    assert_eq!(lines, vec![5, 7], "{raw}");
}

#[test]
fn related_json_move_in_loop() {
    let src = "\
fn take(move s: List[i64]) {}
fn main() {
    let a = List[i64].new()
    for _ in 0..2 {
        let _ = a.len()
        take(move a)
    }
}
";
    let (diag, raw, _) = check_json_single("rel_loop", src);
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0011"), "{raw}");
    let span = diag.get("span").unwrap();
    assert_eq!(span.get("line_start").and_then(JsonVal::as_num), Some(5), "{raw}");
    let rel = diag.get("related").and_then(JsonVal::as_arr).expect("related array");
    assert_eq!(rel.len(), 1, "expected 1 loop move place:\n{raw}");
    assert_eq!(
        rel[0].get("label").and_then(JsonVal::as_str),
        Some("moved here, in an earlier iteration"),
        "{raw}"
    );
    assert_eq!(
        rel[0].get("span").and_then(|s| s.get("line_start")).and_then(JsonVal::as_num),
        Some(6),
        "{raw}"
    );
}

#[test]
fn related_json_stale_slice() {
    let src = "\
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    let s = xs[..]
    xs.push(2)
    let _ = s.len()
}
";
    let (diag, raw, _) = check_json_single("rel_stale_slice", src);
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0041"), "{raw}");
    let span = diag.get("span").unwrap();
    assert_eq!(span.get("line_start").and_then(JsonVal::as_num), Some(6), "{raw}");
    let rel = diag.get("related").and_then(JsonVal::as_arr).expect("related array");
    assert_eq!(rel.len(), 2, "expected 2 related places for stale slice:\n{raw}");
    let pairs: Vec<(&str, i64)> = rel
        .iter()
        .map(|r| {
            (
                r.get("label").and_then(JsonVal::as_str).unwrap(),
                r.get("span").and_then(|s| s.get("line_start")).and_then(JsonVal::as_num).unwrap(),
            )
        })
        .collect();
    assert!(pairs.contains(&("view created here", 4)), "missing view created here:\n{raw}");
    assert!(pairs.contains(&("changed here", 5)), "missing changed here:\n{raw}");
}

#[test]
fn related_json_stale_loop() {
    let src = "\
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    for x in xs {
        xs.push(x)
    }
}
";
    let (diag, raw, _) = check_json_single("rel_stale_loop", src);
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0041"), "{raw}");
    let span = diag.get("span").unwrap();
    assert_eq!(span.get("line_start").and_then(JsonVal::as_num), Some(4), "{raw}");
    let rel = diag.get("related").and_then(JsonVal::as_arr).expect("related array");
    assert_eq!(rel.len(), 1, "expected 1 related place for stale loop:\n{raw}");
    assert_eq!(rel[0].get("label").and_then(JsonVal::as_str), Some("changed here"), "{raw}");
    assert_eq!(
        rel[0].get("span").and_then(|s| s.get("line_start")).and_then(JsonVal::as_num),
        Some(5),
        "{raw}"
    );
}

#[test]
fn related_terminal_output_exact() {
    let src = "\
fn take(move s: List[i64]) {}
fn main() {
    let a = List[i64].new()
    take(move a)
    let x = 1 + 2
    let _ = x
    let _ = a.len()
}
";
    let (_, _, human) = check_json_single("rel_terminal", src);
    // Primary error uses RED (31m), related place uses NOTE (38;5;115m).
    assert!(human.contains("\x1b[31m"), "expected RED in terminal output:\n{human}");
    assert!(human.contains("\x1b[38;5;115m"), "expected NOTE color in terminal output:\n{human}");
    let plain = strip_ansi(&human);
    // Replace the temp file path in the header line with a stable placeholder to assert exact frame layout.
    let lines: Vec<&str> = plain.lines().collect();
    assert!(
        lines[0].starts_with("[E0011] Error: use of moved value `a`"),
        "unexpected line 0:\n{plain}"
    );
    assert!(
        lines[1].starts_with("   ╭─[ ") && lines[1].ends_with("rel_terminal.pa:7:13 ]"),
        "unexpected line 1:\n{plain}"
    );
    let body = lines[2..9].join("\n");
    let expected = [
        "   │",
        " 4 │     take(move a)",
        "   │               ─ value moved here",
        "   ...",
        " 7 │     let _ = a.len()",
        "   │             ┬  ",
        "   │             ╰── use of moved value `a`",
    ]
    .join("\n");
    assert_eq!(body, expected, "exact terminal frame mismatch:\n{plain}");
}

#[test]
fn related_json_move_excludes_returning_branch() {
    let src = "\
fn take(move s: List[i64]) {}
fn work(c: bool) {
    let a = List[i64].new()
    if c {
        take(move a)
        return
    }
    take(move a)
    let _ = a.len()
}
fn main() { work(false) }
";
    let (diag, raw, _) = check_json_single("rel_return_branch", src);
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0011"), "{raw}");
    let rel = diag.get("related").and_then(JsonVal::as_arr).expect("related array");
    let lines: Vec<i64> = rel
        .iter()
        .map(|r| r.get("span").and_then(|s| s.get("line_start")).and_then(JsonVal::as_num).unwrap())
        .collect();
    assert_eq!(lines, vec![8], "must not include move on returning branch (line 5):\n{raw}");
}

#[test]
fn related_json_move_excludes_reassigned_branch() {
    let src = "\
fn take(move s: List[i64]) {}
fn work(c: bool) {
    var a = List[i64].new()
    if c {
        take(move a)
        a = List[i64].new()
    }
    take(move a)
    let _ = a.len()
}
fn main() { work(false) }
";
    let (diag, raw, _) = check_json_single("rel_reassign_branch", src);
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0011"), "{raw}");
    let rel = diag.get("related").and_then(JsonVal::as_arr).expect("related array");
    let lines: Vec<i64> = rel
        .iter()
        .map(|r| r.get("span").and_then(|s| s.get("line_start")).and_then(JsonVal::as_num).unwrap())
        .collect();
    assert_eq!(lines, vec![8], "must not include move followed by reassignment (line 5):\n{raw}");
}

#[test]
fn related_json_move_break_continue_match_loop() {
    // (a) break: move before break reaches after-loop use, move in earlier non-breaking branch does not if reassigned.
    let src_break = "\
fn take(move s: List[i64]) {}
fn work(c: bool) {
    var a = List[i64].new()
    for _ in 0..2 {
        if c {
            take(move a)
            break
        }
        take(move a)
        a = List[i64].new()
    }
    let _ = a.len()
}
fn main() { work(true) }
";
    let (diag, raw, _) = check_json_single("rel_break", src_break);
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0011"), "{raw}");
    let lines: Vec<i64> = diag
        .get("related")
        .and_then(JsonVal::as_arr)
        .unwrap()
        .iter()
        .map(|r| r.get("span").and_then(|s| s.get("line_start")).and_then(JsonVal::as_num).unwrap())
        .collect();
    assert_eq!(lines, vec![6], "break case should only point to line 6:\n{raw}");

    // (b) continue: move before continue reaches next iteration, not line after if; reassigned move does not.
    let src_continue = "\
fn take(move s: List[i64]) {}
fn work(c: bool) {
    var a = List[i64].new()
    for _ in 0..2 {
        let _ = a.len()
        if c {
            take(move a)
            continue
        }
        take(move a)
        a = List[i64].new()
    }
}
fn main() { work(true) }
";
    let (diag, raw, _) = check_json_single("rel_continue", src_continue);
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0011"), "{raw}");
    let lines: Vec<i64> = diag
        .get("related")
        .and_then(JsonVal::as_arr)
        .unwrap()
        .iter()
        .map(|r| r.get("span").and_then(|s| s.get("line_start")).and_then(JsonVal::as_num).unwrap())
        .collect();
    assert_eq!(lines, vec![7], "continue case should only point to line 7:\n{raw}");

    // (c) match arm that returns is excluded.
    let src_match = "\
fn take(move s: List[i64]) {}
fn work(k: i64) {
    let a = List[i64].new()
    match k {
        0 => {
            take(move a)
            return
        }
        1 => {
            take(move a)
        }
        _ => {}
    }
    let _ = a.len()
}
fn main() { work(1) }
";
    let (diag, raw, _) = check_json_single("rel_match_ret", src_match);
    assert_eq!(diag.get("code").and_then(JsonVal::as_str), Some("E0011"), "{raw}");
    let lines: Vec<i64> = diag
        .get("related")
        .and_then(JsonVal::as_arr)
        .unwrap()
        .iter()
        .map(|r| r.get("span").and_then(|s| s.get("line_start")).and_then(JsonVal::as_num).unwrap())
        .collect();
    assert_eq!(lines, vec![10], "match case must exclude returning arm (line 6):\n{raw}");
}
