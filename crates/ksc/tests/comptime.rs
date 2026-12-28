use std::process::Command;

#[test]
fn ksc_test_comptime_eval_constants_and_specialization() {
    let tmp = std::env::temp_dir().join("ks_stage2_comptime_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("comptime.ks");
    std::fs::write(
        &ks_file,
        r#"
fn fib(n: i64) -> i64 {
    if n <= 1 {
        return n
    }
    fib(n - 1) + fib(n - 2)
}

fn make_squares() -> Array[i64, 6] {
    var out: Array[i64, 6] = Array.filled(0)
    for i in 0..6 {
        let k = i.wrapping_to_i64()
        out[i] = k * k
    }
    out
}

comptime let N: usize = 6usize
comptime let FIB10: i64 = fib(10)
comptime let SQUARES: Array[i64, N] = make_squares()

comptime {
    assert(N == 6usize)
    assert(FIB10 == 55)
    assert(SQUARES[5usize] == 25)
}

// Comptime generic parameter feeding monomorphization & Array[T, M]
type FixedVec[T, comptime M: usize] {
    data: Array[T, M],
}

impl[T, comptime M: usize] FixedVec[T, M] {
    pub fn len(self) -> usize {
        M
    }
}

fn sum_array[comptime K: usize](a: Array[i64, K]) -> i64 {
    var total = 0
    for i in 0..K {
        total += a[i]
    }
    total
}

// Comptime function parameters specializing one copy per value + dead-branch folding
fn scale_or_offset(comptime use_mul: bool, comptime k: i64, x: i64) -> i64 {
    if k == 0 {
        compile_error("k must be non-zero")
    }
    if use_mul {
        x * k
    } else {
        x + k
    }
}

@test
fn test_comptime_blocks_and_constants() {
    assert(FIB10 == 55)
    assert(SQUARES[0usize] == 0)
    assert(SQUARES[3usize] == 9)
    assert(SQUARES[5usize] == 25)

    let v = comptime {
        var acc = 0
        for i in 1..11 {
            acc += i
        }
        acc
    }
    assert(v == 55)

    // Expression-based array length using comptime constant
    var doubled: Array[i64, N + 2usize] = Array.filled(7)
    assert(doubled[7usize] == 7)
}

@test
fn test_comptime_generics_and_params() {
    let fv = FixedVec[i64, 4](data: [10, 20, 30, 40])
    assert(fv.len() == 4usize)
    assert(fv.data[2usize] == 30)

    // Comptime generic `K` inferred automatically from `Array[i64, 4]` and `Array[i64, 6]`
    let a4: Array[i64, 4] = [1, 2, 3, 4]
    assert(sum_array(a4) == 10)
    assert(sum_array(SQUARES) == 55)

    // Comptime parameter specialization
    assert(scale_or_offset(true, 3 + 2, 10) == 50)
    assert(scale_or_offset(false, 7, 10) == 17)
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["test", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc test");
    assert!(
        out.status.success(),
        "ksc test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}

#[test]
fn ksc_comptime_specializes_llvm_ir_per_value() {
    let tmp = std::env::temp_dir().join("ks_stage2_comptime_ir_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("spec.ks");
    let exe_file = tmp.join("spec.exe");
    std::fs::write(
        &ks_file,
        r#"
fn mode_op(comptime fast: bool, x: i64) -> i64 {
    if fast { x * 2 } else { x + 1 }
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let x1 = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(5) } else { 5 }
    let x2 = if args.len() > 2usize { args[2usize].try_parse_i64().unwrap_or(5) } else { 5 }
    let a = mode_op(true, x1)
    let b = mode_op(false, x2)
    io.println(f"{a + b}".to_string().as_str())
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args([
            "build",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
            "--emit-llvm",
        ])
        .output()
        .expect("run ksc build --emit-llvm");
    assert!(
        out.status.success(),
        "ksc build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ir_path = exe_file.with_extension("ll");
    let ir = std::fs::read_to_string(&ir_path).expect("read .ll");
    // Specialized copies for `true` and `false` have only the runtime `i64` parameter (no `i1` param).
    assert!(
        ir.contains("@mode_op__true") || !ir.contains("mode_op(i1"),
        "expected comptime param `fast` to be specialized away from runtime IR:\n{ir}"
    );
}

#[test]
fn ksc_rejects_invalid_comptime_code_and_limits() {
    let tmp = std::env::temp_dir().join("ks_stage2_comptime_reject_test");
    std::fs::create_dir_all(&tmp).unwrap();

    let cases: &[(&str, &str, &str)] = &[
        (
            "failed_assert.ks",
            r#"
comptime {
    assert(1 + 1 == 3)
}
fn main() {}
"#,
            "E0029",
        ),
        (
            "compile_error_branch.ks",
            r#"
fn checked(comptime n: i64, x: i64) -> i64 {
    if n <= 0 {
        compile_error("n must be positive")
    }
    x * n
}
fn main() {
    let _y = checked(0, 10)
}
"#,
            "E0029",
        ),
        (
            "runtime_var_in_comptime.ks",
            r#"
fn main() {
    let x = 10
    let _y = comptime { x + 1 }
}
"#,
            "E0029",
        ),
        (
            "runtime_var_for_comptime_param.ks",
            r#"
fn scale(comptime k: i64, x: i64) -> i64 { x * k }
fn main() {
    let r = 5
    let _y = scale(r, 10)
}
"#,
            "E0029",
        ),
        (
            "io_forbidden_in_comptime.ks",
            r#"
fn main() {
    let _x = comptime {
        BlockingIo.new().println("42")
        1
    }
}
"#,
            "E0042",
        ),
        (
            "heap_forbidden_in_comptime.ks",
            r#"
fn main() {
    let _x = comptime {
        let _s = String.from_str("heap")
        1
    }
}
"#,
            "E0029",
        ),
        (
            "div_by_zero_in_comptime.ks",
            r#"
comptime let BAD: i64 = 10 / 0
fn main() {}
"#,
            "E0029",
        ),
        (
            "step_limit_exceeded.ks",
            r#"
fn spin() -> i64 {
    var i = 0
    while true {
        i += 1
    }
    i
}
comptime let X: i64 = spin()
fn main() {}
"#,
            "E0030",
        ),
        (
            "recursion_limit_exceeded.ks",
            r#"
fn inf(n: i64) -> i64 {
    inf(n + 1)
}
comptime let X: i64 = inf(0)
fn main() {}
"#,
            "E0030",
        ),
    ];

    for (fname, src, expected_code) in cases {
        let p = tmp.join(fname);
        std::fs::write(&p, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
            .args(["build", p.to_str().unwrap()])
            .output()
            .expect("run ksc build");
        assert!(
            !out.status.success(),
            "expected `{fname}` to fail with {expected_code}, but it succeeded"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(expected_code),
            "expected `{fname}` error to contain `{expected_code}`, got:\n{stderr}"
        );
    }
}

/// The length of a constant, and errors that name the operation without its types and stand where
/// the program asks for the value.
#[test]
fn length_of_a_constant_and_places_of_errors() {
    let tmp = std::env::temp_dir().join(format!("ksc-comptime-places-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let build = |name: &str, src: &str| {
        let p = tmp.join(name);
        std::fs::write(&p, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_ksc")).args(["build", p.to_str().unwrap()]).output().expect("run ksc build");
        (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let (is_ok, text) = build("length.ks", "comptime let NAMES = [\"a\", \"b\"]\ncomptime let COUNT = NAMES.len()\nfn main() {\n    let n = NAMES.len()\n    assert(n == COUNT && !NAMES.is_empty())\n}\n");
    assert!(is_ok, "{text}");

    std::fs::write(tmp.join("other.ks"), "// Some lines, so that the place is another one.\n//\n//\n//\npub fn third(i: usize) -> i64 {\n    let a = [1, 2]\n    a[checked i]\n}\n").unwrap();
    let (is_ok, text) = build("places.ks", "use other.third\ncomptime let X = third(2)\nfn main() {}\n");
    assert!(!is_ok && text.contains("E0029") && text.contains("places.ks:2:18"), "{text}");

    let (is_ok, text) = build("operation.ks", "comptime let SAME = \"a\" == \"b\"\nfn main() {}\n");
    assert!(!is_ok && text.contains("`StrLen` is not allowed"), "{text}");
}
