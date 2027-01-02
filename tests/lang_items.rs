//! Std types are known by `@lang` id, never by name, and no attribute is ignored.

use std::path::Path;

#[path = "support/check.rs"]
mod support;

fn check(src: &str) -> Result<(), (String, String, String)> {
    support::check(src).map_err(|e| (e.code, e.message, e.hint.unwrap_or_default()))
}

/// The code of the function `bump`.
fn bump_ir(src: &str) -> String {
    let dir = std::env::temp_dir().join(format!("pado_lang_items_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["build", "t.pa", "--emit-llvm"]).output().unwrap();
    assert!(out.status.success(), "{}\n{src}", String::from_utf8_lossy(&out.stderr));
    let ir = std::fs::read_to_string(dir.join("t.ll")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let line = ir.lines().find(|l| l.starts_with("define ") && l.contains("@bump(")).expect("bump is compiled");
    let start = ir.find(line).unwrap();
    let len = ir[start..].find("\n}").expect("function ends");
    ir[start..start + len].to_string()
}

/// A user type gets the same code whatever it is called.
#[test]
fn user_types_named_like_std_types_compile_the_same() {
    let program = |name: &str| {
        format!(
            r#"
type {name} {{ a: i64, b: i64, c: i64 }}
@cold fn bump(n: usize, inout c: {name}, d: {name}) -> i64 {{
    var i = 0usize
    while i < n {{
        c.a += d.a + d.b
        c.b += d.c
        i += 1usize
    }}
    if n > 1000usize {{ bump(n / 2usize, &c, d) }} else {{ c.a }}
}}
fn main() {{
    var c = {name}(a: 1, b: 2, c: 3)
    let d = {name}(a: 4, b: 5, c: 6)
    assert(bump(BlockingIo.new().args().len() * 5000usize, &c, d) != 0)
}}
"#
        )
    };
    let expected = bump_ir(&program("Vec3"));
    assert!(expected.contains("noalias"), "{expected}");
    for name in ["Condvar", "Region", "Bytes", "String", "ThreadScope", "AtomicI64"] {
        let got = bump_ir(&program(name)).replace(&format!("%{name}"), "%Vec3");
        assert_eq!(got, expected, "a type called `{name}`");
    }
}

#[test]
fn unknown_and_misplaced_attributes_are_rejected() {
    // (program, message, hint)
    let bad = [
        ("@noinlin\nfn main() {}", "unknown attribute `@noinlin`", "known attributes here are"),
        ("@inline\nfn main() {}", "unknown attribute `@inline`", "`@cold`"),
        ("@clod\nfn f() {}\nfn main() {}", "unknown attribute `@clod`", "did you mean `@cold`?"),
        ("@fastmath\nfn f() {}\nfn main() {}", "unknown attribute `@fastmath`", "did you mean `@fast_math`?"),
        ("@sao\ntype P { x: i64 }\nfn main() {}", "unknown attribute `@sao`", "did you mean `@soa`?"),
        ("@drive(Eq)\ntype P { x: i64 }\nfn main() {}", "unknown attribute `@drive`", "did you mean `@derive`?"),
        (
            "type P { x: i64 }\nimpl P {\n    @col\n    fn f(self) {}\n}\nfn main() {}",
            "unknown method attribute `@col`",
            "did you mean `@cold`?",
        ),
        ("@noinline\nfn main() {}", "only the standard library may use `@noinline`", ""),
        (
            "@lang(List, owns_memory)\ntype L { p: usize }\nfn main() {}",
            "only the standard library may use `@lang`",
            "",
        ),
        ("@test\ntype P { x: i64 }\nfn main() {}", "`@test` is only supported on `fn`", ""),
        ("@fast_math\ntype P { x: f64 }\nfn main() {}", "`@fast_math` is only supported on `fn`", ""),
        ("@test(slow)\nfn t() {}\nfn main() {}", "`@test` takes no arguments", ""),
        ("@cold\n@cold\nfn f() {}\nfn main() {}", "duplicate attribute `@cold`", "remove one"),
        (
            "type P { x: i64 }\nimpl P {\n    @cold\n    @cold\n    fn f(self) {}\n}\nfn main() {}",
            "duplicate attribute `@cold`",
            "remove one",
        ),
    ];
    for (src, message, hint) in bad {
        let e = check(src).err().unwrap_or_else(|| panic!("accepted:\n{src}"));
        assert!(e.1.contains(message), "{e:?}\n{src}");
        assert!(e.2.contains(hint), "{e:?}\n{src}");
    }
    let good = r#"
@derive(Eq)
@derive(Debug)
@align(16)
type P { x: i64 }
@soa
type Q { x: i64 }
impl P {
    @cold
    @fast_math
    fn f(self) -> i64 { self.x }
}
@cold
@fast_math
fn g() -> f64 { 1.0 }
@test
fn t() { assert(P(x: 1).f() == 1) }
fn main() { let _ = g() }
"#;
    check(good).unwrap_or_else(|e| panic!("{e:?}"));
}

/// Names of std types stay free for user types.
#[test]
fn user_box_is_not_std_box() {
    let src = r#"
type Box[T] { v: T }
fn main() {
    let b = Box[i64](v: 3)
    assert(b.v == 3)
}
"#;
    check(src).unwrap_or_else(|e| panic!("{e:?}"));
}
