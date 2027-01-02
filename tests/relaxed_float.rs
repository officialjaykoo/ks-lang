use std::process::Command;

fn extract_ir_fn(ir: &str, fn_name: &str) -> String {
    let needle = format!("@{fn_name}(");
    let mut in_fn = false;
    let mut out = String::new();
    for line in ir.lines() {
        if !in_fn && line.starts_with("define ") && line.contains(&needle) {
            in_fn = true;
        }
        if in_fn {
            out.push_str(line);
            out.push('\n');
            if line == "}" {
                break;
            }
        }
    }
    assert!(
        !out.is_empty(),
        "expected `@{fn_name}` definition in emitted LLVM IR"
    );
    out
}

#[test]
fn stage3_relaxed_float_sum_and_dot_vectorize_while_strict_stays_scalar() {
    let dir = std::env::temp_dir().join(format!("pado_s3_relaxed_ir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("relaxed.pa");
    let exe_file = dir.join(if cfg!(windows) {
        "relaxed.exe"
    } else {
        "relaxed"
    });

    std::fs::write(
        &pado_file,
        r#"
fn sum_strict(xs: List[f64], depth: i64) -> f64 {
    var acc = 0.0
    for i in 0usize..xs.len() {
        acc += xs[i]
    }
    if depth > 1 {
        return acc + sum_strict(xs, depth - 1) + sum_strict(xs, depth - 2)
    }
    acc
}

fn sum_relaxed(xs: List[f64], depth: i64) -> f64 {
    var acc = 0.0
    @fast_math {
        for i in 0usize..xs.len() {
            acc += xs[i]
        }
    }
    if depth > 1 {
        return acc + sum_relaxed(xs, depth - 1) + sum_relaxed(xs, depth - 2)
    }
    acc
}

fn dot_strict(a: List[f64], b: List[f64], depth: i64) -> f64 {
    let n = a.len()
    var acc = 0.0
    for i in 0usize..n {
        acc += a[i] * b[checked i]
    }
    if depth > 1 {
        return acc + dot_strict(a, b, depth - 1) + dot_strict(a, b, depth - 2)
    }
    acc
}

@fast_math
fn dot_relaxed(a: List[f64], b: List[f64], depth: i64) -> f64 {
    let n = a.len()
    var acc = 0.0
    for i in 0usize..n {
        acc += a[i] * b[checked i]
    }
    if depth > 1 {
        return acc + dot_relaxed(a, b, depth - 1) + dot_relaxed(a, b, depth - 2)
    }
    acc
}

fn check_nan_inf_preserved(zero: f64, one: f64) {
    let inf_val = @fast_math { one / zero }
    let nan_val = @fast_math { zero / zero }
    let inf_plus = @fast_math { inf_val + one }
    let nan_plus = @fast_math { nan_val + one }
    // NaN != NaN must hold (no `nnan`), Inf == Inf must hold (no `ninf`)
    assert(nan_val != nan_val)
    assert(nan_plus != nan_plus)
    assert(inf_val == inf_plus)
    assert(inf_val > 1.0e300)
}

fn main() {
    let n = 1024usize + BlockingIo.new().args().len()
    var a = List[f64].with_capacity(n)
    var b = List[f64].with_capacity(n)
    for i in 0usize..n {
        let x = (i + 1usize).to_f64() * 0.001
        a.push(x)
        b.push(x * 0.5 + 1.0)
    }
    let depth = BlockingIo.new().args().len().wrapping_to_i64()
    let s1 = sum_strict(a, depth)
    let s2 = sum_relaxed(a, depth)
    let d1 = dot_strict(a, b, depth)
    let d2 = dot_relaxed(a, b, depth)
    let sdiff = if s1 > s2 { s1 - s2 } else { s2 - s1 }
    let ddiff = if d1 > d2 { d1 - d2 } else { d2 - d1 }
    assert(sdiff <= 1.0e-11 * s1)
    assert(ddiff <= 1.0e-11 * d1)

    let z = (BlockingIo.new().args().len() - 1usize).to_f64()
    check_nan_inf_preserved(z, 1.0)
}
"#,
    )
    .unwrap();

    // Wide vectors allow more, so the IR for AVX-512 is looked at on every machine. The program that
    // runs is the last one, for this machine.
    for cpu in ["x86-64-v4", "native"] {
        let pado = env!("CARGO_BIN_EXE_pado");
        let build_out = Command::new(pado)
            .args([
                "build",
                "--emit-llvm",
                &format!("--target-cpu={cpu}"),
                pado_file.to_str().unwrap(),
                "-o",
                exe_file.to_str().unwrap(),
            ])
            .output()
            .expect("run pado build --emit-llvm");
        assert!(
            build_out.status.success(),
            "relaxed float build failed:\nstderr: {}",
            String::from_utf8_lossy(&build_out.stderr)
        );

        let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");

        let strict_sum = extract_ir_fn(&ir, "sum_strict");
        let relaxed_sum = extract_ir_fn(&ir, "sum_relaxed");
        let strict_dot = extract_ir_fn(&ir, "dot_strict");
        let relaxed_dot = extract_ir_fn(&ir, "dot_relaxed");

        // Strict loops add one element after the other: no `reassoc`, and no vector accumulator.
        // `vector.reduce.fadd` without `reassoc` adds in order, so it is allowed: LLVM uses it for
        // CPUs with AVX-512.
        for (label, body) in [("sum_strict", &strict_sum), ("dot_strict", &strict_dot)] {
            let vector_accumulator = body.lines().any(|l| {
                l.contains("x double>") && (l.contains(" phi <") || l.contains(" fadd ") || l.contains("fmuladd") || l.contains("llvm.fma"))
            });
            assert!(
                !body.contains("reassoc") && !vector_accumulator,
                "`{label}` must remain strict IEEE FP:\n{body}"
            );
        }

        // Relaxed loops must vectorize with multiple vector accumulators and NO nnan/ninf
        for (label, body) in [("sum_relaxed", &relaxed_sum), ("dot_relaxed", &relaxed_dot)] {
            assert!(
                body.contains("reassoc") && body.contains("contract"),
                "`{label}` must emit `reassoc contract` FMF:\n{body}"
            );
            assert!(
                !body.contains("nnan") && !body.contains("ninf"),
                "`{label}` must NEVER emit `nnan` or `ninf`:\n{body}"
            );
            let vec_acc_ops = body
                .lines()
                .filter(|l| {
                    (l.contains("fadd reassoc") || l.contains("fmuladd") || l.contains("fma"))
                        && l.contains("x double>")
                })
                .count();
            assert!(
                vec_acc_ops >= 2,
                "`{label}` must vectorize with multiple vector accumulators (found {vec_acc_ops}):\n{body}"
            );
            let vec_acc_phis = body
                .lines()
                .filter(|l| l.contains("phi <") && l.contains("x double>"))
                .count();
            assert!(
                vec_acc_phis >= 2,
                "`{label}` must have multiple vector accumulator PHIs (found {vec_acc_phis}):\n{body}"
            );
            assert!(
                body.contains("vector.body"),
                "`{label}` must emit a vectorized loop body:\n{body}"
            );
        }
    }

    let run_out = Command::new(&exe_file).output().expect("run relaxed exe");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "relaxed float runtime check failed:\nstderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
}

#[test]
fn stage3_relaxed_sqrt_emits_reassoc_contract() {
    let dir = std::env::temp_dir().join(format!("pado_s3_relaxed_sqrt_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("relaxed_sqrt.pa");
    let exe_file = dir.join(if cfg!(windows) {
        "relaxed_sqrt.exe"
    } else {
        "relaxed_sqrt"
    });

    std::fs::write(
        &pado_file,
        r#"
@fast_math
fn sqrt_sum_relaxed(xs: List[f64], depth: i64) -> f64 {
    var acc = 0.0
    for i in 0usize..xs.len() {
        acc += sqrt(xs[i])
    }
    if depth > 1 {
        return acc + sqrt_sum_relaxed(xs, depth - 1) + sqrt_sum_relaxed(xs, depth - 2)
    }
    acc
}

fn main() {
    let n = 64usize + BlockingIo.new().args().len()
    var xs = List[f64].with_capacity(n)
    for i in 0usize..n {
        xs.push((i + 1usize).to_f64())
    }
    let s = sqrt_sum_relaxed(xs, BlockingIo.new().args().len().wrapping_to_i64())
    assert(s > 0.0)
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
        "relaxed sqrt build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");
    let fn_ir = extract_ir_fn(&ir, "sqrt_sum_relaxed");
    assert!(
        fn_ir.lines().any(|l| l.contains("reassoc contract") && l.contains("llvm.sqrt")),
        "expected `reassoc contract` on `llvm.sqrt` in `sqrt_sum_relaxed`:\n{fn_ir}"
    );
    assert!(
        !fn_ir.contains("nnan") && !fn_ir.contains("ninf"),
        "`sqrt_sum_relaxed` must not emit `nnan` or `ninf`:\n{fn_ir}"
    );

    let run_out = Command::new(&exe_file).output().expect("run relaxed_sqrt exe");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "relaxed sqrt runtime check failed:\nstderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
}
