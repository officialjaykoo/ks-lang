use std::process::Command;

fn run_pado(args: &[&str]) -> std::process::Output {
    let pado = env!("CARGO_BIN_EXE_pado");
    Command::new(pado).args(args).output().expect("run pado")
}

fn with_temp_pado(name: &str, src: &str, f: impl FnOnce(&std::path::Path, &std::path::Path)) {
    let dir = std::env::temp_dir().join(format!("pado_s4_mv_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    let exe_path = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    std::fs::write(&src_path, src).unwrap();
    f(&src_path, &exe_path);
    let _ = std::fs::remove_dir_all(&dir);
}

fn expect_check_err(name: &str, src: &str, expected_substr: &str) {
    with_temp_pado(name, src, |src_path, _| {
        let out = run_pado(&["check", src_path.to_str().unwrap()]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{name}: expected compile error containing `{expected_substr}`, but check succeeded"
        );
        assert!(
            stderr.contains(expected_substr),
            "{name}: expected `{expected_substr}` in stderr, got:\n{stderr}"
        );
    });
}

fn extract_attr_group(ir: &str, fn_name: &str) -> String {
    let needle = format!("@\"{fn_name}\"");
    let needle_plain = format!("@{fn_name}(");
    let def_line = ir
        .lines()
        .find(|line| line.starts_with("define ") && (line.contains(&needle) || line.contains(&needle_plain)))
        .unwrap_or_else(|| panic!("expected `{fn_name}` definition in emitted LLVM IR:\n{ir}"));
    let group_id = def_line
        .split_whitespace()
        .find(|tok| tok.starts_with('#'))
        .unwrap_or_else(|| panic!("expected attribute group `#N` on `{fn_name}`:\n{def_line}"));
    let prefix = format!("attributes {group_id} = ");
    ir.lines()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("expected `{prefix}...` in emitted LLVM IR"))
        .to_string()
}

#[test]
fn multiversion_dispatch_runs_avx2_and_matches_reference() {
    let src = r#"
fn dot_plain(a: Slice[f64], b: Slice[f64]) -> f64 {
    let n = if a.len() < b.len() { a.len() } else { b.len() }
    var acc: f64 = 0.0
    for i in 0usize..n {
        acc = acc + a[i] * b[i]
    }
    acc
}

@fast_math
@multiversion(avx2, avx512)
@reference(dot_plain, tol = 1e-10)
fn dot_mv(a: Slice[f64], b: Slice[f64]) -> f64 {
    let n = if a.len() < b.len() { a.len() } else { b.len() }
    var vacc = Simd[f64, 4].splat(0.0)
    var i: usize = 0usize
    while i + 4usize <= n {
        let va = Simd[f64, 4].load(a, i)
        let vb = Simd[f64, 4].load(b, i)
        vacc = va.mul_add(vb, vacc)
        i += 4usize
    }
    var acc = vacc.sum()
    while i < n {
        acc = acc + a[i] * b[i]
        i += 1usize
    }
    acc
}

fn main() {
    let k = BlockingIo.new().args().len()
    var xs = List[f64].new()
    var ys = List[f64].new()
    for i in 0..35 {
        let f = (i + k.wrapping_to_i64()).to_f64()
        xs.push(f * 0.5)
        ys.push(f * 0.25 + 1.0)
    }
    let r1 = dot_mv(xs.as_slice(), ys.as_slice())
    let r2 = dot_mv(xs.as_slice(), ys.as_slice())
    let ref_r = dot_plain(xs.as_slice(), ys.as_slice())
    let diff = if r1 > ref_r { r1 - ref_r } else { ref_r - r1 }
    assert(diff < 1e-9)
    assert(r1 == r2)
}
"#;

    // 1. Run @reference equivalence test under --target-cpu=x86-64.
    with_temp_pado("ref_x86_64", src, |src_path, _| {
        let out = run_pado(&[
            "test",
            "--target-cpu=x86-64",
            src_path.to_str().unwrap(),
        ]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "pado test --target-cpu=x86-64 failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(
            stdout.contains("test @reference dot_mv vs dot_plain"),
            "expected @reference pass line:\n{stdout}"
        );
    });

    // 2. Build with --target-cpu=x86-64 --emit-llvm and run with PADO_MV_DEBUG=1.
    with_temp_pado("ir_and_run", src, |src_path, exe_path| {
        let build = run_pado(&[
            "build",
            "--target-cpu=x86-64",
            "--emit-llvm",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ]);
        assert!(
            build.status.success(),
            "build --target-cpu=x86-64 failed:\n{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let ir = std::fs::read_to_string(exe_path.with_extension("ll")).expect("read .ll");

        // Verify clones, resolver, CPUID+XGETBV helper, and per-clone target-features.
        assert!(
            ir.contains("__pado_cpu_level") && ir.contains("cpuid") && ir.contains("xgetbv"),
            "expected __pado_cpu_level with cpuid + xgetbv in IR:\n{ir}"
        );
        assert!(
            ir.contains("dot_mv.__mv_resolve"),
            "expected a resolver in IR:\n{ir}"
        );
        let base_attrs = extract_attr_group(&ir, "dot_mv.__mv_base");
        let avx2_attrs = extract_attr_group(&ir, "dot_mv.__mv_avx2");
        let avx512_attrs = extract_attr_group(&ir, "dot_mv.__mv_avx512");
        assert!(
            !base_attrs.contains("+avx2") && !base_attrs.contains("+avx512f"),
            "baseline clone must not have +avx2/+avx512f:\n{base_attrs}"
        );
        assert!(
            avx2_attrs.contains("+avx2") && avx2_attrs.contains("+fma"),
            "avx2 clone must have +avx2,+fma:\n{avx2_attrs}"
        );
        assert!(
            avx512_attrs.contains("+avx512f") && avx512_attrs.contains("+avx512vl"),
            "avx512 clone must have +avx512f,+avx512vl:\n{avx512_attrs}"
        );

        // Run with PADO_MV_DEBUG=1 and verify AVX2 (or AVX-512) was chosen and resolved only once.
        let run = Command::new(exe_path)
            .env("PADO_MV_DEBUG", "1")
            .output()
            .expect("run multiversion exe");
        let stdout = String::from_utf8_lossy(&run.stdout);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.success(),
            "multiversion exe failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        let mv_lines: Vec<&str> = stdout.lines().filter(|l| l.starts_with("[pado-mv]")).collect();
        assert_eq!(
            mv_lines.len(),
            1,
            "resolver should run once on first call, got:\n{stdout}"
        );
        assert!(
            mv_lines[0] == "[pado-mv] dot_mv -> avx2" || mv_lines[0] == "[pado-mv] dot_mv -> avx512",
            "expected avx2 or avx512 clone on AVX2+ host, got: {}",
            mv_lines[0]
        );
    });

    // 3. Default --target-cpu=native omits runtime dispatch clones.
    with_temp_pado("native_no_dispatch", src, |src_path, exe_path| {
        let build = run_pado(&[
            "build",
            "--emit-llvm",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ]);
        assert!(
            build.status.success(),
            "native build failed:\n{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let ir = std::fs::read_to_string(exe_path.with_extension("ll")).expect("read .ll");
        assert!(
            !ir.contains(".__mv_") && !ir.contains("__pado_cpu_level"),
            "native build must not emit runtime multiversion dispatch"
        );
    });

    // 4. Full debug info (-g) with --target-cpu=x86-64 builds and runs cleanly.
    with_temp_pado("debug_g", src, |src_path, exe_path| {
        let build = run_pado(&[
            "build",
            "-g",
            "--target-cpu=x86-64",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ]);
        assert!(
            build.status.success(),
            "-g --target-cpu=x86-64 build failed:\n{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(exe_path).output().expect("run -g mv exe");
        assert!(run.status.success(), "-g mv exe failed at runtime");
    });
}

#[test]
fn multiversion_compile_errors() {
    // Unknown feature name.
    expect_check_err(
        "unknown_feat",
        r#"
@multiversion(sse99)
fn f(x: i64) -> i64 { x }
fn main() {}
"#,
        "unknown `@multiversion` target",
    );

    // Empty feature list.
    expect_check_err(
        "empty_feats",
        r#"
@multiversion()
fn f(x: i64) -> i64 { x }
fn main() {}
"#,
        "requires at least one target",
    );

    // Duplicate feature name.
    expect_check_err(
        "dup_feat",
        r#"
@multiversion(avx2, avx2)
fn f(x: i64) -> i64 { x }
fn main() {}
"#,
        "duplicate `@multiversion` target",
    );

    // Generic function.
    expect_check_err(
        "generic_fn",
        r#"
@multiversion(avx2)
fn f[T](x: T) -> T { x }
fn main() {}
"#,
        "not supported on generic",
    );

    // Comptime-parameterized function.
    expect_check_err(
        "comptime_param_fn",
        r#"
@multiversion(avx2)
fn f(comptime k: i64, x: i64) -> i64 { x + k }
fn main() {}
"#,
        "not supported on generic or `comptime`-parameterized",
    );

    // @export function.
    expect_check_err(
        "export_fn",
        r#"
@export("mv_exp")
@multiversion(avx2)
pub fn f(x: i64) -> i64 { x }
fn main() {}
"#,
        "cannot be combined with `@export`",
    );

    // Non-function item.
    expect_check_err(
        "on_type",
        r#"
@multiversion(avx2)
type Foo { x: i64 }
fn main() {}
"#,
        "only supported on top-level `fn`",
    );
}

fn find_defined_fn_with_substr(ir: &str, must_contain_a: &str, must_contain_b: &str) -> Option<String> {
    for line in ir.lines() {
        if !line.starts_with("define ") {
            continue;
        }
        if line.contains(must_contain_a) && line.contains(must_contain_b) {
            if let Some(at_pos) = line.find('@') {
                let rest = &line[at_pos + 1..];
                let name = if let Some(quoted) = rest.strip_prefix('"') {
                    quoted.split('"').next().unwrap_or("")
                } else {
                    rest.split('(').next().unwrap_or("")
                };
                return Some(name.to_string());
            }
        }
    }
    None
}

#[test]
fn multiversion_cloning_side_effects_and_outlined_target_features() {
    let src = r#"
fn id_generic[T: Copy](x: T) -> T {
    x
}

@multiversion(avx2, avx512)
fn heavy_mv(a: List[f64], inout vout: List[f64]) -> f64 {
    let tag = "mv_heavy"
    let tag_len = id_generic(tag.byte_len().wrapping_to_i64())

    let direct_scale = fn(v: f64) -> f64 => v * 2.0 + 1.0
    let boxed_add: Box[fn(f64) -> f64] = Box.new(fn(v: f64) -> f64 => v + 0.5)

    let n = a.len()
    vector for i in 0usize..n {
        vout[checked i] = a[i] * 2.0 + 1.0
    }

    var par_out: Array[f64, 64] = Array.filled(0.0)
    par for(grain: 16) i in 0..64 {
        par_out[i] = a[checked i] * 3.0
    }

    var total: f64 = id_generic(tag_len.to_f64())
    for i in 0usize..n {
        total = total + vout[checked i] + par_out[checked i]
    }
    total + direct_scale(a[checked 0usize]) + boxed_add(a[checked 1usize])
}

fn main() {
    let k = BlockingIo.new().args().len()
    var xs = List[f64].new()
    var vout = List[f64].new()
    for i in 0..64 {
        xs.push((i + k.wrapping_to_i64()).to_f64())
        vout.push(0.0)
    }
    let r1 = heavy_mv(xs, &vout)
    let r2 = heavy_mv(xs, &vout)
    assert(r1 == r2)

    var expected: f64 = 8.0
    for i in 0..64 {
        let x = (i + k.wrapping_to_i64()).to_f64()
        expected = expected + (x * 2.0 + 1.0) + (x * 3.0)
    }
    expected = expected + (xs[checked 0usize] * 2.0 + 1.0) + (xs[checked 1usize] + 0.5)
    let diff = if r1 > expected { r1 - expected } else { expected - r1 }
    assert(diff < 1e-9)
}
"#;

    with_temp_pado("cloning_outlined_ir", src, |src_path, exe_path| {
        let build = run_pado(&[
            "build",
            "-g",
            "--target-cpu=x86-64",
            "--emit-llvm",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ]);
        assert!(
            build.status.success(),
            "build failed:\n{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let ir = std::fs::read_to_string(exe_path.with_extension("ll")).expect("read .ll");

        // Verify outlined par-for chunk trampoline/kernel for avx2 carries +avx2 (and base does not).
        let par_avx2 = find_defined_fn_with_substr(&ir, "__pado_par_chunk_", ".__mv_avx2")
            .or_else(|| find_defined_fn_with_substr(&ir, "__par_kernel_", ".__mv_avx2"))
            .or_else(|| find_defined_fn_with_substr(&ir, "@part", ".__mv_avx2"))
            .unwrap_or_else(|| panic!("expected outlined par-for avx2 clone in IR:\n{ir}"));
        let par_avx2_attrs = extract_attr_group(&ir, &par_avx2);
        assert!(
            par_avx2_attrs.contains("+avx2"),
            "outlined par-for avx2 helper `{par_avx2}` must carry +avx2:\n{par_avx2_attrs}"
        );
        let par_base = find_defined_fn_with_substr(&ir, "__pado_par_chunk_", ".__mv_base")
            .or_else(|| find_defined_fn_with_substr(&ir, "__par_kernel_", ".__mv_base"))
            .or_else(|| find_defined_fn_with_substr(&ir, "@part", ".__mv_base"))
            .unwrap_or_else(|| panic!("expected outlined par-for base clone in IR:\n{ir}"));
        let par_base_attrs = extract_attr_group(&ir, &par_base);
        assert!(
            !par_base_attrs.contains("+avx2"),
            "outlined par-for base helper `{par_base}` must not carry +avx2:\n{par_base_attrs}"
        );

        // Verify outlined closure helpers for avx2/base were cloned with the right target
        // attributes (or inlined directly into the corresponding heavy_mv.__mv_* clone by O3).
        if let Some(cls_avx2) = find_defined_fn_with_substr(&ir, "__closure_", ".__mv_avx2") {
            let cls_avx2_attrs = extract_attr_group(&ir, &cls_avx2);
            assert!(
                cls_avx2_attrs.contains("+avx2"),
                "outlined closure avx2 helper `{cls_avx2}` must carry +avx2:\n{cls_avx2_attrs}"
            );
        } else {
            assert!(
                ir.contains("linkageName: \"__closure_") && ir.contains(".__mv_avx2\"") || ir.contains("@heavy_mv.__mv_avx2("),
                "expected closure avx2 clone (defined or inlined into heavy_mv.__mv_avx2) in IR:\n{ir}"
            );
        }
        if let Some(cls_base) = find_defined_fn_with_substr(&ir, "__closure_", ".__mv_base") {
            let cls_base_attrs = extract_attr_group(&ir, &cls_base);
            assert!(
                !cls_base_attrs.contains("+avx2"),
                "outlined closure base helper `{cls_base}` must not carry +avx2:\n{cls_base_attrs}"
            );
        } else {
            assert!(
                ir.contains("linkageName: \"__closure_") && ir.contains(".__mv_base\"") || ir.contains("@heavy_mv.__mv_base("),
                "expected closure base clone (defined or inlined into heavy_mv.__mv_base) in IR:\n{ir}"
            );
        }

        let run = Command::new(exe_path).output().expect("run heavy_mv exe");
        assert!(
            run.status.success(),
            "heavy_mv failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    });
}

#[test]
fn multiversion_dispatcher_abi_shapes() {
    let src = r#"
@derive(Copy)
type Big4 {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
}

@multiversion(avx2, avx512)
fn mv_sret_and_agg(x: Big4, scale: f64) -> Big4 {
    Big4(a: x.a * scale, b: x.b * scale + 1.0, c: x.c * scale + 2.0, d: x.d * scale + 3.0)
}

@multiversion(avx2, avx512)
fn mv_inout(inout dst: Big4, inout acc: f64, delta: f64) {
    dst.a = dst.a + delta
    dst.d = dst.d + delta * 2.0
    acc = acc + dst.a + dst.d
}

@multiversion(avx2, avx512)
fn mv_simd_f64x4(a: Simd[f64, 4], b: Simd[f64, 4]) -> Simd[f64, 4] {
    a * b + Simd[f64, 4].splat(1.0)
}

@multiversion(avx2, avx512)
fn mv_mask_f64x4(a: Simd[f64, 4], b: Simd[f64, 4]) -> Mask[f64, 4] {
    a > b
}

@multiversion(avx2, avx512)
fn mv_mask_select(m: Mask[f64, 4], t: Simd[f64, 4], f: Simd[f64, 4]) -> Simd[f64, 4] {
    m.select(t, f)
}

@multiversion(avx2, avx512)
fn mv_u8x32_mask(a: Simd[u8, 32], b: Simd[u8, 32]) -> Mask[u8, 32] {
    a > b
}

fn main() {
    let k = BlockingIo.new().args().len().to_f64()
    let b0 = Big4(a: k + 1.0, b: k + 2.0, c: k + 3.0, d: k + 4.0)
    let b1 = mv_sret_and_agg(b0, 2.0)
    assert(b1.a == (k + 1.0) * 2.0)
    assert(b1.b == (k + 2.0) * 2.0 + 1.0)
    assert(b1.c == (k + 3.0) * 2.0 + 2.0)
    assert(b1.d == (k + 4.0) * 2.0 + 3.0)

    var b2 = b1
    var acc: f64 = 10.0
    mv_inout(&b2, &acc, 5.0)
    assert(b2.a == b1.a + 5.0)
    assert(b2.d == b1.d + 10.0)
    assert(acc == 10.0 + b2.a + b2.d)

    var arr_a: Array[f64, 4] = [k + 1.0, -2.0, k + 3.0, -4.0]
    var arr_b: Array[f64, 4] = [2.0, 3.0, 4.0, 5.0]
    let va = Simd[f64, 4].load(arr_a, 0usize)
    let vb = Simd[f64, 4].load(arr_b, 0usize)
    let vc = mv_simd_f64x4(va, vb)
    assert(vc.get(0) == (k + 1.0) * 2.0 + 1.0)
    assert(vc.get(1) == -5.0)
    assert(vc.get(2) == (k + 3.0) * 4.0 + 1.0)
    assert(vc.get(3) == -19.0)

    let m = mv_mask_f64x4(va, Simd[f64, 4].splat(0.0))
    assert(m.to_bitmask() == 5u64)
    let sel = mv_mask_select(m, Simd[f64, 4].splat(10.0), Simd[f64, 4].splat(-10.0))
    assert(sel.get(0) == 10.0)
    assert(sel.get(1) == -10.0)
    assert(sel.get(2) == 10.0)
    assert(sel.get(3) == -10.0)

    var u_a: Array[u8, 32] = Array.filled(0u8)
    var u_b: Array[u8, 32] = Array.filled(10u8)
    u_a[0usize] = 20u8
    u_a[31usize] = 25u8
    let vu_a = Simd[u8, 32].load(u_a, 0usize)
    let vu_b = Simd[u8, 32].load(u_b, 0usize)
    let um = mv_u8x32_mask(vu_a, vu_b)
    assert(um.to_bitmask() == (1u64 | (1u64 << 31u64)))
}
"#;

    with_temp_pado("abi_shapes", src, |src_path, exe_path| {
        let build = run_pado(&[
            "build",
            "--target-cpu=x86-64",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ]);
        assert!(
            build.status.success(),
            "abi_shapes build failed:\n{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(exe_path)
            .env("PADO_MV_DEBUG", "1")
            .output()
            .expect("run abi_shapes exe");
        assert!(
            run.status.success(),
            "abi_shapes runtime failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    });
}

#[test]
fn multiversion_recursion_and_cross_calls() {
    let src = r#"
@multiversion(avx2, avx512)
fn mv_fib(n: i64) -> i64 {
    if n <= 1 {
        return n
    }
    mv_fib(n - 1) + mv_fib(n - 2)
}

@multiversion(avx2, avx512)
fn mv_inner(x: i64) -> i64 {
    x * 3 + 1
}

@multiversion(avx2, avx512)
fn mv_outer(n: i64) -> i64 {
    mv_inner(mv_fib(n))
}

fn main() {
    let n = 9 + BlockingIo.new().args().len().wrapping_to_i64()
    let f = mv_fib(n)
    let o = mv_outer(n)
    assert(f == 55)
    assert(o == 166)
}
"#;

    with_temp_pado("rec_and_cross", src, |src_path, exe_path| {
        let build = run_pado(&[
            "build",
            "--target-cpu=x86-64",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ]);
        assert!(
            build.status.success(),
            "rec_and_cross build failed:\n{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(exe_path)
            .env("PADO_MV_DEBUG", "1")
            .output()
            .expect("run rec_and_cross exe");
        let stdout = String::from_utf8_lossy(&run.stdout);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.success(),
            "rec_and_cross runtime failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        let fib_logs = stdout.lines().filter(|l| l.starts_with("[pado-mv] mv_fib ->")).count();
        let inner_logs = stdout.lines().filter(|l| l.starts_with("[pado-mv] mv_inner ->")).count();
        let outer_logs = stdout.lines().filter(|l| l.starts_with("[pado-mv] mv_outer ->")).count();
        assert_eq!(fib_logs, 1, "mv_fib must resolve exactly once across recursion:\n{stdout}");
        assert_eq!(inner_logs, 1, "mv_inner must resolve exactly once:\n{stdout}");
        assert_eq!(outer_logs, 1, "mv_outer must resolve exactly once:\n{stdout}");
    });
}

/// A version for AVX2 and a function without it do not agree in which registers a large vector is.
#[test]
fn vectors_go_between_versions_and_other_functions() {
    let src = r#"
fn helper(a: Simd[f64, 4], b: Simd[f64, 4], n: i64) -> Simd[f64, 4] {
    if n > 5 { return helper(b, a, n - 1) + helper(a, b, n - 2) }
    if n > 0 { return helper(b, a, n - 2) + a }
    a * b + a
}
fn picks(m: Mask[f64, 4], a: Simd[f64, 4], n: i64) -> Simd[f64, 4] {
    if n > 0 { return picks(m, a + a, n - 1) }
    m.select(a, Simd[f64, 4].splat(0.5))
}
fn sum(r: Simd[f64, 4]) -> f64 { r.get(0) * 1000.0 + r.get(1) * 100.0 + r.get(2) * 10.0 + r.get(3) }
type Pair { a: Simd[f64, 4], n: i64 }
@multiversion(avx2, avx512)
fn go(xs: List[f64], n: i64, f: Box[fn(Simd[f64, 4], i64) -> Simd[f64, 4]]) -> f64 {
    let v = Simd[f64, 4].load(xs, checked 0usize)
    let own: Box[fn(Simd[f64, 4]) -> Simd[f64, 4]] = Box.new(move fn(x: Simd[f64, 4]) -> Simd[f64, 4] => x * x)
    let made = own(f(v, n))
    var out: Array[f64, 64] = Array.filled(0.0)
    par for(grain: 4) i in 0..64 { out[i] = sum(helper(v, made, 3)) + i.to_f64() }
    var most = Option[Pair].None
    if n > 3 { most = Some(Pair(a: picks(v > Simd[f64, 4].splat(2.0), v, n), n: n)) }
    let last = match most { Some(p) => sum(p.a) + p.n.to_f64(), None => 0.0 }
    sum(helper(v, v + v, n)) + sum(made) + out[63] + last
}
@multiversion(avx2)
fn twice(a: Simd[f64, 4], m: Mask[f64, 4]) -> Mask[f64, 4] { (a + a > Simd[f64, 4].splat(5.0)) & m }
@multiversion(avx2)
fn small(a: i32, b: Str) -> Option[i32] { if b.is_empty() { None } else { Some(a * 2) } }
fn main() {
    let io = BlockingIo.new()
    var xs = List[f64].new()
    for i in 0..4 { xs.push((i + 1).to_f64()) }
    let k = Simd[f64, 4].splat(xs[checked 2])
    let v = go(xs, 7, Box.new(move fn(x: Simd[f64, 4], n: i64) -> Simd[f64, 4] => helper(x, x + x, n)))
    let v2 = go(xs, 2, Box.new(move fn(x: Simd[f64, 4], n: i64) -> Simd[f64, 4] => x + x))
    let m = twice(k, Simd[f64, 4].load(xs, checked 0usize) > Simd[f64, 4].splat(1.5))
    let (one, two) = (small(4, "a").unwrap_or(1), small(4, "").unwrap_or(1))
    io.println(f"{v} {v2} {m.to_bitmask()} {one} {two}")
}
"#;
    for cpu in ["native", "x86-64", "x86-64-v3"] {
        with_temp_pado("vectors", src, |src_path, exe_path| {
            let cpu = format!("--target-cpu={cpu}");
            let build = run_pado(&["build", &cpu, src_path.to_str().unwrap(), "-o", exe_path.to_str().unwrap()]);
            assert!(build.status.success(), "{cpu}: {}", String::from_utf8_lossy(&build.stderr));
            let run = Command::new(exe_path).output().expect("run");
            assert_eq!(String::from_utf8_lossy(&run.stdout), "3682680 29829 14 8 1\n", "{cpu}: {}", run.status);
        });
    }
}
