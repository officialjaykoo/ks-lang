//! Regression tests for Chunk 8 code review:
//! `Simd`, `multiversion`, `@soa`, and `@fast_math`.

use std::path::PathBuf;
use std::process::Command;

fn run_ok(tag: &str, src: &str, extra_args: &[&str]) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ks_rev_sms_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join(format!("{tag}.ks"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&ks_file, src).unwrap();

    let mut args = vec![
        "build",
        ks_file.to_str().unwrap(),
        "-o",
        exe_file.to_str().unwrap(),
    ];
    args.extend_from_slice(extra_args);

    let build = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(&args)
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
fn simd_load_from_temporary_list_does_not_leak() {
    let src = r#"
fn make_vals() -> List[f64] {
    List[f64].filled(8usize, 3.5)
}

fn run_loads() {
    for _ in 0..10 {
        let v = Simd[f64, 4].load(make_vals(), 2usize)
        assert(v.sum() == 14.0)
    }
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    run_loads()
    assert(alloc_count() - a0 == 10usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#;
    run_ok("simd_temp_list_drop", src, &["--count-allocs"]);
}

#[test]
fn simd_table_lookup_16_works_under_baseline_x86_64_and_multiversion() {
    let src = r#"
@multiversion(avx2)
fn lookup_mv(tbl_in: Array[u8, 16], idx_in: Array[u8, 16]) -> u8 {
    let tbl = Simd[u8, 16].load(tbl_in, 0usize)
    let idx = Simd[u8, 16].load(idx_in, 0usize)
    let out = tbl.table_lookup_16(idx)
    out.get(0) + out.get(1) + out.get(2)
}

fn lookup_base(tbl_in: Array[u8, 16], idx_in: Array[u8, 16]) -> u8 {
    let tbl = Simd[u8, 16].load(tbl_in, 0usize)
    let idx = Simd[u8, 16].load(idx_in, 0usize)
    let out = tbl.table_lookup_16(idx)
    out.get(0) + out.get(1) + out.get(2)
}

fn main() {
    var tbl: Array[u8, 16] = Array.filled(0u8)
    for i in 0usize..16usize {
        tbl[i] = (i * 2usize).wrapping_to_u8()
    }
    var idx: Array[u8, 16] = Array.filled(0u8)
    idx[0usize] = 3u8
    idx[1usize] = 5u8
    idx[2usize] = 20u8 // out of range -> 0

    assert(lookup_base(tbl, idx) == 16u8)
    assert(lookup_mv(tbl, idx) == 16u8)
}
"#;
    // Must build cleanly on baseline `--target-cpu=x86-64` without illegal SSSE3 intrinsic.
    run_ok("simd_tbl16_x86_64", src, &["--target-cpu=x86-64"]);
}

#[test]
fn simd_store_inside_inout_closure_capture_works() {
    let src = r#"
fn main() {
    var dst = List[f64].filled(4usize, 0.0)
    let f = fn[&dst]() {
        let v = Simd[f64, 4].splat(7.0)
        v.store(&dst, 0usize)
    }
    f()
    assert(dst[0usize] == 7.0)
    assert(dst[3usize] == 7.0)
}
"#;
    run_ok("simd_store_closure_inout", src, &[]);
}
