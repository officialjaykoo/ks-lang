use std::path::PathBuf;
use std::process::Command;

#[path = "support/check.rs"]
mod support;

#[test]
fn sema_rejects_mutating_immutable_let() {
    let src = "\
fn main() {
    let x = 1
    x = 2
}
";
    let err = support::check(src).expect_err("should reject mutating `let`");
    assert!(
        err.message.contains("immutable"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn sema_rejects_missing_inout_amp() {
    let src = "\
fn inc(inout x: i64) {
    x += 1
}
fn main() {
    var a = 1
    inc(a)
}
";
    let err = support::check(src).expect_err("should require `&` at call site");
    assert!(
        err.message.contains("&"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn sema_rejects_exclusivity_violation() {
    let src = "\
fn add_both(inout a: i64, inout b: i64) {
    a += 1
    b += 2
}
fn main() {
    var x = 10
    add_both(&x, &x)
}
";
    let err = support::check(src).expect_err("should reject overlapping inout");
    assert!(
        err.message.contains("exclusivity"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn compile_and_run_basic_program() {
    let tmp = std::env::temp_dir().join("pado_stage1_basic");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("basic.pa");
    let exe = tmp.join(if cfg!(windows) { "basic.exe" } else { "basic" });
    std::fs::write(
        &pado_file,
        "\
type Pair { a: i64, b: i64 }

fn bump(inout p: Pair, d: i64) {
    p.a += d
    p.b += d * 2
}

fn main() {
    var p = Pair(a: 1, b: 2)
    for i in 0..5 {
        if i > 0 {
            bump(&p, i)
        }
    }
    BlockingIo.new().println(f\"{p.a + p.b}\".to_string().as_str())
}
",
    )
    .unwrap();

    let status = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", pado_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("run pado build");
    assert!(status.success(), "pado build failed");

    let out = Command::new(&exe).output().expect("run basic.exe");
    assert!(out.status.success());
    // i = 1,2,3,4 -> sum = 10 -> p.a = 1 + 10 = 11, p.b = 2 + 20 = 22 -> 33
    assert_eq!(String::from_utf8_lossy(&out.stdout), "33\n");
}

#[test]
fn compile_and_run_nbody_matches_reference() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .to_path_buf();
    let nbody_pado = repo_root.join("bench/nbody/pado/nbody.pa");
    let expected_path = repo_root.join("bench/nbody/expected.txt");
    let tmp = std::env::temp_dir().join("pado_stage1_nbody_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join(if cfg!(windows) { "nbody.exe" } else { "nbody" });

    let status = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", nbody_pado.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("run pado build on nbody.pa");
    assert!(status.success(), "pado build nbody.pa failed");

    let out = Command::new(&exe)
        .arg("1000")
        .output()
        .expect("run nbody.exe");
    assert!(out.status.success());

    let expected = std::fs::read(&expected_path).expect("read expected.txt");
    assert_eq!(
        out.stdout, expected,
        "nbody output mismatch:\ngot:      {:?}\nexpected: {:?}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&expected)
    );
}
