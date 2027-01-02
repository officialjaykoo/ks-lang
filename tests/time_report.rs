use std::process::Command;

#[test]
fn time_report_prints_all_phases_and_largest_fns_to_stderr() {
    let dir = std::env::temp_dir().join(format!("pado_s4_time_report_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("small.pa");
    let exe_file = dir.join(if cfg!(windows) {
        "small.exe"
    } else {
        "small"
    });

    std::fs::write(
        &pado_file,
        r#"
fn add(a: i64, b: i64) -> i64 {
    a + b
}

fn main() {
    assert(add(2, 3) == 5)
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args([
            "build",
            "--time-report",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --time-report");
    assert!(
        out.status.success(),
        "pado build --time-report failed:\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stdout.trim().is_empty(),
        "expected time report on stderr only, got stdout:\n{stdout}"
    );

    for phase in [
        "module loading + parsing",
        "semantic check",
        "monomorphization",
        "LLVM IR generation",
        "LLVM optimization pipeline",
        "object emission",
        "linking (clang)",
        "total",
    ] {
        assert!(
            stderr.contains(phase),
            "expected phase `{phase}` in --time-report stderr:\n{stderr}"
        );
    }
    assert!(
        stderr.contains("largest LLVM IR functions (pre-opt)") && stderr.contains("insts"),
        "expected largest pre-opt LLVM IR functions list in stderr:\n{stderr}"
    );

    let run = Command::new(&exe_file).output().expect("run built exe");
    assert!(
        run.status.success(),
        "built executable failed:\nstderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Functions that are called once are not all joined into `main`, as LLVM would do whatever their size:
/// in one module, and split into parts as such a program is by default.
#[test]
fn a_large_program_does_not_become_one_function() {
    use std::fmt::Write;
    let dir = std::env::temp_dir().join(format!("pado_call_trees_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut src = String::new();
    for f in 0..30 {
        writeln!(src, "fn step{f}(start: u64) -> u64 {{\n    var x = start").unwrap();
        for i in 0..400 {
            writeln!(src, "    x = x.wrapping_mul({}u64) ^ (x >> {}u64)", 2 * (f * 400 + i) + 3, i % 31 + 1).unwrap();
        }
        src.push_str("    x\n}\n");
    }
    src.push_str("fn main() {\n    var x = BlockingIo.new().args().len().to_u64()\n");
    for f in 0..30 {
        writeln!(src, "    x = step{f}(x)").unwrap();
    }
    src.push_str("    BlockingIo.new().println(f\"{x}\")\n}\n");
    let file = dir.join("large.pa");
    std::fs::write(&file, src).unwrap();
    let exe = dir.join("large.exe");
    let build = |split: Option<&str>| {
        let mut pado = Command::new(env!("CARGO_BIN_EXE_pado"));
        match split {
            Some(v) => pado.env("PADO_SPLIT", v),
            None => pado.env_remove("PADO_SPLIT"),
        };
        pado.env("PADO_CACHE", "0");
        let args = ["build", "--emit-llvm", "--time-report", file.to_str().unwrap(), "-o", exe.to_str().unwrap()];
        let out = pado.args(args).output().unwrap();
        let report = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{report}");
        let run = Command::new(&exe).output().unwrap();
        (report, String::from_utf8_lossy(&run.stdout).trim().to_string())
    };
    let (report, one_module) = build(Some("0"));
    assert!(!report.contains("sums over"), "{report}");
    let ir = std::fs::read_to_string(dir.join("large.ll")).unwrap();
    let apart = ir.lines().filter(|l| l.starts_with("define") && l.contains("step")).count();
    assert!((1..30).contains(&apart), "{apart} of the 30 functions are left");
    let (report, in_parts) = build(None);
    assert!(report.contains("sums over"), "{report}");

    let mut x: u64 = 1;
    for f in 0..30u64 {
        for i in 0..400u64 {
            x = x.wrapping_mul(2 * (f * 400 + i) + 3) ^ (x >> (i % 31 + 1));
        }
    }
    assert_eq!([one_module, in_parts], [x.to_string(), x.to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
}
