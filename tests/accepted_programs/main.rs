//! Correct programs that were once rejected, each group with the wrong programs next to them.
//!
//! A case is `=== name | expected`: lines of output joined by `,`, an error code, `trap`, or
//! `trap after` those lines. A program that crashes in another way does not write them out.

mod borrows;
mod closures;
mod effects;
mod generics;
mod input_output;
mod lent_elements;
mod messages;
mod parallel;
mod proofs;
mod similar_names;
mod values;

use std::process::Command;

fn check_cases(cases: &str) {
    let mut bad = String::new();
    for case in cases.split("=== ").skip(1) {
        let (head, src) = case.split_once('\n').unwrap();
        let (name, want) = head.split_once(" | ").unwrap();
        let dir = std::env::temp_dir().join(format!("pado_accepted_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.pa"), src).unwrap();
        let rejected = want.starts_with("E00");
        let out = Command::new(env!("CARGO_BIN_EXE_pado"))
            .current_dir(&dir)
            .args(if rejected { &["check"][..] } else { &["run", "--count-allocs"] })
            .args(["--error-format=json", "t.pa"])
            .output()
            .expect("run pado");
        let _ = std::fs::remove_dir_all(&dir);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let ok = if rejected {
            !out.status.success() && want.split(" & ").all(|w| stdout.contains(w) || stderr.contains(w))
        } else if want == "trap" {
            !out.status.success() && !stdout.contains("\"code\"") && !stderr.contains("\"code\"")
        } else if let Some(lines) = want.strip_prefix("trap after ") {
            !out.status.success() && stdout.lines().collect::<Vec<_>>().join(",") == lines
        } else {
            out.status.success() && stdout.lines().collect::<Vec<_>>().join(",") == want
        };
        if !ok {
            bad += &format!("`{name}` wants {want}:\n{stdout}{stderr}\n");
        }
    }
    assert!(bad.is_empty(), "{bad}");
}

/// Builds `src` and runs it in its own directory, once for each `(input, threads)`.
fn build_and_run(name: &str, src: &str, runs: &[(&[u8], &str)]) -> Vec<String> {
    use std::io::Write;
    use std::process::Stdio;
    let dir = std::env::temp_dir().join(format!("pado_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let exe = dir.join("t.exe");
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["build", "t.pa", "-o", "t.exe"]).output().expect("run pado");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let outputs = runs.iter().map(|(input, threads)| {
        let mut child = Command::new(&exe)
            .current_dir(&dir)
            .env("PADO_THREADS", threads)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("run the program");
        child.stdin.take().unwrap().write_all(input).unwrap();
        let start = std::time::Instant::now();
        while child.try_wait().unwrap().is_none() {
            if start.elapsed().as_secs() > 60 {
                let _ = child.kill();
                panic!("{name} with {threads} threads hangs");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{name} with {threads} threads: {:?}", out.status);
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
    });
    let outputs = outputs.collect();
    let _ = std::fs::remove_dir_all(&dir);
    outputs
}

/// Builds `src` with `flags`, runs it with `arg`, and gives what it writes to stdout and stderr.
fn build_and_stop(name: &str, flags: &[&str], src: &str, args: &[&str]) -> Vec<(bool, String, String)> {
    let dir = std::env::temp_dir().join(format!("pado_stop_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let exe = dir.join("t.exe");
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["build", "t.pa", "-o", "t.exe"]).args(flags).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = |arg: &&str| {
        let out = Command::new(&exe).arg(arg).output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        (out.status.success(), text(&out.stdout), text(&out.stderr))
    };
    let results = args.iter().map(run).collect();
    let _ = std::fs::remove_dir_all(&dir);
    results
}

/// The place and code of each error of `pado check` for these files, where `main.pa` is the root.
fn errors_of(name: &str, files: &[(&str, &str)]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("pado_errors_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, src) in files {
        std::fs::write(dir.join(file), src).unwrap();
    }
    let args = ["check", "main.pa", "--error-format=json"];
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(args).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let field = |line: &str, name: &str| {
        let rest = line.split_once(&format!("\"{name}\":")).unwrap_or_else(|| panic!("{line}")).1;
        rest.trim_start_matches('"').split([',', '"', '}']).next().unwrap().to_string()
    };
    let place = |l: &str| format!("{}:{} {}", field(l, "file").trim_end_matches(".pa"), field(l, "line_start"), field(l, "code"));
    err.lines().map(place).collect()
}
