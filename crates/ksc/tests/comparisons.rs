//! `==` of text and of enums: the result for each length and variant, no read outside of the text, and
//! that the simple ones are not calls.

use std::fmt::Write;
use std::path::PathBuf;
use std::process::Command;

/// Builds and runs `src`, in parts of about `split` instructions, or as one module for "0". Returns the
/// optimized LLVM IR and the output.
fn run(name: &str, src: &str, split: &str) -> (String, String) {
    let dir: PathBuf = std::env::temp_dir().join("ks_test_comparisons");
    std::fs::create_dir_all(&dir).expect("a directory");
    let file = dir.join(format!("{name}{split}.ks"));
    std::fs::write(&file, src).expect("the program");
    let exe = file.with_extension("exe");
    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .env("KSC_SPLIT", split).env("NO_COLOR", "1").args(["build", "--emit-llvm"]).arg(&file).arg("-o").arg(&exe).output().expect("run ksc");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = Command::new(&exe).output().expect("run the program");
    let text = String::from_utf8(out.stdout).expect("text").replace("\r\n", "\n");
    assert!(out.status.success(), "{name}: {} {text} {}", out.status, String::from_utf8_lossy(&out.stderr));
    (std::fs::read_to_string(exe.with_extension("ll")).expect("the IR"), text)
}

/// The code of the function whose name ends with `name`.
fn body<'a>(ir: &'a str, name: &str) -> &'a str {
    let end = format!("{name}(");
    let at = ir.match_indices("\ndefine ").map(|(i, _)| i + 1);
    let found = at.map(|i| &ir[i..]).find(|f| f.lines().next().is_some_and(|l| l.replace(".ks(", "(").contains(&end)));
    let f = found.unwrap_or_else(|| panic!("no `{name}`"));
    &f[..f.find("\n}").expect("an end")]
}

const LONGEST: usize = 70;

fn letters(n: usize) -> String {
    (0..n).map(|i| char::from(b'a' + (i * 7 % 26) as u8)).collect()
}

/// Both texts are in a page of their own, at its start or at its end, between two that no code may read.
#[test]
fn text_of_each_length_with_a_difference_at_each_place() {
    let pages = if cfg!(windows) {
        r#"
extern "C" fn VirtualAlloc(at: usize, size: usize, kind: u32, access: u32) -> *u8
fn pages() -> usize {
    unsafe {
        let p = VirtualAlloc(0usize, 12288usize, 0x2000u32, 1u32).addr()
        let _ = VirtualAlloc(p + 4096usize, 4096usize, 0x1000u32, 4u32)
        p + 4096usize
    }
}"#
    } else {
        r#"
extern "C" fn mmap(at: usize, size: usize, access: i32, flags: i32, file: i32, from: i64) -> *u8
extern "C" fn mprotect(at: usize, size: usize, access: i32) -> i32
fn pages() -> usize {
    unsafe {
        let p = mmap(0usize, 12288usize, 0i32, 0x22i32, -1i32, 0i64).addr()
        let _ = mprotect(p + 4096usize, 4096usize, 3i32)
        p + 4096usize
    }
}"#
    };
    let src = format!(
        r#"{pages}
type Raw {{ at: usize, len: usize }}
@cold
fn view(at: usize, len: usize) -> Str {{
    let raw = Raw(at: at, len: len)
    unsafe {{ ptr_of(&raw).cast[Str]().read() }}
}}
@cold
fn put(at: usize, i: usize, b: u8) {{ unsafe {{ Ptr[u8].from_addr(at + i).write(b) }} }}
fn letter(i: usize) -> u8 {{ 97u8 + (i % 26usize).wrapping_to_u8() }}

@cold
fn check(a: Str, b: Str, same: bool, what: Str, n: usize, at: usize, inout log: String) {{
    let owned = b.to_string()
    let ok = (a == b) == same && (a != b) != same && (b == a) == same && a.starts_with(b) == same &&
        a.ends_with(b) == same && (a.to_string() == owned) == same && (a.as_bytes() == b.as_bytes()) == same &&
        (n == 0usize || a.contains(b) == same)
    if !ok {{ log.write_format(f"wrong: {{what}} {{n}} {{at}}\n") }}
}}

fn main() {{
    let io = BlockingIo.new()
    var log = String.new()
    let (p, q) = (pages(), pages())
    for n in 0usize..{LONGEST}usize {{
        for ends in 0usize..4usize {{
            let a = if ends & 1usize == 0usize {{ p }} else {{ p + 4096usize - n }}
            let b = if ends & 2usize == 0usize {{ q }} else {{ q + 4096usize - n }}
            for i in 0usize..n {{
                put(a, i, letter(i))
                put(b, i, letter(i))
            }}
            check(view(a, n), view(b, n), true, "same", n, 0usize, &log)
            for i in 0usize..n {{
                put(b, i, letter(i) ^ 1u8)
                check(view(a, n), view(b, n), false, "other", n, i, &log)
                put(b, i, letter(i))
            }}
            if n > 0usize {{
                let shorter = view(b, n - 1usize)
                if view(a, n) == shorter || shorter == view(a, n) || !view(a, n).starts_with(shorter) {{ log.write_format(f"wrong: shorter {{n}}\n") }}
                let last = view(b + 1usize, n - 1usize)
                if !view(a, n).ends_with(last) {{ log.write_format(f"wrong: ends {{n}}\n") }}
            }}
        }}
    }}
    log.push_str("done\n")
    io.print(log.as_str())
}}
"#
    );
    for split in ["0", "300"] {
        assert_eq!(run("pages", &src, split).1, "done\n");
    }
}

#[test]
fn literals_of_each_length() {
    let mut src = String::new();
    let mut checks = String::new();
    for n in 0..=40 {
        let text = letters(n);
        let _ = writeln!(src, "@cold\nfn is_{n}(s: Str) -> bool {{ s == \"{text}\" }}\n@cold\nfn not_{n}(s: Str) -> bool {{ \"{text}\" != s }}");
        let _ = writeln!(src, "@cold\nfn starts_{n}(s: Str) -> bool {{ s.starts_with(\"{text}\") }}");
        let _ = writeln!(checks, "    all(\"{text}\", is_{n}, not_{n}, starts_{n}, &log)");
    }
    let _ = write!(
        src,
        r#"
fn all(text: Str, eq: fn(Str) -> bool, ne: fn(Str) -> bool, starts: fn(Str) -> bool, inout log: String) {{
    let n = text.byte_len()
    let same = text.to_string()
    if !eq(same.as_str()) || ne(same.as_str()) || !starts(same.as_str()) {{ log.write_format(f"wrong: same {{n}}\n") }}
    let longer = f"{{text}}x".to_string()
    if eq(longer.as_str()) || !ne(longer.as_str()) || !starts(longer.as_str()) {{ log.write_format(f"wrong: longer {{n}}\n") }}
    for i in 0usize..n {{
        let other = f"{{text[checked ..i]}}#{{text[checked i + 1usize..]}}".to_string()
        if eq(other.as_str()) || !ne(other.as_str()) || starts(other.as_str()) {{ log.write_format(f"wrong: {{n}} {{i}}\n") }}
        if eq(text[checked ..i]) || starts(text[checked ..i]) {{ log.write_format(f"wrong: shorter {{n}} {{i}}\n") }}
    }}
}}
fn main() {{
    let io = BlockingIo.new()
    var log = String.new()
{checks}    log.push_str("done\n")
    io.print(log.as_str())
}}
"#
    );
    for split in ["0", "300"] {
        let (ir, out) = run("literals", &src, split);
        assert_eq!(out, "done\n");
        for n in 0..=16 {
            let f = body(&ir, &format!("is_{n}"));
            assert!(!f.contains("call "), "{f}");
        }
    }
}

const ENUMS: &str = r#"
@derive(Eq, Ord, Debug, Copyable)
enum Plain { A, B, C, D, E }
@derive(Eq, Ord, Debug, Copyable)
enum Only { It(i64) }
@derive(Eq, Ord, Debug, Copyable)
enum Alone { It }
@derive(Eq, Ord, Debug, Copyable)
enum Inner { None1, Text(String), None2, Flag(bool) }
@derive(Eq, Ord, Debug, Copyable)
enum Outer { X, In(Inner), Y, Two(Inner, i64), Plain(Plain), Z }
@derive(Eq, Ord, Debug, Copyable)
enum Full { A(i32), B(Inner), C(char, u8), D }
@derive(Eq, Ord, Debug, Copyable)
enum Of[T] { No, Yes(T), Both(T, T) }
@derive(Eq)
enum Tree { Leaf, Node(Sub, i64, Sub) }
type Sub { at: Box[Tree] }
impl Eq for Sub { fn eq(self, rhs: Sub) -> bool { self.at.value() == rhs.at.value() } }

// The variants and values are in ascending order.
fn check[T: Eq + Ord](what: Str, xs: Slice[T], inout log: String) {
    for i in 0usize..xs.len() {
        for j in 0usize..xs.len() {
            if (xs[i] == xs[j]) != (i == j) || (xs[i] != xs[j]) == (i == j) || (xs[i] < xs[j]) != (i < j) || (xs[i] >= xs[j]) == (i < j) {
                log.write_format(f"wrong: {what} {i} {j}\n")
            }
        }
    }
}
fn text(s: Str) -> Inner { Inner.Text(s.to_string()) }
fn node(n: i64) -> Tree { if n == 0 { Tree.Leaf } else { Tree.Node(Sub(at: Box.new(node(n - 1))), n, Sub(at: Box.new(Tree.Leaf))) } }

fn main() {
    let io = BlockingIo.new()
    var log = String.new()
    check("plain", [Plain.A, Plain.B, Plain.C, Plain.D, Plain.E][..], &log)
    check("only", [Only.It(1), Only.It(2)][..], &log)
    check("alone", [Alone.It][..], &log)
    check("inner", [Inner.None1, text(""), text("a"), text("ab"), text("b"), Inner.None2, Inner.Flag(false), Inner.Flag(true)][..], &log)
    check("outer", [
        Outer.X, Outer.In(Inner.None1), Outer.In(text("a")), Outer.In(text("b")), Outer.In(Inner.None2), Outer.In(Inner.Flag(true)), Outer.Y,
        Outer.Two(Inner.None1, 1), Outer.Two(Inner.None1, 2), Outer.Two(text("a"), 0), Outer.Two(Inner.None2, 0), Outer.Plain(Plain.A),
        Outer.Plain(Plain.E), Outer.Z,
    ][..], &log)
    check("full", [Full.A(-1), Full.A(1), Full.B(Inner.None1), Full.B(text("x")), Full.C('a', 1u8), Full.C('a', 2u8), Full.C('b', 0u8), Full.D][..], &log)
    check("of", [Of[Inner].No, Of[Inner].Yes(Inner.None1), Of[Inner].Yes(text("q")), Of[Inner].Both(Inner.None1, text("q")), Of[Inner].Both(text("q"), Inner.None1)][..], &log)
    let (a, b, c) = (node(3), node(3), node(4))
    if a != b || a == c || c == Tree.Leaf || Tree.Leaf != Tree.Leaf { log.push_str("wrong: tree\n") }
    log.push_str("done\n")
    io.print(log.as_str())
}
"#;

#[test]
fn enums_with_niches_fields_and_other_enums() {
    for split in ["0", "300"] {
        assert_eq!(run("enums", ENUMS, split).1, "done\n");
    }
}

/// Also between parts, where a function that has only one of them cannot be inlined.
#[test]
fn comparing_with_a_variant_is_not_a_call() {
    let names: Vec<String> = (0..90).map(|i| format!("V{i}")).collect();
    let src = format!(
        r#"
@derive(Eq, Copy)
enum Plain {{ {names} }}
@derive(Eq)
enum Kind {{ {names}, Text(String), Name(String, i64), Number(f64), Letter(char) }}
@cold
fn both(a: Plain, b: Plain) -> bool {{ a == b }}
@cold
fn known(a: Plain) -> bool {{ a == Plain.V7 }}
@cold
fn kind(a: Kind) -> bool {{ a == Kind.V7 }}
@cold
fn not_kind(a: Kind) -> bool {{ a != Kind.V80 }}
@cold
fn any(a: Kind, b: Kind) -> bool {{ a == b }}
fn main() {{
    let io = BlockingIo.new()
    let t = "text".to_string()
    io.print(f"{{both(Plain.V1, Plain.V2)}} {{both(Plain.V3, Plain.V3)}} {{known(Plain.V7)}} {{known(Plain.V8)}}\n")
    io.print(f"{{kind(Kind.V7)}} {{kind(Kind.Text(t.copy()))}} {{not_kind(Kind.V80)}} {{not_kind(Kind.Number(1.0))}}\n")
    io.print(f"{{any(Kind.Text(t.copy()), Kind.Text(t))}} {{any(Kind.Letter('a'), Kind.Letter('b'))}} {{any(Kind.V1, Kind.V1)}}\n")
}}
"#,
        names = names.join(", ")
    );
    for split in ["0", "300"] {
        let (ir, out) = run("known", &src, split);
        assert_eq!(out, "false true true false\ntrue false false true\ntrue false true\n");
        // The variant of a `Kind` is in 8 bytes of a `String`, which LLVM compares in two steps.
        for (name, compares) in [("both", 1), ("known", 1), ("kind", 2), ("not_kind", 2)] {
            let f = body(&ir, name);
            assert!(!f.contains("call ") && !f.contains("alloca") && !f.contains("br ") && f.matches("icmp").count() <= compares, "{f}");
        }
    }
}
