//! Std types are known by `@lang` id, never by name, and no attribute is ignored.

use std::path::Path;

fn check(src: &str) -> Result<ks_sema::HirModule, (&'static str, String, String)> {
    let ast = ks_syntax::parse(src)
        .map_err(|e| (e.code, e.message, e.hint.unwrap_or_default()))?;
    ks_sema::check_module(&ast).map_err(|e| (e.code, e.message, e.hint.unwrap_or_default()))
}

/// The IR of the function `bump`.
fn bump_ir(src: &str) -> String {
    let hir = check(src).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
    let ir = ks_codegen::emit_unoptimized_ir(&ks_mir::lower_and_verify(&hir).expect("MIR"), "lang_items").expect("codegen");
    let start = ir.find("define private i64 @bump(").expect("bump is compiled");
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
fn bump(n: usize, inout c: {name}, d: {name}) -> i64 {{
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

/// Comparisons of a string with the name of a std type, as `line: literal`.
fn name_matches(source: &str, types: &[String]) -> Vec<String> {
    let code: String = source
        .lines()
        .map(|l| if l.trim_start().starts_with("//") { "\n".into() } else { format!("{l}\n") })
        .collect();
    let mut found = Vec::new();
    let mut rest = 0;
    while let Some(open) = code[rest..].find('"').map(|i| rest + i) {
        if code[..open].ends_with('\'') || code[..open].ends_with("'\\") {
            rest = open + 1;
            continue;
        }
        let mut close = open + 1;
        while !code[close..].starts_with('"') {
            let c = code[close..].chars().next().expect("string literal ends");
            close += c.len_utf8();
            if c == '\\' {
                close += code[close..].chars().next().map_or(0, char::len_utf8);
            }
        }
        let literal = &code[open + 1..close];
        rest = close + 1;
        let is_name = literal.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !is_name || !literal.split('_').any(|part| types.iter().any(|t| t == part)) {
            continue;
        }
        let before = code[..open].trim_end();
        let after = code[rest..].trim_start().trim_start_matches(')').trim_start();
        let compared = ["==", "!=", "|", "_with(", "contains(", "find(", "_prefix(", "_suffix(", "eq("]
            .iter()
            .any(|op| before.ends_with(op))
            || ["==", "!=", "|", "=>"].iter().any(|op| after.starts_with(op));
        if compared {
            let line = code[..open].matches('\n').count() + 1;
            found.push(format!("{line}: \"{literal}\""));
        }
    }
    found
}

fn std_type_names() -> Vec<String> {
    let std = ks_syntax::parse(&ks_sema::prelude_source()).expect("std parses");
    let mut names: Vec<String> = ["Slice", "SliceMut", "Array", "Simd", "Mask", "Str", "Ptr"]
        .map(String::from)
        .into();
    names.extend(std.items.into_iter().filter_map(|i| match i.kind {
        ks_syntax::ItemKind::Type(t) => Some(t.name),
        ks_syntax::ItemKind::Enum(e) => Some(e.name),
        _ => None,
    }));
    names
}

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("source directory") {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn crates_after_sema_compare_no_type_names() {
    let types = std_type_names();
    for bad in [
        r#"if hir.structs[*sid].name.starts_with("List__") {"#,
        r#"if f.name.starts_with("__soa_List__len__") {"#,
        "matches!(name,\n    \"AtomicI64\"\n        | \"Condvar\")",
        r#"if sname == "Region" {"#,
        r#"match name { "Mutex" => 1, _ => 0 }"#,
        r#"matches!(x, Some("Rc"))  => 1"#,
    ] {
        assert!(!name_matches(bad, &types).is_empty(), "the search misses {bad}");
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for name in ["ks_mir", "ks_codegen", "ksc"] {
        rust_files(&crates.join(name).join("src"), &mut files);
    }
    assert!(files.len() > 20);
    let mut found = Vec::new();
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
        let hits = name_matches(&source, &types);
        found.extend(hits.iter().map(|h| format!("{}:{h}", file.display())));
    }
    assert!(found.is_empty(), "use `LangItem` or `TypeFlags` instead:\n{}", found.join("\n"));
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
