//! Regression tests for Chunk 7 code review:
//! `enum`, `match`, `Option`/`Result`, and `?`.

use std::path::PathBuf;
use std::process::Command;

fn expect_compile_err(tag: &str, src: &str, needle: &str) {
    let ast = ks_syntax::parse(src).unwrap_or_else(|e| panic!("parse {tag}: {e:?}"));
    let err = ks_sema::check_module(&ast)
        .expect_err(&format!("expected compile error for `{tag}`, but sema succeeded"));
    assert!(
        err.message.contains(needle) || err.code == needle,
        "{tag}: expected error containing `{needle}`, got [{}] {}",
        err.code,
        err.message
    );
}

fn run_ok(tag: &str, src: &str) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ks_rev_emt_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join(format!("{tag}.ks"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&ks_file, src).unwrap();

    let build = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args([
            "build",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build");
    assert!(
        build.status.success(),
        "ksc build failed for {tag}:\nstderr:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let out = Command::new(&exe_file).output().expect("run binary");
    assert!(
        out.status.success(),
        "{tag} failed with {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn int_pattern_out_of_range_is_rejected() {
    expect_compile_err(
        "u8_pattern_256",
        r#"
fn main() {
    let x: u8 = 0u8
    let r = match x {
        256 => 1,
        _ => 2,
    }
    assert(r == 2)
}
"#,
        "out of range",
    );

    expect_compile_err(
        "u8_pattern_neg1",
        r#"
fn main() {
    let x: u8 = 255u8
    let r = match x {
        -1 => 1,
        _ => 2,
    }
    assert(r == 2)
}
"#,
        "out of range",
    );

    expect_compile_err(
        "i8_pattern_200",
        r#"
fn main() {
    let x: i8 = 0i8
    let r = match x {
        200 => 1,
        _ => 2,
    }
    assert(r == 2)
}
"#,
        "out of range",
    );
}

#[test]
fn nested_tuple_exhaustiveness_and_overaligned_enum_match_try() {
    let src = r#"
fn try_simd_ok(x: Option[Simd[f64, 4]]) -> Option[f64] {
    let v = x?
    Some(v.sum())
}

fn try_simd_err(x: Result[i64, Simd[f64, 4]]) -> Result[i64, Simd[f64, 4]] {
    let n = x?
    Ok(n + 1)
}

fn main() {
    // 1. Exhaustive nested tuple match (previously falsely rejected)
    let p = ((true, false), true)
    let r = match p {
        ((true, true), _) => 1,
        ((true, false), _) => 2,
        ((false, _), _) => 3,
    }
    assert(r == 2)

    // 2. Over-aligned (32-byte) Simd[f64, 4] payload inside Option/Result via tuple match & `?`
    let v = Simd[f64, 4].splat(2.5)
    let opt: Option[Simd[f64, 4]] = Some(v)
    let t = (true, opt)
    let s = match t {
        (true, Some(sv)) => sv.sum(),
        _ => 0.0,
    }
    assert(s == 10.0)

    let s2 = try_simd_ok(Some(Simd[f64, 4].splat(3.0))).unwrap()
    assert(s2 == 12.0)

    let res_err: Result[i64, Simd[f64, 4]] = Err(Simd[f64, 4].splat(4.0))
    match try_simd_err(res_err) {
        Err(ev) => assert(ev.sum() == 16.0),
        Ok(_) => assert(false),
    }
}
"#;
    run_ok("enum_nested_tuple_simd_try", src);
}
