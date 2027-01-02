use std::path::PathBuf;
use std::process::Command;

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pado_s4_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn assert_rust_habit_fixable(
    name: &str,
    bad_src: &str,
    expected_hint_substr: &str,
    expected_stdout: &str,
) {
    let dir = test_dir(name);
    let pado_file = dir.join(format!("{name}.pa"));
    let exe = dir.join(if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    });
    std::fs::write(&pado_file, bad_src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");

    // 1. Building broken source reports E0039 and the expected hint.
    let build_bad = Command::new(pado)
        .args(["build", pado_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .output()
        .expect("run pado build on bad source");
    assert!(
        !build_bad.status.success(),
        "{name}: expected E0039 compile failure"
    );
    let bad_stderr = String::from_utf8_lossy(&build_bad.stderr);
    assert!(
        bad_stderr.contains("E0039") && bad_stderr.contains(expected_hint_substr),
        "{name}: expected E0039 and hint `{expected_hint_substr}` in stderr:\n{bad_stderr}"
    );

    // 2. `pado fix` fixes the file cleanly.
    let fix_out = Command::new(pado)
        .args(["fix", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado fix");
    assert!(
        fix_out.status.success(),
        "{name}: `pado fix` failed:\nstderr: {}",
        String::from_utf8_lossy(&fix_out.stderr)
    );

    // 3. Rebuilding and running produces the expected output.
    let build_ok = Command::new(pado)
        .args(["build", pado_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .output()
        .expect("run pado build after fix");
    assert!(
        build_ok.status.success(),
        "{name}: build after `pado fix` failed:\nfixed source:\n{}\nstderr: {}",
        std::fs::read_to_string(&pado_file).unwrap_or_default(),
        String::from_utf8_lossy(&build_ok.stderr)
    );
    let run = Command::new(&exe).output().expect("run fixed exe");
    assert!(
        run.status.success(),
        "{name}: fixed exe failed:\nstderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        expected_stdout,
        "{name}: unexpected stdout"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_rust_habit_hint_only(name: &str, bad_src: &str, expected_hint_substr: &str) {
    let dir = test_dir(name);
    let pado_file = dir.join(format!("{name}.pa"));
    let exe = dir.join(if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    });
    std::fs::write(&pado_file, bad_src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let build_bad = Command::new(pado)
        .args([
            "build",
            "--error-format=json",
            pado_file.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --error-format=json");
    assert!(
        !build_bad.status.success(),
        "{name}: expected E0039 compile failure"
    );
    let stderr = String::from_utf8_lossy(&build_bad.stderr);
    assert!(
        stderr.contains("\"code\":\"E0039\"")
            && stderr.contains(expected_hint_substr)
            && stderr.contains("\"fixes\":[]"),
        "{name}: expected E0039, hint `{expected_hint_substr}`, and empty fixes:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rust_habit_braced_struct_literal_and_fix() {
    let src = "\
type Counter {
    val: i64,
}
fn main() {
    let c = Counter { val: 42 }
    BlockingIo.new().println(f\"{c.val}\".to_string().as_str())
}
";
    assert_rust_habit_fixable("habit_braced_struct", src, "Counter(field: value)", "42");
}

#[test]
fn rust_habit_untyped_and_pipe_closures_hint_only() {
    let untyped = "\
fn main() {
    let f = fn(x) => x + 1
    assert(f(1) == 2)
}
";
    assert_rust_habit_hint_only(
        "habit_untyped_closure",
        untyped,
        "does not infer closure parameter types",
    );

    let pipe = "\
fn main() {
    let f = |x| x + 1
    assert(f(1) == 2)
}
";
    assert_rust_habit_hint_only("habit_pipe_closure", pipe, "fn(x: T) -> R");
}

#[test]
fn rust_habit_let_mut_and_fix() {
    let src = "\
fn main() {
    let mut x = 10
    x += 5
    BlockingIo.new().println(f\"{x}\".to_string().as_str())
}
";
    assert_rust_habit_fixable("habit_let_mut", src, "replace `let mut` with `var`", "15");
}

#[test]
fn rust_habit_semicolon_and_fix() {
    let src = "\
fn main() {
    let x = 7;
    BlockingIo.new().println(f\"{x}\".to_string().as_str());
}
";
    assert_rust_habit_fixable("habit_semicolon", src, "remove `;`", "7");
}

#[test]
fn rust_habit_double_colon_and_fix() {
    let src = "\
fn main() {
    var xs = List[i64]::new()
    xs.push(9)
    BlockingIo.new().println(f\"{xs[checked 0usize]}\".to_string().as_str())
}
";
    assert_rust_habit_fixable("habit_double_colon", src, "replace `::` with `.`", "9");
}

#[test]
fn rust_habit_angle_generics_and_fix() {
    let src = "\
fn sum_list(xs: List<i64>) -> i64 {
    xs[checked 0usize]
}
fn main() {
    var xs = List<i64>.new()
    xs.push(21)
    let r = sum_list(xs)
    BlockingIo.new().println(f\"{r}\".to_string().as_str())
}
";
    assert_rust_habit_fixable("habit_angle_generics", src, "replace `<...>` with `[...]`", "21");
}

#[test]
fn rust_habit_amp_mut_call_and_fix() {
    let src = "\
fn inc(inout x: i64) {
    x += 1
}
fn main() {
    var v = 4
    inc(&mut v)
    BlockingIo.new().println(f\"{v}\".to_string().as_str())
}
";
    assert_rust_habit_fixable("habit_amp_mut", src, "replace `&mut x` with `&x`", "5");
}

#[test]
fn rust_habit_struct_keyword_and_fix() {
    let src = "\
struct Boxed {
    n: i64,
}
fn main() {
    let b = Boxed(n: 33)
    BlockingIo.new().println(f\"{b.n}\".to_string().as_str())
}
";
    assert_rust_habit_fixable("habit_struct_kw", src, "replace `struct` with `type`", "33");
}

#[test]
fn rust_habit_macros_hint_and_assert_fix() {
    let println_macro = "\
fn main() {
    println!(\"hi\")
}
";
    assert_rust_habit_hint_only("habit_println_macro", println_macro, "io.println");

    let assert_macro = "\
fn main() {
    assert!(2 + 2 == 4)
    BlockingIo.new().println(\"4\")
}
";
    assert_rust_habit_fixable("habit_assert_macro", assert_macro, "without `!`", "4");
}

#[test]
fn pado_fix_fixes_multiple_different_errors_in_one_run_and_dry_run_preserves_file() {
    let dir = test_dir("fix_multi_and_dry_run");
    let pado_file = dir.join("multi.pa");
    let exe = dir.join(if cfg!(windows) { "multi.exe" } else { "multi" });

    // Combines distinct fixable errors in one file:
    // struct->type, let mut->var, braced struct literal, ::, <T>, trailing ;, missing move (E0009).
    let broken = "\
struct Counter {
    val: i64,
}
fn main() {
    let mut xs = List<Counter>::new();
    let c = Counter { val: 11 };
    xs.push(c);
    BlockingIo.new().println(f\"{xs[checked 0usize].val}\".to_string().as_str());
}
";
    std::fs::write(&pado_file, broken).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");

    // 1. --dry-run prints a unified diff and leaves the file unchanged on disk.
    let dry = Command::new(pado)
        .args(["fix", "--dry-run", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado fix --dry-run");
    assert!(
        dry.status.success(),
        "pado fix --dry-run failed:\nstderr: {}",
        String::from_utf8_lossy(&dry.stderr)
    );
    let diff = String::from_utf8_lossy(&dry.stdout);
    assert!(
        diff.contains("--- a/") && diff.contains("+++ b/") && diff.contains("@@ "),
        "expected unified-style diff on stdout:\n{diff}"
    );
    let after_dry = std::fs::read_to_string(&pado_file).unwrap();
    assert_eq!(after_dry, broken, "--dry-run must not modify the file");

    // 2. Real `pado fix` resolves all errors in one run, and the fixed file compiles and runs.
    let fix = Command::new(pado)
        .args(["fix", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado fix");
    assert!(
        fix.status.success(),
        "pado fix failed:\nstderr: {}",
        String::from_utf8_lossy(&fix.stderr)
    );
    let fix_stderr = String::from_utf8_lossy(&fix.stderr);
    assert!(
        fix_stderr.contains("applied "),
        "expected fix count in stderr:\n{fix_stderr}"
    );

    let build = Command::new(pado)
        .args(["build", pado_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .output()
        .expect("build fixed multi.pa");
    assert!(
        build.status.success(),
        "build after pado fix failed:\nfixed source:\n{}\nstderr: {}",
        std::fs::read_to_string(&pado_file).unwrap(),
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe).output().expect("run fixed multi.exe");
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "11");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rust_habit_nested_angle_generics_and_valid_uppercase_comparison() {
    // 1. Nested `List<List<i64>>` (where `>>` is lexed as `TokenKind::Shr`) fixes cleanly.
    let nested = "\
fn main() {
    var outer: List<List<i64>> = List<List<i64>>.new()
    var inner = List<i64>.new()
    inner.push(77)
    outer.push(move inner)
    BlockingIo.new().println(f\"{outer[0usize][checked 0usize]}\".to_string().as_str())
}
";
    assert_rust_habit_fixable("habit_nested_generics", nested, "replace `<...>` with `[...]`", "77");

    // 2. Valid Pado comparison starting with an uppercase identifier (both followed by `> (`
    // and inside an index expression) must still compile cleanly without triggering E0039.
    let dir = test_dir("valid_upper_cmp");
    let pado_file = dir.join("upper_cmp.pa");
    let exe = dir.join(if cfg!(windows) { "upper_cmp.exe" } else { "upper_cmp" });
    let valid = "\
comptime let A: i64 = 1

fn main() {
    let x = 2
    let y = 5
    let z = 3
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    let picked = xs[if A < x { 1usize } else { 0usize }]
    if (A < x || y > (z + 1)) && picked == 20 {
        BlockingIo.new().println(\"ok\")
    }
}
";
    std::fs::write(&pado_file, valid).unwrap();
    let pado = env!("CARGO_BIN_EXE_pado");
    let build = Command::new(pado)
        .args(["build", pado_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .output()
        .expect("build upper_cmp.pa");
    assert!(
        build.status.success(),
        "valid uppercase comparison failed to compile:\nstderr: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe).output().expect("run upper_cmp.exe");
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "ok");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rust_habit_braced_struct_missing_comma_has_no_fix() {
    let src = "\
type Counter {
    a: i64,
    b: i64,
}
fn main() {
    let c = Counter { a: 1 b: 2 }
    assert(c.a + c.b == 3)
}
";
    assert_rust_habit_hint_only("habit_braced_no_comma", src, "Counter(field: value)");
}

#[test]
fn pado_fix_preserves_comment_between_struct_name_and_brace() {
    let dir = test_dir("fix_struct_comment");
    let pado_file = dir.join("struct_comment.pa");
    let exe = dir.join(if cfg!(windows) {
        "struct_comment.exe"
    } else {
        "struct_comment"
    });

    let src = "\
type Counter {
    val: i64,
}
fn get_val(c: Counter) -> i64 {
    c.val
}
fn main() {
    let v = get_val(Counter // keep this comment
        { val: 42 })
    BlockingIo.new().println(f\"{v}\".to_string().as_str())
}
";
    std::fs::write(&pado_file, src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let fix = Command::new(pado)
        .args(["fix", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado fix");
    assert!(
        fix.status.success(),
        "pado fix failed:\nstderr: {}",
        String::from_utf8_lossy(&fix.stderr)
    );

    let fixed = std::fs::read_to_string(&pado_file).unwrap();
    assert!(
        fixed.contains("// keep this comment"),
        "expected `// keep this comment` to be preserved after pado fix:\n{fixed}"
    );

    let build = Command::new(pado)
        .args(["build", pado_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .output()
        .expect("build fixed struct_comment.pa");
    assert!(
        build.status.success(),
        "build after pado fix failed:\nfixed:\n{fixed}\nstderr: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe).output().expect("run struct_comment.exe");
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pado_fix_round_cap_prints_remaining_error_and_exits_nonzero() {
    let dir = test_dir("fix_round_cap");
    let pado_file = dir.join("two_fixes.pa");

    // Needs 2 rounds: types are checked once the file can be parsed.
    let src = "\
fn eat(move v: List[i64]) -> usize { v.len() }
fn main() {
    let v = List[i64].new();
    assert(eat(v) == 0)
}
";
    std::fs::write(&pado_file, src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let out = Command::new(pado)
        .env("PADO_FIX_MAX_ROUNDS", "1")
        .args(["fix", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado fix with PADO_FIX_MAX_ROUNDS=1");
    assert!(
        !out.status.success(),
        "expected non-zero exit when error remains after round cap"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("applied 1 fix(es)") && stderr.contains("E0009"),
        "expected 1 applied fix and remaining E0009 diagnostic on stderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rust_habit_string_and_str_len_hint_and_pado_fix() {
    let dir = test_dir("habit_string_len");
    let pado_file = dir.join("str_len.pa");
    let exe = dir.join(if cfg!(windows) {
        "str_len.exe"
    } else {
        "str_len"
    });

    let src = "\
fn main() {
    let s = \"hello\".to_string()
    let lit = \"world\"
    let total = s.len() + lit.len()
    BlockingIo.new().println(f\"{total}\".to_string().as_str())
}
";
    std::fs::write(&pado_file, src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let chk = Command::new(pado)
        .args(["check", "--error-format=json", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado check --error-format=json");
    assert!(!chk.status.success(), "expected E0004 for .len() on String");
    let stderr = String::from_utf8_lossy(&chk.stderr);
    assert!(
        stderr.contains("\"code\":\"E0004\"")
            && stderr.contains("Pado strings have no len(); byte_len() is the byte count (same as Rust's String::len), count_chars() counts characters")
            && stderr.contains("\"applicability\":\"machine-applicable\"")
            && stderr.contains("\".byte_len()\""),
        "expected E0004 with byte_len/count_chars hint and machine-applicable fix:\n{stderr}"
    );

    let fix = Command::new(pado)
        .args(["fix", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado fix");
    assert!(
        fix.status.success(),
        "pado fix failed:\nstderr: {}",
        String::from_utf8_lossy(&fix.stderr)
    );

    let fixed = std::fs::read_to_string(&pado_file).unwrap();
    assert!(
        fixed.contains("s.byte_len() + lit.byte_len()"),
        "expected both .len() calls to be rewritten to .byte_len():\n{fixed}"
    );

    let build = Command::new(pado)
        .args(["build", pado_file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .output()
        .expect("build fixed str_len.pa");
    assert!(
        build.status.success(),
        "build after pado fix failed:\nfixed:\n{fixed}\nstderr: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe).output().expect("run str_len.exe");
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "10");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rust_const_and_str_are_fixed() {
    assert_rust_habit_fixable(
        "rust_const",
        "const MAX: i64 = 10\npub const fn sq(x: i64) -> i64 { x * x }\nfn main() {\n    BlockingIo.new().println(f\"{MAX + sq(3)}\")\n}\n",
        "comptime let MAX: i64 = 10",
        "19",
    );
    assert_rust_habit_fixable(
        "rust_ref_str",
        "fn size(s: &str) -> usize { s.byte_len() }\nfn main() {\n    let n = size(\"abc\")\n    BlockingIo.new().println(f\"{n}\")\n}\n",
        "replace `&str` with `Str`",
        "3",
    );
}

#[test]
fn rust_if_let_and_reference_types_get_a_hint() {
    for (name, src, hint) in [
        ("if_let", "fn main() {\n    let o: Option[i64] = Some(3)\n    if let Some(v) = o { assert(v == 3) }\n}\n", "match value { Some(x) =>"),
        ("else_if_let", "fn main() {\n    let o: Option[i64] = Some(3)\n    if false { } else if let Some(v) = o { assert(v == 3) }\n}\n", "match value { Some(x) =>"),
        ("while_let", "fn main() {\n    var o = List[i64].filled(3, 1)\n    while let Some(v) = o.pop() { assert(v == 1) }\n}\n", "loop { match value"),
        ("local_const", "fn main() {\n    const N: i64 = 3\n    assert(N == 3)\n}\n", "write `let`"),
        ("ref_mut", "fn f(x: &mut i64) { x = 1 }\nfn main() { }\n", "inout name: T"),
        ("ref_slice", "fn f(x: &[i64]) -> usize { x.len() }\nfn main() { }\n", "Slice[T]"),
        ("ref_other", "fn f(x: &i64) -> i64 { x }\nfn main() { }\n", "write `T`"),
    ] {
        assert_rust_habit_hint_only(&format!("rust_{name}"), src, hint);
    }
}
