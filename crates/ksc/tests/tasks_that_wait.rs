//! `IocpIo`: functions and tasks that wait without a thread. `tests/waiting` has the programs that run,
//! each with many schedules: `KS_RANDOM_SCHEDULE` moves tasks to other queues and wakes them for nothing.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("ks_test_tasks_that_wait").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a directory");
    dir
}

fn build(name: &str, src: &Path, flags: &[&str]) -> Result<PathBuf, String> {
    let exe = src.parent().expect("a directory").join(format!("{name}.exe"));
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).arg("build").arg(src).args(flags).arg("-o").arg(&exe).output().expect("run ksc");
    if out.status.success() { Ok(exe) } else { Err(String::from_utf8_lossy(&out.stderr).into_owned()) }
}

/// The output of a program, which must not hang.
fn output(exe: &Path, seed: usize, threads: usize) -> String {
    let mut run = Command::new(exe);
    if seed != 0 {
        run.env("KS_RANDOM_SCHEDULE", seed.to_string());
    }
    if threads != 0 {
        run.env("KS_THREADS", threads.to_string());
    }
    let mut child = run.stdout(std::process::Stdio::piped()).spawn().expect("run the program");
    let start = Instant::now();
    while child.try_wait().expect("its status").is_none() {
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            panic!("{} hangs with seed {seed} and {threads} threads", exe.display());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let out = child.wait_with_output().expect("its output");
    assert!(out.status.success(), "{} fails with seed {seed} and {threads} threads: {}", exe.display(), out.status);
    String::from_utf8(out.stdout).expect("text")
}

fn runs(name: &str, seeds: usize, expected: &str) {
    let src = dir(name).join("main.ks");
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/waiting").join(format!("{name}.ks"));
    std::fs::copy(from, &src).expect("the program");
    let exe = build(name, &src, &[]).unwrap_or_else(|e| panic!("{name}: {e}"));
    for seed in 0..seeds {
        for threads in [0, 1, 2] {
            assert_eq!(output(&exe, seed, threads), expected, "{name} with seed {seed} and {threads} threads");
        }
    }
}

fn fails(name: &str, body: &str, code: &str, says: &str) {
    let src = dir(name).join("main.ks");
    std::fs::write(&src, body).expect("the program");
    let e = build(name, &src, &[]).expect_err(name);
    let plain: String = e.split('\x1b').map(|s| s.strip_prefix('[').and_then(|s| s.split_once('m')).map_or(s, |x| x.1)).collect();
    assert!(plain.contains(code) && plain.contains(says), "{name}: {plain}");
}

#[test]
fn frames_keep_values_borrows_and_drops() {
    runs("frames", 12, "7010 12036\n353\n8\nerr\n222750 102\n");
}

#[test]
fn a_function_waits_for_tasks_that_call_it() {
    runs("fork_join", 8, "6765\n20\n");
}

#[test]
fn many_tasks_sleep_at_once() {
    runs("sleepers", 8, "4950\n9900\n14850\n19800\n24750\n29700\n");
}

#[test]
fn threads_block_until_their_frame_is_done() {
    runs("threads", 4, "ok\n");
}

#[cfg(windows)]
#[test]
fn a_hundred_connections_echo() {
    runs("echo", 10, "errors 0 echoed 150000\nsum 7425000\n");
}

#[cfg(windows)]
#[test]
fn reads_time_out_and_refusals_are_told() {
    runs("timeouts", 1, "timeouts 20\nrefused\n");
}

#[test]
fn what_cannot_wait_is_an_error() {
    fails(
        "recursion",
        "fn a(io: Io, n: i64) {\n    io.sleep(Duration.from_millis(1u64))\n    b(io, n)\n}\nfn b(io: Io, n: i64) { if n > 0 { a(io, n - 1) } }\nfn main() { a(IocpIo.new(), 3) }\n",
        "E0058",
        "calls itself and may wait",
    );
    fails(
        "par_for",
        "fn main() {\n    let io = IocpIo.new()\n    par for i in 0..10 { io.sleep(Duration.from_millis(1u64)) }\n}\n",
        "E0059",
        "the body of a `par for`",
    );
    fails(
        "boxed",
        "fn main() {\n    let f: Box[fn(IocpIo) -> ()] = Box.new(fn(io: IocpIo) { io.sleep(Duration.from_millis(1u64)) })\n    f(IocpIo.new())\n}\n",
        "E0059",
        "a `Box[fn]`",
    );
    fails(
        "lock_in_option",
        "fn main() {\n    let io = IocpIo.new()\n    let mu = Mutex[i64].new(1)\n    let o = mu.try_lock()\n    task_group g { g.start(fn() { io.sleep(Duration.from_millis(1u64)) }) }\n    io.println(f\"{o.is_some()}\")\n}\n",
        "E0043",
        "at the end of a `task_group`",
    );
    fails(
        "not_in_main",
        "fn f() { IocpIo.new().sleep(Duration.from_millis(1u64)) }\nfn main() { f() }\n",
        "E0042",
        "`IocpIo.new()` is only allowed in `main`",
    );
}

/// With `BlockingIo` the same code may recurse and wait anywhere.
#[test]
fn blocking_io_has_no_such_limits() {
    let src = dir("blocking").join("main.ks");
    let text = "fn a(io: Io, n: i64) {\n    io.sleep(Duration.from_millis(1u64))\n    if n > 0 { a(io, n - 1) }\n}\nfn main() {\n    let io = BlockingIo.new()\n    a(io, 3)\n    par for i in 0..4 { a(io, i) }\n    io.println(\"done\")\n}\n";
    std::fs::write(&src, text).expect("the program");
    let exe = build("blocking", &src, &[]).expect("builds");
    assert_eq!(output(&exe, 0, 0), "done\n");
}
