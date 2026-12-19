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
