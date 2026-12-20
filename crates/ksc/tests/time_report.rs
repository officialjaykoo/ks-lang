use std::process::Command;

#[test]
fn time_report_prints_all_phases_and_largest_fns_to_stderr() {
    let dir = std::env::temp_dir().join(format!("ks_s4_time_report_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("small.ks");
    let exe_file = dir.join(if cfg!(windows) {
        "small.exe"
    } else {
        "small"
    });

    std::fs::write(
        &ks_file,
        r#"
fn add(a: i64, b: i64) -> i64 {
    a + b
}

fn main() {
    assert(add(2, 3) == 5)
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args([
            "build",
            "--time-report",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --time-report");
    assert!(
        out.status.success(),
        "ksc build --time-report failed:\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stdout.trim().is_empty(),
        "expected time report on stderr only, got stdout:\n{stdout}"
    );

    for phase in [
        "module loading + parsing",
        "semantic check",
        "monomorphization",
        "LLVM IR generation",
        "LLVM optimization pipeline",
        "object emission",
        "linking (clang)",
        "total",
    ] {
        assert!(
            stderr.contains(phase),
            "expected phase `{phase}` in --time-report stderr:\n{stderr}"
        );
    }
    assert!(
        stderr.contains("largest LLVM IR functions (pre-opt)") && stderr.contains("insts"),
        "expected largest pre-opt LLVM IR functions list in stderr:\n{stderr}"
    );

    let run = Command::new(&exe_file).output().expect("run built exe");
    assert!(
        run.status.success(),
        "built executable failed:\nstderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}
