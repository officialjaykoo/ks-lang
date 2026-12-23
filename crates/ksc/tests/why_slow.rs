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
    let dir = std::env::temp_dir().join(format!("ks_s4_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn why_slow_reports_missed_vectorize_and_matches_g1_codegen() {
    let dir = test_dir("why_slow_llvm");
    let ks_file = dir.join("slow_sample.ks");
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
    let n = 64usize + env.args().len()
    var xs = List[i64].with_capacity(n)
    for i in 0usize..n {
        xs.push(always_inlined(i.wrapping_to_i64()))
    }
    let s = no_vec_loop(&xs)
    let t = never_inlined(s)
    assert(t != 0)
}
";
    std::fs::write(&ks_file, src).unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let out_ws = Command::new(ksc)
        .args([
            "build",
            "--why-slow",
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_ws.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --why-slow");
    assert!(
        out_ws.status.success(),
        "ksc build --why-slow failed:\nstderr: {}",
        String::from_utf8_lossy(&out_ws.stderr)
    );

    let stdout = String::from_utf8_lossy(&out_ws.stdout);
    let stderr = String::from_utf8_lossy(&out_ws.stderr);
    assert!(
        stdout.trim().is_empty(),
        "expected --why-slow report on stderr only, got stdout:\n{stdout}"
    );
    assert!(
        stderr.contains("slow_sample.ks:"),
        "expected KS filename in --why-slow output:\n{stderr}"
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
        !stderr.contains("__ks_main"),
        "expected `__ks_main` mapped to `main` everywhere:\n{stderr}"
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
    let out_verbose = Command::new(ksc)
        .args([
            "build",
            "--why-slow=verbose",
            ks_file.to_str().unwrap(),
            "-o",
            exe_verbose.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --why-slow=verbose");
    assert!(
        out_verbose.status.success(),
        "ksc build --why-slow=verbose failed:\nstderr: {}",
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
    let out_all = Command::new(ksc)
        .args([
            "build",
            "--why-slow=all,verbose",
            ks_file.to_str().unwrap(),
            "-o",
            exe_all.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --why-slow=all,verbose");
    assert!(
        out_all.status.success(),
        "ksc build --why-slow=all,verbose failed:\nstderr: {}",
        String::from_utf8_lossy(&out_all.stderr)
    );
    let stderr_all = String::from_utf8_lossy(&out_all.stderr);
    assert!(
        stderr_all.contains("<prelude>"),
        "expected std `<prelude>` remarks under --why-slow=all,verbose:\n{stderr_all}"
    );

    // Codegen invariance: --why-slow must match -g1 optimized IR identically.
    let out_g1 = Command::new(ksc)
        .args([
            "build",
            "-g1",
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_g1.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build -g1");
    assert!(
        out_g1.status.success(),
        "ksc build -g1 failed:\nstderr: {}",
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
fn why_slow_ks_checks_and_json_output() {
    let dir = test_dir("why_slow_ks_checks");
    let ks_file = dir.join("ks_checks.ks");
    let json_file = dir.join("findings.json");
    let exe_ws = dir.join(if cfg!(windows) { "checks_ws.exe" } else { "checks_ws" });
    let exe_g1 = dir.join(if cfg!(windows) { "checks_g1.exe" } else { "checks_g1" });

    let src = "\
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
        acc += xs[i]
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
        sum += outer[i][0usize]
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
        dst[i] = tmp
        acc += dst[i].data[0usize]
    }
    acc
}

fn main() {
    let argc = env.args().len()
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
    std::fs::write(&ks_file, src).unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let out_ws = Command::new(ksc)
        .args([
            "build",
            "--why-slow",
            "--why-slow-json",
            json_file.to_str().unwrap(),
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_ws.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --why-slow --why-slow-json");
    assert!(
        out_ws.status.success(),
        "ksc build failed:\nstderr: {}",
        String::from_utf8_lossy(&out_ws.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out_ws.stdout).trim().is_empty(),
        "expected empty stdout"
    );

    let stderr = String::from_utf8_lossy(&out_ws.stderr);
    assert!(
        stderr.contains("ks-bounds") && stderr.contains("innermost loop"),
        "expected bounds-check finding in stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("ks-alloc"),
        "expected alloc-in-loop finding in stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("ks-call") && stderr.contains("rec_work"),
        "expected call-in-loop finding for `rec_work` in stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("ks-copy") && stderr.contains("128 bytes"),
        "expected copy-in-loop finding (128 bytes) in stderr:\n{stderr}"
    );

    let json = std::fs::read_to_string(&json_file).expect("read findings.json");
    assert!(
        json.starts_with('[') && json.trim_end().ends_with(']'),
        "expected JSON array in findings.json:\n{json}"
    );
    for expected_key in [
        "\"file\": \"ks_checks.ks\"",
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
    let out_g1 = Command::new(ksc)
        .args([
            "build",
            "-g1",
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_g1.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build -g1");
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
fn why_slow_clean_program_triggers_no_ks_checks() {
    let dir = test_dir("why_slow_clean");
    let ks_file = dir.join("clean.ks");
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
    let n = 64usize + env.args().len()
    var xs = List[i64].with_capacity(n)
    for i in 0usize..n {
        xs.push(i.wrapping_to_i64())
    }
    let s = clean_sum(xs.as_slice())
    assert(s >= 0)
}
";
    std::fs::write(&ks_file, src).unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let out = Command::new(ksc)
        .args([
            "build",
            "--why-slow",
            "--why-slow-json",
            json_file.to_str().unwrap(),
            ks_file.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --why-slow on clean program");
    assert!(
        out.status.success(),
        "ksc build failed:\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let json = std::fs::read_to_string(&json_file).expect("read clean.json");
    for ks_kind in [
        "\"bounds-check\"",
        "\"alloc-in-loop\"",
        "\"call-in-loop\"",
        "\"copy-in-loop\"",
    ] {
        assert!(
            !json.contains(ks_kind),
            "expected no {ks_kind} findings in clean program:\n{json}"
        );
    }

    let run = Command::new(&exe).output().expect("run clean exe");
    assert!(run.status.success());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn why_slow_inlined_std_and_independent_json_flag() {
    let dir = test_dir("why_slow_inlined_std");
    let ks_file = dir.join("inlined_std.ks");
    let json_only = dir.join("only.json");
    let json_both = dir.join("both.json");
    let exe_json = dir.join(if cfg!(windows) { "std_json.exe" } else { "std_json" });
    let exe_both = dir.join(if cfg!(windows) { "std_both.exe" } else { "std_both" });
    let exe_g1 = dir.join(if cfg!(windows) { "std_g1.exe" } else { "std_g1" });

    // Line numbers are intentionally pinned for location assertions:
    // line 5:  assert(total >= 0)              (assert in loop; must not be reported as bounds-check)
    // line 6:  var s = String.with_capacity(16usize)  (inlined std alloc -> alloc-in-loop at line 6)
    // line 10: dst.set(i, v)                   (inlined std index/bounds check -> bounds-check at line 10)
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
        dst.set(i, v)
        total += v
    }
    for i in 0usize..kept.len() {
        total += kept[i].byte_len().wrapping_to_i64()
    }
    total
}

fn main() {
    let n = 4usize + env.args().len()
    var dst = List[i64].with_capacity(16usize)
    for i in 0usize..16usize {
        dst.push(0)
    }
    let r = inlined_std_loop(&dst, n)
    assert(r > 0)
}
";
    std::fs::write(&ks_file, src).unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");

    // 1. --why-slow-json alone: writes JSON file, prints nothing to stderr.
    let out_json = Command::new(ksc)
        .args([
            "build",
            "--why-slow-json",
            json_only.to_str().unwrap(),
            ks_file.to_str().unwrap(),
            "-o",
            exe_json.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --why-slow-json");
    assert!(
        out_json.status.success(),
        "ksc build --why-slow-json failed:\nstderr: {}",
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
        e.contains("\"file\": \"inlined_std.ks\"")
            && e.contains("\"line\": 6,")
            && e.contains("\"kind\": \"alloc-in-loop\"")
    });
    assert!(
        has_alloc_line_6,
        "expected alloc-in-loop at inlined_std.ks:6 (inlined String.with_capacity):\n{json}"
    );

    let has_bounds_line_10 = entries.iter().any(|e| {
        e.contains("\"file\": \"inlined_std.ks\"")
            && e.contains("\"line\": 10,")
            && e.contains("\"kind\": \"bounds-check\"")
    });
    assert!(
        has_bounds_line_10,
        "expected bounds-check at inlined_std.ks:10 (inlined List.set):\n{json}"
    );

    let has_assert_as_bounds = entries.iter().any(|e| {
        e.contains("\"file\": \"inlined_std.ks\"")
            && e.contains("\"line\": 5,")
            && e.contains("\"kind\": \"bounds-check\"")
    });
    assert!(
        !has_assert_as_bounds,
        "assert(total >= 0) at line 5 must not be reported as bounds-check:\n{json}"
    );

    // Regression: top-level env.args() at line 20 inlines std __collect_args's loop,
    // which is not a user loop and must not trigger alloc-in-loop.
    let has_env_args_alloc = entries.iter().any(|e| {
        e.contains("\"file\": \"inlined_std.ks\"")
            && e.contains("\"line\": 20,")
            && e.contains("\"kind\": \"alloc-in-loop\"")
    });
    assert!(
        !has_env_args_alloc,
        "top-level env.args() at line 20 must not be reported as alloc-in-loop:\n{json}"
    );

    // 2. Both --why-slow and --why-slow-json: prints text report to stderr AND writes JSON.
    let out_both = Command::new(ksc)
        .args([
            "build",
            "--why-slow",
            "--why-slow-json",
            json_both.to_str().unwrap(),
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_both.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --why-slow --why-slow-json");
    assert!(
        out_both.status.success(),
        "ksc build --why-slow --why-slow-json failed:\nstderr: {}",
        String::from_utf8_lossy(&out_both.stderr)
    );
    let stderr_both = String::from_utf8_lossy(&out_both.stderr);
    assert!(
        stderr_both.contains("inlined_std.ks:6:") && stderr_both.contains("ks-alloc"),
        "expected alloc-in-loop at inlined_std.ks:6 in stderr:\n{stderr_both}"
    );
    assert!(
        stderr_both.contains("inlined_std.ks:10:") && stderr_both.contains("ks-bounds"),
        "expected bounds-check at inlined_std.ks:10 in stderr:\n{stderr_both}"
    );
    assert!(
        !stderr_both.contains("<prelude>"),
        "expected no <prelude> in stderr:\n{stderr_both}"
    );
    let json2 = std::fs::read_to_string(&json_both).expect("read both.json");
    assert_eq!(json, json2, "JSON output should match with or without --why-slow");

    // 3. Codegen invariance vs -g1.
    let out_g1 = Command::new(ksc)
        .args([
            "build",
            "-g1",
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_g1.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build -g1");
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

/// Runs `ksc check` with `flags` on a program and returns what it prints.
fn check_unproven(name: &str, src: &str, flags: &[&str]) -> String {
    let dir = std::env::temp_dir().join(format!("ksc_unproven_{}_{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let file = dir.join("main.ks");
    std::fs::write(&file, src).expect("write main.ks");
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).arg("check").args(flags).arg(&file).output().expect("run ksc check");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "ksc check failed:\n{}", String::from_utf8_lossy(&out.stderr));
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
        (6, "index: cannot prove `(i * m) + j < xs.len()`"),
        (11, "slice: cannot prove `a <= xs.len()`"),
        (12, "simd: cannot prove `i + 4 <= xs.len()`"),
        (13, "index: cannot prove `0 < rows[i].len()`  (the lengths of elements are not followed)"),
    ];
    for (line, what) in expected {
        let is_it = |l: &&str| l.contains(&format!("main.ks:{line}:")) && l.ends_with(what);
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
