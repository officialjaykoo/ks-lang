//! Every body of std is right, whether a program uses it or not: `compiler/std_bodies_test.pa`, for each system.

use std::process::Command;

#[test]
fn all_of_std_is_checked() {
    // The compiler counts with `NONE`, so it is right only where numbers wrap, as in the one that is built.
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["test", "--check-overflow=off", "compiler/std_bodies_test.pa"])
        .output()
        .expect("run pado test");
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && text.contains("3 passed"), "{text}");
}
