//! `Never`: functions that never return, and `assert(false)`.

use std::process::Command;

/// Runs `pado <cmd>` and returns its success, stdout and stderr.
fn pado(tag: &str, cmd: &str, src: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("pado_never_{tag}_{}", std::process::id()));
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


#[test]
fn a_call_that_never_returns_fits_every_type() {
    let src = r#"extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
fn fail(code: i64) -> Never {
    show(f"fail {code}\n".to_string().as_str())
    assert(false)
}
fn deep(n: i64) -> Never { if n > 3 { fail(n) } else { deep(n + 1) } }
fn spin() -> Never { loop { } }
type G { n: i64 }
impl G { fn quit(self) -> Never { deep(self.n) } }
fn pick[T](move v: Option[T]) -> T { match v { Some(x) => x, None => fail(7) } }
fn pick2(move v: Option[String]) -> String { match v { None => assert(false), Some(x) => x } }
fn sign(n: i64) -> i64 { if n > 0 { 1 } else { if n < 0 { -1 } else { fail(0) } } }
fn wait(n: i64) -> i64 {
    let x = if n > 0 { 5 } else { spin() }
    x + 1
}
fn all(n: i64) -> i64 { match n { 1 => { return 5 }, _ => { return 6 } } }
fn inner(n: i64) -> i64 {
    if n > 0 { return 2 }
    let g = match fail(n) { _ => 1 }
    g + sign(fail(n)) * fail(n)
}
fn main() {
    let io = BlockingIo.new()
    let a = pick2(Some("a".to_string()))
    io.println(f"{pick(Some(3))} {a} {sign(-4)} {wait(4)} {all(1)} {inner(1)}".to_string().as_str())
    let g = G(n: 1)
    g.quit()
}
"#;
    let (ok, out) = pado("fits", "run", src);
    assert!(!ok && out.starts_with("3 a -1 6 5 2\nfail 4\n"), "{out}");
}

#[test]
fn never_is_checked() {
    for (tag, text, src) in [
        ("end", "its end can be reached", "fn f(n: i64) -> Never { if n > 0 { assert(false) } }"),
        ("cond", "its end can be reached", "fn f(n: i64) -> Never { assert(n > 0) }"),
        ("while_true", "its end can be reached", "fn f() -> Never { while true { } }"),
        ("break", "its end can be reached", "fn f(n: i64) -> Never { loop { if n > 0 { break } } }"),
        ("return", "`return` in a function that returns `Never`", "fn f(n: i64) -> Never {\n    if n > 0 { return }\n    loop { }\n}"),
        ("param", "`Never` is not the type of a value", "fn f(n: Never) { }"),
        ("type_arg", "`Never` is not the type of a value", "fn f() { let x = List[Never].new() }"),
        ("extern", "`Never` is not the type of a value", "extern \"C\" fn exit(c: i32) -> Never"),
        ("value", "is no function value", "fn g() -> Never { loop { } }\nfn f() { let h = g }"),
    ] {
        let (ok, out) = pado(tag, "check", &format!("{src}\nfn main() {{ }}\n"));
        assert!(!ok && out.contains(text), "`{tag}` wants {text}:\n{out}");
    }
}
