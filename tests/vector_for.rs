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
fn stage3_vector_for_emits_simd_and_matches_scalar() {
    let dir = std::env::temp_dir().join(format!("pado_s3_vec_for_ir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("vec_for.pa");
    let exe_file = dir.join(if cfg!(windows) {
        "vec_for.exe"
    } else {
        "vec_for"
    });

    std::fs::write(
        &pado_file,
        r#"
fn axpy_vec(a: List[f64], b: List[f64], inout out: List[f64], scale: f64, depth: i64) -> f64 {
    let n = a.len()
    vector for i in 0usize..n {
        out[checked i] = a[i] * scale + b[checked i]
    }
    if depth > 1 {
        return out[checked 0usize] + axpy_vec(a, b, &out, scale, depth - 1) + axpy_vec(a, b, &out, scale, depth - 2)
    }
    out[checked 0usize]
}

fn clamp_vec(x: List[f64], inout out: List[f64], depth: i64) -> f64 {
    let n = x.len()
    vector for i in 0usize..n {
        let v = x[i]
        out[checked i] = if v > 0.0 { v * 2.0 } else { -v }
    }
    if depth > 1 {
        return out[checked 0usize] + clamp_vec(x, &out, depth - 1) + clamp_vec(x, &out, depth - 2)
    }
    out[checked 0usize]
}

fn mandel_row_vec(cr_arr: List[f64], ci: f64, inout bits: List[u8], depth: i64) -> u8 {
    let n = cr_arr.len()
    vector for(width: 8) i in 0usize..n {
        let cr = cr_arr[i]
        var zr = cr
        var zi = ci
        var tr = zr * zr
        var ti = zi * zi
        var iter = 0
        while iter < 49 && (tr + ti <= 4.0) {
            zi = (zr + zr) * zi + ci
            zr = tr - ti + cr
            tr = zr * zr
            ti = zi * zi
            iter += 1
        }
        bits[checked i] = if tr + ti <= 4.0 { 1u8 } else { 0u8 }
    }
    if depth > 1 {
        return mandel_row_vec(cr_arr, ci, &bits, depth - 1).bit_or(mandel_row_vec(cr_arr, ci, &bits, depth - 2))
    }
    bits[checked 0usize]
}

fn main() {
    let n = 103usize // intentionally not a multiple of 4 or 8 to test scalar tail!
    var a = List[f64].with_capacity(n)
    var b = List[f64].with_capacity(n)
    var out_v = List[f64].with_capacity(n)
    var out_c = List[f64].with_capacity(n)
    for i in 0usize..n {
        let v = i.to_f64() - 50.0
        a.push(v)
        b.push(i.to_f64() * 0.25)
        out_v.push(0.0)
        out_c.push(0.0)
    }

    let depth = BlockingIo.new().args().len().wrapping_to_i64()
    let _ = axpy_vec(a, b, &out_v, 3.5, depth)
    for i in 0usize..n {
        let expected = a[i] * 3.5 + b[i]
        assert(out_v[i] == expected)
    }

    let _ = clamp_vec(a, &out_c, depth)
    for i in 0usize..n {
        let v = a[i]
        let expected = if v > 0.0 { v * 2.0 } else { -v }
        assert(out_c[i] == expected)
    }

    // Mandelbrot row parity (64 + 3 = 67 pixels)
    let m = 67usize
    var cr_arr = List[f64].with_capacity(m)
    var bits = List[u8].with_capacity(m)
    let inv = 2.0 / m.to_f64()
    for i in 0usize..m {
        cr_arr.push(i.to_f64() * inv - 1.5)
        bits.push(0u8)
    }
    let ci = 0.15
    let _ = mandel_row_vec(cr_arr, ci, &bits, depth)
    for i in 0usize..m {
        let cr = cr_arr[i]
        var zr = cr
        var zi = ci
        var tr = zr * zr
        var ti = zi * zi
        var iter = 0
        while iter < 49 && (tr + ti <= 4.0) {
            zi = (zr + zr) * zi + ci
            zr = tr - ti + cr
            tr = zr * zr
            ti = zi * zi
            iter += 1
        }
        let expected: u8 = if tr + ti <= 4.0 { 1u8 } else { 0u8 }
        assert(bits[i] == expected)
    }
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
        "vector for build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");
    let axpy_ir = extract_ir_fn(&ir, "axpy_vec");
    let clamp_ir = extract_ir_fn(&ir, "clamp_vec");
    let mandel_ir = extract_ir_fn(&ir, "mandel_row_vec");

    assert!(
        [2, 4, 8, 16].iter().any(|w| {
            axpy_ir.contains(&format!("fmul <{w} x double>"))
                && axpy_ir.contains(&format!("fadd <{w} x double>"))
        }),
        "`axpy_vec` must emit `<2|4|8|16 x double>` SIMD fmul + fadd instructions:\n{axpy_ir}"
    );
    assert!(
        [2, 4, 8, 16].iter().any(|w| {
            clamp_ir.contains(&format!("<{w} x double>"))
                && clamp_ir.contains(&format!("select <{w} x i1>"))
        }),
        "`clamp_vec` must emit `<2|4|8|16 x double>` SIMD + masked select:\n{clamp_ir}"
    );
    assert!(
        mandel_ir.contains("<8 x double>")
            && mandel_ir.contains("fmul <8 x double>")
            && mandel_ir.contains("<8 x i1>"),
        "`mandel_row_vec` must emit <8 x double> SPMD SIMD + <8 x i1> active-lane mask:\n{mandel_ir}"
    );

    let run_out = Command::new(&exe_file).output().expect("run vec_for exe");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "vector for runtime parity check failed:\nstderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
}

#[test]
fn stage3_vector_for_rejects_unvectorizable_loops_e0036() {
    let dir = std::env::temp_dir().join(format!("pado_s3_vec_for_err_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado = env!("CARGO_BIN_EXE_pado");

    let cases: &[(&str, &str, &str)] = &[
        (
            "loop_carried_outer_scalar",
            r#"
fn main() {
    var a = List[f64].new()
    var sum = 0.0
    vector for i in 0usize..a.len() {
        sum += a[i]
    }
}
"#,
            "E0036",
        ),
        (
            "loop_carried_array_dep",
            r#"
fn main() {
    var a = List[f64].new()
    vector for i in 1usize..a.len() {
        a[i] = a[i - 1usize] + 1.0
    }
}
"#,
            "E0036",
        ),
        (
            "indirect_gather",
            r#"
fn main() {
    var a = List[f64].new()
    var idx = List[usize].new()
    var out = List[f64].new()
    vector for i in 0usize..idx.len() {
        out[i] = a[idx[i]]
    }
}
"#,
            "E0036",
        ),
        (
            "non_vectorizable_call",
            r#"
fn opaque(x: f64) -> f64 { x + 1.0 }
fn main() {
    var a = List[f64].new()
    var out = List[f64].new()
    vector for i in 0usize..a.len() {
        out[i] = opaque(a[i])
    }
}
"#,
            "E0036",
        ),
        (
            "non_primitive_local",
            r#"
fn main() {
    var out = List[f64].new()
    vector for i in 0usize..out.len() {
        let s = String.from_str("bad")
        out[i] = 1.0
    }
}
"#,
            "E0036",
        ),
        (
            "return_in_vector_for",
            r#"
fn f(inout out: List[f64]) {
    vector for i in 0usize..out.len() {
        if out[i] > 1.0 {
            return
        }
    }
}
fn main() {}
"#,
            "E0036",
        ),
        (
            "invalid_width",
            r#"
fn main() {
    var out = List[f64].new()
    vector for(width: 3) i in 0usize..out.len() {
        out[i] = 1.0
    }
}
"#,
            "E0036",
        ),
    ];

    for (name, src, expected_code) in cases {
        let pado_file = dir.join(format!("{name}.pa"));
        let exe_file = dir.join(format!("{name}.exe"));
        std::fs::write(&pado_file, src).unwrap();
        let out = Command::new(pado)
            .args([
                "build",
                pado_file.to_str().unwrap(),
                "-o",
                exe_file.to_str().unwrap(),
            ])
            .output()
            .expect("run pado build");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "case `{name}` should fail with {expected_code} but compiled"
        );
        assert!(
            stderr.contains(expected_code),
            "case `{name}` expected `{expected_code}`, got:\n{stderr}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Regression test for vector load/store alignment under native AVX2 (`pado build`):
/// a `List[f64]` (16-byte malloc alignment) and an odd-offset `Slice[f64]` (`a[1..n]`,
/// 8-byte aligned — guaranteed NOT 16/32/64-byte aligned) must execute `vector for(width: 8)`
/// without an aligned-load GPF (`vmovapd`).
#[test]
fn stage3_vector_for_unaligned_list_and_odd_slice_release_runs() {
    let dir = std::env::temp_dir().join(format!("pado_s3_vec_align_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("vec_align.pa");
    let exe_file = dir.join(if cfg!(windows) {
        "vec_align.exe"
    } else {
        "vec_align"
    });

    std::fs::write(
        &pado_file,
        r#"
fn run_slice(a: Slice[f64], inout out: SliceMut[f64]) {
    let n = a.len()
    vector for(width: 8) i in 0usize..n {
        out[checked i] = a[i] * 2.0 + 1.0
    }
}

fn main() {
    let n = 73usize
    var a = List[f64].with_capacity(n)
    var out = List[f64].with_capacity(n)
    for i in 0usize..n {
        a.push(i.to_f64())
        out.push(0.0)
    }

    // 1. Direct List[f64] (malloc 16B aligned, NOT 64B aligned for <8 x double>)
    vector for(width: 8) i in 0usize..n {
        out[i] = a[i] * 3.0
    }
    for i in 0usize..n {
        assert(out[i] == a[i] * 3.0)
    }

    // 2. Odd-offset Slice[f64] / SliceMut[f64] (guaranteed 8B aligned, NOT 16/32/64B aligned)
    let a_odd = a[1usize..n]
    var out_odd = out.as_slice_mut()[1usize..n]
    run_slice(a_odd, &out_odd)
    for i in 1usize..n {
        assert(out[i] == a[i] * 2.0 + 1.0)
    }
}
"#,
    )
    .unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let build_out = Command::new(pado)
        .args([
            "build",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build");
    assert!(
        build_out.status.success(),
        "vec_align build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    let run_out = Command::new(&exe_file).output().expect("run vec_align exe");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "vec_align runtime failed (possible aligned AVX2 load crash):\nstderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
}

/// Regression tests for `vector for` `while` safety on inactive/finished lanes:
/// 1) a `while` body that indexes a `List` with an index out of range only on finished lanes;
/// 2) a `while` body that divides (and takes remainder) by a value that is zero only on finished lanes.
#[test]
fn stage3_vector_for_while_masked_safety_oob_and_div_zero() {
    let dir = std::env::temp_dir().join(format!("pado_s3_vec_safety_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("vec_safety.pa");
    let exe_file = dir.join(if cfg!(windows) {
        "vec_safety.exe"
    } else {
        "vec_safety"
    });

    std::fs::write(
        &pado_file,
        r#"
fn while_oob_list_index(a: List[f64], inout out: List[f64]) {
    let n = out.len()
    let alen = a.len()
    vector for(width: 4) i in 0usize..n {
        var step = 0
        var acc = 0.0
        // For i >= alen, lanes are finished on entry; a[i] is out of range on those lanes.
        while step < 3 && i < alen {
            acc += a[checked i]
            step += 1
        }
        out[i] = acc
    }
}

fn while_oob_shifted_index(a: List[f64], inout out: List[f64]) {
    let n = out.len()
    let alen = a.len()
    vector for(width: 4) i in 0usize..n {
        var acc = 0.0
        for k in 0usize..4usize {
            var active = i + k < alen
            while active {
                acc += a[checked k + i]
                active = false
            }
        }
        out[i] = acc
    }
}

fn while_div_zero_finished_lanes(vals: List[i64], inout out: List[i64]) {
    let n = vals.len()
    vector for(width: 4) i in 0usize..n {
        var x = vals[i]
        var acc = 0
        // Lanes reach x == 0 on different iterations; finished lanes have x == 0.
        while x > 0 {
            var q = 100
            q /= x
            acc += q + (100 / x) + (100 % x)
            x -= 1
        }
        out[checked i] = acc
    }
}

fn main() {
    // 1. OOB index on finished lanes (alen = 5, n = 12 -> chunk 4..8 has 1 active + 3 OOB lanes,
    //    chunk 8..12 has 0 active + 4 OOB lanes)
    var a = List[f64].with_capacity(5usize)
    for i in 0usize..5usize {
        a.push((i + 1usize).to_f64() * 10.0)
    }
    var out1 = List[f64].with_capacity(12usize)
    var out2 = List[f64].with_capacity(12usize)
    for _ in 0usize..12usize {
        out1.push(-1.0)
        out2.push(-1.0)
    }
    while_oob_list_index(a, &out1)
    for i in 0usize..12usize {
        let expected = if i < 5usize { a[checked i] * 3.0 } else { 0.0 }
        assert(out1[checked i] == expected)
    }

    while_oob_shifted_index(a, &out2)
    for i in 0usize..12usize {
        var expected = 0.0
        for k in 0usize..4usize {
            if i + k < 5usize {
                expected += a[checked k + i]
            }
        }
        assert(out2[checked i] == expected)
    }

    // 2. Integer division & remainder by zero on finished lanes
    var vals = List[i64].with_capacity(10usize)
    vals.push(4)
    vals.push(1)
    vals.push(2)
    vals.push(0)
    vals.push(0)
    vals.push(5)
    vals.push(3)
    vals.push(1)
    vals.push(2)
    vals.push(0)
    var out3 = List[i64].with_capacity(10usize)
    for _ in 0usize..10usize {
        out3.push(-1)
    }
    while_div_zero_finished_lanes(vals, &out3)
    for i in 0usize..10usize {
        var x = vals[i]
        var expected = 0
        while x > 0 {
            var q = 100
            q /= x
            expected += q + (100 / x) + (100 % x)
            x -= 1
        }
        assert(out3[checked i] == expected)
    }
}
"#,
    )
    .unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let build_out = Command::new(pado)
        .args([
            "build",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build");
    assert!(
        build_out.status.success(),
        "vec_safety build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    let run_out = Command::new(&exe_file).output().expect("run vec_safety exe");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "vec_safety runtime failed:\nstderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
}

/// A load under a condition reads all lanes at once only if all of them are in the list.
#[test]
fn load_under_a_condition_stays_in_bounds() {
    let dir = std::env::temp_dir().join(format!("pado_vec_masked_load_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let build = |name: &str, src: &str| {
        let (file, exe) = (dir.join(format!("{name}.pa")), dir.join(format!("{name}.exe")));
        std::fs::write(&file, src).unwrap();
        let args = ["build", file.to_str().unwrap(), "-o", exe.to_str().unwrap(), "--emit-llvm"];
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(args).output().unwrap();
        assert!(out.status.success(), "{name}:\n{}", String::from_utf8_lossy(&out.stderr));
        let run = Command::new(&exe).output().unwrap();
        let ir = std::fs::read_to_string(exe.with_extension("ll")).unwrap_or_default();
        (run.status.success(), format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr)), ir)
    };
    // `ys` ends at every place in a vector, and a shift moves the index past both ends.
    let (ok, text, _) = build("ends", r#"
fn pick(xs: Slice[i64], ys: Slice[i64], by: usize, inout out: List[i64]) {
    vector for(width: 4) i in 0..xs.len() {
        out[checked i] = if xs[i] != 0 { ys[checked i + by] } else { -1 }
    }
}
fn main() {
    let io = BlockingIo.new()
    for size in 0usize..14usize { for n in 0usize..14usize { for by in 0usize..3usize {
        // The list has just this many elements.
        var ys = List[i64].with_capacity(size)
        for k in 0..size { ys.push(100 + k.wrapping_to_i64()) }
        var xs = List[i64].filled(n, 0)
        for i in 0..n { if i + by < size && i % 3 != 1 { xs[i] = 1 } }
        var out = List[i64].filled(n, 7)
        pick(xs[..], ys[..], by, &out)
        for i in 0..n {
            let want = if xs[i] != 0 { 100 + (i + by).wrapping_to_i64() } else { -1 }
            assert(out[checked i] == want)
        }
    } } }
    io.println("in bounds")
}
"#);
    assert!(ok && text.contains("in bounds"), "{text}");
    // An active lane past the end, and an index that wraps around, still stop the program.
    for (name, on, by) in [("past", 6, "0usize"), ("wrap", 0, "0usize - 2usize")] {
        let src = format!("fn main() {{\n    let n = BlockingIo.new().args().len()\n    var ys = List[i64].filled(5 * n, 3)\n    var xs = List[i64].filled(8 * n, 0)\n    \
            xs[checked {on}] = 1\n    let by = ({by}) * n\n    var t = List[i64].filled(8, 0)\n    vector for(width: 4) i in 0..8 {{\n        \
            t[i] = if xs[checked i] != 0 {{ ys[checked i + by] }} else {{ 0 }}\n    }}\n    BlockingIo.new().println(f\"end {{t[0]}}\")\n}}\n");
        let (ok, text, _) = build(name, &src);
        assert!(!ok && text.contains("out of bounds"), "{name}: {text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn pado(tag: &str, args: &[&str], src: &str) -> (bool, String) {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("pado_vec_for_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.pa");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(args).arg(&file).output().unwrap();
    let text = [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned()).concat();
    (out.status.success(), text)
}

#[test]
fn a_vector_for_reads_elements_before_the_current_one() {
    let src = r#"fn plain(xs: Slice[i64], n: usize) -> List[i64] requires n <= xs.len() {
    var out = List[i64].filled(n, 0)
    let m = out.len()
    vector for i in 1..m {
        out[i] = xs[checked i] - xs[checked i - 1]
    }
    out
}
fn proven(xs: Slice[i64]) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    vector for(width: 8) i in 1..xs.len() {
        out[checked i] = xs[i] * 3 - xs[i - 1]
    }
    out
}
fn cond(xs: Slice[i64]) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    vector for(width: 8) i in 1..xs.len() {
        var v = 9
        if xs[i] > 5 { v = xs[i] * 3 - xs[i - 1] }
        out[checked i] = v
    }
    out
}
fn unsure(xs: Slice[i64]) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    vector for(width: 8) i in 0..xs.len() {
        var v = 9
        if i >= 1 { v = xs[i] * 3 - xs[checked i - 1] }
        out[checked i] = v
    }
    out
}
fn two(xs: Slice[i64], k: usize) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    vector for i in k..xs.len() {
        out[checked i] = xs[i] + xs[i - k]
    }
    out
}
fn main() {
    let io = BlockingIo.new()
    for n in 1usize..40 {
        var xs = List[i64].with_capacity(n)
        for i in 0..n { xs.push((i * i % 13).wrapping_to_i64()) }
        let a = plain(xs[..], n)
        let b = proven(xs[..])
        let c = cond(xs[..])
        let d = two(xs[..], 3)
        let e = unsure(xs[..])
        assert(e[checked 0] == 9)
        for i in 1..n {
            let (p, q) = (xs[i - 1], xs[i])
            assert(a[checked i] == q - p)
            assert(b[checked i] == q * 3 - p)
            assert(c[checked i] == (if q > 5 { q * 3 - p } else { 9 }))
            assert(e[checked i] == q * 3 - p)
            if i >= 3 { assert(d[checked i] == q + xs[i - 3]) }
        }
    }
    io.println("ok")
}
"#;
    for args in [&["run"][..], &["run", "--check-overflow"]] {
        let (ok, text) = pado("before", args, src);
        assert!(ok && text.contains("ok"), "{args:?}: {text}");
    }
}

#[test]
fn a_vector_for_rejects_reads_before_the_start_and_of_other_lanes() {
    let carried = "loop-carried dependency on `xs`";
    for (tag, body, code, message) in [
        ("start", "for i in 0..n { o[checked i] = xs[i - 1] }", "E0046", "`i - 1` wraps if `i < 1`"),
        ("start_2", "for i in 1..n { o[checked i] = xs[i - 2] }", "E0046", "`i - 2` wraps if `i < 2`"),
        ("back", "for i in 1..n { xs[i] = xs[i - 1] }", "E0036", carried),
        ("ahead", "for i in 0..n { xs[i] = xs[checked i + 1] }", "E0036", carried),
        ("write_ahead", "for i in 0..n { xs[checked i + 1] = xs[i] }", "E0036", carried),
        ("write_back", "for i in 1..n { xs[i - 1] = xs[i] }", "E0036", "on store to `xs`"),
        ("reversed", "for i in 1..n { o[checked i] = xs[n - i] }", "E0036", "requires unit-stride"),
    ] {
        let src = format!(
            "fn f(inout xs: List[i64], inout o: List[i64]) {{\n    let n = xs.len()\n    vector {body}\n}}\n\
             fn main() {{\n    var a = List[i64].filled(9, 1)\n    var b = a.clone()\n    f(&a, &b)\n}}\n"
        );
        let (ok, text) = pado(tag, &["build", "--error-format=json"], &src);
        assert!(!ok && text.contains(code) && text.contains(message), "{tag}: {text}");
    }
}

#[test]
fn a_vector_for_rejects_what_its_lanes_would_do_in_another_order() {
    for (tag, body, message) in [
        ("inner_store", "for k in 0usize..3 { a[checked i + k] = 1 }", "at an index with the inner loop variable `k`"),
        ("inner_both", "for k in 0usize..3 { a[checked i + k] = a[checked i + k] * 2 }", "at an index with the inner loop variable `k`"),
        ("inner_read", "for k in 0usize..3 { a[checked i] = a[checked i + k] }", "loop-carried dependency on `a`"),
        ("other_row", "a[checked i] = m[checked i][0]", "needs the same container in all lanes"),
        ("diagonal", "m[checked i][checked i] = 1", "needs the same container in all lanes"),
        ("call_in_index", "a[checked i] = b[checked next(&n)]", "cannot call non-vectorizable functions"),
        // The call ran once for all lanes.
        ("called_container", "a[checked i] = made()[checked i]", "cannot call non-vectorizable functions"),
        ("part_of_tuple", "a[checked i] = b[checked (i, 0).0]", ""),
    ] {
        let src = format!(
            "fn next(inout n: usize) -> usize {{\n    n += 1\n    n\n}}\nfn made() -> List[i64] {{ [1, 2][..].to_list() }}\nfn main() {{\n    var n = 0usize\n    let b: Array[i64, 16] = Array.filled(1)\n    \
             var a: Array[i64, 16] = Array.filled(1)\n    var m: Array[Array[i64, 8], 8] = Array.filled(Array.filled(0))\n    vector for i in 0usize..8 {{ {body} }}\n    \
             assert(n + b[checked 0].wrapping_to_usize() + m[checked 0][0].wrapping_to_usize() + a[checked 0].wrapping_to_usize() > 0)\n}}\n"
        );
        let (ok, text) = pado(tag, &["build", "--error-format=json"], &src);
        assert!(!ok && text.contains("E0036") && text.contains(message), "{tag}: {text}");
    }
}
