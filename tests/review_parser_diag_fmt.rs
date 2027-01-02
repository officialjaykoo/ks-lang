use std::path::PathBuf;
use std::process::Command;

fn pado_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pado")
}

fn work_dir(tag: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/tmp")
        .join(format!("pado_rev_pdf_{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_ok(tag: &str, src: &str) {
    let dir = work_dir(tag);
    let pado_file = dir.join(format!("{tag}.pa"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    std::fs::write(&pado_file, src).unwrap();

    let build = Command::new(pado_bin())
        .args(["build", pado_file.to_str().unwrap(), "-o", exe_file.to_str().unwrap()])
        .output()
        .expect("run pado build");
    assert!(
        build.status.success(),
        "pado build failed for {tag}:\nstderr:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let run = Command::new(&exe_file).output().expect("run compiled exe");
    assert!(
        run.status.success(),
        "compiled exe failed for {tag}:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn check_err_stderr(tag: &str, src: &str) -> String {
    let dir = work_dir(tag);
    let pado_file = dir.join(format!("{tag}.pa"));
    std::fs::write(&pado_file, src).unwrap();

    let out = Command::new(pado_bin())
        .args(["check", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado check");
    assert!(
        !out.status.success(),
        "expected pado check to fail for {tag}, but it succeeded"
    );
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    stderr
}

#[test]
fn pattern_i64_min_and_out_of_range_rejected_cleanly() {
    let ok_src = r#"
fn classify(x: i64) -> i64 {
    match x {
        -9223372036854775808 => 1
        9223372036854775807 => 2
        _ => 0
    }
}

fn main() {
    let min_v: i64 = -9223372036854775807 - 1
    let max_v: i64 = 9223372036854775807
    assert(classify(min_v) == 1)
    assert(classify(max_v) == 2)
    assert(classify(42) == 0)
}
"#;
    run_ok("pat_i64_min", ok_src);

    let bad_pos = r#"
fn f(x: i64) -> i64 {
    match x {
        9223372036854775808 => 1
        _ => 0
    }
}
"#;
    let stderr_pos = check_err_stderr("pat_i64_pos_ovf", bad_pos);
    assert!(
        stderr_pos.contains("E0002") && stderr_pos.contains("out of range"),
        "expected E0002 out of range, got:\n{stderr_pos}"
    );

    let bad_neg = r#"
fn f(x: i64) -> i64 {
    match x {
        -9223372036854775809 => 1
        _ => 0
    }
}
"#;
    let stderr_neg = check_err_stderr("pat_i64_neg_ovf", bad_neg);
    assert!(
        stderr_neg.contains("E0002") && stderr_neg.contains("out of range"),
        "expected E0002 out of range, got:\n{stderr_neg}"
    );
}

#[test]
fn human_diagnostic_aligns_after_utf8_comments() {
    let src = "// 한글 주석이 여러 글자 들어간 첫 번째 줄입니다\nfn main() {\n    let x = missing_ident\n}\n";
    let stderr = check_err_stderr("utf8_diag_align", src);
    assert!(
        stderr.contains("E0003") && stderr.contains(":3:13"),
        "expected E0003 at line 3 col 13 in human diagnostic, got:\n{stderr}"
    );
}

#[test]
fn write_format_and_tuple_show_inside_inout_closure_capture() {
    let src = r#"
fn main() {
    var buf = String.new()
    let append = fn[&buf]() {
        buf.write_format(f"v={1},")
        (2, 3).show(&buf)
    }
    append()
    assert(buf.as_str() == "v=1,(2, 3)")
}
"#;
    run_ok("fmt_inout_closure", src);
}

#[test]
fn parser_syntax_errors_report_e0002_not_e0001() {
    let bad_vec = r#"
fn main() {
    vector for(bad: 4) i in 0usize..8usize {
        let x = i
    }
}
"#;
    let stderr_vec = check_err_stderr("vec_for_opt_e0002", bad_vec);
    assert!(
        stderr_vec.contains("E0002"),
        "expected E0002 for invalid vector for option, got:\n{stderr_vec}"
    );

    let bad_attr = r#"
fn main() {
    @bogus {
        let x = 1
    }
}
"#;
    let stderr_attr = check_err_stderr("block_attr_e0002", bad_attr);
    assert!(
        stderr_attr.contains("E0002"),
        "expected E0002 for unsupported block attribute, got:\n{stderr_attr}"
    );
}
