use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn array_filled_and_contextual_for_index() {
    let tmp = std::env::temp_dir().join("ks_stage1_filled_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("filled.ks");
    let exe = tmp.join(if cfg!(windows) { "filled.exe" } else { "filled" });
    std::fs::write(
        &ks_file,
        "\
fn main() {
    var xs: Array[i64, 5] = Array.filled(10)
    var sum = 0
    for i in 0..5 {
        xs[i] += i.to_i64()
        sum += xs[i]
    }
    print_i64(sum)
}
",
    )
    .unwrap();

    let status = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["build", ks_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("run ksc build");
    assert!(status.success(), "ksc build failed");

    let out = Command::new(&exe).output().expect("run filled.exe");
    assert!(out.status.success());
    // 10+11+12+13+14 = 60
    assert_eq!(String::from_utf8_lossy(&out.stdout), "60\n");
}

#[test]
fn compile_and_run_spectral_norm_matches_reference() {
    let root = repo_root();
    let src = root.join("bench/spectral-norm/ks/spectral-norm.ks");
    let expected = std::fs::read(root.join("bench/spectral-norm/expected.txt")).unwrap();
    let tmp = std::env::temp_dir().join("ks_stage1_spectral_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join(if cfg!(windows) { "spectral.exe" } else { "spectral" });

    let status = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("run ksc build");
    assert!(status.success(), "ksc build spectral-norm.ks failed");

    let out = Command::new(&exe).arg("100").output().expect("run spectral");
    assert!(out.status.success());
    assert_eq!(
        out.stdout,
        expected,
        "got: {:?}, expected: {:?}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&expected)
    );
}

#[test]
fn compile_and_run_fannkuch_redux_matches_reference() {
    let root = repo_root();
    let src = root.join("bench/fannkuch-redux/ks/fannkuch-redux.ks");
    let expected = std::fs::read(root.join("bench/fannkuch-redux/expected.txt")).unwrap();
    let tmp = std::env::temp_dir().join("ks_stage1_fannkuch_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join(if cfg!(windows) { "fannkuch.exe" } else { "fannkuch" });

    let status = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("run ksc build");
    assert!(status.success(), "ksc build fannkuch-redux.ks failed");

    let out = Command::new(&exe).arg("7").output().expect("run fannkuch");
    assert!(out.status.success());
    assert_eq!(
        out.stdout,
        expected,
        "got: {:?}, expected: {:?}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&expected)
    );
}
