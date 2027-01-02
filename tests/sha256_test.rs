use std::process::Command;

#[test]
fn std_sha256_vectors_and_splits() {
    let pado = env!("CARGO_BIN_EXE_pado");
    let out = Command::new(pado)
        .args(["test", "compiler/sha256_test.pa"])
        .output()
        .expect("run pado test compiler/sha256_test.pa");
    assert!(
        out.status.success(),
        "sha256_test.pa failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}

#[test]
fn pado_linux_typechecks_with_std_io_posix() {
    let pado = env!("CARGO_BIN_EXE_pado");
    let out = Command::new(pado)
        .args(["check", "compiler/pado_linux.pa"])
        .output()
        .expect("run pado check compiler/pado_linux.pa");
    assert!(
        out.status.success(),
        "pado_linux.pa check failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
