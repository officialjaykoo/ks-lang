//! `EventedIo`: functions and tasks that wait without a thread. `tests/waiting` has the programs that run,
//! each with many schedules: `PADO_RANDOM_SCHEDULE` moves tasks to other queues and wakes them for nothing.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("pado_test_tasks_that_wait").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a directory");
    dir
}

fn build(name: &str, src: &Path, flags: &[&str]) -> Result<PathBuf, String> {
    let exe = src.parent().expect("a directory").join(format!("{name}.exe"));
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("build").arg(src).args(flags).arg("-o").arg(&exe).output().expect("run pado");
    if out.status.success() { Ok(exe) } else { Err(String::from_utf8_lossy(&out.stderr).into_owned()) }
}

/// The output of a program, which must not hang.
fn output(exe: &Path, seed: usize, threads: usize) -> String {
    let mut run = Command::new(exe);
    if seed != 0 {
        run.env("PADO_RANDOM_SCHEDULE", seed.to_string());
    }
    if threads != 0 {
        run.env("PADO_THREADS", threads.to_string());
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

fn text(name: &str) -> String {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/waiting").join(format!("{name}.pa"));
    std::fs::read_to_string(from).expect("the program")
}

fn runs(name: &str, seeds: usize, expected: &str) {
    runs_with(name, &text(name), seeds, &[0, 1, 2], expected);
}

/// The program with `BlockingIo`. With one thread, tasks that need each other to go on would stop.
fn runs_blocking(name: &str, seeds: usize, threads: &[usize], expected: &str) {
    let text = text(name).replace("\r\n", "\n").replace("use std.io.EventedIo\n", "").replace("EventedIo.new()", "BlockingIo.new()");
    runs_with(&format!("{name}_blocking"), &text, seeds, threads, expected);
}

fn runs_with(name: &str, text: &str, seeds: usize, threads: &[usize], expected: &str) {
    let src = dir(name).join("main.pa");
    std::fs::write(&src, text).expect("the program");
    let exe = build(name, &src, &[]).unwrap_or_else(|e| panic!("{name}: {e}"));
    for seed in 0..seeds {
        for &threads in threads {
            assert_eq!(output(&exe, seed, threads), expected, "{name} with seed {seed} and {threads} threads");
        }
    }
}

/// What the programs of `fails` use of std.
const USES: &str = "use std.io.EventedIo
use std.rc.Rc
use std.sync.Condvar
use std.sync.Mutex
use std.sync.Receiver
use std.sync.channel
use std.task.Task
use std.thread.JoinHandle
use std.thread.thread_scope
use std.thread.thread_spawn
use std.time.Duration
";

fn fails(name: &str, body: &str, code: &str, says: &str) {
    let src = dir(name).join("main.pa");
    std::fs::write(&src, format!("{USES}{body}")).expect("the program");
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

#[test]
fn tasks_have_results() {
    let part = "300 task 7 1 task 8 2.5 9\n494000\n";
    runs("results", 6, &format!("{part}{part}46368 5 5\n0\n"));
}

#[test]
fn a_thread_runs_the_task_it_waits_for() {
    runs("nested_results", 6, "7657\n7650\n7659\n7652\n7653\n");
}

#[test]
fn jobs_in_jobs_all_run_once() {
    runs("nested_jobs", 12, &"2584 1265 182280000\n".repeat(5));
}

#[test]
fn short_sleeps_end_and_never_too_early() {
    runs("short_sleeps", 10, "1 0\n3 0\n40 0\n400 0\n");
}

#[test]
fn channels_conditions_and_threads_wake_tasks() {
    let mut expected = String::new();
    for cap in [1, 2, 7, 64, 0] {
        for (s, r) in [(1, 1), (4, 1), (1, 4), (5, 5)] {
            expected += &format!("{cap} {s} {r} {}\n", s * 150);
        }
    }
    runs("channels", 10, &(expected + "200 570 1999000\n"));
}

#[test]
fn every_wait_with_an_io_ends_if_its_task_is_canceled() {
    runs("cancel_waits", 6, "93333333 123\n");
    runs_blocking("cancel_waits", 3, &[0, 1, 2], "93333333 123\n");
    runs("cancel_own_io", 3, "true\ntrue true\ntrue\n");
}

#[test]
fn a_task_cancels_its_group() {
    runs("cancel_from_inside", 6, "7 true true true\n");
    runs_blocking("cancel_from_inside", 3, &[8], "7 true true true\n");
    let start = "fn main() {\n    task_group g {\n        g.start(fn() { g.start(fn() { }) })\n    }\n}\n";
    fails("start_from_inside", start, "E0033", "`g` of type `TaskGroup`");
    let passed = "use std.task.TaskGroup\nfn stop(g: TaskGroup) { g.cancel_all() }\nfn main() {\n    task_group g {\n        g.start(fn() { stop(g) })\n    }\n}\n";
    fails("group_from_inside", passed, "E0033", "`g` of type `TaskGroup`");
}

#[test]
fn errors_cancel_the_rest_of_a_group_and_cleanup_is_shielded() {
    let expected = "try -6\nreturn -5\nok 6\nbreak 20\nchild -900\nclean true 1131 7\nticks 60 loops 2000\nbody 1 -3\n";
    runs("cancel_groups", 6, expected);
    runs_blocking("cancel_groups", 6, &[0, 1, 2], expected);
}

#[test]
fn a_cancel_that_meets_the_end_of_a_wait_loses_nothing() {
    runs("cancel_races", 10, "ok\n");
    runs_blocking("cancel_races", 6, &[0, 2], "ok\n");
}

#[test]
fn a_canceled_read_ends_after_the_system_is_done_with_its_buffer() {
    runs("cancel_sockets", 8, "ends 1111\nraces 150\naccepts 20\n");
}

#[test]
fn a_task_without_a_result_has_no_handle() {
    let body = "fn main() {\n    let io = EventedIo.new()\n    task_group g {\n        let t = g.start(fn() { let _ = io.sleep(Duration.from_millis(1u64)) })\n        t.cancel()\n    }\n}\n";
    fails("no_handle", body, "E0004", "let the closure that `g.start` gets return a value");
}

#[test]
fn a_group_outlives_a_move_to_another_worker() {
    runs("moving_groups", 6, "8000\n");
}

#[test]
fn a_hundred_connections_echo() {
    runs("echo", 10, "errors 0 echoed 150000\nsum 7425000\n");
}

#[test]
fn long_tasks_do_not_keep_others_from_the_network() {
    runs_with("busy_tasks", &text("busy_tasks"), 5, &[4], "at once\n");
}

#[test]
fn reads_time_out_and_refusals_are_told() {
    runs("timeouts", 1, "timeouts 20\nrefused\n");
}

/// Whichever `Io` set the limit, and not once it is off again.
#[test]
fn a_limit_of_blocking_io_holds_for_tasks() {
    runs("mixed_timeouts", 1, "read timed out on time\nwrite timed out on time\nread 1\n");
}

#[test]
fn what_cannot_wait_is_an_error() {
    fails(
        "recursion",
        "fn a(io: Io, n: i64) {\n    let _ = io.sleep(Duration.from_millis(1u64))\n    b(io, n)\n}\nfn b(io: Io, n: i64) { if n > 0 { a(io, n - 1) } }\nfn main() { a(EventedIo.new(), 3) }\n",
        "E0058",
        "calls itself and may wait",
    );
    fails(
        "par_for",
        "fn main() {\n    let io = EventedIo.new()\n    par for i in 0..10 { let _ = io.sleep(Duration.from_millis(1u64)) }\n}\n",
        "E0059",
        "the body of a `par for`",
    );
    fails(
        "boxed",
        "fn main() {\n    let f: Box[fn(EventedIo) -> ()] = Box.new(fn(io: EventedIo) { let _ = io.sleep(Duration.from_millis(1u64)) })\n    f(EventedIo.new())\n}\n",
        "E0059",
        "a `Box[fn]`",
    );
    fails(
        "lock_in_option",
        "fn main() {\n    let io = EventedIo.new()\n    let mu = Mutex[i64].new(1)\n    let o = mu.try_lock()\n    task_group g { g.start(fn() { let _ = io.sleep(Duration.from_millis(1u64)) }) }\n    io.println(f\"{o.is_some()}\")\n}\n",
        "E0043",
        "at the end of a `task_group`",
    );
    fails(
        "not_in_main",
        "fn f() { let _ = EventedIo.new().sleep(Duration.from_millis(1u64)) }\nfn main() { f() }\n",
        "E0042",
        "`EventedIo.new()` is only allowed in `main`",
    );
}

#[test]
fn what_blocks_the_thread_of_tasks_is_an_error() {
    let with = |body: &str| format!("fn main() {{\n    let io = EventedIo.new()\n    let _ = io.sleep(Duration.from_millis(1u64))\n{body}\n}}\n");
    fails("recv", &with("    let (tx, rx) = channel[i64](1usize)\n    let _ = rx.recv()"), "E0060", "`Receiver.recv` blocks the thread");
    fails("join", &with("    let h = thread_spawn(fn() { 5 })\n    let _ = h.join()"), "E0060", "`JoinHandle.join` blocks the thread");
    let below = "fn get(rx: Receiver[i64]) -> bool { rx.recv().is_ok() }\n".to_string();
    fails("below", &(below + &with("    let (tx, rx) = channel[i64](1usize)\n    let _ = get(rx)")), "E0060", "`get` blocks the thread");
    let boxed = "    let (tx, rx) = channel[i64](1usize)\n    let f: Box[fn() -> bool] = Box.new(fn[move rx]() => rx.recv().is_ok())\n    let _ = f()";
    fails("boxed", &with(boxed), "E0060", "a closure that this `Box[fn]` can have blocks the thread");
    fails(
        "second_lock",
        &with("    let a = Mutex[i64].new(1)\n    let b = Mutex[i64].new(1)\n    let cv = Condvar.new()\n    let other = a.lock()\n    var guard = b.lock()\n    let _ = cv.wait_on(io, &guard)\n    io.println(f\"{other.value()}\")"),
        "E0043",
        "by `other`",
    );
}

#[test]
fn threads_are_joined_before_the_end_of_their_handles() {
    runs("joined_threads", 6, "5 6 108 7 9 0\n");
    let start = "fn main() {\n    let io = EventedIo.new()\n    let _ = io.sleep(Duration.from_millis(1u64))\n";
    let list = "    var hs = List[JoinHandle[i64]].new()\n    hs.push(thread_spawn(fn() { 5 }))\n";
    for (name, body, says) in [
        ("forgotten", "    let h = thread_spawn(fn() { 5 })", "the end of `h`"),
        ("discarded", "    let _ = thread_spawn(fn() { 5 })", "the end of `_`"),
        ("one_way", "    let h = thread_spawn(fn() { 5 })\n    if io.args().len() > 1usize { return }\n    let _ = h.join_on(io)", "the end of `h`"),
        ("overwritten", "    var h = thread_spawn(fn() { 5 })\n    h = thread_spawn(fn() { 5 })\n    let _ = h.join_on(io)", "the end of `h`"),
        ("in_option", "    let h = Some(thread_spawn(fn() { 5 }))", "the end of `h`"),
        ("in_box", "    let h = thread_spawn(fn() { 5 })\n    let f = Box.new(fn[move h]() -> i64 { 3 })", "the end of `f`"),
        ("in_task", "    let h = thread_spawn(fn() { 5 })\n    task_group g { g.start(fn[move h]() { let _ = io.sleep(Duration.from_millis(1u64)) }) }", "the end of `h`"),
        ("scope", "    thread_scope(fn(s) { s.spawn(fn() { let x = 1 }) })", "`thread_scope` blocks the thread"),
    ] {
        fails(name, &format!("{start}{body}\n}}\n"), "E0060", says);
    }
    fails("in_list", &format!("{start}{list}}}\n"), "E0060", "the end of `hs`");
    fails("break", &format!("{start}{list}    for h in hs.into_iter() {{\n        let _ = h.join_on(io)\n        break\n    }}\n}}\n"), "E0060", "the end of this value");
    // The place is in the program, although it happens in std.
    let kept = "    hs.retain(fn(h) -> bool {\n        let _ = io.sleep(Duration.from_millis(1u64))\n        false\n    })\n    for h in hs.into_iter() { let _ = h.join_on(io) }\n";
    fails("in_std", &format!("{start}{list}{kept}}}\n"), "E0060", "in `List.retain`, the end of this value");
    fails("below", &format!("fn f() {{ let h = thread_spawn(fn() {{ 5 }}) }}\n{start}    f()\n}}\n"), "E0060", "`f` blocks the thread");
}

#[test]
fn a_result_stays_with_who_started_the_task() {
    let with = |body: &str| format!("fn main() {{\n    let s = \"abc\".to_string()\n    task_group g {{\n{body}\n    }}\n}}\n");
    fails("borrowed_result", &with("        let t = g.start(fn() { s.as_str() })"), "E0006", "may not borrow");
    fails("rc_result", &with("        let t = g.start(fn() { Rc[i64].new(5) })"), "E0033", "not `Sendable`");
    fails("moved_handle", &with("        let t = g.start(fn() { 5 })\n        g.start(fn[move t]() { let _ = t.is_done() })"), "E0033", "`Task[i64]`");
    let outside = "fn main() {\n    var ts = List[Task[i64]].new()\n    task_group g {\n        ts.push(g.start(fn() { 5 }))\n        g.start(fn() { let _ = ts.len() })\n    }\n}\n";
    fails("shared_handle", outside, "E00", "");
    let shared = "fn main() {\n    var ts = List[Task[i64]].new()\n    task_group g { ts.push(g.start(fn() { 5 })) }\n    task_group g { g.start(fn() { let _ = ts.len() }) }\n}\n";
    fails("shared_handle_later", shared, "E0033", "is not `Sync`");
}

/// With `BlockingIo` the same code may recurse and wait anywhere.
#[test]
fn blocking_io_has_no_such_limits() {
    let src = dir("blocking").join("main.pa");
    let text = "use std.time.Duration\nfn a(io: Io, n: i64) {\n    let _ = io.sleep(Duration.from_millis(1u64))\n    if n > 0 { a(io, n - 1) }\n}\nfn main() {\n    let io = BlockingIo.new()\n    a(io, 3)\n    par for i in 0..4 { a(io, i) }\n    io.println(\"done\")\n}\n";
    std::fs::write(&src, text).expect("the program");
    let exe = build("blocking", &src, &[]).expect("builds");
    assert_eq!(output(&exe, 0, 0), "done\n");
}

#[test]
fn blocking_io_long_wait_wakes_without_lost_wakeup() {
    let src = dir("blocking_sleep_wake").join("main.pa");
    let text = "use std.sync.AtomicI64\nuse std.sync.Ordering\nuse std.time.Duration\nfn main() {\n    let io = BlockingIo.new()\n    var sum = AtomicI64.new(0)\n    task_group g {\n        let _ = g.start(fn() {\n            let _ = io.sleep(Duration.from_millis(20u64))\n            let _ = sum.fetch_add(10, Ordering.Relaxed)\n        })\n        for _ in 0..3 {\n            let _ = g.start(fn() {\n                let _ = io.sleep(Duration.from_millis(2u64))\n                let _ = sum.fetch_add(1, Ordering.Relaxed)\n            })\n        }\n    }\n    io.println(f\"{sum.load(Ordering.Relaxed)}\")\n}\n";
    std::fs::write(&src, text).expect("the program");
    let exe = build("blocking_sleep_wake", &src, &[]).expect("builds");
    assert_eq!(output(&exe, 0, 0), "13\n");
}
