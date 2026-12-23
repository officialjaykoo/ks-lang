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
        xs[i] += i.wrapping_to_i64()
        sum += xs[i]
    }
    BlockingIo.new().println(f\"{sum}\".to_string().as_str())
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

#[test]
fn out_of_bounds_array_index_aborts() {
    let tmp = std::env::temp_dir().join("ks_stage1_oob_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("oob.ks");
    let exe = tmp.join(if cfg!(windows) { "oob.exe" } else { "oob" });
    std::fs::write(
        &ks_file,
        "\
fn main() {
    let xs: Array[i64, 4] = [10, 20, 30, 40]
    let io = BlockingIo.new()
    let args = io.args()
    let idx = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(4usize) } else { 4usize }
    io.println(f\"{xs[checked idx]}\".to_string().as_str())
}
",
    )
    .unwrap();

    let status = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["build", ks_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("run ksc build");
    assert!(status.success(), "ksc build oob.ks failed");

    let ok_out = Command::new(&exe).arg("2").output().expect("run oob 2");
    assert!(ok_out.status.success());
    assert_eq!(String::from_utf8_lossy(&ok_out.stdout), "30\n");

    let bad_out = Command::new(&exe).arg("4").output().expect("run oob 4");
    assert!(
        !bad_out.status.success(),
        "expected out-of-bounds index to abort, but exited with {:?}",
        bad_out.status
    );
}

#[test]
fn nbody_proven_bounds_and_full_unroll() {
    let root = repo_root();
    let src = root.join("bench/nbody/ks/nbody.ks");
    let tmp = std::env::temp_dir().join("ks_stage1_nbody_ir_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join(if cfg!(windows) { "nbody.exe" } else { "nbody" });
    let ll = exe.with_extension("ll");

    let status = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args([
            "build",
            src.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
            "--emit-llvm",
        ])
        .status()
        .expect("run ksc build --emit-llvm");
    assert!(status.success(), "ksc build nbody.ks --emit-llvm failed");

    let ir = std::fs::read_to_string(&ll).expect("read nbody.ll");
    // nbody's advance/energy functions (or inlined main loop) must have no array bounds traps
    // (only stdlib alloc/List helpers used by io.args() may contain trap).
    for line in ir.lines() {
        assert!(
            !line.contains("oob") && !line.contains("bounds.fail"),
            "unexpected array bounds check in nbody IR: {line}"
        );
    }
    assert!(
        ir.contains("llvm.sqrt.v2f64") || ir.contains("llvm.sqrt.v4f64"),
        "expected vectorized sqrt in optimized nbody IR"
    );
    assert!(
        ir.contains("add nuw") || ir.contains("add nsw"),
        "expected non-wrapping `nuw`/`nsw` loop induction increment in nbody IR"
    );

    let expected = std::fs::read(root.join("bench/nbody/expected.txt")).unwrap();
    let run_out = Command::new(&exe).arg("1000").output().expect("run nbody 1000");
    assert!(run_out.status.success(), "nbody 1000 exited with {:?}", run_out.status);
    assert_eq!(
        run_out.stdout,
        expected,
        "nbody 1000 output mismatch: got {:?}, expected {:?}",
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&expected)
    );
}
