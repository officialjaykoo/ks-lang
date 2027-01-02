use std::process::Command;

fn run_pado_test(name: &str, src: &str) -> std::process::Output {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s4_ref_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(pado)
        .args(["test", src_path.to_str().unwrap()])
        .output()
        .expect("run pado test");
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn expect_check_err(name: &str, src: &str, expected_substr: &str) {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s4_ref_err_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(pado)
        .args(["check", src_path.to_str().unwrap()])
        .output()
        .expect("run pado check");
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "{name}: expected compile error containing `{expected_substr}`, but check succeeded"
    );
    assert!(
        stderr.contains(expected_substr),
        "{name}: expected `{expected_substr}` in stderr, got:\n{stderr}"
    );
}

#[test]
fn reference_matching_pair_passes_and_build_omits_harness() {
    let src = r#"
fn add_plain(a: i64, b: i64) -> i64 {
    a.wrapping_add(b)
}

@reference(add_plain)
fn add_fast(a: i64, b: i64) -> i64 {
    b.wrapping_add(a)
}

fn sum_slice_plain(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        acc = acc.wrapping_add(xs[i])
    }
    acc
}

@reference(sum_slice_plain)
fn sum_slice_fast(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    var i: usize = 0usize
    while i + 2usize <= xs.len() {
        acc = acc.wrapping_add(xs[i]).wrapping_add(xs[i + 1usize])
        i += 2usize
    }
    while i < xs.len() {
        acc = acc.wrapping_add(xs[i])
        i += 1usize
    }
    acc
}

fn main() {
    assert(add_fast(2, 3) == 5)
}
"#;

    let out = run_pado_test("matching_pair", src);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "expected matching @reference pairs to pass:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("test @reference add_fast vs add_plain")
            && stdout.contains("test @reference sum_slice_fast vs sum_slice_plain"),
        "expected @reference ok lines in stdout:\n{stdout}"
    );

    // Normal `pado build --emit-llvm` must ignore `@reference` (zero runner code in IR).
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s4_ref_ir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    let exe_path = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    std::fs::write(&src_path, src).unwrap();
    let build = Command::new(pado)
        .args([
            "build",
            "--emit-llvm",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --emit-llvm");
    let ir = std::fs::read_to_string(exe_path.with_extension("ll")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        build.status.success(),
        "pado build failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    assert!(
        !ir.contains("__pado_ref_"),
        "normal pado build must not emit @reference harness code"
    );
}

#[test]
fn reference_wrong_fast_version_fails_and_prints_inputs() {
    let src = r#"
fn double_plain(x: i64) -> i64 {
    x + x
}

@reference(double_plain)
fn double_wrong(x: i64) -> i64 {
    if x == -1 {
        return 999
    }
    x + x
}
"#;

    let out = run_pado_test("wrong_fast", src);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !out.status.success(),
        "expected wrong fast version to fail pado test"
    );
    assert!(
        stdout.contains("FAIL @reference: double_wrong vs double_plain")
            && stdout.contains("inputs: (-1)")
            && stdout.contains("double_wrong: 999")
            && stdout.contains("double_plain: -2"),
        "expected function name, exact inputs, and both results in stdout:\n{stdout}"
    );
}

#[test]
fn reference_abort_is_reported_as_mismatch_without_crashing_runner() {
    let src = r#"
fn safe_plain(x: i64) -> i64 {
    x
}

@reference(safe_plain)
fn panicking_fast(x: i64) -> i64 {
    assert(x != -1)
    x
}

fn ok_plain(x: i64) -> i64 {
    x
}

@reference(ok_plain)
fn ok_fast(x: i64) -> i64 {
    x
}
"#;

    let out = run_pado_test("abort_mismatch", src);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !out.status.success(),
        "expected aborting fast version to fail pado test"
    );
    assert!(
        stdout.contains("FAIL @reference: panicking_fast vs safe_plain")
            && stdout.contains("inputs: (-1)")
            && stdout.contains("panicking_fast: <aborted>")
            && stdout.contains("safe_plain: -1")
            && stdout.contains("test @reference ok_fast vs ok_plain"),
        "expected abort reported as mismatch and subsequent check still run:\n{stdout}"
    );
}

#[test]
fn reference_fast_math_requires_tolerance_and_passes_with_tolerance() {
    // 1. Missing tolerance on @fast_math -> compile error.
    expect_check_err(
        "fast_math_no_tol",
        r#"
fn sum_plain(xs: Slice[f64]) -> f64 {
    var acc: f64 = 0.0
    for i in 0usize..xs.len() {
        acc = acc + xs[i]
    }
    acc
}

@fast_math
@reference(sum_plain)
fn sum_fast(xs: Slice[f64]) -> f64 {
    var acc: f64 = 0.0
    for i in 0usize..xs.len() {
        acc = acc + xs[i]
    }
    acc
}
"#,
        "requires a tolerance",
    );

    // 2. With tolerance on @fast_math -> passes.
    let out = run_pado_test(
        "fast_math_with_tol",
        r#"
fn fma_plain(a: f64, b: f64) -> f64 {
    a * b + 1.0
}

@fast_math
@reference(fma_plain, tol = 1e-12)
fn fma_fast(a: f64, b: f64) -> f64 {
    a * b + 1.0
}
"#,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "expected @fast_math with tolerance to pass:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("test @reference fma_fast vs fma_plain"),
        "expected @reference ok line:\n{stdout}"
    );
}

#[test]
fn reference_bad_signature_missing_target_and_unsupported_type_errors() {
    // Missing target function.
    expect_check_err(
        "missing_target",
        r#"
@reference(does_not_exist)
fn f(x: i64) -> i64 {
    x
}
"#,
        "not found",
    );

    // Signature mismatch.
    expect_check_err(
        "sig_mismatch",
        r#"
fn plain(x: i32) -> i32 {
    x
}

@reference(plain)
fn fast(x: i64) -> i64 {
    x
}
"#,
        "signature mismatch",
    );

    // Unsupported type (String).
    expect_check_err(
        "unsupported_type",
        r#"
fn plain_s(s: String) -> usize {
    s.byte_len()
}

@reference(plain_s)
fn fast_s(s: String) -> usize {
    s.byte_len()
}
"#,
        "unsupported type",
    );
}

#[test]
fn reference_author_added_cases_are_executed() {
    let src = r#"
fn id_plain(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        acc = acc + xs[i]
    }
    acc
}

@reference(id_plain)
@reference_case([10, 20, 12])
fn id_fast(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        acc = acc + xs[i]
    }
    if acc == 42 {
        return 0
    }
    acc
}
"#;

    let out = run_pado_test("author_case", src);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !out.status.success(),
        "expected author-added @reference_case([10, 20, 12]) to trigger mismatch"
    );
    assert!(
        stdout.contains("FAIL @reference: id_fast vs id_plain")
            && stdout.contains("inputs: ([10, 20, 12])")
            && stdout.contains("id_fast: 0")
            && stdout.contains("id_plain: 42"),
        "expected mismatch on author-added input ([10, 20, 12]):\n{stdout}"
    );
}
