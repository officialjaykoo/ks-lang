use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .to_path_buf()
}

#[test]
fn array_filled_and_contextual_for_index() {
    let tmp = std::env::temp_dir().join("pado_stage1_filled_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("filled.pa");
    let exe = tmp.join(if cfg!(windows) { "filled.exe" } else { "filled" });
    std::fs::write(
        &pado_file,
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

    let status = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", pado_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("run pado build");
    assert!(status.success(), "pado build failed");

    let out = Command::new(&exe).output().expect("run filled.exe");
    assert!(out.status.success());
    // 10+11+12+13+14 = 60
    assert_eq!(String::from_utf8_lossy(&out.stdout), "60\n");
}

#[test]
fn compile_and_run_spectral_norm_matches_reference() {
    let root = repo_root();
    let src = root.join("bench/spectral-norm/pado/spectral_norm.pa");
    let expected = std::fs::read(root.join("bench/spectral-norm/expected.txt")).unwrap();
    let tmp = std::env::temp_dir().join("pado_stage1_spectral_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join(if cfg!(windows) { "spectral.exe" } else { "spectral" });

    let status = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("run pado build");
    assert!(status.success(), "pado build spectral_norm.pa failed");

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

/// `n` below 6 takes one permutation at a time. The expected output is that of Rust-best.
#[test]
fn fannkuch_simd_matches_reference_for_small_and_large_n() {
    let root = repo_root();
    let src = root.join("bench/fannkuch-redux/pado/fannkuch_simd.pa");
    let tmp = std::env::temp_dir().join("pado_fannkuch_simd_test");
    std::fs::create_dir_all(&tmp).unwrap();
    for cpu in ["native", "x86-64"] {
        let exe = tmp.join(format!("fannkuch-simd-{cpu}{}", std::env::consts::EXE_SUFFIX));
        let status = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap(), &format!("--target-cpu={cpu}")])
            .status()
            .expect("run pado");
        assert!(status.success(), "pado build fannkuch_simd.pa failed");
        for (n, checksum, flips) in [(1, 0, 0), (2, -1, 1), (3, 2, 2), (4, 4, 4), (5, 11, 7), (6, 49, 10), (7, 228, 16), (8, 1616, 22)] {
            let out = Command::new(&exe).arg(n.to_string()).output().expect("run fannkuch-simd");
            let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
            assert_eq!(text, format!("{checksum}\nPfannkuchen({n}) = {flips}\n"), "{cpu}, n = {n}");
        }
    }
}

/// The same bytes as the plain program: each start of the generator modulo 4, short last lines, and more than a block.
#[test]
fn fasta_revcomp_simd_matches_the_plain_program() {
    let root = repo_root();
    let tmp = std::env::temp_dir().join("pado_fasta_revcomp_simd_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let build = |name: &str, cpu: &str| {
        let src = root.join(format!("bench/fasta-revcomp/pado/{}.pa", name.replace('-', "_")));
        let exe = tmp.join(format!("{name}-{cpu}{}", std::env::consts::EXE_SUFFIX));
        let status = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap(), &format!("--target-cpu={cpu}")])
            .status()
            .expect("run pado");
        assert!(status.success(), "pado build {name} failed");
        exe
    };
    let plain = build("fasta-revcomp", "native");
    for cpu in ["native", "x86-64"] {
        let simd = build("fasta-revcomp-simd", cpu);
        for n in (0..=30).chain([59, 60, 61, 1000, 3889, 50001]) {
            for mode in ["revcomp", "fasta"] {
                let run = |exe: &std::path::Path| Command::new(exe).args([&n.to_string(), mode]).output().expect("run fasta-revcomp");
                let (a, b) = (run(&plain), run(&simd));
                assert!(b.status.success() && a.stdout == b.stdout, "{cpu}, n = {n}, {mode}");
            }
        }
    }
}

/// The same digits as the plain program, for sizes around the 32 elements of a step and above.
#[test]
fn spectral_norm_simd_matches_the_plain_program() {
    let root = repo_root();
    let tmp = std::env::temp_dir().join("pado_spectral_norm_simd_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let build = |name: &str, cpu: &str| {
        let src = root.join(format!("bench/spectral-norm/pado/{}.pa", name.replace('-', "_")));
        let exe = tmp.join(format!("{name}-{cpu}{}", std::env::consts::EXE_SUFFIX));
        let status = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap(), &format!("--target-cpu={cpu}")])
            .status()
            .expect("run pado");
        assert!(status.success(), "pado build {name} failed");
        exe
    };
    let plain = build("spectral-norm", "native");
    for cpu in ["native", "x86-64"] {
        let simd = build("spectral-norm-simd", cpu);
        for n in (1..=9).chain([31, 32, 33, 63, 64, 65, 100, 333]) {
            for threads in ["1", "3"] {
                let run = |exe: &std::path::Path| Command::new(exe).args([&n.to_string(), threads]).output().expect("run spectral-norm");
                let (a, b) = (run(&plain), run(&simd));
                assert!(b.status.success() && a.stdout == b.stdout, "{cpu}, n = {n}, {threads} threads");
                assert!(String::from_utf8_lossy(&b.stderr).contains(&format!("workers={threads}")));
            }
        }
    }
}

/// The same line as the plain program: sizes around a word of 64 nodes and a part of 16384.
#[test]
fn graph_bfs_dir_matches_the_plain_program() {
    let root = repo_root();
    let tmp = std::env::temp_dir().join("pado_graph_bfs_dir_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let build = |name: &str, cpu: &str| {
        let src = root.join(format!("bench/graph-bfs/pado/{}.pa", name.replace('-', "_")));
        let exe = tmp.join(format!("{name}-{cpu}{}", std::env::consts::EXE_SUFFIX));
        let status = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap(), &format!("--target-cpu={cpu}")])
            .status()
            .expect("run pado");
        assert!(status.success(), "pado build {name} failed");
        exe
    };
    let plain = build("graph-bfs", "native");
    for cpu in ["native", "x86-64"] {
        let dir = build("graph-bfs-dir", cpu);
        for n in (1..=5).chain([63, 64, 65, 300, 16383, 16384, 16385, 50000]) {
            let run = |exe: &std::path::Path| Command::new(exe).args([&n.to_string(), "7"]).output().expect("run graph-bfs");
            let (a, b) = (run(&plain), run(&dir));
            assert!(a.status.success() && b.status.success() && a.stdout == b.stdout, "{cpu}, n = {n}");
        }
    }
}

#[test]
fn compile_and_run_fannkuch_redux_matches_reference() {
    let root = repo_root();
    let src = root.join("bench/fannkuch-redux/pado/fannkuch_redux.pa");
    let expected = std::fs::read(root.join("bench/fannkuch-redux/expected.txt")).unwrap();
    let tmp = std::env::temp_dir().join("pado_stage1_fannkuch_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join(if cfg!(windows) { "fannkuch.exe" } else { "fannkuch" });

    let status = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("run pado build");
    assert!(status.success(), "pado build fannkuch_redux.pa failed");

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
    let tmp = std::env::temp_dir().join("pado_stage1_oob_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("oob.pa");
    let exe = tmp.join(if cfg!(windows) { "oob.exe" } else { "oob" });
    std::fs::write(
        &pado_file,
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

    let status = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", pado_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("run pado build");
    assert!(status.success(), "pado build oob.pa failed");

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

/// A loop-carried value fits one 256-bit register (the options for LLVM in `compiler/code/llvm.pa`).
fn assert_no_wide_f64_phi(ir: &str) {
    for line in ir.lines() {
        assert!(
            !line.contains("phi <8 x double>") && !line.contains("phi <16 x double>"),
            "loop-carried value wider than a register: {line}"
        );
    }
}

/// Four independent biquad filters: 8 loop-carried `f64`, which LLVM's own limit joins into
/// wide phis (2.3x slower).
#[test]
fn loop_carried_floats_stay_in_one_register() {
    let tmp = std::env::temp_dir().join("pado_loop_carried_floats_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let src = tmp.join("biquad.pa");
    let exe = tmp.join(if cfg!(windows) { "biquad.exe" } else { "biquad" });
    std::fs::write(
        &src,
        r#"
// Four second-order filters in a row
type S { z1: f64, z2: f64 }
fn tick(inout st: Array[S, 4], x: f64) -> f64 {
    var y = x
    for i in 0..4 {
        let o = 0.2 * y + st[i].z1
        st[i].z1 = 0.4 * y + 0.5 * o + st[i].z2
        st[i].z2 = 0.2 * y - 0.3 * o
        y = o
    }
    y
}
fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = args[checked 1].try_parse_i64().unwrap()
    var st: Array[S, 4] = Array.filled(S(z1: 0.0, z2: 0.0))
    var sum = 0.0
    var x = 0.5
    for _ in 0..n {
        x = 3.7 * x * (1.0 - x)
        sum += tick(&st, x)
    }
    io.println(f"{sum:.6}".to_string().as_str())
}
"#,
    )
    .unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap(), "--emit-llvm"])
        .status()
        .expect("run pado build --emit-llvm");
    assert!(status.success(), "pado build biquad.pa --emit-llvm failed");
    let ir = std::fs::read_to_string(exe.with_extension("ll")).expect("read biquad.ll");
    assert_no_wide_f64_phi(&ir);
}

#[test]
fn nbody_proven_bounds_and_full_unroll() {
    let root = repo_root();
    let src = root.join("bench/nbody/pado/nbody.pa");
    let tmp = std::env::temp_dir().join("pado_stage1_nbody_ir_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join(if cfg!(windows) { "nbody.exe" } else { "nbody" });
    let ll = exe.with_extension("ll");

    let status = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args([
            "build",
            src.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
            "--emit-llvm",
        ])
        .status()
        .expect("run pado build --emit-llvm");
    assert!(status.success(), "pado build nbody.pa --emit-llvm failed");

    let ir = std::fs::read_to_string(&ll).expect("read nbody.ll");
    // nbody's advance/energy functions (or inlined main loop) must have no array bounds traps
    // (only stdlib alloc/List helpers used by io.args() may contain trap).
    for line in ir.lines() {
        assert!(
            // `simd.oob` is a `Simd` load in std's text functions; nbody.pa uses no `Simd`.
            line.contains("simd.oob") || !line.contains("oob") && !line.contains("bounds.fail"),
            "unexpected array bounds check in nbody IR: {line}"
        );
        // Every pair is flat code: no body is found by a loop index (56 = size of `Body`).
        assert!(
            !(line.contains(" = mul ") && line.ends_with(", 56")),
            "nbody's step is not fully unrolled: {line}"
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
    assert_no_wide_f64_phi(&ir);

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

/// Prefetching changes no result: the same line as the plain program.
#[test]
fn aliasing_kernel_prefetch_matches_the_plain_program() {
    let root = repo_root();
    let tmp = std::env::temp_dir().join("pado_aliasing_prefetch_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let run = |name: &str| {
        let src = root.join(format!("bench/aliasing-kernel/pado/{}.pa", name.replace('-', "_")));
        let exe = tmp.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let status = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap()])
            .status()
            .expect("run pado");
        assert!(status.success(), "pado build {name} failed");
        let out = Command::new(&exe).arg("3").output().expect("run aliasing-kernel");
        assert!(out.status.success() && !out.stdout.is_empty());
        out.stdout
    };
    assert_eq!(run("aliasing-kernel"), run("aliasing-kernel-prefetch"));
}

/// `par-sort-data` asserts the order itself. With random data it prints the line of `par-sort`, and the
/// sorted keys and the sorted keys after swaps have the same line.
#[test]
fn par_sort_data_sorts_each_kind() {
    let root = repo_root();
    let tmp = std::env::temp_dir().join("pado_par_sort_data_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let build = |name: &str| {
        let src = root.join(format!("bench/par-sort/pado/{}.pa", name.replace('-', "_")));
        let exe = tmp.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let status = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap()])
            .status()
            .expect("run pado");
        assert!(status.success(), "pado build {name} failed");
        exe
    };
    let run = |exe: &std::path::Path, args: &[&str]| {
        let out = Command::new(exe).args(args).output().expect("run par-sort");
        assert!(out.status.success(), "{args:?}");
        out.stdout
    };
    let (plain, data) = (build("par-sort"), build("par-sort-data"));
    for n in ["1", "300", "50000"] {
        assert_eq!(run(&plain, &[n]), run(&data, &[n, "random"]));
        assert_eq!(run(&data, &[n, "sorted"]), run(&data, &[n, "nearly-sorted"]));
        run(&data, &[n, "duplicates"]);
    }
}
