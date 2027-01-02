use std::process::Command;

fn run_pado_test(name: &str, src: &str) -> std::process::Output {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_rev_drr_{name}_{}", std::process::id()));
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
    let dir = std::env::temp_dir().join(format!("pado_rev_drr_err_{name}_{}", std::process::id()));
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
fn reference_case_rejects_out_of_range_and_mismatched_suffix_int_literals() {
    expect_check_err(
        "i8_pos_overflow",
        r#"
fn id_plain(x: i8) -> i8 { x }

@reference(id_plain)
@reference_case(128)
fn id_fast(x: i8) -> i8 { x }
"#,
        "does not fit in `i8`",
    );

    expect_check_err(
        "i8_neg_overflow",
        r#"
fn id_plain(x: i8) -> i8 { x }

@reference(id_plain)
@reference_case(-129)
fn id_fast(x: i8) -> i8 { x }
"#,
        "does not fit in `i8`",
    );

    expect_check_err(
        "u8_overflow",
        r#"
fn id_plain(x: u8) -> u8 { x }

@reference(id_plain)
@reference_case(256)
fn id_fast(x: u8) -> u8 { x }
"#,
        "does not fit in `u8`",
    );

    expect_check_err(
        "u8_negative",
        r#"
fn id_plain(x: u8) -> u8 { x }

@reference(id_plain)
@reference_case(-1)
fn id_fast(x: u8) -> u8 { x }
"#,
        "cannot apply unary `-` to `u8`",
    );

    expect_check_err(
        "suffix_mismatch",
        r#"
fn id_plain(x: i8) -> i8 { x }

@reference(id_plain)
@reference_case(10u32)
fn id_fast(x: i8) -> i8 { x }
"#,
        "argument type mismatch: expected `i8`, found `u32`",
    );
}

#[test]
fn reference_case_accepts_exact_int_boundaries_and_matching_suffix() {
    let src = r#"
fn id_i8_plain(x: i8) -> i8 { x }

@reference(id_i8_plain)
@reference_case(-128)
@reference_case(127)
@reference_case(10i8)
fn id_i8_fast(x: i8) -> i8 { x }

fn id_u8_plain(x: u8) -> u8 { x }

@reference(id_u8_plain)
@reference_case(0)
@reference_case(255)
@reference_case(42u8)
fn id_u8_fast(x: u8) -> u8 { x }

fn id_i64_plain(x: i64) -> i64 { x }

@reference(id_i64_plain)
@reference_case(-9223372036854775808)
@reference_case(9223372036854775807)
fn id_i64_fast(x: i64) -> i64 { x }
"#;
    let out = run_pado_test("int_bounds_ok", src);
    assert!(
        out.status.success(),
        "expected pado test to pass\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
