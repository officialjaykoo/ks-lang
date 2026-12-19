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
fn step1a_semicolons_let_mut_and_nested_block_comments() {
    let valid = r#"
/* outer /* nested block comment */ still outer */
fn sum_up(n: i64) -> i64 {
    let mut acc: i64 = 0;
    for i in 0..n {
        if i % 2 == 0 {
            acc += i;
        }
    }
    acc
}

fn main() {
    let io = BlockingIo.new();
    let total = sum_up(10);
    io.println(f"{total}".to_string().as_str());
}
"#;
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("step1a_smoke");
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("step1a.ks");
    std::fs::write(&ks_file, valid).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["run", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc");
    assert!(
        out.status.success(),
        "step1a valid program failed:\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "20");

    // Old `var` syntax must fail with an error pointing to `let mut`.
    let old_var = concat!("fn f() { ", "var x = 1; }");
    let err_var = ks_syntax::parse(old_var).unwrap_err();
    assert!(
        err_var.message.contains("let mut"),
        "expected `var` error to mention `let mut`, got: {}",
        err_var.message
    );

    // Missing `;` between statements must fail with an error mentioning `;`.
    let missing_semi = concat!("fn f() { let x = 1\n", "let y = 2; }");
    let err_semi = ks_syntax::parse(missing_semi).unwrap_err();
    assert!(
        err_semi.message.contains(';'),
        "expected missing semicolon error to mention `;`, got: {}",
        err_semi.message
    );

    // Unterminated block comment must fail with E0001.
    let bad_comment = concat!("/* unterminated ", "/* nested */");
    let err_comment = ks_syntax::parse(bad_comment).unwrap_err();
    assert_eq!(err_comment.code, "E0001");
}
