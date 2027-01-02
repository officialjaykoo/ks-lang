use std::process::Command;

fn extract_attr_group(ir: &str, fn_name: &str) -> String {
    let needle = format!("@{fn_name}(");
    let def_line = ir
        .lines()
        .find(|line| line.starts_with("define ") && line.contains(&needle))
        .unwrap_or_else(|| panic!("expected `@{fn_name}` definition in emitted LLVM IR:\n{ir}"));
    let group_id = def_line
        .split_whitespace()
        .find(|tok| tok.starts_with('#'))
        .unwrap_or_else(|| panic!("expected attribute group `#N` on `@{fn_name}`:\n{def_line}"));
    let prefix = format!("attributes {group_id} = ");
    ir.lines()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("expected `{prefix}...` in emitted LLVM IR"))
        .to_string()
}

#[test]
fn cold_attr_and_cold_path_emit_expected_llvm_ir_and_run() {
    let dir = std::env::temp_dir().join(format!("pado_s4_cold_attr_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("cold_ok.pa");
    let exe_file = dir.join(if cfg!(windows) {
        "cold_ok.exe"
    } else {
        "cold_ok"
    });

    std::fs::write(
        &pado_file,
        r#"
type Counter { val: i64 }

impl Counter {
    @cold
    fn bump_slow(inout self, delta: i64) -> i64 {
        self.val += delta * 2
        self.val
    }
}

@cold
fn slow_helper(x: i64) -> i64 {
    x * 3 + 7
}

fn hot_branch(x: i64) -> i64 {
    if x > 100 {
        cold_path()
        return slow_helper(x)
    }
    x + 1
}

fn hot_match(x: i64) -> i64 {
    match x {
        999 => {
            cold_path()
            slow_helper(x)
        }
        _ => x + 2,
    }
}

fn ct_helper() -> i64 {
    cold_path()
    42
}

comptime let CT_VAL: i64 = ct_helper()

fn main() {
    let n = BlockingIo.new().args().len().wrapping_to_i64()
    // Standalone `cold_path()` with no dominating branch is a no-op.
    cold_path()
    var c = Counter(val: n)
    let a = hot_branch(n)
    assert(a == n + 1)
    let b = hot_branch(n + 200)
    assert(b == (n + 200) * 3 + 7)
    let m = hot_match(n)
    assert(m == n + 2)
    let d = c.bump_slow(5)
    assert(d == n + 10)
    assert(CT_VAL == 42)
}
"#,
    )
    .unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let build_out = Command::new(pado)
        .args([
            "build",
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --emit-llvm");
    assert!(
        build_out.status.success(),
        "cold_attr build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");

    // Both top-level `@cold fn` and `@cold` impl method must carry `cold` and `noinline`.
    for fn_name in ["slow_helper", "Counter__bump_slow"] {
        let attrs = extract_attr_group(&ir, fn_name);
        assert!(
            attrs.contains("cold") && attrs.contains("noinline"),
            "`@{fn_name}` must have `cold` and `noinline` attributes, got:\n{attrs}"
        );
    }

    // `cold_path()` must emit `!prof !{!"branch_weights", ...}` on the dominating branches
    // (surviving `-O3` in `--emit-llvm` output) and emit no `llvm.assume` or fake call.
    assert!(
        ir.contains("!prof !")
            && (ir.contains("!\"branch_weights\", i32 1, i32 2000")
                || ir.contains("!\"branch_weights\", i32 2000, i32 1")),
        "expected `!prof` with `branch_weights` (1, 2000) in emitted LLVM IR:\n{ir}"
    );
    assert!(
        !ir.contains("llvm.assume"),
        "`cold_path()` must not emit `llvm.assume`:\n{ir}"
    );

    // Compiled binary must execute cleanly and pass all assertions.
    let run_out = Command::new(&exe_file).output().expect("run cold_ok exe");
    assert!(
        run_out.status.success(),
        "cold_ok execution failed:\nstderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cold_attr_and_cold_path_reject_misuse() {
    let dir = std::env::temp_dir().join(format!("pado_s4_cold_err_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let bad_cases = [
        ("@cold\ntype S { x: i64 }\nfn main() {}\n", "@cold"),
        ("@cold\nenum E { A, B }\nfn main() {}\n", "@cold"),
        ("@cold\nextern \"C\" fn abs(x: i32) -> i32\nfn main() {}\n", "@cold"),
        ("@cold(1)\nfn f() {}\nfn main() {}\n", "@cold"),
        (
            "type S { x: i64 }\nimpl S {\n    @cold(1)\n    fn f(self) -> i64 { self.x }\n}\nfn main() {}\n",
            "@cold",
        ),
        ("fn main() {\n    @cold { let x = 1 }\n}\n", "@cold"),
        ("fn main() {\n    cold_path(1)\n}\n", "cold_path"),
    ];

    for (idx, (bad_src, expected_substr)) in bad_cases.iter().enumerate() {
        let pado_file = dir.join(format!("bad_{idx}.pa"));
        let exe_file = dir.join(if cfg!(windows) {
            format!("bad_{idx}.exe")
        } else {
            format!("bad_{idx}")
        });
        std::fs::write(&pado_file, bad_src).unwrap();
        let res = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args([
                "build",
                pado_file.to_str().unwrap(),
                "-o",
                exe_file.to_str().unwrap(),
            ])
            .output()
            .expect("run pado on bad case");
        assert!(
            !res.status.success(),
            "bad case {idx} unexpectedly succeeded:\n{bad_src}"
        );
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(
            stderr.contains(expected_substr),
            "bad case {idx} stderr did not mention `{expected_substr}`:\n{stderr}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}
