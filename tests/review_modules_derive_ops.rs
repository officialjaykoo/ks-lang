//! Regression tests for Chunk 11 code review:
//! Modules, `@derive`, `defer`/`errdefer`, numeric casts, and operators.

use std::path::PathBuf;
use std::process::Command;

fn run_ok(tag: &str, src: &str) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("pado_rev_mdo_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join(format!("{tag}.pa"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&pado_file, src).unwrap();

    let build = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args([
            "build",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build");
    assert!(
        build.status.success(),
        "pado build failed for {tag}:\nstderr:\n{}",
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
fn float_truncated_to_int_saturates_without_ub_at_max_bounds() {
    let src = r#"
fn main() {
    let huge: f64 = 1.0e30
    let neg_huge: f64 = -1.0e30
    let nan: f64 = 0.0 / 0.0
    let i64_min: i64 = -9223372036854775807 - 1

    assert(huge.truncated_to_i64() == 9223372036854775807)
    assert(neg_huge.truncated_to_i64() == i64_min)
    assert(huge.truncated_to_u64() == 18446744073709551615u64)
    assert(neg_huge.truncated_to_u64() == 0u64)
    assert(nan.truncated_to_i64() == 0)
    assert(nan.truncated_to_u64() == 0u64)

    let huge_f32: f32 = 1.0e20
    assert(huge_f32.truncated_to_i32() == 2147483647i32)
    assert(huge_f32.truncated_to_u32() == 4294967295u32)
}
"#;
    run_ok("float_trunc_sat", src);
}

#[test]
fn float_try_to_int_rejects_power_of_two_overflow_boundary() {
    let src = r#"
fn main() {
    let p63: f64 = 9223372036854775808.0
    let neg_p63: f64 = -9223372036854775808.0
    let p64: f64 = 18446744073709551616.0
    let p31: f32 = 2147483648.0
    let p32: f32 = 4294967296.0
    let i64_min: i64 = -9223372036854775807 - 1

    assert(p63.try_to_i64().is_none())
    assert(neg_p63.try_to_i64().unwrap() == i64_min)
    assert(p64.try_to_u64().is_none())
    assert(p31.try_to_i32().is_none())
    assert(p32.try_to_u32().is_none())
}
"#;
    run_ok("float_try_bounds", src);
}

#[test]
fn u128_try_to_u128_succeeds_above_i128_max() {
    let src = r#"
fn main() {
    let big: u128 = 340282366920938463463374607431768211455u128
    assert(big.try_to_u128().unwrap() == big)

    let neg: i128 = -1i128
    assert(neg.try_to_u128().is_none())

    let pos: i128 = 42i128
    assert(pos.try_to_u128().unwrap() == 42u128)
}
"#;
    run_ok("u128_try_cast", src);
}
