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
        {
            return true;
        }
    }
    false
}

#[test]
fn why_slow_reports_missed_vectorize_and_inline_and_matches_g1_codegen() {
    let dir = std::env::temp_dir().join(format!("ks_s4_why_slow_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("slow_sample.ks");
    let exe_ws = dir.join(if cfg!(windows) {
        "slow_ws.exe"
    } else {
        "slow_ws"
    });
    let exe_g1 = dir.join(if cfg!(windows) {
        "slow_g1.exe"
    } else {
        "slow_g1"
    });
    let exe_all = dir.join(if cfg!(windows) {
        "slow_all.exe"
    } else {
        "slow_all"
    });
    let exe_verbose = dir.join(if cfg!(windows) {
        "slow_verbose.exe"
    } else {
        "slow_verbose"
    });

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
        xs[i] = (prev / 2) + i.to_i64() + 1
        acc += xs[i]
    }
    acc
}

fn main() {
    let n = 64usize + env.args().len()
    var xs = List[i64].with_capacity(n)
    for i in 0usize..n {
        xs.push(always_inlined(i.to_i64()))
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
        stderr.contains("inline"),
        "expected `inline` remark in --why-slow output:\n{stderr}"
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

    // --why-slow=verbose should include passed/success remarks (e.g. `inlined into`).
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
