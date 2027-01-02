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
        if (bytes[i] == b'!' || bytes[i] == b'#') && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            out.push(bytes[i] as char);
            out.push('N');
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

#[test]
fn debug_info_g_emits_dwarf_metadata_and_runs() {
    let dir = std::env::temp_dir().join(format!("pado_s4_dbg_full_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("dbg_prog.pa");
    let exe_file = dir.join(if cfg!(windows) {
        "dbg_prog.exe"
    } else {
        "dbg_prog"
    });

    // Line numbers are intentionally pinned for DILocation assertions:
    // line 1: type Point { x: i64, y: i64 }
    // line 3: enum Choice { A(i64), B }
    // line 5: @cold
    // line 6: fn compute(p: Point, c: Choice) -> i64 {
    // line 7:     let total = p.x + p.y
    // ...
    let src = "\
type Point { x: i64, y: i64 }

enum Choice { A(i64), B }

@cold
fn compute(p: Point, c: Choice) -> i64 {
    let total = p.x + p.y
    match c {
        Choice.A(v) => total + v,
        Choice.B => total,
    }
}

fn main() {
    let n = BlockingIo.new().args().len().wrapping_to_i64()
    let pt = Point(x: n + 10, y: n + 20)
    let res = compute(pt, Choice.A(5))
    assert(res == 2 * n + 35)
}
";
    std::fs::write(&pado_file, src).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args([
            "build",
            "-g",
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build -g --emit-llvm");
    assert!(
        out.status.success(),
        "pado build -g failed:\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");

    assert!(
        ir.contains("!DICompileUnit("),
        "expected !DICompileUnit in -g IR:\n{ir}"
    );
    assert!(
        ir.contains("!DISubprogram(name: \"main\""),
        "expected !DISubprogram for `main` in -g IR:\n{ir}"
    );
    assert!(
        ir.contains("!DISubprogram(name: \"compute\""),
        "expected !DISubprogram for `compute` in -g IR:\n{ir}"
    );
    assert!(
        ir.contains("!DILocation(line: 7,") || ir.contains("!DILocation(line: 6,"),
        "expected !DILocation matching Pado source line 6/7 in -g IR:\n{ir}"
    );
    assert!(
        ir.contains("!DILocalVariable(name: \"total\""),
        "expected !DILocalVariable for `total` in -g IR:\n{ir}"
    );

    let run = Command::new(&exe_file).output().expect("run -g exe");
    assert!(
        run.status.success(),
        "-g executable failed:\nstderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn debug_info_g1_preserves_optimized_ir_without_variables() {
    let dir = std::env::temp_dir().join(format!("pado_s4_dbg_g1_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("g1_prog.pa");
    let exe_none = dir.join(if cfg!(windows) {
        "no_dbg.exe"
    } else {
        "no_dbg"
    });
    let exe_g1 = dir.join(if cfg!(windows) {
        "with_g1.exe"
    } else {
        "with_g1"
    });

    let src = "\
@cold
fn work(n: i64) -> i64 {
    var acc: i64 = 0
    for i in 0..n {
        acc += i * 3 + 1
    }
    acc
}

fn main() {
    let n = BlockingIo.new().args().len().wrapping_to_i64() + 10
    let r = work(n)
    assert(r > 0)
}
";
    std::fs::write(&pado_file, src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let out_none = Command::new(pado)
        .args([
            "build",
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_none.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build without -g");
    assert!(
        out_none.status.success(),
        "no-debug build failed:\nstderr: {}",
        String::from_utf8_lossy(&out_none.stderr)
    );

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
        "-g1 build failed:\nstderr: {}",
        String::from_utf8_lossy(&out_g1.stderr)
    );

    let ir_none = std::fs::read_to_string(exe_none.with_extension("ll")).expect("read no_dbg.ll");
    let ir_g1 = std::fs::read_to_string(exe_g1.with_extension("ll")).expect("read with_g1.ll");

    // Without -g/-g1, no debug metadata is emitted.
    assert!(
        !ir_none.contains("!DICompileUnit") && !ir_none.contains("!DILocation"),
        "expected no debug metadata without -g/-g1"
    );

    // With -g1, line tables are emitted without local variables.
    assert!(
        ir_g1.contains("!DICompileUnit(")
            && ir_g1.contains("LineTablesOnly")
            && ir_g1.contains("!DILocation("),
        "expected LineTablesOnly debug metadata with -g1:\n{ir_g1}"
    );
    assert!(
        !ir_g1.contains("!DILocalVariable("),
        "expected no !DILocalVariable with -g1:\n{ir_g1}"
    );

    // Optimized IR instructions for `work` must stay identical once debug metadata is stripped.
    // `main` installs `__pado_trace_init()` under `-g1` for crash/stop call paths.
    assert_eq!(
        extract_stripped_fn_body(&ir_none, "work", "no-debug"),
        extract_stripped_fn_body(&ir_g1, "work", "-g1"),
        "optimized IR for `work` changed under -g1"
    );
    assert!(!ir_none.contains("__pado_trace_init"), "no-debug build must not call __pado_trace_init");
    assert!(ir_g1.contains("__pado_trace_init"), "-g1 build should install __pado_trace_init");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn debug_info_g1_leaves_at_f_in_string_constants_alone() {
    let dir = std::env::temp_dir().join(format!("pado_s4_dbg_atf_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("atf.pa");
    let exe = dir.join(if cfg!(windows) { "atf.exe" } else { "atf" });
    let src = "fn main() {\n    let io = BlockingIo.new()\n    io.println(\"mail @f0 @f1\")\n}\n";
    std::fs::write(&pado_file, src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let out = Command::new(pado)
        .args([
            "build",
            "-g1",
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build -g1 --emit-llvm");
    assert!(
        out.status.success(),
        "-g1 build failed:\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ir = std::fs::read_to_string(exe.with_extension("ll")).expect("read atf.ll");
    assert!(
        ir.contains("mail @f0 @f1"),
        "string constant was rewritten in emitted IR:\n{ir}"
    );
    let run = Command::new(&exe).output().expect("run atf");
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "mail @f0 @f1");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn call_path_on_stop_and_crash_with_g1() {
    let dir = std::env::temp_dir().join(format!("pado_call_path_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado = env!("CARGO_BIN_EXE_pado");

    // 1. Stop inside inlined functions under -g1 prints full caller chain.
    let stop_pado = dir.join("stop_chain.pa");
    std::fs::write(&stop_pado, "fn inner(x: i64) -> i64 {\n    assert(x > 0)\n    x\n}\nfn middle(x: i64) -> i64 {\n    inner(x - 10)\n}\nfn outer(x: i64) -> i64 {\n    middle(x)\n}\nfn main() {\n    let _ = outer(5)\n}\n").unwrap();
    let out = Command::new(pado).args(["run", "-g1", stop_pado.to_str().unwrap()]).output().expect("run -g1 stop");
    assert!(!out.status.success(), "expected stop to fail");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("assert failed"), "missing stop reason: {stderr}");
    assert!(stderr.contains("call path:") && stderr.contains("inner") && stderr.contains("middle") && stderr.contains("outer") && stderr.contains("main"), "missing inlined call path: {stderr}");

    // 2. Without -g, no call path is printed.
    let out_no_g = Command::new(pado).args(["run", stop_pado.to_str().unwrap()]).output().expect("run no-g stop");
    assert!(!out_no_g.status.success());
    let stderr_no_g = String::from_utf8_lossy(&out_no_g.stderr);
    assert!(stderr_no_g.contains("assert failed") && !stderr_no_g.contains("call path:"), "unexpected call path without -g: {stderr_no_g}");

    // 3. Crash (access violation / SIGSEGV) under -g1 prints crash header and call path.
    let crash_pado = dir.join("crash_chain.pa");
    std::fs::write(&crash_pado, "fn crash_inner(p: *i64) {\n    unsafe { p.write(42) }\n}\nfn crash_outer(p: *i64) {\n    crash_inner(p)\n}\nfn main() {\n    let n = BlockingIo.new().args().len()\n    let p: *i64 = unsafe { Ptr[i64].from_addr(n * 8usize) }\n    crash_outer(p)\n}\n").unwrap();
    let out_c = Command::new(pado).args(["run", "-g1", crash_pado.to_str().unwrap()]).output().expect("run -g1 crash");
    assert!(!out_c.status.success(), "expected crash to fail");
    let stderr_c = String::from_utf8_lossy(&out_c.stderr);
    assert!(stderr_c.contains("crash:") && stderr_c.contains("call path:") && stderr_c.contains("crash_inner") && stderr_c.contains("crash_outer"), "missing crash call path: {stderr_c}");

    let _ = std::fs::remove_dir_all(&dir);
}
