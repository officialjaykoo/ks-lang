use std::process::Command;

#[test]
fn pado_check_emit_mir_lowers_and_verifies_stage1_control_flow() {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_mir_s1_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(
        &src_path,
        r#"
@fast_math
fn add_scaled(a: f64, b: f64, k: f64) -> f64 {
    (a + b) * k
}

fn clamp_sum(n: i64) -> i64 {
    if n < 0 {
        cold_path()
        return 0
    }
    var acc: i64 = 0
    for i in 0..n {
        if i > 100 && i != 105 {
            break
        }
        acc += i
    }
    acc
}

fn main() {
    let _ = add_scaled(1.0, 2.0, 3.0)
    let _ = clamp_sum(10)
}
"#,
    )
    .unwrap();

    let out = Command::new(pado)
        .args(["check", src_path.to_str().unwrap(), "--emit-mir"])
        .output()
        .expect("run pado check --emit-mir");
    let _ = std::fs::remove_dir_all(&dir);

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "pado check --emit-mir failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("fn add_scaled("), "missing add_scaled:\n{stdout}");
    assert!(stdout.contains("@fast_math"), "missing @fast_math:\n{stdout}");
    assert!(stdout.contains("fn clamp_sum("), "missing clamp_sum:\n{stdout}");
    assert!(stdout.contains("[cold]"), "missing [cold] branch marker:\n{stdout}");
    assert!(stdout.contains("switchInt("), "missing switchInt:\n{stdout}");
    assert!(stdout.contains("return"), "missing return terminator:\n{stdout}");
}

#[test]
fn pado_test_with_mir_executes_scalars_loops_inout_short_circuit_and_fast_math() {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_mir_exec_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(
        &src_path,
        r#"
fn bump(inout x: i64, delta: i64) {
    x += delta
}

fn fib(n: i64) -> i64 {
    if n <= 1 {
        return n
    }
    fib(n - 1) + fib(n - 2)
}

@fast_math
fn relaxed_norm(a: f64, b: f64) -> f64 {
    sqrt(a * a + b * b)
}

fn short_circuit_guard(d: i64) -> bool {
    d != 0 && (100 / d) > 10
}

fn loop_sum(limit: i64) -> i64 {
    var s: i64 = 0
    for i in 0..limit {
        if i % 2 == 0 {
            continue
        }
        if i > 9 {
            break
        }
        s += i
    }
    s
}

@test
fn test_mir_stage1_execution() {
    var x: i64 = 10
    bump(&x, 32)
    assert(x == 42)
    assert(fib(10) == 55)
    assert(relaxed_norm(3.0, 4.0) == 5.0)
    assert(!short_circuit_guard(0))
    assert(short_circuit_guard(5))
    assert(!short_circuit_guard(20))
    assert(loop_sum(100) == 25)
    let big: f64 = 1e30
    assert(big.truncated_to_i64() == 9223372036854775807)
}
"#,
    )
    .unwrap();

    let out = Command::new(pado)
        .args(["test", "--mir", src_path.to_str().unwrap()])
        .output()
        .expect("run pado test --mir");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        out.status.success(),
        "pado test --mir failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
