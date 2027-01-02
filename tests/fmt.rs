use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn pado_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pado")
}

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pado_fmt_test_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fmt_stdin(input: &str) -> (bool, String, String) {
    let mut child = Command::new(pado_bin())
        .args(["fmt", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pado fmt --stdin");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().expect("wait pado fmt --stdin");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn fmt_small_before_after_and_idempotency() {
    let before = "\
type   Point{
  pub x:i64,
  pub y:i64,
}


fn   add( a:i64 , b:i64 )->i64 {

  let neg = - a
  let sum = a+b
  var total = 0
  for i in 0 .. 10 {
    total += i
  }
  let empty = {}
  let one = {sum}  // trailing
  one + neg + total
}


fn main() {
  let p = Point( x:1, y:2 )
  let xs = [ 1, 2, 3 ]
  let v = xs[ checked 0 ]
  let s = f\"x={p.x}, y={p.y}\"
  assert(add(p.x, p.y) == 48 && v == 1 && !s.is_empty())
}
";
    let (ok, first, err) = fmt_stdin(before);
    assert!(ok, "pado fmt --stdin failed:\n{err}");
    assert!(
        first.contains("type Point {\n    pub x: i64,\n    pub y: i64,\n}"),
        "struct formatting mismatch:\n{first}"
    );
    assert!(
        first.contains("fn add(a: i64, b: i64) -> i64 {\n    let neg = -a\n"),
        "fn/unary formatting mismatch:\n{first}"
    );
    assert!(
        first.contains("    let sum = a + b\n    var total = 0\n    for i in 0..10 {\n        total += i\n    }\n    let empty = {}\n    let one = { sum } // trailing\n"),
        "operators/braces/comment formatting mismatch:\n{first}"
    );
    assert!(
        first.contains("    let p = Point(x: 1, y: 2)\n"),
        "call args formatting mismatch:\n{first}"
    );
    assert!(
        first.contains("    let s = f\"x={p.x}, y={p.y}\"\n"),
        "f-string must remain verbatim:\n{first}"
    );
    assert!(
        !first.contains("\n\n\n"),
        "should collapse >1 blank lines:\n{first}"
    );
    assert!(first.ends_with('\n') && !first.ends_with("\n\n"));

    // Idempotency: formatting again yields byte-identical output.
    let (ok2, second, err2) = fmt_stdin(&first);
    assert!(ok2, "second fmt failed:\n{err2}");
    assert_eq!(first, second, "pado fmt must be idempotent");
}

#[test]
fn fmt_crlf_check_and_syntax_error_skip() {
    let dir = test_dir("crlf_and_check");
    let f_crlf = dir.join("crlf.pa");
    let src_crlf = "fn main() {\r\n  let x=1+2\r\n  assert(x==3)\r\n}\r\n";
    std::fs::write(&f_crlf, src_crlf).unwrap();

    // --check exits 1 when unformatted and leaves file untouched.
    let chk1 = Command::new(pado_bin())
        .args(["fmt", "--check", f_crlf.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!chk1.status.success(), "--check should exit 1 on unformatted file");
    assert_eq!(std::fs::read_to_string(&f_crlf).unwrap(), src_crlf);

    // Format in place preserves CRLF.
    let run = Command::new(pado_bin())
        .args(["fmt", f_crlf.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(run.status.success(), "pado fmt failed: {}", String::from_utf8_lossy(&run.stderr));
    let after = std::fs::read_to_string(&f_crlf).unwrap();
    assert_eq!(after, "fn main() {\r\n    let x = 1 + 2\r\n    assert(x == 3)\r\n}\r\n");

    // --check now exits 0.
    let chk2 = Command::new(pado_bin())
        .args(["fmt", "--check", f_crlf.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(chk2.status.success(), "--check should exit 0 after formatting");

    // Syntax-error file is skipped (untouched on disk) and reports an error.
    let f_bad = dir.join("broken.pa");
    let bad_src = "fn main( {\n  let x = \n";
    std::fs::write(&f_bad, bad_src).unwrap();
    let bad_run = Command::new(pado_bin())
        .args(["fmt", f_bad.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!bad_run.status.success(), "syntax-error file should exit non-zero");
    assert_eq!(std::fs::read_to_string(&f_bad).unwrap(), bad_src);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fmt_package_root_skips_hidden_and_build() {
    let dir = test_dir("pkg_skip");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join(".hidden")).unwrap();
    std::fs::create_dir_all(dir.join("build")).unwrap();
    std::fs::write(dir.join("pado.toml"), "[package]\nname = \"demo\"\n").unwrap();
    std::fs::write(dir.join("src/main.pa"), "fn main() {\n  let x=1+2\n}\n").unwrap();
    std::fs::write(dir.join(".hidden/a.pa"), "fn f() {\n  let x=1+2\n}\n").unwrap();
    std::fs::write(dir.join("build/b.pa"), "fn g() {\n  let x=1+2\n}\n").unwrap();

    let run = Command::new(pado_bin())
        .args(["fmt"])
        .current_dir(dir.join("src"))
        .output()
        .unwrap();
    assert!(run.status.success(), "pado fmt in package failed: {}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(
        std::fs::read_to_string(dir.join("src/main.pa")).unwrap(),
        "fn main() {\n    let x = 1 + 2\n}\n"
    );
    // Hidden and build directories must not be touched.
    assert_eq!(
        std::fs::read_to_string(dir.join(".hidden/a.pa")).unwrap(),
        "fn f() {\n  let x=1+2\n}\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("build/b.pa")).unwrap(),
        "fn g() {\n  let x=1+2\n}\n"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

fn collect_ks_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            collect_ks_files(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("pado") {
            out.push(p);
        }
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

/// Perturb leading indentation and horizontal spacing on non-string/non-comment lines
/// without merging tokens or changing line breaks.
fn perturb_spaces(src: &str, rng: &mut Rng) -> String {
    let mut out = String::with_capacity(src.len() + src.len() / 4);
    for line in src.split('\n') {
        let trimmed_end = line.strip_suffix('\r').unwrap_or(line);
        let trimmed = trimmed_end.trim_start_matches([' ', '\t']);
        // Random leading spaces (0..12) on non-empty lines.
        if !trimmed.is_empty() {
            let lead = (rng.next() % 11) as usize;
            for _ in 0..lead {
                out.push(' ');
            }
            // Perturb horizontal spaces outside quotes and comments.
            let bytes = trimmed.as_bytes();
            let mut i = 0;
            let mut in_str = false;
            let mut in_char = false;
            let mut esc = false;
            while i < bytes.len() {
                let b = bytes[i];
                if esc {
                    out.push(b as char);
                    esc = false;
                    i += 1;
                    continue;
                }
                if in_str {
                    if b == b'\\' {
                        esc = true;
                    } else if b == b'"' {
                        in_str = false;
                    }
                    out.push(b as char);
                    i += 1;
                    continue;
                }
                if in_char {
                    if b == b'\\' {
                        esc = true;
                    } else if b == b'\'' {
                        in_char = false;
                    }
                    out.push(b as char);
                    i += 1;
                    continue;
                }
                if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    // Copy trailing comment verbatim.
                    out.push_str(&trimmed[i..]);
                    break;
                }
                if b == b'"' {
                    in_str = true;
                    out.push('"');
                    i += 1;
                    continue;
                }
                if b == b'\'' {
                    in_char = true;
                    out.push('\'');
                    i += 1;
                    continue;
                }
                if b == b' ' {
                    // Expand existing space to 1..4 spaces (never removes space between words).
                    let extra = 1 + (rng.next() % 3) as usize;
                    for _ in 0..extra {
                        out.push(' ');
                    }
                    while i < bytes.len() && bytes[i] == b' ' {
                        i += 1;
                    }
                    continue;
                }
                // Copy UTF-8 char cleanly.
                let ch = trimmed[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out.push('\n');
        // Occasionally add an extra blank line.
        if rng.next() % 13 == 0 {
            out.push('\n');
        }
    }
    out
}

#[test]
fn fmt_fuzz_all_compiler_and_std_files() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    collect_ks_files(&manifest_dir.join("compiler"), &mut files);
    collect_ks_files(&manifest_dir.join("std"), &mut files);
    assert!(
        files.len() > 150,
        "expected >150 .pa files in compiler/ and std/, found {}",
        files.len()
    );

    let dir = test_dir("fuzz_all");
    let mut rng = Rng(0x51A7_F00D_CAFE_BABEu64);
    let mut orig_map = Vec::with_capacity(files.len());
    for (idx, path) in files.iter().enumerate() {
        let orig = std::fs::read_to_string(path).unwrap();
        let perturbed = perturb_spaces(&orig, &mut rng);
        let dst = dir.join(format!("f_{idx:04}.pa"));
        std::fs::write(&dst, &perturbed).unwrap();
        orig_map.push((path.clone(), dst, orig));
    }

    // Format every perturbed file in one pass (always-on SAFETY AST/token/comment check runs on each).
    let run = Command::new(pado_bin())
        .args(["fmt", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "pado fmt failed on fuzzed compiler/std files:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );

    // Every file must now be idempotent (`--check` exits 0).
    let chk = Command::new(pado_bin())
        .args(["fmt", "--check", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        chk.status.success(),
        "fuzzed files not idempotent after fmt:\n{}",
        String::from_utf8_lossy(&chk.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fmt_no_trailing_newline_lf_and_crlf() {
    // A5: files without a trailing newline must format cleanly (both LF and CRLF).
    let (ok_lf, out_lf, err_lf) = fmt_stdin("fn main() {\n  let x=1+2\n}");
    assert!(ok_lf, "pado fmt --stdin failed without trailing LF:\n{err_lf}");
    assert_eq!(out_lf, "fn main() {\n    let x = 1 + 2\n}\n");

    let (ok_crlf, out_crlf, err_crlf) = fmt_stdin("fn main() {\r\n  let x=1+2\r\n}");
    assert!(ok_crlf, "pado fmt --stdin failed without trailing CRLF:\n{err_crlf}");
    assert_eq!(out_crlf, "fn main() {\r\n    let x = 1 + 2\r\n}\r\n");

    let dir = test_dir("no_trailing_nl");
    let f_lf = dir.join("no_nl.pa");
    let f_crlf = dir.join("no_nl_crlf.pa");
    std::fs::write(&f_lf, "fn f(a:i64)->i64 {\n  a+1\n}").unwrap();
    std::fs::write(&f_crlf, "fn f(a:i64)->i64 {\r\n  a+1\r\n}").unwrap();

    for f in [&f_lf, &f_crlf] {
        let run = Command::new(pado_bin())
            .args(["fmt", f.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "pado fmt failed on {} without final newline:\n{}",
            f.display(),
            String::from_utf8_lossy(&run.stderr)
        );
    }
    assert_eq!(std::fs::read_to_string(&f_lf).unwrap(), "fn f(a: i64) -> i64 {\n    a + 1\n}\n");
    assert_eq!(std::fs::read_to_string(&f_crlf).unwrap(), "fn f(a: i64) -> i64 {\r\n    a + 1\r\n}\r\n");
    let _ = std::fs::remove_dir_all(&dir);
}
