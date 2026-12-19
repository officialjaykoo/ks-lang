//! Toolchain smoke test: `ksc smoke` builds IR through LLVM, emits an object,
//! links a native executable, and the executable prints 5050.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn smoke_builds_links_and_runs() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("smoke");
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join(if cfg!(windows) { "smoke.exe" } else { "smoke" });
    let _ = std::fs::remove_file(&exe);

    let status = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["smoke", "--emit-llvm", "-o"])
        .arg(&exe)
        .status()
        .expect("failed to start ksc");
    assert!(status.success(), "ksc smoke failed: {status}");
    assert!(exe.with_extension("o").is_file(), "object file was not written");

    let out = Command::new(&exe).output().expect("failed to run smoke executable");
    assert!(out.status.success(), "smoke executable failed: {}", out.status);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        ks_codegen::SMOKE_EXPECTED_OUTPUT
    );
}

#[test]
fn polish_leading_dot_move_param_fast_math_and_try_from_utf8() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("polish_syntax");
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    let exe = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    let _ = std::fs::remove_file(&exe);

    let src = r#"
type Wrap { v: i64 }

impl Wrap {
    fn into_val(move self) -> i64 {
        self.v
    }
}

fn take_list(move xs: List[i64]) -> usize {
    xs.len()
}

@fast_math
fn fast_add(a: f64, b: f64, c: f64) -> f64 {
    a + b + c
}

fn fast_block(a: f64, b: f64) -> f64 {
    @fast_math {
        a * b + 1.0
    }
}

fn main() {
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    let sum = xs
        .iter()
        .map(fn(x: i64) => x + 1)
        .fold(0, fn(acc: i64, x: i64) => acc + x)
    assert(sum == 32)
    assert(take_list(move xs) == 2)

    let w = Wrap(v: 42)
    assert(w.into_val() == 42)

    assert(fast_add(1.0, 2.0, 3.0) == 6.0)
    assert(fast_block(2.0, 3.0) == 7.0)

    let raw = "hi".as_bytes()
    match Str.try_from_utf8(raw) {
        Ok(s) => assert(s.byte_len() == 2),
        Err(_) => assert(false),
    }
}
"#;
    std::fs::write(&src_path, src).unwrap();

    let build = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["build"])
        .arg(&src_path)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("failed to run ksc build");
    assert!(
        build.status.success(),
        "polish program failed to build:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );

    let run = Command::new(&exe).output().expect("failed to run polish exe");
    assert!(
        run.status.success(),
        "polish executable failed:\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );

    // Negative cases: old syntax / names must produce clear errors naming the new form.
    let bad_cases = [
        ("fn f(sink x: i64) -> i64 { x }\nfn main() {}\n", "move"),
        ("type S { v: i64 }\nimpl S { fn f(sink self) -> i64 { self.v } }\nfn main() {}\n", "move"),
        ("@relaxed\nfn f(x: f64) -> f64 { x + 1.0 }\nfn main() {}\n", "@fast_math"),
        ("fn f(x: f64) -> f64 { @relaxed { x + 1.0 } }\nfn main() {}\n", "@fast_math"),
        ("fn main() { let _ = Str.from_utf8(\"hi\".as_bytes()) }\n", "try_from_utf8"),
    ];
    for (idx, (bad_src, expected_hint)) in bad_cases.iter().enumerate() {
        let p = dir.join(format!("bad_{idx}.ks"));
        let out_exe = dir.join(format!("bad_{idx}.exe"));
        std::fs::write(&p, bad_src).unwrap();
        let res = Command::new(env!("CARGO_BIN_EXE_ksc"))
            .args(["build"])
            .arg(&p)
            .arg("-o")
            .arg(&out_exe)
            .output()
            .expect("failed to run ksc on bad case");
        assert!(
            !res.status.success(),
            "bad case {idx} unexpectedly succeeded:\n{bad_src}"
        );
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(
            stderr.contains(expected_hint),
            "bad case {idx} error did not mention `{expected_hint}`:\n{stderr}"
        );
    }
}

#[test]
fn builtin_prelude_parses_cleanly() {
    let mut failures = Vec::new();
    for (name, src) in ks_sema::prelude_files() {
        if let Err(err) = ks_syntax::parse(src) {
            failures.push(format!("{name}: {err:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "builtin prelude file(s) failed to parse:\n{}",
        failures.join("\n")
    );
    let combined = ks_sema::prelude_source();
    ks_syntax::parse(&combined).expect("combined builtin prelude failed to parse");
}
