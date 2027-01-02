use std::process::Command;

fn run_pado(args: &[&str]) -> std::process::Output {
    let pado = env!("CARGO_BIN_EXE_pado");
    Command::new(pado).args(args).output().expect("run pado")
}

fn with_temp_pado(name: &str, src: &str, f: impl FnOnce(&std::path::Path, &std::path::Path)) {
    let dir = std::env::temp_dir().join(format!("pado_s4_simd_{name}_{}", std::process::id()));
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

#[test]
fn simd_f64x4_ops_and_masks_match_scalar() {
    let src = r#"
fn main() {
    let a: Simd[f64, 4] = Simd[f64, 4].from(1.0, -2.0, 3.0, -4.0)
    let b: Simd[f64, 4] = Simd[f64, 4].splat(2.0)

    let add_v = a + b
    assert(add_v.get(0) == 3.0)
    assert(add_v.get(1) == 0.0)
    assert(add_v.get(2) == 5.0)
    assert(add_v.get(3) == -2.0)

    let sub_v = a - b
    assert(sub_v.get(0) == -1.0)
    assert(sub_v.get(2) == 1.0)

    let mul_v = a * b
    assert(mul_v.get(1) == -4.0)
    assert(mul_v.get(3) == -8.0)

    let div_v = a / b
    assert(div_v.get(0) == 0.5)
    assert(div_v.get(2) == 1.5)

    let neg_v = -a
    assert(neg_v.get(0) == -1.0)
    assert(neg_v.get(1) == 2.0)

    let abs_v = a.abs()
    assert(abs_v.get(1) == 2.0)
    assert(abs_v.get(3) == 4.0)

    let min_v = a.min(b)
    assert(min_v.get(0) == 1.0)
    assert(min_v.get(2) == 2.0)

    let max_v = a.max(b)
    assert(max_v.get(0) == 2.0)
    assert(max_v.get(2) == 3.0)

    let sq = Simd[f64, 4].from(1.0, 4.0, 9.0, 16.0).sqrt()
    assert(sq.get(0) == 1.0)
    assert(sq.get(1) == 2.0)
    assert(sq.get(2) == 3.0)
    assert(sq.get(3) == 4.0)

    let fma_v = a.mul_add(b, Simd[f64, 4].splat(1.0))
    assert(fma_v.get(0) == 3.0)
    assert(fma_v.get(1) == -3.0)
    assert(fma_v.get(2) == 7.0)
    assert(fma_v.get(3) == -7.0)

    let frac = Simd[f64, 4].from(1.2, 2.7, -1.2, -2.7)
    assert(frac.floor().get(0) == 1.0)
    assert(frac.floor().get(2) == -2.0)
    assert(frac.ceil().get(0) == 2.0)
    assert(frac.ceil().get(2) == -1.0)
    assert(frac.round().get(1) == 3.0)
    assert(frac.round().get(3) == -3.0)

    assert(a.sum() == -2.0)
    assert(Simd[f64, 4].from(1.0, 2.0, 3.0, 4.0).product() == 24.0)
    assert(a.reduce_min() == -4.0)
    assert(a.reduce_max() == 3.0)

    let s = a.set(1, 99.0)
    assert(s.get(1) == 99.0)
    assert(a.get(1) == -2.0)

    let sh = a.shuffle(3, 2, 1, 0)
    assert(sh.get(0) == -4.0)
    assert(sh.get(1) == 3.0)
    assert(sh.get(2) == -2.0)
    assert(sh.get(3) == 1.0)

    let m1: Mask[f64, 4] = a > Simd[f64, 4].splat(0.0)
    let m2: Mask[f64, 4] = a < Simd[f64, 4].splat(2.0)
    assert(m1.any())
    assert(!m1.all())
    assert(m1.to_bitmask() == 5u64)
    assert((m1 & m2).to_bitmask() == 1u64)
    assert((m1 | m2).to_bitmask() == 15u64)
    assert((!m1).to_bitmask() == 10u64)
    assert((m1 == m1).all())
    assert((m1 != m2).any())

    let sel = m1.select(Simd[f64, 4].splat(10.0), Simd[f64, 4].splat(-10.0))
    assert(sel.get(0) == 10.0)
    assert(sel.get(1) == -10.0)
    assert(sel.get(2) == 10.0)
    assert(sel.get(3) == -10.0)
}
"#;
    with_temp_pado("f64x4_ops", src, |src_path, _| {
        let out = run_pado(&["run", src_path.to_str().unwrap()]);
        assert!(
            out.status.success(),
            "f64x4 ops failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    });
}

#[test]
fn simd_int_wrapping_shifts_and_table_lookup_16() {
    let src = r#"
fn main() {
    let x = Simd[i32, 4].from(-5i32, 2i32, 7i32, -10i32)
    let y = Simd[i32, 4].from(3i32, -1i32, 4i32, 2i32)
    assert((x + y).get(0) == -2i32)
    assert((x - y).get(2) == 3i32)
    assert((x * y).get(1) == -2i32)
    assert(x.abs().get(3) == 10i32)
    assert(x.min(y).get(0) == -5i32)
    assert(x.max(y).get(2) == 7i32)
    assert(x.sum() == -6i32)
    assert(Simd[i32, 4].from(1i32, 2i32, 3i32, 4i32).product() == 24i32)
    assert(x.reduce_min() == -10i32)
    assert(x.reduce_max() == 7i32)

    // Wrapping integer arithmetic (no nsw/nuw poison):
    let imax = Simd[i32, 4].splat(2147483647i32)
    let imin = imax + Simd[i32, 4].splat(1i32)
    assert(imin.get(0) == -2147483648i32)
    assert((imin - Simd[i32, 4].splat(1i32)).get(0) == 2147483647i32)
    assert((-imin).get(0) == -2147483648i32)
    assert(imin.abs().get(0) == -2147483648i32)
    let u8_max = Simd[u8, 16].splat(255u8)
    assert((u8_max + Simd[u8, 16].splat(1u8)).get(0) == 0u8)

    // Shifts masked to bit_width - 1 (both scalar and vector RHS, including width and width + 1):
    let (w8, w32) = (8u8, 32u32)
    let bits = Simd[u32, 4].from(1u32, 2u32, 4u32, 8u32)
    assert((bits << w32).get(0) == 1u32)
    assert((bits << (w32 + 1u32)).get(0) == 2u32)
    assert((bits >> w32).get(3) == 8u32)
    assert((bits >> (w32 + 1u32)).get(3) == 4u32)
    let sh_vec = Simd[u32, 4].from(32u32, 33u32, 34u32, 35u32)
    let shl_v = bits << sh_vec
    assert(shl_v.get(0) == 1u32)
    assert(shl_v.get(1) == 4u32)
    assert(shl_v.get(2) == 16u32)
    assert(shl_v.get(3) == 64u32)
    let b8 = Simd[u8, 4].from(1u8, 2u8, 4u8, 8u8)
    assert((b8 << w8).get(0) == 1u8)
    assert((b8 << (w8 + 1u8)).get(0) == 2u8)

    // table_lookup_16 on u8x16: idx < 16 reads tbl[idx], idx >= 16 (including 16..127 and >=128) -> 0
    let tbl16 = Simd[u8, 16].from(
        10u8, 11u8, 12u8, 13u8, 14u8, 15u8, 16u8, 17u8,
        18u8, 19u8, 20u8, 21u8, 22u8, 23u8, 24u8, 25u8
    )
    let idx16 = Simd[u8, 16].from(
        15u8, 0u8, 16u8, 17u8, 31u8, 127u8, 128u8, 255u8,
        3u8, 2u8, 1u8, 0u8, 0u8, 0u8, 0u8, 15u8
    )
    let l16 = tbl16.table_lookup_16(idx16)
    assert(l16.get(0) == 25u8)
    assert(l16.get(1) == 10u8)
    assert(l16.get(2) == 0u8)
    assert(l16.get(3) == 0u8)
    assert(l16.get(4) == 0u8)
    assert(l16.get(5) == 0u8)
    assert(l16.get(6) == 0u8)
    assert(l16.get(7) == 0u8)
    assert(l16.get(8) == 13u8)

    // table_lookup_16 on u8x32: per-16-byte-half lookup; indices >= 16 (crossing halves) return 0
    var tbl32_arr: Array[u8, 32] = Array.filled(0u8)
    for i in 0usize..16usize {
        tbl32_arr[i] = (10u8 + i.wrapping_to_u8())
        tbl32_arr[16usize + i] = (100u8 + i.wrapping_to_u8())
    }
    let tbl32 = Simd[u8, 32].load(tbl32_arr, 0usize)
    var idx32_arr: Array[u8, 32] = Array.filled(0u8)
    idx32_arr[0usize] = 1u8    // lower half lane 0 -> tbl32[1] = 11
    idx32_arr[1usize] = 16u8   // crosses half (>= 16) -> 0
    idx32_arr[2usize] = 31u8   // crosses half (>= 16) -> 0
    idx32_arr[16usize] = 1u8   // upper half lane 16 -> tbl32[16 + 1] = 101
    idx32_arr[17usize] = 16u8  // >= 16 -> 0
    idx32_arr[31usize] = 15u8  // upper half lane 31 -> tbl32[16 + 15] = 115
    let idx32 = Simd[u8, 32].load(idx32_arr, 0usize)
    let l32 = tbl32.table_lookup_16(idx32)
    assert(l32.get(0) == 11u8)
    assert(l32.get(1) == 0u8)
    assert(l32.get(2) == 0u8)
    assert(l32.get(16) == 101u8)
    assert(l32.get(17) == 0u8)
    assert(l32.get(31) == 115u8)

    // u8x32 movemask check
    let hi_bytes = Simd[u8, 32].splat(0x80u8).set(0, 0x01u8).set(31, 0x01u8)
    let m32 = hi_bytes >= Simd[u8, 32].splat(0x80u8)
    assert(m32.any())
    assert(!m32.all())
    assert(m32.to_bitmask() == 0x7FFFFFFEu64)
}
"#;
    with_temp_pado("int_u8_ops", src, |src_path, _| {
        let out = run_pado(&["run", src_path.to_str().unwrap()]);
        assert!(
            out.status.success(),
            "int/u8 ops failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    });
}

#[test]
fn simd_and_mask_in_memory_containers_closures_and_generics() {
    let src = r#"
type SimdBox {
    tag: u8,
    v: Simd[f64, 4],
    m: Mask[f64, 4],
}

fn apply_v(f: fn(Simd[f64, 4]) -> Simd[f64, 4], x: Simd[f64, 4]) -> Simd[f64, 4] {
    f(x)
}

fn dup_copy[T: Clone](x: T) -> T {
    x.clone()
}

@cold
fn double_vec[T: SimdElem, comptime N: usize](v: Simd[T, N]) -> Simd[T, N] {
    v + v
}

fn main() {
    let v = Simd[f64, 4].from(1.0, -2.0, 3.0, -4.0)
    let m: Mask[f64, 4] = v > Simd[f64, 4].splat(0.0)

    // 1. Struct field (with preceding u8 field to stress 32-byte alignment padding)
    let sb = SimdBox(tag: 7u8, v: v, m: m)
    assert(sb.tag == 7u8)
    assert(sb.v.sum() == -2.0)
    assert(sb.m.to_bitmask() == 5u64)

    // 2. Array of Simd and Mask
    let arr_v: Array[Simd[f64, 4], 2] = [v, v + Simd[f64, 4].splat(1.0)]
    assert(arr_v[1usize].sum() == 2.0)
    let arr_m: Array[Mask[f64, 4], 2] = [m, !m]
    assert(arr_m[0usize].to_bitmask() == 5u64)
    assert(arr_m[1usize].to_bitmask() == 10u64)

    // 3. List of Simd and Mask (over-aligned heap allocation)
    var list_v = List[Simd[f64, 4]].new()
    list_v.push(v)
    list_v.push(v * Simd[f64, 4].splat(3.0))
    assert(list_v[0usize].sum() == -2.0)
    assert(list_v[1usize].sum() == -6.0)

    var list_m = List[Mask[f64, 4]].new()
    list_m.push(m)
    list_m.push(!m)
    assert(list_m[0usize].to_bitmask() == 5u64)
    assert(list_m[1usize].to_bitmask() == 10u64)

    // 4. Option[Simd] and Option[Mask] (8-byte-aligned enum payload)
    let opt_v: Option[Simd[f64, 4]] = Some(v)
    let got_v = match opt_v {
        Some(x) => x.sum(),
        None => 0.0,
    }
    assert(got_v == -2.0)

    let opt_m: Option[Mask[f64, 4]] = Some(m)
    let got_m = match opt_m {
        Some(x) => x.to_bitmask(),
        None => 0u64,
    }
    assert(got_m == 5u64)

    // 5. Closure capture of Simd and Mask
    let res = apply_v(fn(x) => m.select(x + v, x - v), Simd[f64, 4].splat(10.0))
    assert(res.get(0) == 11.0)
    assert(res.get(1) == 12.0)
    assert(res.get(2) == 13.0)
    assert(res.get(3) == 14.0)

    // 6. Clone trait & generic monomorphization with distinct (T, N)
    let vc = dup_copy(v)
    assert(vc.sum() == -2.0)
    let n = BlockingIo.new().args().len()
    let nf = n.to_f64()
    let d_f64 = double_vec(v + Simd[f64, 4].splat(nf))
    assert(d_f64.sum() == 2.0 * (-2.0 + 4.0 * nf))
    let ni = n.wrapping_to_i32() + 4i32
    let d_i32 = double_vec(Simd[i32, 8].splat(ni))
    assert(d_i32.sum() == 16i32 * ni)
}
"#;
    with_temp_pado("containers_generics", src, |src_path, exe_path| {
        let out = run_pado(&[
            "build",
            "--emit-llvm",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ]);
        assert!(
            out.status.success(),
            "containers/generics build failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let ir = std::fs::read_to_string(exe_path.with_extension("ll")).expect("read .ll");
        assert!(
            ir.contains("double_vec__f64__4") && ir.contains("double_vec__i32__8"),
            "expected distinct mangled names for double_vec[f64, 4] and double_vec[i32, 8] in IR"
        );
        let run = Command::new(exe_path).output().expect("run exe");
        assert!(
            run.status.success(),
            "containers/generics run failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    });
}

#[test]
fn simd_load_store_and_reference_equivalence() {
    let src = r#"
fn sum_slice_plain(xs: Slice[f64]) -> f64 {
    var acc: f64 = 0.0
    for i in 0usize..xs.len() {
        acc = acc + xs[i]
    }
    acc
}

@fast_math
@reference(sum_slice_plain, tol = 1e-12)
fn sum_slice_simd(xs: Slice[f64]) -> f64 {
    var vacc = Simd[f64, 4].splat(0.0)
    var i: usize = 0usize
    while i + 4usize <= xs.len() {
        let v = Simd[f64, 4].load(xs, i)
        vacc = vacc + v
        i += 4usize
    }
    var acc = vacc.sum()
    while i < xs.len() {
        acc = acc + xs[i]
        i += 1usize
    }
    acc
}

fn main() {
    var arr: Array[f64, 8] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]
    let v = Simd[f64, 4].load(arr, 2usize)
    assert(v.sum() == 18.0)

    let doubled = v * Simd[f64, 4].splat(2.0)
    doubled.store(&arr, 0usize)
    assert(arr[0usize] == 6.0)
    assert(arr[3usize] == 12.0)

    var xs = List[f64].new()
    for i in 0..8 {
        xs.push(i.to_f64())
    }
    unsafe {
        let vu = Simd[f64, 4].load_unchecked(xs, 4usize)
        assert(vu.sum() == 22.0)
        (vu + Simd[f64, 4].splat(1.0)).store_unchecked(&xs, 0usize)
    }
    assert(xs[0usize] == 5.0)
    assert(xs[3usize] == 8.0)
}
"#;
    with_temp_pado("load_store_ref", src, |src_path, _| {
        let out = run_pado(&["test", src_path.to_str().unwrap()]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "simd load/store/@reference test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(
            stdout.contains("test @reference sum_slice_simd vs sum_slice_plain"),
            "expected @reference pass line in stdout:\n{stdout}"
        );
    });
}

fn extract_fn_ir<'a>(ir: &'a str, fn_name: &str) -> &'a str {
    let needle = format!("@{fn_name}(");
    let start = ir
        .lines()
        .enumerate()
        .find_map(|(_, line)| {
            if line.starts_with("define ") && line.contains(&needle) {
                ir.find(line)
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("expected `@{fn_name}` definition in emitted LLVM IR:\n{ir}"));
    let rest = &ir[start..];
    let end = rest
        .find("\n}\n")
        .map(|i| i + 3)
        .unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn simd_ir_shape_debug_info_and_why_slow() {
    let src = r#"
@cold
fn f64x4_fma(a: Simd[f64, 4], b: Simd[f64, 4], c: Simd[f64, 4]) -> Simd[f64, 4] {
    a.mul_add(b, c)
}

@cold
fn i32x4_wrap(a: Simd[i32, 4], b: Simd[i32, 4]) -> Simd[i32, 4] {
    (a + b) * (a - b)
}

@cold
fn u8x32_cmp_mask(a: Simd[u8, 32], b: Simd[u8, 32]) -> u64 {
    let m = a == b
    m.to_bitmask()
}

fn main() {
    let n = BlockingIo.new().args().len()
    let nf = n.to_f64()
    let fa = Simd[f64, 4].from(nf, nf + 1.0, nf + 2.0, nf + 3.0)
    let fb = Simd[f64, 4].from(nf + 1.0, nf + 2.0, nf + 3.0, nf + 4.0)
    let fc = Simd[f64, 4].from(nf + 2.0, nf + 3.0, nf + 4.0, nf + 5.0)
    let f = f64x4_fma(fa, fb, fc)
    assert(f.sum() > 0.0)

    let ni = n.wrapping_to_i32()
    let ia = Simd[i32, 4].from(ni, ni + 1i32, ni + 2i32, ni + 3i32)
    let ib = Simd[i32, 4].from(ni + 4i32, ni + 5i32, ni + 6i32, ni + 7i32)
    let w = i32x4_wrap(ia, ib)
    assert(w.get(0) == (ni + (ni + 4i32)) * (ni - (ni + 4i32)))

    let nb = n.wrapping_to_u8()
    var ba: Array[u8, 32] = Array.filled(nb)
    var bb: Array[u8, 32] = Array.filled(nb)
    ba[0usize] = nb + 1u8
    let mask_bits = u8x32_cmp_mask(Simd[u8, 32].load(ba, 0usize), Simd[u8, 32].load(bb, 0usize))
    assert(mask_bits == 0xFFFFFFFEu64)
}
"#;
    // 1. IR shape (host target, checking target-independent LLVM vector IR of each @cold fn):
    with_temp_pado("ir_shape", src, |src_path, exe_path| {
        let out = run_pado(&[
            "build",
            "--emit-llvm",
            "--why-slow",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ]);
        assert!(
            out.status.success(),
            "ir shape / --why-slow build failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let ir = std::fs::read_to_string(exe_path.with_extension("ll")).expect("read .ll");

        let fma_ir = extract_fn_ir(&ir, "f64x4_fma");
        assert!(
            fma_ir.contains("<4 x double>") && fma_ir.contains("llvm.fma.v4f64"),
            "expected <4 x double> and llvm.fma.v4f64 in f64x4_fma IR:\n{fma_ir}"
        );

        let wrap_ir = extract_fn_ir(&ir, "i32x4_wrap");
        assert!(
            wrap_ir.contains("<4 x i32>")
                && !wrap_ir.contains("add nsw")
                && !wrap_ir.contains("add nuw")
                && !wrap_ir.contains("sub nsw")
                && !wrap_ir.contains("mul nsw"),
            "expected wrapping <4 x i32> ops (no nsw/nuw) in i32x4_wrap IR:\n{wrap_ir}"
        );

        let cmp_ir = extract_fn_ir(&ir, "u8x32_cmp_mask");
        assert!(
            cmp_ir.contains("<32 x i8>") && cmp_ir.contains("icmp eq <32 x i8>"),
            "expected vector icmp eq <32 x i8> in u8x32_cmp_mask IR:\n{cmp_ir}"
        );
    });

    // 2. Full debug info (-g) with Simd and Mask locals:
    with_temp_pado("debug_g", src, |src_path, exe_path| {
        let out = run_pado(&[
            "build",
            "-g",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ]);
        assert!(
            out.status.success(),
            "-g build with Simd/Mask locals failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let run = Command::new(exe_path).output().expect("run -g exe");
        assert!(run.status.success(), "-g exe failed at runtime");
    });
}

/// `checked` in front of the index of a load or store: one check for all lanes, and none where the
/// range is proven.
#[test]
fn simd_checked_index_is_one_check_for_all_lanes() {
    let src = r#"
@cold
fn load_at(xs: List[f64], i: usize) -> Simd[f64, 4] { Simd[f64, 4].load(xs, checked i) }

@cold
fn store_at(inout xs: List[f64], i: usize, v: Simd[f64, 4]) { v.store(&xs, checked i + 1) }

@cold
fn load_proven(xs: List[f64], i: usize) -> Simd[f64, 4] {
    if xs.len() < 4 || i > xs.len() - 4 { return Simd[f64, 4].splat(0.0) }
    Simd[f64, 4].load(xs, checked i)
}

fn main() {
    let n = BlockingIo.new().args().len()
    var xs = List[f64].filled(n + 5, 2.0)
    store_at(&xs, n, load_at(xs, n) + load_proven(xs, n))
    assert(xs[checked n + 1] == 4.0)
}
"#;
    with_temp_pado("checked_ir", src, |src_path, exe_path| {
        let out = run_pado(&["build", "--emit-llvm", src_path.to_str().unwrap(), "-o", exe_path.to_str().unwrap()]);
        assert!(out.status.success(), "build failed:\n{}", String::from_utf8_lossy(&out.stderr));
        let ir = std::fs::read_to_string(exe_path.with_extension("ll")).expect("read .ll");
        for (name, access, traps) in
            [("load_at", "load <4 x double>", 1), ("store_at", "store <4 x double>", 1), ("load_proven", "load <4 x double>", 0)]
        {
            let body = extract_fn_ir(&ir, name);
            let count = |what: &str| body.matches(what).count();
            assert_eq!((count(access), count("unreachable")), (1, traps), "one access and {traps} checks in `{name}`:\n{body}");
        }
        let run = Command::new(exe_path).output().expect("run exe");
        assert!(run.status.success(), "exe failed at runtime");
    });
}

#[test]
fn simd_short_load_traps_at_runtime() {
    let src = r#"
fn main() {
    var xs = List[f64].new()
    xs.push(1.0)
    xs.push(2.0)
    let _v = Simd[f64, 4].load(xs, checked 0usize)
}
"#;
    with_temp_pado("short_load", src, |src_path, _| {
        let out = run_pado(&["run", src_path.to_str().unwrap()]);
        assert!(
            !out.status.success(),
            "expected short Simd load to trap with non-zero exit status"
        );
    });
}

#[test]
fn simd_compile_errors() {
    // Non-power-of-two lane count.
    expect_check_err(
        "bad_len_3",
        r#"
fn f(x: Simd[f64, 3]) -> f64 { x.sum() }
fn main() {}
"#,
        "power of two",
    );

    // Unsupported element type.
    expect_check_err(
        "bad_elem_i128",
        r#"
fn f(x: Simd[i128, 2]) -> i128 { x.sum() }
fn main() {}
"#,
        "element type",
    );

    // Out-of-range lane index in get.
    expect_check_err(
        "bad_get_idx",
        r#"
fn main() {
    let v = Simd[f64, 4].splat(1.0)
    let _x = v.get(4)
}
"#,
        "out of range",
    );

    // Out-of-range index in shuffle.
    expect_check_err(
        "bad_shuffle_idx",
        r#"
fn main() {
    let v = Simd[f64, 4].splat(1.0)
    let _s = v.shuffle(0, 1, 2, 4)
}
"#,
        "out of range",
    );

    // load_unchecked requires unsafe.
    expect_check_err(
        "unchecked_no_unsafe",
        r#"
fn main() {
    let arr: Array[f64, 4] = [1.0, 2.0, 3.0, 4.0]
    let _v = Simd[f64, 4].load_unchecked(arr, 0usize)
}
"#,
        "requires an `unsafe` block",
    );

    // store to immutable binding rejected.
    expect_check_err(
        "store_immutable",
        r#"
fn main() {
    let arr: Array[f64, 4] = [1.0, 2.0, 3.0, 4.0]
    let v = Simd[f64, 4].splat(2.0)
    v.store(&arr, 0usize)
}
"#,
        "immutable",
    );

    // @export with Simd rejected.
    expect_check_err(
        "export_simd",
        r#"
@export("bad_simd")
pub fn bad_simd(a: Simd[f64, 4]) -> Simd[f64, 4] { a }
fn main() {}
"#,
        "cannot be passed or returned across C ABI",
    );

    // extern "C" with Simd rejected.
    expect_check_err(
        "extern_simd",
        r#"
extern "C" fn c_simd(a: Simd[f64, 4]) -> f64
fn main() {}
"#,
        "cannot be passed or returned across C ABI",
    );

    // Comptime Simd rejected cleanly (no panic).
    expect_check_err(
        "comptime_simd",
        r#"
comptime let V: Simd[f64, 4] = Simd[f64, 4].splat(1.0)
fn main() {}
"#,
        "comptime",
    );

    // Formatting Simd without Show rejected cleanly (no panic).
    expect_check_err(
        "fmt_simd",
        r#"
fn main() {
    let v = Simd[f64, 4].splat(1.0)
    let _s = f"{v}".to_string()
}
"#,
        "Show",
    );
}

/// One rule for lanes, reductions and `par for`: the smaller one, a number before a NaN, and the first
/// one of two that are equal, which 0.0 and -0.0 are.
#[test]
fn float_min_and_max_have_one_rule() {
    let src = r#"
fn sign(x: f64) -> f64 { 1.0 / x }
fn same(a: f64, b: f64) -> bool { if a != a { b != b } else { a == b && (a != 0.0 || sign(a) == sign(b)) } }
fn low(a: f64, b: f64) -> f64 { if b < a || a != a { b } else { a } }
fn high(a: f64, b: f64) -> f64 { if b > a || a != a { b } else { a } }

fn pairs(xs: Slice[f64]) {
    for x in xs { for y in xs {
        let (a, b) = (Simd[f64, 4].splat(x), Simd[f64, 4].splat(y))
        let (c, d) = (Simd[f32, 8].splat(x.to_f32()), Simd[f32, 8].splat(y.to_f32()))
        assert(same(a.min(b).get(1), low(x, y)) && same(a.max(b).get(2), high(x, y)))
        assert(same(c.min(d).get(7).to_f64(), low(x, y)) && same(c.max(d).get(0).to_f64(), high(x, y)))
        assert(same(a.min_fast(b).get(3), if y < x { y } else { x }))
        assert(same(a.max_fast(b).get(0), if y > x { y } else { x }))
        assert(same(c.min_fast(d).get(5).to_f64(), if y < x { y } else { x }))
        assert(same(c.max_fast(d).get(4).to_f64(), if y > x { y } else { x }))
    } }
}

fn reductions(xs: Slice[f64]) {
    var h = 1u64
    for round in 0..4000 {
        var v = List[f64].filled(16, 0.0)
        // Few values, so that there are zeros, ties and vectors without any number.
        let kinds = (round.wrapping_to_u64() % 7u64 + 1u64).wrapping_to_usize()
        for i in 0..16 {
            h = h * 6364136223846793005u64 + 1442695040888963407u64
            v[i] = xs[checked (h >> 40u64).wrapping_to_usize() % kinds]
        }
        var f = List[f32].filled(16, 0.0f32)
        for i in 0..16 { f[i] = v[i].to_f32() }
        let (l2, h2) = in_order(v[..2])
        let (l4, h4) = in_order(v[..4])
        let (l8, h8) = in_order(v[..8])
        let (l16, h16) = in_order(v[..])
        let (a2, a4, a8) = (Simd[f64, 2].load(v[..], 0), Simd[f64, 4].load(v[..], 0), Simd[f64, 8].load(v[..], 0))
        assert(same(a2.reduce_min(), l2) && same(a2.reduce_max(), h2))
        assert(same(a4.reduce_min(), l4) && same(a4.reduce_max(), h4))
        assert(same(a8.reduce_min(), l8) && same(a8.reduce_max(), h8))
        let (b2, b4) = (Simd[f32, 2].load(f[..], 0), Simd[f32, 4].load(f[..], 0))
        let (b8, b16) = (Simd[f32, 8].load(f[..], 0), Simd[f32, 16].load(f[..], 0))
        assert(same(b2.reduce_min().to_f64(), l2) && same(b2.reduce_max().to_f64(), h2))
        assert(same(b4.reduce_min().to_f64(), l4) && same(b4.reduce_max().to_f64(), h4))
        assert(same(b8.reduce_min().to_f64(), l8) && same(b8.reduce_max().to_f64(), h8))
        assert(same(b16.reduce_min().to_f64(), l16) && same(b16.reduce_max().to_f64(), h16))
    }
}

fn in_order(xs: Slice[f64]) -> (f64, f64) {
    var (lo, hi) = (xs[checked 0], xs[checked 0])
    for x in xs { lo = low(lo, x)
        hi = high(hi, x) }
    (lo, hi)
}

fn main() {
    let io = BlockingIo.new()
    // Not constants: the compiler must not know them.
    let one = BlockingIo.new().args().len().to_f64()
    let nan = (one - one) / (one - one)
    var xs = List[f64].new()
    xs.push(nan)
    xs.push(one / 0.0)
    xs.push(-0.0 * one)
    xs.push(0.0 * one)
    xs.push(-one / 0.0)
    xs.push(one)
    xs.push(-2.0 * one)
    pairs(xs[..])
    reductions(xs[..])
    let lo = par for x in xs reduce(min: 5.0) { x }
    let hi = par for x in xs reduce(max: -5.0) { x }
    assert(lo == -one / 0.0 && hi == one / 0.0)
    io.println("one rule")
}
"#;
    with_temp_pado("min_rule", src, |src_path, exe_path| {
        let out = run_pado(&["build", src_path.to_str().unwrap(), "-o", exe_path.to_str().unwrap()]);
        assert!(out.status.success(), "build:\n{}", String::from_utf8_lossy(&out.stderr));
        let out = Command::new(exe_path).output().expect("run");
        let all = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && all.contains("one rule"), "{all}");
    });
    let src = "fn main() {\n    let a = Simd[i32, 4].splat(1i32)\n    let b = a.min_fast(a)\n}\n";
    expect_check_err("min_fast_int", src, "`Simd.min_fast` is for floats");
}

#[test]
fn simd_approx_recip_sqrt() {
    let src = r#"
fn check[comptime N: usize](x: f64) {
    let r = Simd[f64, N].splat(x).approx_recip_sqrt()
    let exact = 1.0 / sqrt(x)
    let err = ((r - Simd[f64, N].splat(exact)) / Simd[f64, N].splat(exact)).abs()
    assert(err.reduce_max() < 2.0e-10)
}
fn main() {
    var x = 1.2e-38
    while x < 3.3e38 {
        check[2](x)
        check[4](x)
        check[8](x)
        x *= 1.0137
    }
    let r = Simd[f64, 8].from(1.0, 4.0, 16.0, 64.0, 256.0, 1024.0, 4096.0, 16384.0).approx_recip_sqrt()
    let exact = Simd[f64, 8].from(1.0, 0.5, 0.25, 0.125, 0.0625, 0.03125, 0.015625, 0.0078125)
    assert((r - exact).abs().reduce_max() < 2.0e-10)
}
"#;
    with_temp_pado("approx_recip_sqrt", src, |src_path, _| {
        let out = run_pado(&["run", src_path.to_str().unwrap()]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    });
    expect_check_err(
        "approx_recip_sqrt_f32",
        "fn main() {\n    let _r = Simd[f32, 4].splat(1.0f32).approx_recip_sqrt()\n}\n",
        "`Simd.approx_recip_sqrt` requires the element type `f64`",
    );
}

#[test]
fn simd_approx_recip() {
    let src = r#"
fn check[comptime N: usize](x: f64) {
    let one = Simd[f64, N].splat(1.0)
    let v = Simd[f64, N].splat(x)
    assert((v.approx_recip() * v - one).abs().reduce_max() < 1.0e-10)
    assert(((-v).approx_recip() * v + one).abs().reduce_max() < 1.0e-10)
}
fn main() {
    var x = 1.2e-38
    while x < 8.5e37 {
        check[2](x)
        check[4](x)
        check[8](x)
        x *= 1.0137
    }
    check[4](8.5e37)
    let r = Simd[f64, 8].from(1.0, -2.0, 4.0, 8.0, 16.0, 32.0, -64.0, 128.0).approx_recip()
    let exact = Simd[f64, 8].from(1.0, -0.5, 0.25, 0.125, 0.0625, 0.03125, -0.015625, 0.0078125)
    assert((r - exact).abs().reduce_max() < 1.0e-10)
}
"#;
    with_temp_pado("approx_recip", src, |src_path, _| {
        let out = run_pado(&["run", src_path.to_str().unwrap()]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    });
    expect_check_err(
        "approx_recip_f32",
        "fn main() {\n    let _r = Simd[f32, 4].splat(1.0f32).approx_recip()\n}\n",
        "`Simd.approx_recip` requires the element type `f64`",
    );
}

#[test]
fn simd_bitcast_mul_high_pairs_and_saturating() {
    let src = r#"
fn clamp_i16(v: i32) -> i16 {
    if v < -32768i32 { -32768i16 } else if v > 32767i32 { 32767i16 } else { v.wrapping_to_i16() }
}

fn test_u16_mul_high[comptime N: usize]() {
    let edges: Array[u16, 8] = [0u16, 1u16, 2u16, 255u16, 256u16, 32767u16, 32768u16, 65535u16]
    var a_arr: Array[u16, N] = Array.filled(0u16)
    var b_arr: Array[u16, N] = Array.filled(0u16)
    for shift in 0usize..8usize {
        for i in 0usize..N {
            a_arr[i] = edges[checked i % 8usize]
            b_arr[i] = edges[checked (i + shift) % 8usize]
        }
        let got = Simd[u16, N].load(a_arr, 0usize).mul_high(Simd[u16, N].load(b_arr, 0usize))
        var out: Array[u16, N] = Array.filled(0u16)
        got.store(&out, 0usize)
        for i in 0usize..N {
            let want = ((a_arr[i].to_u32() * b_arr[i].to_u32()) >> 16u32).wrapping_to_u16()
            assert(out[i] == want)
        }
    }
}

fn test_i16_mul_high[comptime N: usize]() {
    let edges: Array[i16, 8] = [0i16, 1i16, -1i16, 256i16, -256i16, 32767i16, -32767i16, -32768i16]
    var a_arr: Array[i16, N] = Array.filled(0i16)
    var b_arr: Array[i16, N] = Array.filled(0i16)
    for shift in 0usize..8usize {
        for i in 0usize..N {
            a_arr[i] = edges[checked i % 8usize]
            b_arr[i] = edges[checked (i + shift) % 8usize]
        }
        let got = Simd[i16, N].load(a_arr, 0usize).mul_high(Simd[i16, N].load(b_arr, 0usize))
        var out: Array[i16, N] = Array.filled(0i16)
        got.store(&out, 0usize)
        for i in 0usize..N {
            let want = ((a_arr[i].to_i32() * b_arr[i].to_i32()) >> 16i32).wrapping_to_i16()
            assert(out[i] == want)
        }
    }
}

fn test_mul_add_pairs[comptime N: usize, comptime HALF: usize]() {
    let edges: Array[i16, 8] = [0i16, 1i16, -1i16, 1000i16, -1000i16, 32767i16, -32767i16, -32768i16]
    var a_arr: Array[i16, N] = Array.filled(0i16)
    var b_arr: Array[i16, N] = Array.filled(0i16)
    for shift in 0usize..8usize {
        for i in 0usize..N {
            a_arr[i] = edges[checked i % 8usize]
            b_arr[i] = edges[checked (i + shift) % 8usize]
        }
        let got = Simd[i16, N].load(a_arr, 0usize).mul_add_pairs(Simd[i16, N].load(b_arr, 0usize))
        var out: Array[i32, HALF] = Array.filled(0i32)
        got.store(&out, 0usize)
        for i in 0usize..HALF {
            let p0 = a_arr[checked 2usize * i].to_i32().wrapping_mul(b_arr[checked 2usize * i].to_i32())
            let p1 = a_arr[checked (2usize * i + 1usize)].to_i32().wrapping_mul(b_arr[checked (2usize * i + 1usize)].to_i32())
            assert(out[i] == p0.wrapping_add(p1))
        }
    }
}

fn test_saturating_mul_add_pairs[comptime N: usize, comptime HALF: usize]() {
    let u_edges: Array[u8, 8] = [0u8, 1u8, 2u8, 63u8, 127u8, 128u8, 254u8, 255u8]
    let i_edges: Array[i8, 8] = [0i8, 1i8, -1i8, 64i8, -64i8, 127i8, -127i8, -128i8]
    var a_arr: Array[u8, N] = Array.filled(0u8)
    var b_arr: Array[i8, N] = Array.filled(0i8)
    for shift in 0usize..8usize {
        for i in 0usize..N {
            a_arr[i] = u_edges[checked i % 8usize]
            b_arr[i] = i_edges[checked (i + shift) % 8usize]
        }
        let got = Simd[u8, N].load(a_arr, 0usize).saturating_mul_add_pairs(Simd[i8, N].load(b_arr, 0usize))
        var out: Array[i16, HALF] = Array.filled(0i16)
        got.store(&out, 0usize)
        for i in 0usize..HALF {
            let p0 = a_arr[checked 2usize * i].to_i32() * b_arr[checked 2usize * i].to_i32()
            let p1 = a_arr[checked (2usize * i + 1usize)].to_i32() * b_arr[checked (2usize * i + 1usize)].to_i32()
            assert(out[i] == clamp_i16(p0 + p1))
        }
    }
    // Explicit clamp overflow high (255*127 + 255*127 = 64770 -> 32767) and low (255*-128 + 255*-128 = -65280 -> -32768)
    let hi = Simd[u8, N].splat(255u8).saturating_mul_add_pairs(Simd[i8, N].splat(127i8))
    let lo = Simd[u8, N].splat(255u8).saturating_mul_add_pairs(Simd[i8, N].splat(-128i8))
    assert(hi.reduce_min() == 32767i16 && hi.reduce_max() == 32767i16)
    assert(lo.reduce_min() == -32768i16 && lo.reduce_max() == -32768i16)
}

fn test_saturating_u8[comptime N: usize]() {
    let edges: Array[u8, 8] = [0u8, 1u8, 2u8, 51u8, 127u8, 128u8, 254u8, 255u8]
    var a_arr: Array[u8, N] = Array.filled(0u8)
    var b_arr: Array[u8, N] = Array.filled(0u8)
    for shift in 0usize..8usize {
        for i in 0usize..N {
            a_arr[i] = edges[checked i % 8usize]
            b_arr[i] = edges[checked (i + shift) % 8usize]
        }
        let va = Simd[u8, N].load(a_arr, 0usize)
        let vb = Simd[u8, N].load(b_arr, 0usize)
        var add_out: Array[u8, N] = Array.filled(0u8)
        var sub_out: Array[u8, N] = Array.filled(0u8)
        va.saturating_add(vb).store(&add_out, 0usize)
        va.saturating_sub(vb).store(&sub_out, 0usize)
        for i in 0usize..N {
            let s = a_arr[i].to_u32() + b_arr[i].to_u32()
            let want_add = if s > 255u32 { 255u8 } else { s.wrapping_to_u8() }
            let want_sub = if a_arr[i] < b_arr[i] { 0u8 } else { a_arr[i] - b_arr[i] }
            assert(add_out[i] == want_add)
            assert(sub_out[i] == want_sub)
        }
    }
}

fn test_saturating_i8[comptime N: usize]() {
    let edges: Array[i8, 8] = [0i8, 1i8, -1i8, 64i8, -64i8, 127i8, -127i8, -128i8]
    var a_arr: Array[i8, N] = Array.filled(0i8)
    var b_arr: Array[i8, N] = Array.filled(0i8)
    for shift in 0usize..8usize {
        for i in 0usize..N {
            a_arr[i] = edges[checked i % 8usize]
            b_arr[i] = edges[checked (i + shift) % 8usize]
        }
        let va = Simd[i8, N].load(a_arr, 0usize)
        let vb = Simd[i8, N].load(b_arr, 0usize)
        var add_out: Array[i8, N] = Array.filled(0i8)
        var sub_out: Array[i8, N] = Array.filled(0i8)
        va.saturating_add(vb).store(&add_out, 0usize)
        va.saturating_sub(vb).store(&sub_out, 0usize)
        for i in 0usize..N {
            let sa = a_arr[i].to_i32() + b_arr[i].to_i32()
            let want_add = if sa > 127i32 { 127i8 } else if sa < -128i32 { -128i8 } else { sa.wrapping_to_i8() }
            let ss = a_arr[i].to_i32() - b_arr[i].to_i32()
            let want_sub = if ss > 127i32 { 127i8 } else if ss < -128i32 { -128i8 } else { ss.wrapping_to_i8() }
            assert(add_out[i] == want_add)
            assert(sub_out[i] == want_sub)
        }
    }
}

fn main() {
    // Bitcast roundtrips across 16-byte and 32-byte vectors
    var bytes32: Array[u8, 32] = Array.filled(0u8)
    for i in 0usize..32usize { bytes32[i] = (i * 7usize + 3usize).wrapping_to_u8() }
    let v32 = Simd[u8, 32].load(bytes32, 0usize)
    let r32 = v32.bitcast[u16]().bitcast[i32]().bitcast[u64]().bitcast[i8]().bitcast[u8]()
    var out32: Array[u8, 32] = Array.filled(0u8)
    r32.store(&out32, 0usize)
    for i in 0usize..32usize { assert(out32[i] == bytes32[i]) }
    assert(Simd[u32, 4].splat(0x0403_0201u32).bitcast[u8]().get(0) == 1u8)
    assert(Simd[u32, 4].splat(0x0403_0201u32).bitcast[u8]().get(3) == 4u8)
    assert(Simd[u32, 4].splat(0x0403_0201u32).bitcast[u16]().get(0) == 0x0201u16)
    assert(Simd[u32, 4].splat(0x0403_0201u32).bitcast[u16]().get(1) == 0x0403u16)

    // 16-byte and 32-byte vectors for all new ops
    test_u16_mul_high[8]()
    test_u16_mul_high[16]()
    test_i16_mul_high[8]()
    test_i16_mul_high[16]()
    test_mul_add_pairs[8, 4]()
    test_mul_add_pairs[16, 8]()
    test_saturating_mul_add_pairs[16, 8]()
    test_saturating_mul_add_pairs[32, 16]()
    test_saturating_u8[16]()
    test_saturating_u8[32]()
    test_saturating_i8[16]()
    test_saturating_i8[32]()

    // Saturating add/sub on 32-bit and 64-bit lanes
    assert(Simd[u32, 4].splat(0xFFFF_FFFFu32).saturating_add(Simd[u32, 4].splat(1u32)).get(0) == 0xFFFF_FFFFu32)
    assert(Simd[u32, 4].splat(0u32).saturating_sub(Simd[u32, 4].splat(1u32)).get(0) == 0u32)
    assert(Simd[i64, 4].splat(9223372036854775807i64).saturating_add(Simd[i64, 4].splat(1i64)).get(0) == 9223372036854775807i64)
}
"#;
    with_temp_pado("simd_new_ops", src, |src_path, _| {
        let out = run_pado(&["run", src_path.to_str().unwrap()]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    });
    expect_check_err(
        "mul_high_bad_elem",
        "fn main() {\n    let a = Simd[u32, 4].splat(1u32)\n    let _r = a.mul_high(a)\n}\n",
        "`Simd.mul_high` requires 16-bit integer lanes",
    );
    expect_check_err(
        "bitcast_bad_size",
        "fn main() {\n    let a = Simd[u8, 2].splat(1u8)\n    let _r = a.bitcast[u16]()\n}\n",
        "does not produce a valid lane count",
    );
    expect_check_err(
        "sat_add_float",
        "fn main() {\n    let a = Simd[f32, 4].splat(1.0f32)\n    let _r = a.saturating_add(a)\n}\n",
        "`Simd.saturating_add` requires an integer element type",
    );
}
