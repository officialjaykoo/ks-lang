//! Stage 3.6 guaranteed bounds-check elimination tests:
//! - Unoptimized LLVM IR assertions proving the compiler itself drops `llvm.trap`
//!   for proven patterns (before LLVM runs).
//! - Negative IR assertions proving unproven or resized-in-loop patterns KEEP `llvm.trap`.
//! - Runtime correctness and real out-of-range abort tests.

use std::path::PathBuf;
use std::process::Command;

fn extract_fn_ir<'a>(ir: &'a str, fn_name: &str) -> &'a str {
    let needle = format!("@{fn_name}(");
    let start = ir
        .find(&needle)
        .unwrap_or_else(|| panic!("could not find {needle} in emitted IR"));
    let def_start = ir[..start].rfind("define ").unwrap_or(start);
    let rest = &ir[def_start..];
    let end = rest.find("\n}\n").map(|i| i + 3).unwrap_or(rest.len());
    &rest[..end]
}

fn emit_unopt_ir(tag: &str, src: &str) -> String {
    let ast = ks_syntax::parse(src).expect("parse ks source");
    let hir = ks_sema::check_module(&ast).expect("sema check");
    ks_codegen::emit_unoptimized_ir(&hir, tag).expect("emit unoptimized IR")
}

fn compile_binary(tag: &str, src: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(tag);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join(format!("{tag}.ks"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&ks_file, src).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args([
            "build",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build");
    assert!(
        out.status.success(),
        "ksc build failed for {tag}:\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe_file
}

#[test]
fn proven_bounds_patterns_emit_zero_traps_and_run_correctly() {
    let src = r#"
@soa
type Body {
    x: f64,
    y: f64,
}

fn bce_list_len(xs: List[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        acc += xs[i]
    }
    acc
}

fn bce_list_subrange(xs: List[i64], a: usize) -> i64 {
    var acc: i64 = 0
    for i in a..xs.len() {
        acc += xs[i]
    }
    acc
}

fn bce_slice_mut_len(inout s: SliceMut[i64], scale: i64) -> i64 {
    var acc: i64 = 0
    for i in 0usize..s.len() {
        s[i] = s[i] * scale
        acc += s[i]
    }
    acc
}

fn bce_guarded_if_bound(xs: Slice[i64], a: usize, b: usize) -> i64 {
    var acc: i64 = 0
    if b <= xs.len() {
        for i in a..b {
            acc += xs[i]
        }
    }
    acc
}

fn bce_early_exit_bound(xs: Slice[i64], a: usize, b: usize) -> i64 {
    if b > xs.len() {
        return -1
    }
    var acc: i64 = 0
    for i in a..b {
        acc += xs[i]
    }
    acc
}

fn bce_dominating_if_idx(xs: Slice[i64], idx: usize) -> i64 {
    if idx < xs.len() {
        return xs[idx]
    }
    0
}

fn bce_while_len(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    var i: usize = 0usize
    while i < xs.len() {
        acc += xs[i]
        i += 1usize
    }
    acc
}

fn bce_let_len_alias(xs: List[i64]) -> i64 {
    let n = xs.len()
    var acc: i64 = 0
    for i in 0usize..n {
        acc += xs[i]
    }
    acc
}

fn bce_array_comptime_n(a: Array[i64, 8], n: usize) -> i64 {
    var acc: i64 = 0
    for i in 0usize..8usize {
        acc += a[i]
    }
    if n <= 8usize {
        for j in 0usize..n {
            acc += a[j]
        }
    }
    acc
}

fn bce_soa_list_len(inout ps: List[Body]) -> f64 {
    var acc: f64 = 0.0
    for i in 0usize..ps.len() {
        ps[i].x += 1.0
        acc += ps[i].x + ps[i].y
    }
    acc
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    xs.push(30)
    xs.push(40)

    let r1 = bce_list_len(xs)
    let r2 = bce_list_subrange(xs, 1usize)
    let r3 = bce_guarded_if_bound(xs.as_slice(), 1usize, 3usize)
    let r4 = bce_early_exit_bound(xs.as_slice(), 0usize, 2usize)
    let r5 = bce_dominating_if_idx(xs.as_slice(), 2usize)
    let r6 = bce_while_len(xs.as_slice())
    let r7 = bce_let_len_alias(xs)

    var sm = xs.as_slice_mut()
    let r8 = bce_slice_mut_len(&sm, 2)

    var arr: Array[i64, 8] = [1, 2, 3, 4, 5, 6, 7, 8]
    let r9 = bce_array_comptime_n(arr, 4usize)

    var ps = List[Body].new()
    ps.push(Body(x: 1.0, y: 2.0))
    ps.push(Body(x: 3.0, y: 4.0))
    let r10 = bce_soa_list_len(&ps)

    io.println(f"{r1} {r2} {r3} {r4} {r5} {r6} {r7} {r8} {r9} {r10:.1}".to_string().as_str())
}
"#;
    let ir = emit_unopt_ir("bce_proven", src);

    let mut failures = Vec::new();
    for fn_name in [
        "bce_list_len",
        "bce_list_subrange",
        "bce_slice_mut_len",
        "bce_guarded_if_bound",
        "bce_early_exit_bound",
        "bce_dominating_if_idx",
        "bce_while_len",
        "bce_let_len_alias",
        "bce_array_comptime_n",
        "bce_soa_list_len",
    ] {
        let fn_ir = extract_fn_ir(&ir, fn_name);
        let traps = fn_ir.matches("llvm.trap").count();
        if traps > 0 {
            failures.push(format!("{fn_name}: {traps} trap(s) still present"));
        }
    }
    assert!(
        failures.is_empty(),
        "proven functions still emitted `llvm.trap`:\n  {}",
        failures.join("\n  ")
    );

    let exe = compile_binary("bce_proven", src);
    let run = Command::new(&exe).output().expect("run bce_proven");
    assert!(
        run.status.success(),
        "bce_proven failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    // r1=100, r2=90, r3=50, r4=30, r5=30, r6=100, r7=100, r8=200, r9=36+10=46, r10=4.0+8.0=12.0
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        "100 90 50 30 30 100 100 200 46 12.0"
    );
}

#[test]
fn unproven_and_resized_patterns_must_keep_bounds_checks() {
    let src = r#"
fn shrink_list(inout xs: List[i64]) {
    let _ = xs.pop()
}

fn keep_unknown_bound(xs: Slice[i64], n: usize) -> i64 {
    var acc: i64 = 0
    for i in 0usize..n {
        acc += xs[i]
    }
    acc
}

fn keep_resized_pop(inout xs: List[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        let _ = xs.pop()
        acc += xs[i]
    }
    acc
}

fn keep_inout_call(inout xs: List[i64]) -> i64 {
    let n = xs.len()
    var acc: i64 = 0
    for i in 0usize..n {
        shrink_list(&xs)
        acc += xs[i]
    }
    acc
}

fn keep_while_mutated_idx(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    var i: usize = 0usize
    while i < xs.len() {
        i += 1usize
        acc += xs[i]
    }
    acc
}

fn main() {
    var xs = List[i64].new()
    xs.push(1)
    xs.push(2)
    let _ = keep_unknown_bound(xs.as_slice(), 1usize)
    let _ = keep_resized_pop(&xs)
    let _ = keep_inout_call(&xs)
    let _ = keep_while_mutated_idx(xs.as_slice())
}
"#;
    let ir = emit_unopt_ir("bce_keep", src);

    let mut missing = Vec::new();
    for fn_name in [
        "keep_unknown_bound",
        "keep_resized_pop",
        "keep_inout_call",
        "keep_while_mutated_idx",
    ] {
        let fn_ir = extract_fn_ir(&ir, fn_name);
        if !fn_ir.contains("llvm.trap") {
            missing.push(fn_name);
        }
    }
    assert!(
        missing.is_empty(),
        "unsafe/unproven functions dropped `llvm.trap` unexpectedly: {:?}",
        missing
    );
}

#[test]
fn out_of_range_indexing_still_panics_at_runtime() {
    let cases = [
        (
            "bce_oob_list",
            r#"
fn main() {
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    let io = BlockingIo.new()
    let args = io.args()
    let idx = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(5usize) } else { 5usize }
    io.println(f"{xs[idx]}".to_string().as_str())
}
"#,
        ),
        (
            "bce_oob_resized_in_loop",
            r#"
fn main() {
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        let _ = xs.pop()
        acc += xs[i]
    }
    BlockingIo.new().println(f"{acc}".to_string().as_str())
}
"#,
        ),
        (
            "bce_oob_slice",
            r#"
fn main() {
    var xs = List[i64].new()
    xs.push(10)
    let s = xs.as_slice()
    let io = BlockingIo.new()
    let args = io.args()
    let idx = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(1usize) } else { 1usize }
    io.println(f"{s[idx]}".to_string().as_str())
}
"#,
        ),
    ];

    for (tag, src) in cases {
        let exe = compile_binary(tag, src);
        let out = Command::new(&exe).output().expect("run oob binary");
        assert!(
            !out.status.success(),
            "expected `{tag}` to abort on out-of-range index, but it exited with {:?}",
            out.status
        );
    }
}

#[test]
fn matmul_style_par_kernel_vectorizes_inner_loop() {
    let src = r#"
fn main() {
    let n: usize = 128usize
    let bs: usize = 64usize
    var a = List[f64].filled(n * n, 1.5)
    var b = List[f64].filled(n * n, 2.0)
    var c = List[f64].filled(n * n, 0.0)
    let a_s = a.as_slice()
    let b_s = b.as_slice()
    let band_stride = bs * n

    par for(grain: 1) (bi, c_band) in c.chunks_mut(band_stride) {
        let ii = bi * bs
        var kk: usize = 0usize
        while kk < n {
            var jj: usize = 0usize
            while jj < n {
                for li in 0..bs {
                    let a_row = (ii + li) * n
                    let c_row = li * n
                    for k in kk..(kk + bs) {
                        let a_ik = a_s[a_row + k]
                        let b_row = k * n
                        let c_off = c_row + jj
                        let b_off = b_row + jj
                        for j in 0..bs {
                            c_band[c_off + j] += a_ik * b_s[b_off + j]
                        }
                    }
                }
                jj += bs
            }
            kk += bs
        }
    }

    BlockingIo.new().println(f"{c[0usize]:.1}".to_string().as_str())
}
"#;
    let ast = ks_syntax::parse(src).expect("parse matmul kernel");
    let hir = ks_sema::check_module(&ast).expect("sema matmul kernel");
    let ir = ks_codegen::emit_ir_with_avx2_override(&hir, "bce_matmul_vec", true)
        .expect("emit O3 IR for matmul kernel");

    let has_vec_fp = ir.lines().any(|line| {
        (line.contains("fmul ") || line.contains("fadd ") || line.contains("llvm.fmuladd.v"))
            && (line.contains("<4 x double>")
                || line.contains("<2 x double>")
                || line.contains("<8 x double>"))
    });
    assert!(
        has_vec_fp,
        "expected vectorized `<N x double>` fmul/fadd/fma in emitted O3 IR for matmul-style kernel"
    );
}
