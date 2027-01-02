use std::path::PathBuf;
use std::process::Command;

fn normalize_ir_line(line: &str) -> String {
    let mut s = line.to_string();
    for prefix in [", !dbg !", " !dbg !"] {
        while let Some(pos) = s.find(prefix) {
            let rest = &s[pos + prefix.len()..];
            let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            s.replace_range(pos..pos + prefix.len() + digits, "");
        }
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'!' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            out.push_str("!N");
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

fn extract_stripped_fn_body(ir: &str, fn_name: &str, build_label: &str) -> Vec<String> {
    let needle = format!("@{fn_name}(");
    let mut in_fn = false;
    let mut lines = Vec::new();
    for line in ir.lines() {
        if !in_fn && line.starts_with("define ") && line.contains(&needle) {
            in_fn = true;
            lines.push(normalize_ir_line(line));
            continue;
        }
        if in_fn {
            let trimmed = line.trim_start();
            if trimmed.starts_with("#dbg_") {
                continue;
            }
            lines.push(normalize_ir_line(line));
            if line == "}" {
                break;
            }
        }
    }
    assert!(
        !lines.is_empty(),
        "expected `@{fn_name}` definition in {build_label} LLVM IR"
    );
    lines
}

fn has_passed_remark(stderr: &str) -> bool {
    for line in stderr.lines() {
        let lower = line.to_ascii_lowercase();
        if (lower.contains("inlined into") && !lower.contains("not inlined into"))
            || lower.contains("completely unrolled")
            || lower.contains("unrolled loop by a factor")
            || lower.contains("slp vectorized")
            || lower.contains("stores slp vectorized")
            || lower.contains("hoisting ")
            || lower.contains("load eliminated")
            || lower.contains("computed dependence info, invoking the transform")
        {
            return true;
        }
    }
    false
}

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pado_s4_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn why_slow_reports_missed_vectorize_and_matches_g1_codegen() {
    let dir = test_dir("why_slow_llvm");
    let pado_file = dir.join("slow_sample.pa");
    let exe_ws = dir.join(if cfg!(windows) { "slow_ws.exe" } else { "slow_ws" });
    let exe_g1 = dir.join(if cfg!(windows) { "slow_g1.exe" } else { "slow_g1" });
    let exe_all = dir.join(if cfg!(windows) { "slow_all.exe" } else { "slow_all" });
    let exe_verbose = dir.join(if cfg!(windows) { "slow_verbose.exe" } else { "slow_verbose" });

    let src = "\
@cold
fn never_inlined(x: i64) -> i64 {
    x * 7 + 13
}

fn always_inlined(x: i64) -> i64 {
    x + 1
}

fn no_vec_loop(inout xs: List[i64]) -> i64 {
    var acc: i64 = 0
    for i in 1usize..xs.len() {
        let prev = xs[i - 1usize]
        xs[i] = (prev / 2) + i.wrapping_to_i64() + 1
        acc += xs[i]
    }
    acc
}

fn main() {
    let n = 64usize + BlockingIo.new().args().len()
    var xs = List[i64].with_capacity(n)
    for i in 0usize..n {
        xs.push(always_inlined(i.wrapping_to_i64()))
    }
    let s = no_vec_loop(&xs)
    let t = never_inlined(s)
    assert(t != 0)
}
";
    std::fs::write(&pado_file, src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let out_ws = Command::new(pado)
        .args([
            "build",
            "--why-slow",
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_ws.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --why-slow");
    assert!(
        out_ws.status.success(),
        "pado build --why-slow failed:\nstderr: {}",
        String::from_utf8_lossy(&out_ws.stderr)
    );

    let stdout = String::from_utf8_lossy(&out_ws.stdout);
    let stderr = String::from_utf8_lossy(&out_ws.stderr);
    assert!(
        stdout.trim().is_empty(),
        "expected --why-slow report on stderr only, got stdout:\n{stdout}"
    );
    assert!(
        stderr.contains("slow_sample.pa:"),
        "expected Pado filename in --why-slow output:\n{stderr}"
    );
    assert!(
        stderr.contains("no_vec_loop") && stderr.contains("loop-vectorize"),
        "expected `no_vec_loop` and `loop-vectorize` remark in --why-slow output:\n{stderr}"
    );
    assert!(
        !stderr.contains("<prelude>"),
        "expected std `<prelude>` remarks hidden by default:\n{stderr}"
    );
    assert!(
        !stderr.contains("__pado_main"),
        "expected `__pado_main` mapped to `main` everywhere:\n{stderr}"
    );
    assert!(
        !has_passed_remark(&stderr),
        "expected passed/success remarks hidden by default:\n{stderr}"
    );
    assert!(
        !stderr.contains("never_inlined"),
        "expected @cold noinline remark hidden in default mode:\n{stderr}"
    );

    // --why-slow=verbose should include passed/success remarks and @cold noinline remarks.
    let out_verbose = Command::new(pado)
        .args([
            "build",
            "--why-slow=verbose",
            pado_file.to_str().unwrap(),
            "-o",
            exe_verbose.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --why-slow=verbose");
    assert!(
        out_verbose.status.success(),
        "pado build --why-slow=verbose failed:\nstderr: {}",
        String::from_utf8_lossy(&out_verbose.stderr)
    );
    let stderr_verbose = String::from_utf8_lossy(&out_verbose.stderr);
    assert!(
        has_passed_remark(&stderr_verbose),
        "expected passed/success remarks under --why-slow=verbose:\n{stderr_verbose}"
    );
    assert!(
        !stderr_verbose.contains("<prelude>"),
        "expected `<prelude>` still hidden under --why-slow=verbose without `all`:\n{stderr_verbose}"
    );

    // --why-slow=all,verbose should surface stdlib `<prelude>` remarks as well.
    let out_all = Command::new(pado)
        .args([
            "build",
            "--why-slow=all,verbose",
            pado_file.to_str().unwrap(),
            "-o",
            exe_all.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --why-slow=all,verbose");
    assert!(
        out_all.status.success(),
        "pado build --why-slow=all,verbose failed:\nstderr: {}",
        String::from_utf8_lossy(&out_all.stderr)
    );
    let stderr_all = String::from_utf8_lossy(&out_all.stderr);
    assert!(
        stderr_all.contains("<prelude>"),
        "expected std `<prelude>` remarks under --why-slow=all,verbose:\n{stderr_all}"
    );

    // Codegen invariance: --why-slow must match -g1 optimized IR identically.
    let out_g1 = Command::new(pado)
        .args([
            "build",
            "-g1",
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_g1.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build -g1");
    assert!(
        out_g1.status.success(),
        "pado build -g1 failed:\nstderr: {}",
        String::from_utf8_lossy(&out_g1.stderr)
    );

    let ir_ws = std::fs::read_to_string(exe_ws.with_extension("ll")).expect("read ws.ll");
    let ir_g1 = std::fs::read_to_string(exe_g1.with_extension("ll")).expect("read g1.ll");

    assert_eq!(
        extract_stripped_fn_body(&ir_g1, "never_inlined", "-g1"),
        extract_stripped_fn_body(&ir_ws, "never_inlined", "--why-slow"),
        "optimized IR for `never_inlined` changed under --why-slow"
    );
    assert_eq!(
        extract_stripped_fn_body(&ir_g1, "main", "-g1"),
        extract_stripped_fn_body(&ir_ws, "main", "--why-slow"),
        "optimized IR for `main` changed under --why-slow"
    );

    let run = Command::new(&exe_ws).output().expect("run --why-slow exe");
    assert!(
        run.status.success(),
        "--why-slow executable failed:\nstderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn why_slow_pado_checks_and_json_output() {
    let dir = test_dir("why_slow_pado_checks");
    let pado_file = dir.join("pado_checks.pa");
    let json_file = dir.join("findings.json");
    let exe_ws = dir.join(if cfg!(windows) { "checks_ws.exe" } else { "checks_ws" });
    let exe_g1 = dir.join(if cfg!(windows) { "checks_g1.exe" } else { "checks_g1" });

    let src = "\
@derive(Copy)
type BigBuf {
    data: Array[i64, 16]
}

fn rec_work(k: i64, x: i64) -> i64 {
    if k <= 0 {
        return x
    }
    rec_work(k - 1, x + 1) + rec_work(k - 2, x + 2)
}

fn check_bounds(xs: Slice[i64], n: usize) -> i64 {
    var acc: i64 = 0
    for i in 0usize..n {
        acc += xs[checked i]
    }
    acc
}

fn check_alloc(n: usize) -> i64 {
    var outer = List[List[i64]].with_capacity(n)
    for i in 0usize..n {
        var tmp = List[i64].with_capacity(8usize)
        tmp.push(i.wrapping_to_i64())
        outer.push(move tmp)
    }
    var sum: i64 = 0
    for i in 0usize..outer.len() {
        sum += outer[i][checked 0usize]
    }
    sum
}

fn check_call(n: usize, depth: i64) -> i64 {
    var acc: i64 = 0
    for i in 0usize..n {
        acc += rec_work(depth, i.wrapping_to_i64())
    }
    acc
}

fn check_copy(inout dst: List[BigBuf], src: Slice[BigBuf]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..src.len() {
        var tmp = src[i]
        tmp.data[0usize] += i.wrapping_to_i64()
        dst[checked i] = tmp
        acc += dst[i].data[0usize]
    }
    acc
}

fn main() {
    let argc = BlockingIo.new().args().len()
    let n = 4usize + argc
    var xs = List[i64].with_capacity(16usize)
    for i in 0usize..16usize {
        xs.push(i.wrapping_to_i64())
    }
    let a = check_bounds(xs.as_slice(), n)
    let b = check_alloc(n)
    let c = check_call(n, 3 + argc.wrapping_to_i64())

    var src = List[BigBuf].with_capacity(n)
    var dst = List[BigBuf].with_capacity(n)
    for i in 0usize..n {
        let arr: Array[i64, 16] = Array.filled(i.wrapping_to_i64() + 1)
        src.push(BigBuf(data: arr))
        let z: Array[i64, 16] = Array.filled(0)
        dst.push(BigBuf(data: z))
    }
    let d = check_copy(&dst, src.as_slice())
    assert(a + b + c + d != 0)
}
";
    std::fs::write(&pado_file, src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let out_ws = Command::new(pado)
        .args([
            "build",
            "--why-slow",
            "--why-slow-json",
            json_file.to_str().unwrap(),
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_ws.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --why-slow --why-slow-json");
    assert!(
        out_ws.status.success(),
        "pado build failed:\nstderr: {}",
        String::from_utf8_lossy(&out_ws.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out_ws.stdout).trim().is_empty(),
        "expected empty stdout"
    );

    let stderr = String::from_utf8_lossy(&out_ws.stderr);
    assert!(
        stderr.contains("pado-bounds") && stderr.contains("innermost loop"),
        "expected bounds-check finding in stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("pado-alloc"),
        "expected alloc-in-loop finding in stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("pado-call") && stderr.contains("rec_work"),
        "expected call-in-loop finding for `rec_work` in stderr:\n{stderr}"
    );
    // The element that changes is not part of the copy.
    assert!(
        stderr.contains("pado-copy") && stderr.contains("120 bytes"),
        "expected copy-in-loop finding (120 bytes) in stderr:\n{stderr}"
    );

    let json = std::fs::read_to_string(&json_file).expect("read findings.json");
    assert!(
        json.starts_with('[') && json.trim_end().ends_with(']'),
        "expected JSON array in findings.json:\n{json}"
    );
    for expected_key in [
        "\"file\": \"pado_checks.pa\"",
        "\"line\":",
        "\"col\":",
        "\"function\":",
        "\"kind\": \"bounds-check\"",
        "\"kind\": \"alloc-in-loop\"",
        "\"kind\": \"call-in-loop\"",
        "\"kind\": \"copy-in-loop\"",
        "\"pass\":",
        "\"reason\":",
        "\"hint\":",
    ] {
        assert!(
            json.contains(expected_key),
            "expected `{expected_key}` in findings.json:\n{json}"
        );
    }

    // Codegen invariance vs -g1.
    let out_g1 = Command::new(pado)
        .args([
            "build",
            "-g1",
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_g1.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build -g1");
    assert!(out_g1.status.success());
    let ir_ws = std::fs::read_to_string(exe_ws.with_extension("ll")).expect("read ws.ll");
    let ir_g1 = std::fs::read_to_string(exe_g1.with_extension("ll")).expect("read g1.ll");
    assert_eq!(
        extract_stripped_fn_body(&ir_g1, "main", "-g1"),
        extract_stripped_fn_body(&ir_ws, "main", "--why-slow"),
        "optimized IR for `main` changed under --why-slow --why-slow-json"
    );

    let run = Command::new(&exe_ws).output().expect("run checks exe");
    assert!(
        run.status.success(),
        "checks exe failed:\nstderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn why_slow_clean_program_triggers_no_pado_checks() {
    let dir = test_dir("why_slow_clean");
    let pado_file = dir.join("clean.pa");
    let json_file = dir.join("clean.json");
    let exe = dir.join(if cfg!(windows) { "clean.exe" } else { "clean" });

    let src = "\
fn clean_sum(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        acc += xs[i]
    }
    acc
}

fn main() {
    let n = 64usize + BlockingIo.new().args().len()
    var xs = List[i64].with_capacity(n)
    for i in 0usize..n {
        xs.push(i.wrapping_to_i64())
    }
    let s = clean_sum(xs.as_slice())
    assert(s >= 0)
}
";
    std::fs::write(&pado_file, src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let out = Command::new(pado)
        .args([
            "build",
            "--why-slow",
            "--why-slow-json",
            json_file.to_str().unwrap(),
            pado_file.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --why-slow on clean program");
    assert!(
        out.status.success(),
        "pado build failed:\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let json = std::fs::read_to_string(&json_file).expect("read clean.json");
    for pado_kind in [
        "\"bounds-check\"",
        "\"alloc-in-loop\"",
        "\"call-in-loop\"",
        "\"copy-in-loop\"",
    ] {
        assert!(
            !json.contains(pado_kind),
            "expected no {pado_kind} findings in clean program:\n{json}"
        );
    }

    let run = Command::new(&exe).output().expect("run clean exe");
    assert!(run.status.success());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn why_slow_inlined_std_and_independent_json_flag() {
    let dir = test_dir("why_slow_inlined_std");
    let pado_file = dir.join("inlined_std.pa");
    let json_only = dir.join("only.json");
    let json_both = dir.join("both.json");
    let exe_json = dir.join(if cfg!(windows) { "std_json.exe" } else { "std_json" });
    let exe_both = dir.join(if cfg!(windows) { "std_both.exe" } else { "std_both" });
    let exe_g1 = dir.join(if cfg!(windows) { "std_g1.exe" } else { "std_g1" });

    // Line numbers are intentionally pinned for location assertions:
    // line 5:  assert(total >= 0)              (assert in loop; must not be reported as bounds-check)
    // line 6:  var s = String.with_capacity(16usize)  (inlined std alloc -> alloc-in-loop at line 6)
    // line 10: dst.set(checked i, v)                   (inlined std index/bounds check -> bounds-check at line 10)
    let src = "\
fn inlined_std_loop(inout dst: List[i64], n: usize) -> i64 {
    var kept = List[String].with_capacity(n)
    var total: i64 = 0
    for i in 0usize..n {
        assert(total >= 0)
        var s = String.with_capacity(16usize)
        s.push_str(\"hi\")
        let v = s.byte_len().wrapping_to_i64() + i.wrapping_to_i64()
        kept.push(move s)
        dst.set(checked i, v)
        total += v
    }
    for i in 0usize..kept.len() {
        total += kept[i].byte_len().wrapping_to_i64()
    }
    total
}

fn main() {
    let n = 4usize + BlockingIo.new().args().len()
    var dst = List[i64].with_capacity(16usize)
    for i in 0usize..16usize {
        dst.push(0)
    }
    let r = inlined_std_loop(&dst, n)
    assert(r > 0)
}
";
    std::fs::write(&pado_file, src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");

    // 1. --why-slow-json alone: writes JSON file, prints nothing to stderr.
    let out_json = Command::new(pado)
        .args([
            "build",
            "--why-slow-json",
            json_only.to_str().unwrap(),
            pado_file.to_str().unwrap(),
            "-o",
            exe_json.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --why-slow-json");
    assert!(
        out_json.status.success(),
        "pado build --why-slow-json failed:\nstderr: {}",
        String::from_utf8_lossy(&out_json.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out_json.stdout).trim().is_empty(),
        "expected empty stdout for --why-slow-json"
    );
    assert!(
        String::from_utf8_lossy(&out_json.stderr).trim().is_empty(),
        "expected empty stderr for --why-slow-json alone, got:\n{}",
        String::from_utf8_lossy(&out_json.stderr)
    );

    let json = std::fs::read_to_string(&json_only).expect("read only.json");
    assert!(
        !json.contains("<prelude>"),
        "expected no <prelude> entries in default JSON output:\n{json}"
    );

    let entries: Vec<&str> = json.split("  {").skip(1).collect();
    let has_alloc_line_6 = entries.iter().any(|e| {
        e.contains("\"file\": \"inlined_std.pa\"")
            && e.contains("\"line\": 6,")
            && e.contains("\"kind\": \"alloc-in-loop\"")
    });
    assert!(
        has_alloc_line_6,
        "expected alloc-in-loop at inlined_std.pa:6 (inlined String.with_capacity):\n{json}"
    );

    let has_bounds_line_10 = entries.iter().any(|e| {
        e.contains("\"file\": \"inlined_std.pa\"")
            && e.contains("\"line\": 10,")
            && e.contains("\"kind\": \"bounds-check\"")
    });
    assert!(
        has_bounds_line_10,
        "expected bounds-check at inlined_std.pa:10 (inlined List.set):\n{json}"
    );

    let has_assert_as_bounds = entries.iter().any(|e| {
        e.contains("\"file\": \"inlined_std.pa\"")
            && e.contains("\"line\": 5,")
            && e.contains("\"kind\": \"bounds-check\"")
    });
    assert!(
        !has_assert_as_bounds,
        "assert(total >= 0) at line 5 must not be reported as bounds-check:\n{json}"
    );

    // Regression: top-level io.args() at line 20 inlines std __collect_args's loop,
    // which is not a user loop and must not trigger alloc-in-loop.
    let has_args_alloc = entries.iter().any(|e| {
        e.contains("\"file\": \"inlined_std.pa\"")
            && e.contains("\"line\": 20,")
            && e.contains("\"kind\": \"alloc-in-loop\"")
    });
    assert!(
        !has_args_alloc,
        "top-level io.args() at line 20 must not be reported as alloc-in-loop:\n{json}"
    );

    // 2. Both --why-slow and --why-slow-json: prints text report to stderr AND writes JSON.
    let out_both = Command::new(pado)
        .args([
            "build",
            "--why-slow",
            "--why-slow-json",
            json_both.to_str().unwrap(),
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_both.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --why-slow --why-slow-json");
    assert!(
        out_both.status.success(),
        "pado build --why-slow --why-slow-json failed:\nstderr: {}",
        String::from_utf8_lossy(&out_both.stderr)
    );
    let stderr_both = String::from_utf8_lossy(&out_both.stderr);
    assert!(
        stderr_both.contains("inlined_std.pa:6:") && stderr_both.contains("pado-alloc"),
        "expected alloc-in-loop at inlined_std.pa:6 in stderr:\n{stderr_both}"
    );
    assert!(
        stderr_both.contains("inlined_std.pa:10:") && stderr_both.contains("pado-bounds"),
        "expected bounds-check at inlined_std.pa:10 in stderr:\n{stderr_both}"
    );
    assert!(
        !stderr_both.contains("<prelude>"),
        "expected no <prelude> in stderr:\n{stderr_both}"
    );
    let json2 = std::fs::read_to_string(&json_both).expect("read both.json");
    assert_eq!(json, json2, "JSON output should match with or without --why-slow");

    // 3. Codegen invariance vs -g1.
    let out_g1 = Command::new(pado)
        .args([
            "build",
            "-g1",
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_g1.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build -g1");
    assert!(out_g1.status.success());
    let ir_both = std::fs::read_to_string(exe_both.with_extension("ll")).expect("read both.ll");
    let ir_g1 = std::fs::read_to_string(exe_g1.with_extension("ll")).expect("read g1.ll");
    assert_eq!(
        extract_stripped_fn_body(&ir_g1, "main", "-g1"),
        extract_stripped_fn_body(&ir_both, "main", "--why-slow"),
        "optimized IR for `main` changed under --why-slow --why-slow-json"
    );

    let run = Command::new(&exe_both).output().expect("run inlined_std exe");
    assert!(
        run.status.success(),
        "inlined_std exe failed:\nstderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs `pado check` with `flags` on a program and returns what it prints.
fn check_unproven(name: &str, src: &str, flags: &[&str]) -> String {
    let dir = std::env::temp_dir().join(format!("pado_unproven_{}_{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let file = dir.join("main.pa");
    std::fs::write(&file, src).expect("write main.pa");
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("check").args(flags).arg(&file).output().expect("run pado check");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "pado check failed:\n{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("UTF-8")
}

#[test]
fn unproven_accesses_are_listed_with_what_is_missing() {
    let src = "\
fn at(xs: List[i64], i: usize) -> i64 { xs[i] }
fn sum(xs: List[f64], n: usize, m: usize) -> f64 {
    var s = 0.0
    for i in 0..n {
        for j in 0..m {
            s += xs[i * m + j]
        }
    }
    s
}
fn part(xs: Slice[i64], a: usize) -> usize { xs[a..].len() }
fn lanes(xs: Slice[f64], i: usize) -> f64 { Simd[f64, 4].load(xs, i).sum() }
fn deep(rows: List[List[i64]], i: usize) -> i64 { if i < rows.len() { rows[i][0] } else { 0 } }
fn main() {
    let _ = at(List[i64].filled(3, 1), 1)
    let _ = sum(List[f64].filled(6, 1.0), 2, 3)
    let _ = part(List[i64].filled(3, 1).as_slice(), 1)
    let _ = lanes(List[f64].filled(4, 1.0).as_slice(), 0)
    let _ = deep(List[List[i64]].new(), 0)
}
";
    let text = check_unproven("listed", src, &["--unproven"]);
    let lines: Vec<&str> = text.lines().collect();
    let expected = [
        (1, "index: cannot prove `i < xs.len()`"),
        // A copy of the loop has no check, but only if a guard passes.
        (6, "index: cannot prove `i * m + j < xs.len()`"),
        (11, "slice: cannot prove `a <= xs.len()`"),
        (12, "simd: cannot prove `i + 4 <= xs.len()`"),
        (13, "index: cannot prove `0 < rows[i].len()`  (the lengths of elements are not followed)"),
    ];
    for (line, what) in expected {
        let is_it = |l: &&str| l.contains(&format!("main.pa:{line}:")) && l.ends_with(what);
        assert!(lines.iter().any(|l| is_it(&l)), "line {line}, {what} is not in:\n{text}");
    }
    assert_eq!(lines.len(), expected.len() + 1, "{text}");
    assert_eq!(lines.last(), Some(&"runtime checks left: 5"));

    let json = check_unproven("json", src, &["--unproven", "--error-format=json"]);
    assert_eq!(json.lines().count(), 5, "{json}");
    assert!(json.contains(r#""line":1,"col":"#) && json.contains(r#""kind":"index","missing":"i < xs.len()","note":null}"#), "{json}");
}

#[test]
fn proven_accesses_are_not_listed() {
    let src = "\
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let xs = List[i64].filled(3, 1)
    for i in 0..xs.len() { let _ = at(xs, i) + xs[i] }
}
";
    assert_eq!(check_unproven("proven", src, &["--unproven"]), "runtime checks left: 0\n");
}

#[test]
fn vector_loops_negated_and_unequal_numbers_are_proven() {
    let src = "\
fn scale(xs: SliceMut[f64], from: usize, to: usize) {
    if to > xs.len() { return }
    vector for(width: 4) i in from..to { xs[i] = xs[i] * 2.0 }
}
fn below(t: i64, xs: Array[f64, 23]) -> f64 {
    if t >= 0 || t < -1000 { return 0.0 }
    var n = -t
    while n > 22 { n -= 22 }
    xs[n.wrapping_to_usize()]
}
fn last(xs: List[i64]) -> i64 { if xs.len() == 0 { 0 } else { xs[xs.len() - 1] } }
fn after(xs: List[i64]) -> i64 {
    var i: usize = 0
    while i < xs.len() && xs[i] == 1 { i += 1 }
    if i != xs.len() { xs[i] } else { 0 }
}
fn main() {
    var xs = List[f64].filled(9, 1.0)
    scale(xs.as_slice_mut(), 1, 8)
    vector for i in 0..xs.len() { xs[i] = xs[i] + 1.0 }
    var a: Array[f64, 8] = Array.filled(1.0)
    vector for(width: 8) k in 0usize..8usize { a[k] = xs[k] }
    let _ = below(-3, Array.filled(0.0)) + a[0]
    let ys = List[i64].filled(3, 1)
    let _ = last(ys) + after(ys)
}
";
    assert_eq!(check_unproven("lanes", src, &["--unproven"]), "runtime checks left: 0\n");
}

#[test]
fn a_vector_loop_does_not_prove_too_much() {
    let src = "\
fn next(xs: SliceMut[f64], ys: Slice[f64]) {
    if ys.len() != xs.len() { return }
    vector for(width: 4) i in 0..xs.len() { xs[i] = ys[i + 1] }
}
fn negated(t: i64, xs: Array[f64, 23]) -> f64 {
    let n = -t
    if t < 0 && n < 23 { xs[n.wrapping_to_usize()] } else { 0.0 }
}
fn main() {
    var xs = List[f64].filled(9, 1.0)
    let ys = xs.clone()
    next(xs.as_slice_mut(), ys.as_slice())
    let _ = negated(-1, Array.filled(0.0))
}
";
    let text = check_unproven("too_much", src, &["--unproven"]);
    for what in ["simd: cannot prove `i + 1 + 4 <= ys.len()`", "index: cannot prove `n < 23`"] {
        assert!(text.contains(what), "{what} is not in:\n{text}");
    }
}

#[test]
fn accesses_with_checked_are_only_counted() {
    let src = "\
fn sum(xs: List[i64], i: usize, j: usize) -> i64 { xs[checked i] + xs[j] }
fn part(xs: Slice[f64], a: usize) -> f64 { xs[checked a..].len().to_f64() + Simd[f64, 4].load(xs, checked a).sum() }
fn main() {
    let _ = sum(List[i64].filled(3, 1), 1, 2)
    let _ = part(List[f64].filled(8, 1.0).as_slice(), 1)
}
";
    let text = check_unproven("checked", src, &["--unproven"]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[0].ends_with("main.pa:1:52: index: cannot prove `j < xs.len()`"), "{text}");
    assert_eq!(lines[1], "runtime checks left: 1, and 3 with `checked`");
    #[cfg(windows)]
    assert!(!text.contains('\\'), "{text}");
}

/// The program reaches every index, slice and vector access of the standard library.
#[test]
fn std_has_no_access_that_is_not_proven_or_marked() {
    let src = r#"
use std.collections.Deque
use std.net.SocketAddr
use std.thread.thread_scope
@derive(Copy)
@soa type P { x: f64, y: i64 }
@derive(Clone) type K { a: i64 }
fn main() {
    let io = BlockingIo.new()
    let xs = List[u8].filled(40, 65u8)
    let b = Bytes.from_slice(xs.as_slice())
    let c = Bytes.from_slice(xs.as_slice())
    io.println(f"{b[3]} {b == c}")
    match Str.try_from_utf8(xs.as_slice()) { Ok(s) => io.println(s), Err(_) => {} }
    let big: u128 = 12345678901234567890123u128
    let neg: i128 = -5i128
    io.println(f"{big} {neg} {big:x} {255:x} {255u64:X}")
    var ps = List[P].new()
    ps.push(P(x: 1.0, y: 2))
    match ps.get(0) { Some(p) => io.println(f"{p.y}"), None => {} }
    match ps.last() { Some(p) => io.println(f"{p.y}"), None => {} }
    match ps.first() { Some(p) => io.println(f"{p.y}"), None => {} }
    let addr = SocketAddr.try_parse("127.0.0.1:0").unwrap()
    let l = io.tcp_listen(addr, 1u32).unwrap()
    let at = io.tcp_local_addr(l).unwrap()
    let st = io.tcp_connect(at).unwrap()
    let _ = io.tcp_write_all(st, xs.as_slice())
    region r {
        let v = r.alloc(5)
        io.println(f"{r.bytes_used()} {v.value()}")
    }
    thread_scope(fn(s) { let _ = s.spawn(fn() { }) })
    var a = List[u64].filled(3, 1u64)
    a.sort_unstable()
    a.reverse()
    a.set(0, 1u64)
    a.swap(0, 1)
    a.insert(0, 1u64)
    let _ = a.remove(0) + a.swap_remove(0)
    var bytes = Bytes.new()
    bytes.push(1u8)
    bytes.set(0, 2u8)
    var q = Deque[i64].new()
    q.push_back(1)
    q.value_mut(0) = q[0] + 1
    a.as_slice_mut().swap(0, 1)
    let _ = a.as_slice_mut().split_at_mut(1)
    var d = List[i64].filled(3, 1)
    d.sort_unstable()
    d.sort()
    var dv = d.as_slice_mut()
    __vq_sort_part_i64(&dv, 0, 3, 1)
    var fl = List[f64].filled(3, 1.0)
    fl.sort_unstable()
    var e = List[u32].filled(3, 1u32)
    e.sort_unstable()
    e.sort()
    var f = List[i32].filled(3, 1i32)
    f.sort_unstable()
    var fv = f.as_slice_mut()
    __vq_sort_part_i32(&fv, 0, 3, 1)
    var g = List[f32].filled(3, 1.0f32)
    g.sort_unstable()
    io.println(f"{a[0]} {d[0]} {e[0]} {f[0]}")
}
"#;
    let text = check_unproven("std", src, &["--unproven=all"]);
    // A division that nothing proves has a check, and need not be marked yet.
    let std: Vec<&str> = text.lines().filter(|l| l.starts_with("std/") && !l.contains(": divide: ")).collect();
    assert!(std.is_empty(), "{std:#?}");
    assert!(text.ends_with(", and 7 with `checked`\n"), "{text}");
}

#[test]
fn checks_of_calls_are_listed_where_the_call_is() {
    let src = "\
type Grid { rows: List[List[i64]] }
fn change(inout xs: List[i64], b: Bytes, i: usize, j: usize) -> u8 {
    xs.set(i, 1)
    xs.swap(i, j)
    xs.insert(checked i + j, 2)
    b[i]
}
fn deep(inout g: Grid, i: usize) { if i < g.rows.len() { g.rows[i].set(0, 1) } }
fn proven(inout xs: List[i64], b: Bytes) {
    for i in 0..xs.len() { xs.set(i, 1)
        xs.swap(i, 0) }
    for i in 0..b.len() { let _ = b[i] + b.as_slice()[i] }
    xs.insert(xs.len(), 2)
    xs.reverse()
    if xs.len() > 3 { let _ = xs.remove(3) }
}
fn main() {
    var xs = List[i64].filled(3, 1)
    var b = Bytes.new()
    b.push(1u8)
    let _ = change(&xs, b, 0, 1)
    proven(&xs, b)
    var g = Grid(rows: List[List[i64]].new())
    deep(&g, 0)
}
";
    let text = check_unproven("calls", src, &["--unproven"]);
    let lines: Vec<&str> = text.lines().collect();
    let expected = [
        (3, "call: cannot prove `i < xs.len()`"),
        (4, "call: cannot prove `j < xs.len()`"),
        (6, "call: cannot prove `i < b.len()`"),
        (8, "call: cannot prove `0 < g.rows[i].len()`  (the lengths of elements are not followed)"),
    ];
    assert_eq!(lines.len(), expected.len() + 1, "{text}");
    for ((line, what), l) in expected.iter().zip(&lines) {
        assert!(l.contains(&format!("main.pa:{line}:")) && l.ends_with(what), "line {line}, {what} is not in:\n{text}");
    }
    assert_eq!(lines.last(), Some(&"runtime checks left: 4, and 1 with `checked`"));
}

#[test]
fn accesses_that_cannot_run_and_lanes_that_are_off_are_proven() {
    let src = "\
fn end(text: Slice[u8]) -> u32 {
    var at = 0usize
    for i in 0u32..5u32 {
        while at < text.len() { at += 1usize }
        if at == text.len() || text[at] != 46u8 { return 1u32 }
        at += 1usize
    }
    0u32
}
fn lanes(xs: List[f64], out: SliceMut[f64]) {
    if out.len() != xs.len() { return }
    vector for i in 0..xs.len() {
        var v = 0.0
        if xs[i] > 1.0 { v = xs[i] * 3.0 + out[i] }
        out[i] = v
    }
}
fn main() {
    let _ = end(List[u8].filled(9, 1u8).as_slice())
    var out = List[f64].filled(9, 1.0)
    lanes(List[f64].filled(9, 2.0), out.as_slice_mut())
}
";
    assert_eq!(check_unproven("dead", src, &["--unproven"]), "runtime checks left: 0\n");
}

#[test]
fn a_masked_load_does_not_prove_too_much() {
    let src = "\
fn lanes(xs: List[f64], out: SliceMut[f64]) {
    if out.len() != xs.len() { return }
    vector for i in 0..xs.len() {
        var v = 0.0
        if xs[i] > 1.0 { v = xs[i + 1] }
        out[i] = v
    }
}
fn main() {
    var out = List[f64].filled(9, 1.0)
    lanes(List[f64].filled(9, 0.0), out.as_slice_mut())
}
";
    let text = check_unproven("masked", src, &["--unproven"]);
    assert!(text.ends_with("runtime checks left: 2\n") && text.lines().take(2).all(|l| l.contains(":5:")), "{text}");
}

#[test]
fn lengths_are_followed_through_removals_and_sorts() {
    let src = "\
use std.collections.Deque
@soa type P { k: u64, v: u64 }
fn ends(xs: List[i64], b: Bytes, q: Deque[i64]) -> i64 {
    if xs.is_empty() || b.is_empty() || q.is_empty() { return 0 }
    xs[0] + xs[xs.len() - 1] + b[0].to_i64() + q[0]
}
fn removed(inout xs: List[i64]) -> i64 {
    if xs.len() < 4 { return 0 }
    let _ = xs.pop()
    let _ = xs.remove(0) + xs.swap_remove(1)
    xs[0]
}
fn drain(inout xs: List[i64]) -> i64 {
    var sum = 0
    while !xs.is_empty() { sum += xs.swap_remove(0) }
    sum
}
fn sorted(n: usize) -> u64 {
    var xs = List[u64].new()
    var ps = List[P].new()
    for i in 0..n { xs.push(1u64) }
    for i in 0..n { ps.push(P(k: 1u64, v: 1u64)) }
    xs.sort_by_key(fn(x: u64) => x)
    xs.sort_by(fn(a: u64, b: u64) => a < b)
    ps.sort_by_key(fn(p) => p.k)
    var sum = 0u64
    for i in 0..n { sum += xs[i] + ps[i].v }
    var view = xs.as_slice_mut()
    let len = view.len()
    view.sort_unstable()
    for i in 0..len { sum += view[i] }
    sum
}
fn main() {
    var xs = List[i64].filled(9, 1)
    let _ = ends(xs, Bytes.new(), Deque[i64].new()) + removed(&xs) + drain(&xs)
    let _ = sorted(3)
}
";
    assert_eq!(check_unproven("removed", src, &["--unproven"]), "runtime checks left: 0\n");
}

#[test]
fn a_removal_leaves_no_more_than_there_is() {
    let src = "\
fn twice(inout xs: List[i64]) -> i64 {
    if xs.len() < 1 { return 0 }
    let _ = xs.pop()
    let _ = xs.pop()
    if xs.is_empty() { return xs[0] }
    0
}
fn after(inout xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    let _ = xs.pop()
    xs[i]
}
fn at(xs: List[i64], i: usize) -> i64 requires i + 1 < xs.len() { xs[i] }
fn main() {
    var xs = List[i64].new()
    let _ = twice(&xs) + after(&xs, 0) + at(xs, checked BlockingIo.new().args().len())
}
";
    let text = check_unproven("removed_twice", src, &["--unproven"]);
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.len() == 3 && lines[0].contains(":5:") && lines[1].contains(":11:"), "{text}");
    assert_eq!(lines[2], "runtime checks left: 2, and 1 with `checked`");
}

const NONE_LEFT: &str = "runtime checks left: 0\n";

/// What `pado check --unproven` counts, without the list.
fn unproven_count(name: &str, src: &str) -> String {
    let text = check_unproven(name, src, &["--unproven"]);
    text.lines().last().expect("a count").to_string()
}

#[test]
fn products_bound_the_index_of_a_grid() {
    // Three lists filled by one nest, and read by row and column.
    let grid = "\
fn main() {
    let n = BlockingIo.new().args().len() * 8usize
    var a = List[f64].new()
    var b = List[f64].new()
    var c = List[f64].new()
    for i in 0..n {
        for j in 0..n {
            a.push(1.0)
            b.push(2.0)
            c.push(3.0)
        }
    }
    var t = 0.0
    for i in 0..n {
        t += a[i * n + i] + b[i * n + i]
        let row = i * n
        for j in 0..n { t += c[row + j] }
    }
    assert(t > 0.0)
}
";
    assert_eq!(check_unproven("grid", grid, &["--unproven"]), NONE_LEFT);
    // One element too far, a row too long, and another factor.
    for (name, from, to) in [
        ("grid_next", "c[row + j]", "c[row + j + 1usize]"),
        ("grid_row", "for j in 0..n { t", "for j in 0..n + 1usize { t"),
        ("grid_other", "let row = i * n", "let row = i * (n + 1usize)"),
        ("grid_gap", "c.push(3.0)", "if j != 5usize { c.push(3.0) }"),
        ("grid_twice", "let row = i * n", "let row = (i + 1usize) * n"),
    ] {
        assert!(grid.contains(from), "{name}");
        assert_eq!(unproven_count(name, &grid.replace(from, to)), "runtime checks left: 1", "{name}");
    }
}

#[test]
fn products_follow_a_par_for_over_all_tasks() {
    let src = "\
fn add(a: i64, b: i64) -> i64 { a + b }
fn main() {
    let n = BlockingIo.new().args().len() + 3usize
    let m = n - 1usize
    var xs = List[i64].new()
    for i in 0..n {
        xs.push(0)
        for _ in 1..m { xs.push(1) }
    }
    let total = n * m
    let s = par for t in 0..total reduce(add: 0) { xs[t] }
    assert(s > 0)
}
";
    assert_eq!(check_unproven("tasks", src, &["--unproven"]), NONE_LEFT);
    let more = src.replace("let total = n * m", "let total = n * n");
    assert_eq!(unproven_count("tasks_more", &more), "runtime checks left: 1");
}

#[test]
fn bits_of_a_u64_bound_an_index() {
    let src = "\
fn top(k: u64, t: Array[i64, 256]) -> i64 { t[k.shr(56u64).to_usize()] }
fn low(k: u64, t: Array[i64, 16]) -> i64 { t[k.bit_and(15u64).to_usize()] }
fn rest(k: u64, xs: List[i64]) -> i64 {
    let n = xs.len().to_u64()
    if n == 0u64 { return 0 }
    xs[(k % n).to_usize()]
}
fn main() {}
";
    assert_eq!(check_unproven("bits", src, &["--unproven"]), NONE_LEFT);
    for (name, from, to) in [("bits_top", "56u64", "55u64"), ("bits_low", "15u64", "16u64"), ("bits_rest", "let n = xs.len()", "let n = (xs.len() + 1usize)")] {
        assert_eq!(unproven_count(name, &src.replace(from, to)), "runtime checks left: 1", "{name}");
    }
}

#[test]
fn a_par_for_and_calls_keep_the_lengths_that_they_do_not_change() {
    let src = "\
type Pair { xs: List[i64], n: usize }
fn fill(inout xs: List[i64], v: i64) { for i in 0..xs.len() { xs[i] = v } }
fn twice(inout xs: List[i64]) { fill(&xs, 1)
    xs.sort() }
fn count(inout p: Pair) { p.n += 1usize
    p.xs[0usize] = 1 }
fn main() {
    let n = BlockingIo.new().args().len()
    var xs = List[i64].filled(n, 0)
    par for i in 0..n { xs[i] = 1 }
    twice(&xs)
    var p = Pair(xs: List[i64].filled(n, 0), n: 0usize)
    count(&p)
    var s: i64 = 0
    for i in 0..n { s += xs[i] + p.xs[i] }
    assert(s > 0)
}
";
    assert_eq!(unproven_count("kept", src), "runtime checks left: 1"); // `p.xs[0]` in `count`
    // The change is two calls away.
    let shorter = src.replace("{ xs[i] = v } }", "{ xs[i] = v }\n let _ = xs.pop() }");
    assert_eq!(unproven_count("kept_pop", &shorter), "runtime checks left: 2");
    let other = src.replace("p.n += 1usize", "p.xs = List[i64].new()");
    assert_eq!(unproven_count("kept_new", &other), "runtime checks left: 2");
}

#[test]
fn a_deque_keeps_its_length_through_push_and_pop() {
    let src = "\
use std.collections.Deque
fn main() {
    let n = BlockingIo.new().args().len()
    var q = Deque[i64].new()
    for i in 0..n { q.push_back(1) }
    var s: i64 = 0
    for i in 0..n { s += q[i] }
    q.push_front(2)
    s += q[n]
    let _ = q.pop_back()
    s += q[n - 1usize]
    assert(s > 0)
}
";
    // `n` may be zero for the last one.
    let text = check_unproven("deque", src, &["--unproven"]);
    assert!(text.contains(":10:"), "{text}");
    assert!(text.ends_with("runtime checks left: 1\n"), "{text}");
}

#[test]
fn a_ring_counter_stays_below_the_length() {
    let src = "\
fn main() {
    let s: Str = \"GGCC\"
    let b = s.as_bytes()
    let len = b.len()
    var pos = 0usize
    var rem = BlockingIo.new().args().len()
    var sum = 0u8
    while rem > 0usize {
        var i = 0usize
        while i < 3usize {
            sum += b[pos]
            pos += 1usize
            if pos == len { pos = 0usize }
            i += 1usize
        }
        rem -= 1usize
    }
    assert(sum > 0u8)
}
";
    assert_eq!(check_unproven("ring", src, &["--unproven"]), NONE_LEFT);
    assert_eq!(unproven_count("ring_empty", &src.replace("GGCC", "")), "runtime checks left: 1");
    assert_eq!(unproven_count("ring_late", &src.replace("pos == len {", "pos > len {")), "runtime checks left: 1");
}

/// Rows of a table, slices of a known length, and what a closure or the kernel of a `par for` gets.
#[test]
fn rows_slices_and_captures_are_followed() {
    let src = r#"
fn row1(xs: List[f64], w: usize, h: usize) -> f64 {
    if w == 0usize { return 0.0 }
    assert(h <= xs.len() / w)
    var s = 0.0
    for y in 0usize..h {
        for x in 0usize..w { s += xs[y * w + x] }
    }
    s
}
fn row4(a: List[f64], b: List[f64], w: usize, h: usize) -> f64 {
    if w < 5usize { return 0.0 }
    assert(h <= a.len() / w && h <= b.len() / w)
    var s = 0.0
    for y in 0usize..h {
        let r = y * w
        s += a[r] + b[r + 1usize] + a[r + w - 2usize] + b[r + w - 1usize]
        for x in 0usize..(w - 4usize) { s += a[r + x] + b[r + 4usize + x] }
    }
    s
}
fn row5(a: List[f64], w: usize, h: usize) -> f64 {
    if h < 5usize || w == 0usize { return 0.0 }
    assert(h <= a.len() / w)
    var s = 0.0
    for y in (h - 2usize)..h {
        for x in 0usize..w { s += a[y * w + x] }
    }
    for y in 2usize..(h - 2usize) {
        let r0 = (y - 2usize) * w
        let r4 = (y + 2usize) * w
        for x in 0usize..w { s += a[r0 + x] + a[r4 + x] }
    }
    s
}
fn both(a: List[f64], b: List[f64], n: usize) -> f64 {
    assert(n <= a.len() && n <= b.len())
    var s = 0.0
    for i in 0usize..n { s += a[i] + b[i] }
    s
}
fn part(xs: List[f64], a: usize, w: usize) -> f64 {
    let p = xs[checked a..a + w]
    var s = 0.0
    for i in 0usize..w { s += p[i] }
    if w > 3usize { s += p[w - 1usize] + p[2usize] }
    s
}
fn part4(xs: List[f64], a: usize) -> f64 {
    let p = xs[checked a..a + 4usize]
    p[0usize] + p[3usize]
}
fn apply(f: fn(usize) -> f64, i: usize) -> f64 { f(i) }
fn clos(n: usize) -> f64 {
    let xs = List[f64].filled(n, 1.0)
    let f = fn(i: usize) -> f64 { if i < xs.len() { xs[i] } else { 0.0 } }
    let g = fn(i: usize) -> f64 { if i < n { xs[i] } else { 0.0 } }
    f(1usize) + g(2usize)
}
fn par3(xs: List[f64], w: usize, h: usize) -> f64 {
    if w == 0usize { return 0.0 }
    assert(h <= xs.len() / w)
    par for y in 0usize..h reduce(+: 0.0) {
        var s = 0.0
        for x in 0usize..w { s += xs[y * w + x] }
        s
    }
}
fn par4(xs: List[f64], w: usize, h: usize) -> f64 {
    if w == 0usize { return 0.0 }
    assert(h <= xs.len() / w)
    par for y in 0usize..h reduce(+: 0.0) {
        let r = xs[y * w..(y + 1usize) * w]
        var s = 0.0
        for v in r { s += v }
        s
    }
}
fn bounded(xs: List[f64], w: usize, h: usize) -> f64 {
    assert(w <= 65536usize && h <= 65536usize && xs.len() == w * h)
    var s = 0.0
    for y in 0usize..h {
        for x in 0usize..w { s += xs[y * w + x] }
    }
    s
}
fn v2(a: List[f64], inout b: List[f64], w: usize, h: usize) {
    if w == 0usize || h < 5usize { return }
    assert(h <= a.len() / w && h <= b.len() / w)
    for y in 0usize..h {
        let row = y * w
        for x in 0usize..w { b[row + x] = a[row + x] }
    }
}
fn h1(a: List[f64], inout b: List[f64], w: usize, h: usize) {
    if w < 5usize { return }
    assert(h <= a.len() / w && h <= b.len() / w)
    let inner = w - 4usize
    for y in 0usize..h {
        let row = y * w
        let b2 = row + 2usize
        for x in 0usize..inner { b[b2 + x] = a[row + x] }
    }
}
fn main() {}
"#;
    assert_eq!(check_unproven("rows", src, &["--unproven"]), "runtime checks left: 0, and 2 with `checked`\n");
}

/// `w * h` may wrap, so a list that is as long may be shorter than its rows. And a closure may
/// change what it captured.
#[test]
fn lengths_that_wrap_and_captures_that_change_are_not_trusted() {
    let src = r#"
fn row2(xs: List[f64], w: usize, h: usize) -> f64 {
    assert(xs.len() == w * h)
    var s = 0.0
    for y in 0usize..h {
        for x in 0usize..w { s += xs[y * w + x] }
    }
    s
}
fn row3(w: usize, h: usize) -> f64 {
    var s = 0.0
    let xs = List[f64].filled(w * h, 1.0)
    for y in 0usize..h {
        let r = y * w
        for x in 0usize..w { s += xs[r + x] }
    }
    s
}
fn changed2() {
    let xs = List[f64].filled(5usize, 1.0)
    var n = 5usize
    var f = fn[&n](i: usize) -> f64 { n += 1usize
        if i < n { xs[i] } else { 0.0 } }
    let a = f(5usize)
    let b = f(6usize)
}
fn changed3() {
    let xs = List[f64].filled(5usize, 1.0)
    var n = 5usize
    var f = fn[move n](i: usize) -> f64 { n += 1usize
        if i < n { xs[i] } else { 0.0 } }
    let a = f(5usize)
}
fn main() {}
"#;
    let text = check_unproven("wraps", src, &["--unproven"]);
    assert!(text.ends_with("runtime checks left: 4\n"), "{text}");
}

#[test]
fn unproven_says_when_the_prover_gave_up() {
    let program = |numbers: usize| {
        let names: Vec<String> = (0..numbers).map(|i| format!("p{i}")).collect();
        let order: String =
            (0..numbers).flat_map(|i| (0..i).map(move |j| format!("    assert(p{j} <= p{i})\n"))).collect();
        let reads: String = names.iter().map(|p| format!("    if {p} < xs.len() {{ s = s + xs[{p}] }}\n")).collect();
        format!(
            "fn f(xs: List[i64], {}: usize) -> i64 {{\n    var s = 0\n{order}{reads}    s + xs[p0]\n}}
fn main() {{
    let n = BlockingIo.new().args().len()
    let xs = List[i64].filled(n, 1)
    assert(f(xs, {}) >= 0)
}}
",
            names.join(": usize, "),
            vec!["n"; numbers].join(", ")
        )
    };
    let gave_up = "(the prover gave up: this function takes too much work)";
    // Only the last read has no condition.
    let text = check_unproven("few_facts", &program(4), &["--unproven"]);
    assert!(text.contains("cannot prove `p0 < xs.len()`\n") && !text.contains(gave_up), "{text}");
    assert_eq!(text.lines().last(), Some("runtime checks left: 1"));
    let text = check_unproven("many_facts", &program(36), &["--unproven"]);
    assert!(text.contains(gave_up), "{text}");
}
