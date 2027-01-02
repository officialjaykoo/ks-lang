//! Moving a captured value out of a closure, and functions that end in an endless loop.

use std::process::Command;

/// Runs `pado <cmd>` and returns its success, stdout and stderr.
fn pado(tag: &str, cmd: &str, src: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("pado_capmove_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("t.pa");
    std::fs::write(&pado_file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args([cmd, "--error-format=json"])
        .arg(&pado_file)
        .output()
        .expect("run pado");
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
        ("branch", "let u = D(n: 2)\nlet h = thread_spawn(fn[move s, move u]() { if s.n == 1 { let _ = eat(move u) }\nshow(\"end\") })\nh.join()", "drop 2\nenddrop 1\n"),
        ("again", "let h = thread_spawn(fn[move s]() { let _ = eat(move s)\ns = D(n: 5) })\nh.join()", "drop 1\ndrop 5\n"),
        ("changed", "let h = thread_spawn(fn[move s]() -> D { s.n = 7\ns })\nlet d = h.join()", "drop 7\n"),
    ] {
        let src = format!("{HEAD}fn main() {{\nlet s = D(n: 1)\n{body}\n}}\n");
        assert_eq!(pado(tag, "run", &src), (true, want.to_string()), "`{tag}`");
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
        let (ok, out) = pado(&format!("bad_{tag}"), "check", &format!("{HEAD}fn main() {{\nlet s = D(n: 1)\n{body}\n}}\n"));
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
    assert_eq!(pado("loops", "run", src), (true, "9 21 10 4 4\n".to_string()));
    let (ok, out) = pado("break", "check", "fn f() -> i64 { loop { if true { break } } }\nfn main() { let _ = f() }\n");
    assert!(!ok && out.contains("E0006"), "{out}");
}

/// A `move` parameter shows `move` at the call in a closure too, but not for a view or an element of a
/// list that is `Copy`.
#[test]
fn views_and_copies_move_like_outside_of_a_closure() {
    let head = "@derive(Copy)\ntype P { a: i64, b: i64, c: i64 }\nfn put[T](inout xs: List[T], move x: T) { xs.push(move x) }\n";
    let (ok, out) = pado("mark", "check", &format!("{head}fn main() {{\nlet s = \"a\".to_string()\nlet f = fn() {{ var xs = List[String].new()\n put(&xs, s) }}\nf()\n}}\n"));
    assert!(!ok && out.contains("E0009"), "{out}");
    let (ok, out) = pado("copied", "check", &format!("{head}fn main() {{\nlet s = \"a\"\nlet f = fn() {{ var xs = List[Str].new()\n put(&xs, s) }}\nf()\n}}\n"));
    assert!(ok, "{out}");
    let src = format!(
        "{head}fn main() {{
    var (names, all) = (List[Str].new(), List[P].new())
    names.push(\"a\")
    names.push(\"b\")
    all.push(P(a: 1, b: 2, c: 3))
    var (names2, all2, sum) = (List[Str].new(), List[P].new(), 0)
    for x in names {{ put(&names2, move x) }}
    for p in all {{ put(&all2, move p) }}
    all.clear()
    for p in all2 {{ sum += p.a * 100 + p.b * 10 + p.c }}
    let s = names2[checked 1]
    let f = fn() {{ names2.push(move s) }}
    BlockingIo.new().println(f\"{{sum}} {{s}}\".to_string().as_str())
}}
"
    )
    .replace("fn() { names2", "fn[&names2]() { names2");
    assert_eq!(pado("copies", "run", &src), (true, "123 b\n".to_string()));
}

fn refused(tag: &str, src: &str, message: &str) {
    let (ok, text) = pado(tag, "check", src);
    assert!(!ok && text.contains(message), "`{tag}`: {text}");
}

/// A callee may skip a closure that it gets, and a closure may never return: what held before the call may still hold after it.
#[test]
fn a_passed_closure_may_never_run() {
    let head = "fn look(s: Str) -> bool { s.byte_len() > 0 }\nfn maybe(f: fn()) {}\nfn main() {\n var t = \"text\".to_string()\n var v: Str = t.as_str()\n";
    for (name, call) in [("skipped", "maybe(fn[&v]() { v = \"ok\" })"), ("endless", "maybe(fn() { loop {} })")] {
        let src = format!("{head} {call}\n t.push_str(\"more\")\n let _ = look(v)\n}}\n");
        refused(name, &src, "use of `v` after `t` changed");
    }
}

/// A closure without a capture list sees its variables as they are, also those that it has a copy of.
#[test]
fn a_captured_number_does_not_change() {
    let program = |list: &str| format!("fn main() {{\n var n = 1\n let f = fn{list}() => n\n n = 5\n assert(f() == 1 && n == 5)\n}}\n");
    refused("number", &program(""), "`[move n]`");
    refused("inout_number", "fn both(inout x: i64, f: fn() -> i64) -> i64 { f() }\nfn main() {\n var n = 1\n let _ = both(&n, fn() => n)\n}\n", "E0040");
    assert!(pado("kept_number", "run", &program("[move n]")).0);
    assert!(pado("number_in_a_task", "run", "use std.thread.thread_scope\nfn main() {\n thread_scope(fn(s) {\n  var n = 1\n  while n < 4 {\n   s.spawn(fn() { assert(n < 4) })\n   n += 1\n  }\n })\n}\n").0);
}
