use std::process::Command;

#[test]
fn simd_builtins_prelude_only_rejected_in_user_code() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s3_simd_priv_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    let exe_path = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    std::fs::write(
        &src_path,
        r#"
fn main() {
    let _ = __simd_has_avx2()
}
"#,
    )
    .unwrap();
    let out = Command::new(ksc)
        .args(["build", src_path.to_str().unwrap(), "-o", exe_path.to_str().unwrap()])
        .output()
        .expect("run ksc build");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success(), "user code must not be allowed to call prelude SIMD intrinsics");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("internal to the standard library prelude"),
        "expected prelude-only error, got:\n{stderr}"
    );
}

#[test]
fn simd_avx2_builtins_runtime_results() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s3_simd_run_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(
        &src_path,
        r#"
fn main() {
    let ok = __simd_selftest_avx2()
    if ok {
        BlockingIo.new().println("avx2_ok")
    } else {
        BlockingIo.new().println("no_avx2")
    }
}
"#,
    )
    .unwrap();
    let out = Command::new(ksc)
        .args(["run", src_path.to_str().unwrap()])
        .output()
        .expect("run ksc run");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "simd_avx2_builtins_runtime_results failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let trimmed = stdout.trim();
    assert!(
        trimmed == "avx2_ok" || trimmed == "no_avx2",
        "unexpected output: {trimmed}"
    );
}

#[test]
fn simd_avx2_compile_time_gate_ir() {
    let src = r#"
fn main() {
    let n = env.args().len()
    var a = List[u64].filled(4usize, n.to_u64())
    var b = List[u32].filled(8usize, n.wrapping_to_u32())
    a[1usize] = n.to_u64() + 7u64
    b[2usize] = n.wrapping_to_u32() + 13u32
    let c = __simd_gate_ir_probe(&a, &b, n.wrapping_to_u32())
    let out = c + a[0usize].to_usize() + b[0usize].to_usize()
    BlockingIo.new().println(f"{out}".to_string().as_str())
}
"#;
    let ast = ks_syntax::parse(src).expect("parse");
    let hir = ks_sema::check_module(&ast).expect("sema check_module");

    // Non-AVX2 target: must emit ZERO AVX2 intrinsics, ZERO compress tables, and ZERO 256-bit vector ops.
    let ir_no_avx2 =
        ks_codegen::emit_ir_with_avx2_override(&hir, "simd_no_avx2", false).expect("ir no_avx2");
    assert!(
        !ir_no_avx2.contains("llvm.x86.avx2"),
        "non-AVX2 IR must not emit llvm.x86.avx2 intrinsics"
    );
    assert!(
        !ir_no_avx2.contains("__ks_avx2_compress_"),
        "non-AVX2 IR must not emit AVX2 compress tables"
    );
    assert!(
        !ir_no_avx2.contains("<4 x i64>") && !ir_no_avx2.contains("<8 x i32>"),
        "non-AVX2 IR must not emit 256-bit vector ops"
    );

    // AVX2 target: must emit 256-bit vector ops and both compress tables.
    let ir_avx2 =
        ks_codegen::emit_ir_with_avx2_override(&hir, "simd_avx2", true).expect("ir avx2");
    assert!(
        ir_avx2.contains("<4 x i64>") || ir_avx2.contains("<8 x i32>"),
        "AVX2 IR should emit 256-bit vector ops"
    );
    assert!(
        ir_avx2.contains("__ks_avx2_compress_64") && ir_avx2.contains("__ks_avx2_compress_32"),
        "AVX2 IR should emit both 64-bit and 32-bit compress permute tables"
    );
}
