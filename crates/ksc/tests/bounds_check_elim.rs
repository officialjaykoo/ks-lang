//! Stage 3.6 guaranteed bounds-check elimination tests:
//! - Unoptimized LLVM IR assertions proving the compiler itself drops `llvm.trap`
//!   for proven patterns (before LLVM runs).
//! - Negative IR assertions proving unproven or resized-in-loop patterns KEEP `llvm.trap`.
//! - Runtime correctness and real out-of-range abort tests.

use std::path::PathBuf;
use std::process::Command;

fn defined_fn_names(ir: &str) -> Vec<&str> {
    let mut names = Vec::new();
    for line in ir.lines() {
        if !line.starts_with("define ") {
            continue;
        }
        if let Some(at) = line.find('@') {
            let after_at = &line[at + 1..];
            if let Some(lparen) = after_at.find('(') {
                names.push(after_at[..lparen].trim_matches('"'));
            }
        }
    }
    names
}

fn extract_fn_ir_opt<'a>(ir: &'a str, fn_name: &str) -> Option<&'a str> {
    let mut offset = 0usize;
    for line in ir.split_inclusive('\n') {
        if line.starts_with("define ")
            && let Some(at) = line.find('@')
            && let Some(lparen) = line[at + 1..].find('(')
        {
            let name = line[at + 1..at + 1 + lparen].trim_matches('"');
            if name == fn_name {
                let rest = &ir[offset..];
                let end = rest.find("\n}\n").map(|i| i + 3).unwrap_or(rest.len());
                return Some(&rest[..end]);
            }
        }
        offset += line.len();
    }
    None
}

fn extract_fn_ir<'a>(ir: &'a str, fn_name: &str) -> &'a str {
    extract_fn_ir_opt(ir, fn_name).unwrap_or_else(|| {
        panic!(
            "could not find `define ... @{fn_name}(` in emitted IR; defined functions: {:?}",
            defined_fn_names(ir)
        )
    })
}

fn find_fn_by_prefix<'a>(ir: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
    let name = defined_fn_names(ir)
        .into_iter()
        .find(|n| n.starts_with(prefix))?;
    Some((name, extract_fn_ir_opt(ir, name)?))
}

fn emit_unopt_ir(tag: &str, src: &str) -> String {
    let ast = ks_syntax::parse(src).expect("parse ks source");
    let hir = ks_sema::check_module(&ast).expect("sema check");
    ks_codegen::emit_unoptimized_ir(&ks_mir::lower_and_verify(&hir).expect("MIR"), tag).expect("emit unoptimized IR")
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
        acc += xs[checked i]
    }
    acc
}

fn keep_resized_pop(inout xs: List[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        let _ = xs.pop()
        acc += xs[checked i]
    }
    acc
}

fn keep_inout_call(inout xs: List[i64]) -> i64 {
    let n = xs.len()
    var acc: i64 = 0
    for i in 0usize..n {
        shrink_list(&xs)
        acc += xs[checked i]
    }
    acc
}

fn keep_while_mutated_idx(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    var i: usize = 0usize
    while i < xs.len() {
        i += 1usize
        acc += xs[checked i]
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
    io.println(f"{xs[checked idx]}".to_string().as_str())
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
        acc += xs[checked i]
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
    io.println(f"{s[checked idx]}".to_string().as_str())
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
                        let a_ik = a_s[checked a_row + k]
                        let b_row = k * n
                        let c_off = c_row + jj
                        let b_off = b_row + jj
                        for j in 0..bs {
                            c_band[checked c_off + j] += a_ik * b_s[checked b_off + j]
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

    // 1. Unoptimized IR: RyuJIT-style outermost-nest loop cloning must hoist ONE guard
    //    above `for li in 0..bs` (covering `a_s`, `c_band`, and `b_s` across `li`/`k`/`j`),
    //    with zero `llvm.trap` in `for.fast` and checked fallback retained in `for.slow`.
    let unopt_ir =
        ks_codegen::emit_unoptimized_ir(&ks_mir::lower_and_verify(&hir).expect("MIR"), "bce_matmul_unopt").expect("emit unopt IR");
    let (unopt_name, unopt_kernel) = find_fn_by_prefix(&unopt_ir, "__par_kernel_")
        .unwrap_or_else(|| {
            panic!(
                "could not find `__par_kernel_*` in unoptimized IR; defined functions: {:?}",
                defined_fn_names(&unopt_ir)
            )
        });
    assert_eq!(
        unopt_kernel.matches("for.fast:").count(),
        1,
        "expected exactly one hoisted `for.fast:` above the `li/k/j` nest inside `{unopt_name}`:\n{unopt_kernel}"
    );
    assert_eq!(
        unopt_kernel.matches("for.slow:").count(),
        1,
        "expected exactly one `for.slow:` fallback inside `{unopt_name}`:\n{unopt_kernel}"
    );
    assert!(
        unopt_kernel.contains("lv.guard"),
        "expected hoisted `lv.guard` inside `{unopt_name}`:\n{unopt_kernel}"
    );
    let fast_start = unopt_kernel.find("for.fast:").unwrap();
    let slow_start = unopt_kernel[fast_start..]
        .find("for.slow:")
        .map(|i| fast_start + i)
        .unwrap();
    assert!(
        !unopt_kernel[fast_start..slow_start].contains("llvm.trap"),
        "fast nest copy inside `{unopt_name}` must emit zero `llvm.trap`:\n{}",
        &unopt_kernel[fast_start..slow_start]
    );
    assert!(
        unopt_kernel[slow_start..].contains("llvm.trap"),
        "slow fallback nest inside `{unopt_name}` must retain `llvm.trap`"
    );

    // 2. Optimized O3 IR: assert vectorization inside the matmul kernel function itself
    //    (`__par_kernel_*`, or `__ks_par_chunk_*` if LLVM inlined the kernel into its
    //    non-reducing chunk trampoline — never anywhere in the module).
    let ir = ks_codegen::emit_ir_with_avx2_override(&ks_mir::lower_and_verify(&hir).expect("MIR"), "bce_matmul_vec", true)
        .expect("emit O3 IR for matmul kernel");
    let (opt_name, opt_kernel) = find_fn_by_prefix(&ir, "__par_kernel_")
        .or_else(|| find_fn_by_prefix(&ir, "__ks_par_chunk_"))
        .unwrap_or_else(|| {
            panic!(
                "could not find `__par_kernel_*` or `__ks_par_chunk_*` in O3 IR; defined functions: {:?}",
                defined_fn_names(&ir)
            )
        });
    let has_vec_fp = opt_kernel.lines().any(|line| {
        (line.contains("fmul ") || line.contains("fadd ") || line.contains("llvm.fmuladd.v"))
            && (line.contains("<4 x double>")
                || line.contains("<2 x double>")
                || line.contains("<8 x double>"))
    });
    assert!(
        has_vec_fp,
        "expected vectorized `<N x double>` fmul/fadd/fma inside `{opt_name}`:\n{opt_kernel}"
    );
}

#[test]
fn loop_versioning_standalone_row_axpy_guards_and_vectorizes() {
    let src = r#"
fn matmul_row_axpy(
    inout c_band: SliceMut[f64],
    b_s: Slice[f64],
    a_ik: f64,
    c_off: usize,
    b_off: usize,
    bs: usize,
) {
    for j in 0usize..bs {
        c_band[checked c_off + j] += a_ik * b_s[checked b_off + j]
    }
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let bs = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(64usize) } else { 64usize }
    let c_off = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(0usize) } else { 0usize }
    let b_off = if args.len() > 3usize { args[3usize].try_parse_usize().unwrap_or(0usize) } else { 0usize }
    var c = List[f64].filled(256usize, 1.0)
    let b = List[f64].filled(256usize, 2.0)
    var cm = c.as_slice_mut()
    matmul_row_axpy(&cm, b.as_slice(), 3.0, c_off, b_off, bs)
    io.println(f"{c[checked c_off]:.1}".to_string().as_str())
}
"#;
    let ast = ks_syntax::parse(src).expect("parse matmul_row_axpy");
    let hir = ks_sema::check_module(&ast).expect("sema matmul_row_axpy");

    // 1. Unoptimized IR: top-level innermost loop gets `lv.guard`, unchecked `for.fast`,
    //    and checked `for.slow`.
    let unopt_ir =
        ks_codegen::emit_unoptimized_ir(&ks_mir::lower_and_verify(&hir).expect("MIR"), "bce_axpy_unopt").expect("emit unopt IR");
    let fn_ir = extract_fn_ir(&unopt_ir, "matmul_row_axpy");
    assert!(
        fn_ir.contains("lv.guard") && fn_ir.contains("for.fast:") && fn_ir.contains("for.slow:"),
        "expected loop-versioning guard (`lv.guard`, `for.fast`, `for.slow`) inside `matmul_row_axpy`:\n{fn_ir}"
    );
    let fast_start = fn_ir.find("for.fast:").unwrap();
    let slow_start = fn_ir[fast_start..]
        .find("for.slow:")
        .map(|i| fast_start + i)
        .unwrap();
    assert!(
        !fn_ir[fast_start..slow_start].contains("llvm.trap"),
        "versioned fast loop inside `matmul_row_axpy` still emitted `llvm.trap`"
    );
    assert!(
        fn_ir[slow_start..].contains("llvm.trap"),
        "versioned slow fallback inside `matmul_row_axpy` must retain `llvm.trap`"
    );

    // 2. Optimized O3 IR: vectorizes inside `matmul_row_axpy` (or `__ks_main` / `main` if inlined).
    let opt_ir = ks_codegen::emit_ir_with_avx2_override(&ks_mir::lower_and_verify(&hir).expect("MIR"), "bce_axpy_vec", true)
        .expect("emit O3 IR");
    let (opt_name, opt_fn) = extract_fn_ir_opt(&opt_ir, "matmul_row_axpy")
        .map(|s| ("matmul_row_axpy", s))
        .or_else(|| extract_fn_ir_opt(&opt_ir, "__ks_main").map(|s| ("__ks_main", s)))
        .unwrap_or_else(|| ("main", extract_fn_ir(&opt_ir, "main")));
    let has_vec_fp = opt_fn.lines().any(|line| {
        (line.contains("fmul ") || line.contains("fadd ") || line.contains("llvm.fmuladd.v"))
            && (line.contains("<4 x double>")
                || line.contains("<2 x double>")
                || line.contains("<8 x double>"))
    });
    assert!(
        has_vec_fp,
        "expected vectorized `<N x double>` fmul/fadd/fma inside `{opt_name}`:\n{opt_fn}"
    );
}

#[test]
fn loop_versioning_guard_failure_traps_at_exact_element() {
    // `xs` has length 5, `k = 2`, `n = 5` -> guard `n <= len && k <= len - n` (`5 <= 5 && 2 <= 0`)
    // fails, so the checked fallback loop must run iterations j = 0, 1, 2 (indices 2, 3, 4),
    // write j = 3 to unbuffered stderr (`eprintln` -> raw OS `write(fd=2)` which survives
    // `llvm.trap`, unlike block-buffered C `printf` stdout on a pipe), and trap on `xs[5]`.
    let src = r#"
fn run_guarded(io: BlockingIo, s: Slice[i64], k: usize, n: usize) -> i64 {
    var acc: i64 = 0
    for j in 0usize..n {
        io.eprintln(f"{j}".to_string().as_str())
        acc += s[checked k + j]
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
    xs.push(50)

    let args = io.args()
    let k = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(2usize) } else { 2usize }
    let n = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(5usize) } else { 5usize }
    let acc = run_guarded(io, xs.as_slice(), k, n)
    io.println(f"done {acc}".to_string().as_str())
}
"#;
    // Confirm `run_guarded`'s loop actually IS versioned (so the runtime test exercises
    // the guard-failed slow fallback, not an unversioned loop).
    let unopt_ir = emit_unopt_ir("bce_lv_exact_trap_ir", src);
    let fn_ir = extract_fn_ir(&unopt_ir, "run_guarded");
    assert!(
        fn_ir.contains("for.fast:") && fn_ir.contains("for.slow:"),
        "expected `run_guarded` to be loop-versioned:\n{fn_ir}"
    );
    let fast_start = fn_ir.find("for.fast:").unwrap();
    let slow_start = fn_ir[fast_start..]
        .find("for.slow:")
        .map(|i| fast_start + i)
        .unwrap();
    assert!(
        !fn_ir[fast_start..slow_start].contains("llvm.trap"),
        "expected `run_guarded` fast loop to have zero `llvm.trap`"
    );

    let exe = compile_binary("bce_lv_exact_trap", src);

    // Guard passes (`k=1, n=4`, indices 1..5 in len 5): fast path runs and computes 20+30+40+50=140.
    let ok_out = Command::new(&exe)
        .args(["1", "4"])
        .output()
        .expect("run bce_lv_exact_trap (in-bounds)");
    assert!(
        ok_out.status.success(),
        "expected in-bounds call (k=1, n=4) to succeed, stderr:\n{}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&ok_out.stdout).trim(), "done 140");

    // Guard fails (`k=2, n=5`, index 5 OOB): slow path runs j=0..2, prints j=3, traps on s[5].
    let trap_out = Command::new(&exe)
        .args(["2", "5"])
        .output()
        .expect("run bce_lv_exact_trap (oob)");
    assert!(
        !trap_out.status.success(),
        "expected guard-failed versioned loop to trap at j=3, but it exited with {:?}",
        trap_out.status
    );
    let stderr = String::from_utf8_lossy(&trap_out.stderr).replace("\r\n", "\n");
    let (printed, stop) = stderr.trim().rsplit_once('\n').expect("lines");
    assert!(stop.ends_with(".ks:6:9: stopped: index 5 is out of bounds: the length is 5"), "{stderr}");
    assert_eq!(
        printed,
        "0\n1\n2\n3",
        "expected exact trap on j=3 (index 5) after running j=0..2, got stderr:\n{stderr}"
    );
}

#[test]
fn loop_versioning_skips_push_and_already_proven_loops() {
    let src = r#"
fn no_version_push(inout xs: List[i64], k: usize, n: usize) -> i64 {
    var acc: i64 = 0
    for j in 0usize..n {
        xs.push(j.wrapping_to_i64())
        acc += xs[checked k + j]
    }
    acc
}

fn no_version_already_proven(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    for j in 0usize..xs.len() {
        acc += xs[j]
    }
    acc
}

fn main() {
    var xs = List[i64].new()
    xs.push(1)
    xs.push(2)
    let _ = no_version_push(&xs, 0usize, 2usize)
    let _ = no_version_already_proven(xs.as_slice())
}
"#;
    let ir = emit_unopt_ir("bce_lv_skip", src);

    let push_ir = extract_fn_ir(&ir, "no_version_push");
    assert!(
        !push_ir.contains("for.fast:") && !push_ir.contains("for.slow:"),
        "loop that pushes to base must not be versioned:\n{push_ir}"
    );
    assert!(
        push_ir.contains("llvm.trap"),
        "loop that pushes to base must keep its bounds check:\n{push_ir}"
    );

    let proven_ir = extract_fn_ir(&ir, "no_version_already_proven");
    assert!(
        !proven_ir.contains("for.fast:") && !proven_ir.contains("for.slow:"),
        "already-proven loop must not be versioned:\n{proven_ir}"
    );
    assert!(
        !proven_ir.contains("llvm.trap"),
        "already-proven loop must emit zero traps:\n{proven_ir}"
    );
}

#[test]
fn println_output_flushed_on_bounds_trap_without_flushing_normal_println() {
    let src = r#"
fn normal_println_only(io: Io, s: Str) {
    io.println(s)
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    xs.push(30)
    xs.push(40)
    xs.push(50)

    let args = io.args()
    let k = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(2usize) } else { 2usize }
    let n = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(5usize) } else { 5usize }
    let s = xs.as_slice()
    var acc: i64 = 0
    for j in 0usize..n {
        io.println(f"{j}".to_string().as_str())
        acc += s[checked k + j]
    }
    normal_println_only(io, f"done {acc}".to_string().as_str())
}
"#;
    // 1. Normal `println` path must NOT call `fflush`.
    let unopt_ir = emit_unopt_ir("bce_trap_flush_ir", src);
    let normal_ir = extract_fn_ir(&unopt_ir, "normal_println_only__BlockingIo");
    assert!(
        !normal_ir.contains("@fflush("),
        "normal `println` path must not call `fflush`:\n{normal_ir}"
    );

    // 2. Piped `stdout` lines printed before an out-of-range index survive the trap.
    let exe = compile_binary("bce_trap_flush", src);
    let out = Command::new(&exe)
        .args(["2", "5"])
        .output()
        .expect("run bce_trap_flush");
    assert!(
        !out.status.success(),
        "expected out-of-range trap, but exited with {:?}",
        out.status
    );
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(
        stdout.trim(),
        "0\n1\n2\n3",
        "expected buffered `println` lines before trap to be flushed to piped stdout, got:\n{stdout}"
    );
}

#[test]
fn flush_before_trap_stays_outlined_cold_inaccessiblemem_in_opt_ir() {
    // Nested hot loop with unproven bounds checks (matmul-style): in optimized O3 IR,
    // no function for a stop other than `__ks_flush_before_trap` may call `@fflush` directly, and
    // `__ks_flush_before_trap` must carry `cold`, `noinline`, and `memory(inaccessiblemem: readwrite)`
    // so cold trap blocks never pessimize hot-loop alias analysis or vectorization.
    let src = r#"
fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(64usize) } else { 64usize }
    var c = List[f64].filled(n * n, 0.0)
    let b = List[f64].filled(n * n, 2.0)
    var cm = c.as_slice_mut()
    let bs_slice = b.as_slice()
    for k in 0usize..n {
        let b_off = k * n
        for j in 0usize..n {
            cm[checked j] += 1.5 * bs_slice[checked b_off + j]
        }
    }
    io.println(f"{c[checked 0usize]:.1}".to_string().as_str())
}
"#;
    let ast = ks_syntax::parse(src).expect("parse flush_before_trap kernel");
    let hir = ks_sema::check_module(&ast).expect("sema flush_before_trap kernel");
    let opt_ir = ks_codegen::emit_ir_with_avx2_override(&ks_mir::lower_and_verify(&hir).expect("MIR"), "bce_flush_trap_attr", true)
        .expect("emit O3 IR");

    let names = defined_fn_names(&opt_ir);
    for name in &names {
        // `print` to a console is not in a cold block.
        if ["__ks_flush_before_trap", "__io_print", "__io_println", "__io_put"].contains(name) {
            continue;
        }
        let fn_ir = extract_fn_ir(&opt_ir, name);
        assert!(
            !fn_ir.contains("@fflush("),
            "function `{name}` called `@fflush` directly in O3 IR (must go through `__ks_flush_before_trap`):\n{fn_ir}"
        );
    }

    let stop = opt_ir.lines().find(|l| l.contains("void @__ks_stop(") && l.starts_with("define")).expect("__ks_stop");
    let attributes = stop.rsplit_once('#').expect("attributes").1.split(' ').next().expect("a number");
    let attributes = opt_ir.lines().find(|l| l.starts_with(&format!("attributes #{attributes} "))).expect("a group");
    for want in ["cold", "noinline", "memory(inaccessiblemem: readwrite)"] {
        assert!(attributes.contains(want), "`__ks_stop` is not {want}: {attributes}");
    }

    let helper_ir = extract_fn_ir(&opt_ir, "__ks_flush_before_trap");
    assert!(
        helper_ir.contains("@fflush("),
        "expected `__ks_flush_before_trap` to call `@fflush`:\n{helper_ir}"
    );

    let header = helper_ir.lines().next().unwrap_or("");
    let attr_group_id = header
        .split_whitespace()
        .find(|tok| tok.starts_with('#') && tok[1..].chars().all(|c| c.is_ascii_digit()));
    let attr_text = if let Some(gid) = attr_group_id {
        let prefix = format!("attributes {gid} =");
        opt_ir
            .lines()
            .find(|l| l.starts_with(&prefix))
            .unwrap_or_else(|| {
                panic!("could not find `{prefix}` in O3 IR for header `{header}`")
            })
            .to_string()
    } else {
        header.to_string()
    };

    assert!(
        attr_text.contains("cold"),
        "expected `cold` attribute on `__ks_flush_before_trap`, got: {attr_text}"
    );
    assert!(
        attr_text.contains("noinline"),
        "expected `noinline` attribute on `__ks_flush_before_trap`, got: {attr_text}"
    );
    assert!(
        attr_text.contains("memory(inaccessiblemem: readwrite)"),
        "expected `memory(inaccessiblemem: readwrite)` on `__ks_flush_before_trap`, got: {attr_text}"
    );
}

#[test]
fn loop_nest_versioning_hoists_guard_above_outer_loop() {
    let src = r#"
fn nested_dot(a: Slice[i64], b: Slice[i64], rows: usize, cols: usize) -> i64 {
    var acc: i64 = 0
    for i in 0usize..rows {
        let row = i * cols
        for j in 0usize..cols {
            acc += a[checked row + j] * b[checked row + j]
        }
    }
    acc
}

fn main() {
    let io = BlockingIo.new()
    let a = List[i64].filled(12usize, 3)
    let b = List[i64].filled(12usize, 4)
    let r = nested_dot(a.as_slice(), b.as_slice(), 3usize, 4usize)
    io.println(f"{r}".to_string().as_str())
}
"#;
    let unopt_ir = emit_unopt_ir("bce_nest_hoist", src);
    let fn_ir = extract_fn_ir(&unopt_ir, "nested_dot");

    // Exactly one guard hoisted above `for i` (not duplicated inside `for i`).
    assert_eq!(
        fn_ir.matches("for.fast:").count(),
        1,
        "expected exactly one `for.fast:` above `for i` in `nested_dot`:\n{fn_ir}"
    );
    assert_eq!(
        fn_ir.matches("for.slow:").count(),
        1,
        "expected exactly one `for.slow:` in `nested_dot`:\n{fn_ir}"
    );
    assert!(
        fn_ir.contains("lv.guard")
            && fn_ir.contains("llvm.usub.with.overflow.i64")
            && fn_ir.contains("llvm.umul.with.overflow.i64")
            && fn_ir.contains("llvm.uadd.with.overflow.i64"),
        "expected overflow-safe pre-nest guard intrinsics in `nested_dot`:\n{fn_ir}"
    );
    let fast_start = fn_ir.find("for.fast:").unwrap();
    let slow_start = fn_ir[fast_start..]
        .find("for.slow:")
        .map(|i| fast_start + i)
        .unwrap();
    assert!(
        !fn_ir[fast_start..slow_start].contains("llvm.trap"),
        "versioned fast nest in `nested_dot` must have zero `llvm.trap`"
    );
    assert!(
        fn_ir[slow_start..].contains("llvm.trap"),
        "versioned slow fallback in `nested_dot` must retain `llvm.trap`"
    );

    let exe = compile_binary("bce_nest_hoist", src);
    let out = Command::new(&exe).output().expect("run bce_nest_hoist");
    assert!(
        out.status.success(),
        "bce_nest_hoist failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "144");
}

#[test]
fn loop_nest_versioning_slow_path_traps_at_exact_element() {
    let src = r#"
fn nested_sum(io: Io, s: Slice[i64], rows: usize, cols: usize) -> i64 {
    var acc: i64 = 0
    for i in 0usize..rows {
        let row = i * cols
        for j in 0usize..cols {
            io.println(f"{i},{j}".to_string().as_str())
            acc += s[checked row + j]
        }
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
    xs.push(50)

    let args = io.args()
    let rows = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(3usize) } else { 3usize }
    let cols = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(2usize) } else { 2usize }
    let acc = nested_sum(io, xs.as_slice(), rows, cols)
    io.println(f"done {acc}".to_string().as_str())
}
"#;
    // Confirm `nested_sum` actually gets outermost-nest versioning.
    let unopt_ir = emit_unopt_ir("bce_nest_exact_trap_ir", src);
    let fn_ir = extract_fn_ir(&unopt_ir, "nested_sum__BlockingIo");
    assert_eq!(
        fn_ir.matches("for.fast:").count(),
        1,
        "expected `nested_sum` to be nest-versioned:\n{fn_ir}"
    );
    let fast_start = fn_ir.find("for.fast:").unwrap();
    let slow_start = fn_ir[fast_start..]
        .find("for.slow:")
        .map(|i| fast_start + i)
        .unwrap();
    assert!(
        !fn_ir[fast_start..slow_start].contains("llvm.trap"),
        "expected `nested_sum` fast nest to have zero `llvm.trap`"
    );

    let exe = compile_binary("bce_nest_exact_trap", src);

    // Fast path (`rows=2, cols=2`, max index 3 < 5): computes 10+20+30+40=100.
    let ok_out = Command::new(&exe)
        .args(["2", "2"])
        .output()
        .expect("run bce_nest_exact_trap (in-bounds)");
    assert!(
        ok_out.status.success(),
        "expected in-bounds nest (2x2) to succeed, stderr:\n{}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    let ok_stdout = String::from_utf8_lossy(&ok_out.stdout).replace("\r\n", "\n");
    assert!(ok_stdout.trim().ends_with("done 100"), "got:\n{ok_stdout}");

    // Slow path (`rows=3, cols=2`, max index 5 == len 5): runs (0,0)..(2,0), prints (2,1), traps on s[5].
    let trap_out = Command::new(&exe)
        .args(["3", "2"])
        .output()
        .expect("run bce_nest_exact_trap (oob)");
    assert!(
        !trap_out.status.success(),
        "expected guard-failed nest to trap at (2,1), exited with {:?}",
        trap_out.status
    );
    let stdout = String::from_utf8_lossy(&trap_out.stdout).replace("\r\n", "\n");
    assert_eq!(
        stdout.trim(),
        "0,0\n0,1\n1,0\n1,1\n2,0\n2,1",
        "expected exact trap at (2,1) (index 5), got stdout:\n{stdout}"
    );
}

#[test]
fn loop_nest_versioning_skips_mutated_bounds_and_resized_containers() {
    let src = r#"
fn nest_mutated_inner_bound(xs: Slice[i64], n: usize) -> i64 {
    var acc: i64 = 0
    var m: usize = 1usize
    for i in 0usize..n {
        m += 1usize
        for j in 0usize..m {
            acc += xs[checked j]
        }
    }
    acc
}

fn nest_resized_container(inout xs: List[i64], rows: usize, cols: usize) -> i64 {
    var acc: i64 = 0
    for i in 0usize..rows {
        for j in 0usize..cols {
            let _ = xs.pop()
            acc += xs[checked i * cols + j]
        }
    }
    acc
}

fn main() {
    var xs = List[i64].filled(16usize, 1)
    let _ = nest_mutated_inner_bound(xs.as_slice(), 3usize)
    let _ = nest_resized_container(&xs, 2usize, 2usize)
}
"#;
    let ir = emit_unopt_ir("bce_nest_skip", src);

    for fn_name in ["nest_mutated_inner_bound", "nest_resized_container"] {
        let fn_ir = extract_fn_ir(&ir, fn_name);
        assert!(
            !fn_ir.contains("for.fast:") && !fn_ir.contains("for.slow:"),
            "`{fn_name}` must not be versioned when inner bound or container length mutates:\n{fn_ir}"
        );
        assert!(
            fn_ir.contains("llvm.trap"),
            "`{fn_name}` must retain its bounds checks:\n{fn_ir}"
        );
    }
}

/// The length of a list in a tuple is followed like that of a list in a struct.
#[test]
fn lists_in_tuples_are_proven() {
    let bin = compile_binary(
        "bce_tuple_lists",
        r#"
type W { t: (i64, List[i64]), n: i64 }
@cold
fn a(v: (i64, List[i64])) -> i64 { var s = v.0
    for e in v.1 { s += e }
    s }
@cold
fn b(v: (List[String], (i64, List[i64]))) -> i64 {
    var s = 0
    for e in v.1.1 { s = s * 10 + e }
    for t in v.0 { s = s * 10 + t.byte_len().wrapping_to_i64() }
    s
}
@cold
fn c(inout v: (i64, List[i64])) -> i64 {
    var s = 0
    for i in 0..v.1.len() { v.0 += v.1[i]
        v.1[i] = 1
        s += v.1[i] }
    s + v.0
}
@cold
fn d(w: W) -> i64 { var s = 0
    for e in w.t.1 { s += e * w.n }
    s }
@cold
fn e(n: i64) -> i64 {
    var l: List[i64] = List.new()
    for i in 0..n { l.push(i) }
    let t = (l, n)
    let u = t
    var s = 0
    for i in 0..u.0.len() { s += u.0[i] }
    let (x, y) = u
    for i in 0..x.len() { s += x[i] * y }
    s
}
fn main() {
    let v = (1, list([1, 2, 3][..]))
    var w = (0, list([4, 5][..]))
    let z = (strs(), (0, list([7, 8][..])))
    let q = W(t: (0, list([1, 2][..])), n: 3)
    let r = c(&w)
    BlockingIo.new().println(f"{a(v)} {b(z)} {r} {d(q)} {e(4)}")
}
fn list(xs: Slice[i64]) -> List[i64] { var l: List[i64] = List.new()
    for x in xs { l.push(x) }
    l }
fn strs() -> List[String] { var l: List[String] = List.new()
    l.push("a".to_string())
    l }
"#,
    );
    let out = Command::new(&bin).output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "7 781 11 9 30");
}

/// What changes the list, the tuple, or which list it is ends what was known about its length.
/// Without `checked`, so each range is proven; and the program knows what comes out.
const TEXT_RANGES: &str = r#"
type Part { name: String, view: Str, from: usize }
fn head(s: Str) -> Str { if s.byte_len() >= 3 { s[0..3] } else { "" } }
fn first(s: Str) -> Str { if s.is_empty() { "-" } else { s[..1] } }
fn within(s: Str, a: usize, b: usize) -> Str { if a <= b && b <= s.byte_len() { s[a..b] } else { "" } }
fn twice(s: Str, n: usize) -> Str {
    if n > s.byte_len() { return "" }
    let t = s[n..]
    if t.byte_len() >= 2 { t[..2] } else { t[..] }
}
fn bytes(s: Str) -> i64 {
    var n = 0
    let b = s.as_bytes()
    for i in 0..s.byte_len() { n += b[i].to_i64() }
    if b.len() >= 2 { n += s[..2].byte_len().wrapping_to_i64() }
    n
}
fn literal() -> Str { let s = "hello"
    s[1..4] }
fn constant() -> Str { "hello"[1..5] }
fn owned(s: String) -> Str { if s.byte_len() >= 3 { s[1..3] } else { s[..] } }
fn owned_bytes(s: String, i: usize) -> u8 { if i < s.byte_len() { s.as_bytes()[i] } else { 0u8 } }
fn field(p: Part) -> usize {
    var n = 0usize
    if p.name.byte_len() >= 2 { n += p.name[..2].byte_len() }
    if p.from <= p.view.byte_len() { n += p.view[p.from..].byte_len() }
    n
}
fn upper(inout s: String) -> usize {
    if s.byte_len() < 2 { return 0 }
    s.uppercase()
    s[..2].byte_len()
}
fn copied(s: Str) -> String {
    let t = s.to_string()
    if s.byte_len() >= 2 { t[..2].to_string() } else { t }
}
fn again(inout s: String) -> usize {
    s.push_str("abc")
    if s.byte_len() < 3 { return 0 }
    let a = s[..3].byte_len()
    s.clear()
    a + s[0..0].byte_len()
}
fn scan(s: Str) -> usize {
    var n = 0usize
    var i: usize = 0
    while i < s.byte_len() { n += s[i..].byte_len() + s[..i].byte_len() + s[i..i + 1].byte_len()
        i += 1 }
    n
}
fn trimmed(s: Str) -> Str { var t = s
    while t.byte_len() > 1 { t = t[..t.byte_len() - 1] }
    t }
fn main() {
    assert(head("abcd") == "abc" && head("ab") == "" && first("") == "-" && first("xy") == "x")
    assert(within("hello", 1, 3) == "el" && within("hello", 3, 1) == "" && within("hello", 2, 9) == "" && within("", 0, 0) == "")
    assert(twice("abcdef", 3) == "de" && twice("abcd", 3) == "d" && twice("ab", 3) == "" && twice("ab", 2) == "")
    assert(bytes("ab") == 197 && literal() == "ell" && constant() == "ello")
    let s = "hey".to_string()
    assert(owned(s) == "ey" && owned_bytes(s, 1) == 101u8 && owned_bytes(s, 3) == 0u8)
    assert(field(Part(name: "abc".to_string(), view: "xyz", from: 1)) == 4 && field(Part(name: String.new(), view: "", from: 1)) == 0)
    var u = "abc".to_string()
    assert(upper(&u) == 2 && u.as_str() == "ABC" && again(&u) == 3 && u.is_empty())
    assert(copied("abc").as_str() == "ab" && copied("a").as_str() == "a" && scan("abc") == 12 && trimmed("abc") == "a")
}
"#;

#[test]
fn ranges_of_text_are_proven() {
    let ir = emit_unopt_ir("bce_text_ranges", TEXT_RANGES);
    assert!(!extract_fn_ir(&ir, "within").contains("slice.oob") && extract_fn_ir(&ir, "within").contains("utf8.chk"));
    let out = Command::new(compile_binary("bce_text_ranges", TEXT_RANGES)).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn ranges_of_text_that_may_be_too_long_are_not_proven() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("bce_text_not_proven");
    std::fs::create_dir_all(&dir).unwrap();
    let cases = r#"
fn pushed(inout s: String) -> Str { if s.byte_len() >= 3 { s.push('x') }
    s[..3] }
---
fn cleared(inout s: String) -> usize { if s.byte_len() < 3 { return 0 }
    s.clear()
    s[..3].byte_len() }
---
fn truncated(inout s: String, n: usize) -> usize { if s.byte_len() < 3 { return 0 }
    s.truncate(n)
    s[..3].byte_len() }
---
fn called(inout s: String) -> usize { if s.byte_len() < 3 { return 0 }
    fill(&s)
    s[..3].byte_len() }
---
fn other(s: Str, t: Str) -> Str { if s.byte_len() >= 3 { t[..3] } else { "" } }
---
fn replaced(s: Str, t: Str) -> Str { var u = s
    if u.byte_len() < 3 { return "" }
    u = t
    u[..3] }
---
fn field_changed(inout p: Part) -> usize { if p.name.byte_len() < 3 { return 0 }
    p.name = String.new()
    p.name[..3].byte_len() }
---
fn whole_changed(inout p: Part) -> usize { if p.view.byte_len() < 3 { return 0 }
    p = Part(name: String.new(), view: "", from: 0)
    p.view[..3].byte_len() }
---
fn other_field(p: Part) -> usize { if p.view.byte_len() < 3 { return 0 }
    p.name[..3].byte_len() }
---
fn swapped(inout a: String, inout b: String) -> usize { if a.byte_len() < 3 { return 0 }
    swap(&a, &b)
    a[..3].byte_len() }
---
fn empty(s: Str) -> Str { if s.is_empty() { s[..1] } else { "" } }
---
fn not_empty(s: Str) -> Str { if s.is_empty() { "" } else { s[..2] } }
---
fn too_long() -> Str { "abc"[..4] }
---
fn backwards(s: Str, a: usize, b: usize) -> Str { if a <= s.byte_len() && b <= s.byte_len() { s[a..b] } else { "" } }
---
fn wraps(s: Str, i: usize) -> Str { if i + 2 <= s.byte_len() { s[i..i + 2] } else { "" } }
---
fn chars(s: Str) -> Str { if s.count_chars() >= 3 { s[..3] } else { "" } }
---
fn part(s: Str) -> Str { if s.byte_len() < 3 { return "" }
    let t = s[1..]
    t[..3] }
---
fn merged(s: Str, k: bool) -> Str { var t = s
    let n = t.byte_len()
    if k { t = "" }
    t[..n] }
---
fn looped(inout s: String) -> usize { var n = 0usize
    for i in 0..s.byte_len() { n += s[i..].byte_len()
        s.clear() }
    n }
"#;
    for (i, case) in cases.split("---").enumerate() {
        let path = dir.join(format!("{i}.ks"));
        let src = format!("type Part {{ name: String, view: Str, from: usize }}\n@cold\nfn fill(inout s: String) {{ s.truncate(1) }}\n{case}\nfn main() {{ }}\n");
        std::fs::write(&path, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_ksc")).arg("check").arg(&path).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && stderr.contains("E0046") && stderr.matches("Error").count() == 1, "{case}: {stderr}");
    }
}

#[test]
fn a_proven_range_of_text_still_stops_inside_a_character() {
    let src = r#"
fn head(s: Str) -> Str { if s.byte_len() >= 2 { s[..2] } else { "" } }
fn main() {
    let io = BlockingIo.new()
    io.println(head("abc"))
    io.println(head("aéb"))
    io.println("not here")
}
"#;
    let out = Command::new(compile_binary("bce_text_cut", src)).output().unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!out.status.success() && stdout.trim() == "ab" && stderr.contains("inside a character"), "{stdout}{stderr}");
}

#[test]
fn lists_in_tuples_that_change_are_not_proven() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("bce_tuple_changes");
    std::fs::create_dir_all(&dir).unwrap();
    for (case, src) in [
        (
            "callpart",
            r#"
@cold
fn h(inout l: List[i64]) { l.clear() }
fn f(inout v: (i64, List[i64])) -> i64 { var s = 0
    for i in 0..v.1.len() { s += v.1[i]
        h(&v.1) }
    s }
fn main() { }
"#,
        ),
        (
            "ifmerge",
            r#"
fn f(w: List[i64], k: bool) -> i64 { var t = (w.clone(), 1)
    let n = t.0.len()
    if k { t = (List.new(), 1) }
    var s = 0
    for i in 0..n { s += t.0[i] }
    s }
fn main() { }
"#,
        ),
        (
            "pop",
            r#"
fn f(inout v: (i64, List[i64])) -> i64 { var s = 0
    for i in 0..v.1.len() { s += v.1[i]
        let _ = v.1.pop() }
    s }
fn main() { }
"#,
        ),
        (
            "destruct",
            r#"
fn f(w: List[i64]) -> i64 { var t = (w.clone(), w.clone())
    t.1.clear()
    let (a, b) = t
    var s = 0
    for i in 0..a.len() { s += b[i] }
    s }
fn main() { }
"#,
        ),
        (
            "lenself",
            r#"
fn f(inout v: (usize, List[i64])) -> i64 { v.0 = v.1.len()
    var s = 0
    v.1.clear()
    for i in 0..v.0 { s += v.1[i] }
    s }
fn main() { }
"#,
        ),
        (
            "samelen",
            r#"
fn f(a: List[i64], b: List[i64]) -> i64 { var t = (a.clone(), b.clone())
    var s = 0
    for i in 0..t.0.len() { s += t.1[i] }
    s }
fn main() { }
"#,
        ),
        (
            "swaplists",
            r#"
fn f(a: List[i64], b: List[i64]) -> i64 { let t = (a.clone(), b.clone())
    let u = (t.1.clone(), t.0.clone())
    var s = 0
    for i in 0..a.len() { s += u.0[i] }
    s }
fn main() { }
"#,
        ),
        (
            "matcharm",
            r#"
fn f(w: List[i64], k: i64) -> i64 { var t = (w.clone(), 1)
    let n = t.0.len()
    match k { 0 => { t.0.clear() }, _ => { } }
    var s = 0
    for i in 0..n { s += t.0[i] }
    s }
fn main() { }
"#,
        ),
        (
            "break",
            r#"
fn f(w: List[i64], k: i64) -> i64 { var t = (w.clone(), 1)
    let n = t.0.len()
    loop { t.0 = List.new()
        break }
    var s = 0
    for i in 0..n { s += t.0[i] }
    s }
fn main() { }
"#,
        ),
        (
            "clear",
            r#"
fn f(inout v: (i64, List[i64])) -> i64 { var s = 0
    for i in 0..v.1.len() { s += v.1[i]
        v.1.clear() }
    s }
fn main() { }
"#,
        ),
        (
            "part",
            r#"
fn f(inout v: (i64, List[i64]), w: List[i64]) -> i64 { var s = 0
    for i in 0..v.1.len() { s += v.1[i]
        v.1 = w.clone() }
    s }
fn main() { }
"#,
        ),
        (
            "whole",
            r#"
fn f(inout v: (i64, List[i64]), w: List[i64]) -> i64 { var s = 0
    for i in 0..v.1.len() { s += v.1[i]
        v = (0, w.clone()) }
    s }
fn main() { }
"#,
        ),
        (
            "inner",
            r#"
fn f(w: List[i64]) -> i64 { var t = ((w.clone(), 1), 1)
    var s = 0
    for i in 0..t.0.0.len() { s += t.0.0[i]
        t.0 = (List.new(), 2) }
    s }
fn main() { }
"#,
        ),
        (
            "swap",
            r#"
fn f(inout v: (List[i64], List[i64])) -> i64 { var s = 0
    let n = v.0.len()
    swap(&v.0, &v.1)
    for i in 0..n { s += v.0[i] }
    s }
fn main() { }
"#,
        ),
        (
            "push",
            r#"
fn f(inout v: (i64, List[i64])) {
    for e in v.1 {
        v.1.push(e)
    }
}
fn main() {}
"#,
        ),
    ] {
        let path = dir.join(format!("{case}.ks"));
        std::fs::write(&path, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_ksc")).arg("check").arg(&path).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        let code = if case == "push" { "E0041" } else { "E0046" };
        assert!(!out.status.success() && stderr.contains(code), "{case}: {stderr}");
    }
}
