//! Moving a captured value out of a closure, and functions that end in an endless loop.

use std::process::Command;

/// Runs `ksc <cmd>` and returns its success, stdout and stderr.
fn ksc(tag: &str, cmd: &str, src: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("ks_capmove_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("t.ks");
    std::fs::write(&ks_file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args([cmd, "--error-format=json"])
        .arg(&ks_file)
        .output()
        .expect("run ksc");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text.replace("\r\n", "\n"))
}

const HEAD: &str = r#"use std.thread.thread_spawn
extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
type D { n: i64 }
impl Drop for D { fn drop(inout self) { show(f"drop {self.n}\n".to_string().as_str()) } }
impl D { fn done(move self) -> i64 { self.n } }
fn eat(move d: D) -> i64 { d.n }
type B { a: D, b: D }
"#;

/// A thread or task body runs once, so it may move captured values out. The rest drops with it.
#[test]
fn threads_and_tasks_move_captured_values_out() {
    for (tag, body, want) in [
        ("arg", "let u = D(n: 2)\nlet h = thread_spawn(fn[move s, move u]() -> i64 { eat(move s) + u.n })\nlet _ = h.join()", "drop 1\ndrop 2\n"),
        ("result", "let u = D(n: 2)\nlet h = thread_spawn(fn[move s, move u]() -> D { u })\nlet d = h.join()", "drop 1\ndrop 2\n"),
        ("field", "let p = B(a: move s, b: D(n: 2))\nlet h = thread_spawn(fn[move p]() -> i64 { eat(move p.a) + p.b.n })\nlet _ = h.join()", "drop 1\ndrop 2\n"),
        ("task", "let u = D(n: 2)\ntask_group g { g.start(fn[move s, move u]() { let _ = s.done() }) }", "drop 1\ndrop 2\n"),
        ("iter", "var xs = List[D].new()\nxs.push(move s)\nxs.push(D(n: 2))\nxs.push(D(n: 3))\nlet it = xs.into_iter()\nlet h = thread_spawn(fn[move it]() -> i64 {\n    for d in it { if d.n == 2 { return d.n } }\n    0\n})\nlet _ = h.join()", "drop 1\ndrop 2\ndrop 3\n"),
    ] {
        let src = format!("{HEAD}fn main() {{\nlet s = D(n: 1)\n{body}\n}}\n");
        assert_eq!(ksc(tag, "run", &src), (true, want.to_string()), "`{tag}`");
    }
}

/// Any other closure could run again after the value is gone.
#[test]
fn other_closures_may_not_move_captured_values_out() {
    for (tag, code, body) in [
        ("arg", "E0011", "let f = fn[move s]() -> i64 { eat(move s) }\nlet _ = f() + f()"),
        ("method", "E0011", "let f = fn[move s]() -> i64 { s.done() }\nlet _ = f()"),
        ("result", "E0011", "let f = fn[move s]() -> D { s }\nlet _ = f()"),
        ("boxed", "E0011", "let f: Box[fn() -> i64] = Box.new(fn[move s]() -> i64 { eat(move s) })\nlet _ = f()"),
        ("by reference", "E0006", "let f = fn() -> i64 { eat(move s) }\nlet _ = f()"),
        ("unmarked", "E0009", "let h = thread_spawn(fn[move s]() -> i64 { eat(s) })\nlet _ = h.join()"),
        ("twice", "E0011", "let h = thread_spawn(fn[move s]() -> i64 { eat(move s) + s.n })\nlet _ = h.join()"),
        ("loop", "E0011", "let h = thread_spawn(fn[move s]() -> i64 { loop { let _ = eat(move s) } })\nlet _ = h.join()"),
    ] {
        let (ok, out) = ksc(&format!("bad_{tag}"), "check", &format!("{HEAD}fn main() {{\nlet s = D(n: 1)\n{body}\n}}\n"));
        assert!(!ok && out.contains(code), "`{tag}` wants {code}:\n{out}");
    }
}

#[test]
fn an_endless_loop_may_end_a_function() {
    let src = r#"fn first(xs: List[i64], n: i64) -> i64 {
    var i = 0usize
    loop {
        if xs[checked i] > n { return xs[i] }
        for k in 0..3 { if k == 1 { break } }
        i += 1usize
    }
}
fn text(n: i64) -> String {
    var i = n
    loop {
        loop {
            i += 1
            if i % 7 == 0 { break }
        }
        if i > 20 { return f"{i}".to_string() }
    }
}
fn pick(b: bool) -> i64 {
    var i = 0
    let r = if b { 5 } else {
        loop {
            i += 1
            if i > 3 { return i }
        }
    }
    r * 2
}
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    xs.push(9)
    let f = fn(v: i64) -> i64 { loop { if v > 0 { return v } } }
    BlockingIo.new().println(f"{first(xs, 3)} {text(1)} {pick(true)} {pick(false)} {f(4)}".to_string().as_str())
}
"#;
    assert_eq!(ksc("loops", "run", src), (true, "9 21 10 4 4\n".to_string()));
    let (ok, out) = ksc("break", "check", "fn f() -> i64 { loop { if true { break } } }\nfn main() { let _ = f() }\n");
    assert!(!ok && out.contains("E0006"), "{out}");
}
