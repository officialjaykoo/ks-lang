//! Rules that cannot change later without breaking programs (SPEC §2): moves in loops, types without a size,
//! names of a program before names of std, `use` lines, reserved words, the place of a `{`, `pub` fields,
//! `match` on `IoError`, and the text of floats and of `Debug`.

use std::path::PathBuf;
use std::process::{Command, Output};

fn ksc(args: &[&str], dir: &PathBuf) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(dir).args(args).output().expect("run ksc")
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ks_settled_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `=== name | wanted`, then the program, then more files, each after `--- file.ks`. What is wanted is
/// an error (`E0011 & part of the message & another part`) or what the program prints, with `,` between lines.
fn check_cases(cases: &str) {
    let mut bad = String::new();
    for case in cases.split("=== ").skip(1) {
        let (head, text) = case.split_once('\n').unwrap();
        let (name, want) = head.split_once(" | ").unwrap();
        let dir = folder(name);
        let mut files = text.split("--- ");
        std::fs::write(dir.join("t.ks"), files.next().unwrap()).unwrap();
        for file in files {
            let (path, text) = file.split_once('\n').unwrap();
            std::fs::write(dir.join(path), text).unwrap();
        }
        let rejected = want.starts_with("E00");
        let out = ksc(&[if rejected { "check" } else { "run" }, "--error-format=json", "t.ks"], &dir);
        let _ = std::fs::remove_dir_all(&dir);
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let ok = if rejected {
            !out.status.success() && want.split(" & ").all(|w| stdout.contains(w) || stderr.contains(w))
        } else {
            out.status.success() && stdout.lines().collect::<Vec<_>>().join(",") == want
        };
        if !ok {
            bad += &format!("`{name}` wants {want}:\n{stdout}{stderr}\n");
        }
    }
    assert!(bad.is_empty(), "{bad}");
}

fn fixes(name: &str, before: &str, after: &str) {
    let dir = folder(name);
    std::fs::write(dir.join("t.ks"), before).unwrap();
    let out = ksc(&["fix", "t.ks"], &dir);
    let fixed = std::fs::read_to_string(dir.join("t.ks")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(fixed, after, "{name}");
}

#[test]
fn a_value_moved_in_a_loop_is_gone() {
    check_cases(r##"
=== for | E0011 & an earlier iteration
fn take(move s: String) {}
fn main() {
    let s = "a".to_string()
    for i in 0..3 { take(move s) }
}
=== while_condition | E0011 & an earlier iteration
fn take(move s: String) -> bool { true }
fn main() {
    let s = "a".to_string()
    while take(move s) { }
}
=== before_continue | E0011 & an earlier iteration
fn take(move s: String) {}
fn main() {
    let s = "a".to_string()
    loop {
        if 1 < 2 {
            take(move s)
            continue
        }
        break
    }
}
=== used_after_break | E0011 & use of moved value
fn take(move s: String) {}
fn main() {
    let s = "a".to_string()
    let io = BlockingIo.new()
    for i in 0..3 {
        if i == 1 {
            take(move s)
            break
        }
    }
    io.println(s.as_str())
}
=== inner_break_does_not_leave_the_outer_loop | E0011 & an earlier iteration
fn take(move s: String) {}
fn main() {
    let s = "a".to_string()
    for i in 0..3 {
        for j in 0..3 {
            take(move s)
            break
        }
    }
}
=== field | E0011
type P { a: String, b: String }
fn take(move s: String) {}
fn main() {
    let p = P(a: "a".to_string(), b: "b".to_string())
    for i in 0..3 { take(move p.a) }
}
=== captured | E0011 & an earlier iteration
fn main() {
    let s = "a".to_string()
    for i in 0..2 {
        let f = fn[move s]() { let _ = s.byte_len() }
        f()
    }
}
=== question_mark | E0011 & an earlier iteration
fn take(move s: String) -> Result[i64, i64] { Ok(1) }
fn all() -> Result[i64, i64] {
    let s = "a".to_string()
    for i in 0..3 { let _ = take(move s)? }
    Ok(1)
}
fn main() { let _ = all() }
=== moved_and_left_or_new | a0,b1,b2,c
fn take(io: Io, move s: String) { io.println(s.as_str()) }
fn once(io: Io) {
    let s = "a0".to_string()
    for i in 0..3 {
        if i == 1 {
            take(io, move s)
            break
        }
    }
}
fn main() {
    let io = BlockingIo.new()
    once(io)
    var t = "b1".to_string()
    for i in 0..2 {
        take(io, move t)
        t = if i == 0 { "b2".to_string() } else { "c".to_string() }
    }
    take(io, move t)
}
=== arm_that_returns | abc 1,abc 2
fn take(io: Io, move s: String) -> i64 {
    io.println(f"{s} 1")
    1
}
fn f(io: Io, n: i64) -> i64 {
    let x = "abc".to_string()
    match n {
        0 => { return take(io, move x) }
        _ => {}
    }
    io.println(f"{x} 2")
    2
}
fn main() {
    let io = BlockingIo.new()
    let _ = f(io, 0) + f(io, 1)
}
=== used_by_defer | E0011
fn take(move s: String) {}
fn show(s: Str) { let _ = s.byte_len() }
fn main() {
    let s = "a".to_string()
    defer show(s.as_str())
    take(move s)
}
"##);
}

#[test]
fn a_type_that_contains_itself_needs_a_box() {
    check_cases(r##"
=== field | E0061 & contains itself & Box
type A { a: A }
fn main() {}
=== variant | E0061 & Box
enum B { X(i64, B), Y }
fn main() { let b = B.Y }
=== tuple | E0061
type A { a: (i64, A) }
fn main() {}
=== array | E0061
type A { a: Array[A, 2] }
fn main() {}
=== option | E0061
type A { a: Option[A] }
fn main() {}
=== two_types | E0061
type A { b: B }
type B { a: Option[A] }
fn main() {}
=== generic | E0061
type W[T] { x: T }
type A { a: W[A] }
fn main() {}
=== unused_generic | E0061
type A[T] { x: T, a: Option[A[T]] }
fn main() {}
=== unused_with_a_lock | 1
use std.sync.Mutex
type Shared[T] { m: Mutex[T] }
fn main() { BlockingIo.new().println("1") }
=== indirect | 6
enum Tree { Leaf(i64), Node(Box[Tree], Box[Tree]) }
type Rose { v: i64, kids: List[Rose] }
fn sum(t: Tree) -> i64 {
    match t {
        Tree.Leaf(v) => v,
        Tree.Node(a, b) => sum(a.value()) + sum(b.value()),
    }
}
fn main() {
    let r = Rose(v: 3, kids: List[Rose].new())
    let t = Tree.Node(Box.new(Tree.Leaf(1)), Box.new(Tree.Leaf(2)))
    BlockingIo.new().println(f"{sum(t) + r.v}")
}
"##);
}

/// So std can get new functions, types, traits, methods and default methods.
#[test]
fn names_of_a_program_come_before_names_of_std() {
    check_cases(r##"
=== own_trait_before_methods_of_std | a,9 7 5 44 70
trait Mine {
    fn len(self) -> i64
    fn iter(self) -> i64
    fn first(self) -> i64
}
impl[T] Mine for List[T] {
    fn len(self) -> i64 { 7 }
    fn iter(self) -> i64 { 5 }
    fn first(self) -> i64 { 9 }
}
trait Empty { fn is_empty(self) -> i64 }
impl[T] Empty for List[T] { fn is_empty(self) -> i64 { 44 } }
trait Get { fn get(self, k: Str) -> i64 }
impl Get for Map[String, i64] { fn get(self, k: Str) -> i64 { 70 } }
fn main() {
    let io = BlockingIo.new()
    var xs = List[String].new()
    xs.push("a".to_string())
    for x in xs { io.println(x.as_str()) }
    let m = Map[String, i64].new()
    io.println(f"{xs.first()} {xs.len()} {xs.iter()} {xs.is_empty()} {m.get(\"a\")}")
}
=== own_trait_before_a_trait_of_std | 1000 2
type C { n: i64 }
impl Iter for C {
    type Item = i64
    fn next(inout self) -> Option[i64] {
        if self.n == 0 { return None }
        self.n -= 1
        Some(self.n)
    }
}
trait Mine { fn map(self) -> i64 }
impl Mine for C { fn map(self) -> i64 { 1000 } }
fn main() {
    let c = C(n: 2)
    var turns = 0
    let m = c.map()
    for i in c { turns += 1 }
    BlockingIo.new().println(f"{m} {turns}")
}
=== own_functions | 4 1.5 42.5 9 5,mine
fn sqrt(a: f64) -> f64 { a }
fn floor(a: f64) -> f64 { 1.5 }
fn pow(a: f64, b: f64) -> f64 { 42.5 }
fn abs(a: i32) -> i32 { 9i32 }
fn puts(a: i64) -> i64 { a }
fn assert(io: Io, b: bool) { io.println("mine") }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{sqrt(4.0)} {floor(3.5)} {pow(2.0, 2.0)} {abs(-3i32)} {puts(5)}")
    assert(io, false)
}
=== own_types_and_traits_next_to_derives | A(x: 1) 12 3 true
trait Show { fn hi(self) -> i64 }
trait Eq { fn hi2(self) -> i64 }
type List { x: i64 }
type String { x: i64 }
@derive(Show, Eq, Debug)
type A { x: i64 }
impl Show for A { fn hi(self) -> i64 { 12 } }
fn main() {
    let a = A(x: 1)
    BlockingIo.new().println(f"{a} {a.hi()} {List(x: 3).x} {a == a}".to_string().as_str())
}
=== own_methods_next_to_derives | A(x: 1, b: B(x: 1)) true 3 3
trait Mine {
    fn hash(self) -> i64
    fn show(self) -> i64
    fn eq(self, o: i64) -> i64
}
impl Mine for i64 {
    fn hash(self) -> i64 { 3 }
    fn show(self) -> i64 { 3 }
    fn eq(self, o: i64) -> i64 { 3 }
}
@derive(Show, Eq, Hash, Debug)
type B { x: i64 }
@derive(Show, Eq, Hash, Debug)
type A { x: i64, b: B }
fn main() {
    let a = A(x: 1, b: B(x: 1))
    let n: i64 = 5
    BlockingIo.new().println(f"{a} {a == a} {n.hash()} {n.eq(4)}".to_string().as_str())
}
=== std_does_not_see_them | 1 3
type Q { x: i64 }
impl Q { fn lt(self, o: Q) -> i64 { 3 } }
impl Ord for Q { fn lt(self, rhs: Self) -> bool { self.x < rhs.x } }
impl Eq for Q { fn eq(self, rhs: Self) -> bool { self.x == rhs.x } }
fn main() {
    var xs = List[Q].new()
    xs.push(Q(x: 3))
    xs.push(Q(x: 1))
    xs.sort()
    BlockingIo.new().println(f"{xs[checked 0].x} {xs[checked 0].lt(Q(x: 1))}")
}
=== two_own_traits | E00 & ambiguous
trait One { fn twice(self) -> i64 }
trait Two { fn twice(self) -> i64 }
impl One for i64 { fn twice(self) -> i64 { 1 } }
impl Two for i64 { fn twice(self) -> i64 { 2 } }
fn main() {
    let n: i64 = 5
    let _ = n.twice()
}
"##);
}

#[test]
fn a_name_is_brought_in_once() {
    check_cases(r##"
=== twice | E0007 & duplicate name `f`: `use a.f` brings it in too & `b.f`
use a.f
use b.f
fn main() { let _ = f() }
--- a.ks
pub fn f() -> i64 { 1 }
--- b.ks
pub fn f() -> i64 { 2 }
=== module_and_item | E0007 & duplicate name `sync`
use std.sync
use a.sync
fn main() { sync() }
--- a.ks
pub fn sync() {}
=== one_and_the_module | 1 2
use a.f
use b
fn main() { BlockingIo.new().println(f"{f()} {b.f()}") }
--- a.ks
pub fn f() -> i64 { 1 }
--- b.ks
pub fn f() -> i64 { 2 }
"##);
    fixes("same_line", "use std.rc.Rc\nuse std.rc.Rc\nfn main() {\n    let _ = Rc.new(1)\n}\n", "use std.rc.Rc\n\nfn main() {\n    let _ = Rc.new(1)\n}\n");
}

#[test]
fn reserved_words_are_no_names() {
    for word in ["self", "Self", "vector", "select", "timeout", "cancel_shield", "ensures"] {
        let cases = [
            ("function", format!("fn {word}() {{}}\nfn main() {{}}\n")),
            ("local", format!("fn main() {{ let {word} = 1 }}\n")),
            ("loop", format!("fn main() {{ for {word} in 0..2 {{}} }}\n")),
            ("type", format!("type {word} {{ x: i64 }}\nfn main() {{}}\n")),
            ("field", format!("type A {{ {word}: i64 }}\nfn main() {{}}\n")),
        ];
        for (what, text) in cases {
            check_cases(&format!("=== {what}_{word} | E0002 & `{word}`\n{text}"));
        }
    }
    check_cases(r##"
=== parameter | E0002 & `timeout`
fn f(timeout: i64) {}
fn main() {}
=== value | E0002 & `select`
fn main() { let x = select }
=== uses_that_stay | 6 12 2
type A { x: i64 }
impl A {
    fn new(x: i64) -> Self { A(x: x) }
    fn twice(self) -> i64 { self.x * 2 }
}
fn main() {
    var xs = List[i64].filled(8, 1)
    vector for i in 0..xs.len() { xs[i] += 1 }
    let m = Simd[i64, 4].splat(1) < Simd[i64, 4].splat(2)
    let v = m.select(Simd[i64, 4].splat(3), Simd[i64, 4].splat(4))
    BlockingIo.new().println(f"{A.new(3).twice()} {v.sum()} {xs[checked 7]}")
}
"##);
}

#[test]
fn a_brace_is_on_the_line_of_what_it_opens() {
    let message = "a `{` must be on the line of what it opens";
    for (name, text) in [
        ("function", "fn main()\n{\n}\n"),
        ("requires", "fn f(n: i64) -> i64\n    requires n > 0\n{\n    n\n}\nfn main() {}\n"),
        ("type", "type A\n{ x: i64 }\nfn main() {}\n"),
        ("enum", "enum A\n{ X }\nfn main() {}\n"),
        ("trait", "trait A\n{ fn f(self) }\nfn main() {}\n"),
        ("default_method", "trait A {\n    fn f(self) -> i64\n    { 1 }\n}\nfn main() {}\n"),
        ("impl", "type A { x: i64 }\nimpl A\n{ fn f(self) {} }\nfn main() {}\n"),
        ("if", "fn main() {\n    if 1 < 2\n    { }\n}\n"),
        ("else", "fn main() {\n    if 1 < 2 { } else\n    { }\n}\n"),
        ("match", "fn main() {\n    match 1\n    { _ => {} }\n}\n"),
        ("for", "fn main() {\n    for i in 0..2\n    { }\n}\n"),
        ("while", "fn main() {\n    while 1 > 2\n    { }\n}\n"),
        ("unsafe", "fn main() {\n    unsafe\n    { }\n}\n"),
    ] {
        check_cases(&format!("=== brace_{name} | E0002 & {message} & end of the line before it\n{text}"));
    }
    fixes(
        "braces",
        "type A // why\n{\n    x: i64\n}\nfn main()\n{\n    let a = A(x: 3)\n    if a.x == 3\n    {\n    }\n    else\n    {\n    }\n}\n",
        "type A { // why\n\n    x: i64\n}\nfn main() {\n    let a = A(x: 3)\n    if a.x == 3 {\n    } else {\n    }\n}\n",
    );
}

#[test]
fn a_field_is_private_to_its_module_without_pub() {
    let shapes = "--- shapes.ks\npub type P { pub x: i64, y: i64 }\nimpl P {\n    pub fn new(x: i64, y: i64) -> P { P(x: x, y: y) }\n    pub fn y(self) -> i64 { self.y }\n}\npub type Q { pub a: i64, pub b: i64 }\n";
    for (name, want, body) in [
        ("read", "E0021 & field `y` of `P` in module `shapes` is private & pub y", "let _ = P.new(1, 2).y + 1"),
        ("write", "E0021 & field `y`", "var p = P.new(1, 2)\n    p.y = 3"),
        ("create", "E0021 & field `y`", "let p = P(x: 1, y: 2)"),
        ("pattern", "E0021 & field `y`", "match P.new(1, 2) { P(y: 2) => {}, _ => {} }"),
        ("public", "1 2 3 4 1", "let p = P.new(1, 2)\n    let q = Q(a: 3, b: 4)\n    let k = match p { P(x: x, ..) => x }\n    BlockingIo.new().println(f\"{p.x} {p.y()} {q.a} {q.b} {k}\")"),
    ] {
        check_cases(&format!("=== field_{name} | {want}\nuse shapes.P\nuse shapes.Q\nfn main() {{\n    {body}\n}}\n{shapes}"));
    }
}

#[test]
fn a_match_on_io_error_has_an_arm_for_others() {
    let kinds = ["NotFound", "PermissionDenied", "Failed", "AddrInUse", "ConnectionRefused", "ConnectionReset", "TimedOut", "Unsupported", "InvalidUtf8"];
    let arms = |open: &str, close: &str| kinds.map(|k| format!("        {open}IoError.{k}{close} => 1,\n")).concat();
    let (plain, nested) = (arms("", ""), arms("Err(", ")"));
    check_cases(&format!(r##"
=== all_kinds | E0012 & missing `_` & a later std can have more kinds
fn f(e: IoError) -> i64 {{
    match e {{
{plain}    }}
}}
fn main() {{}}
=== all_kinds_in_a_result | E0012 & missing `Err(_)`
fn f(r: Result[i64, IoError]) -> i64 {{
    match r {{
        Ok(n) => n,
{nested}    }}
}}
fn main() {{}}
=== and_others | 1 1 5
fn f(e: IoError) -> i64 {{
    match e {{
{plain}        _ => 0,
    }}
}}
fn g(r: Result[i64, IoError]) -> i64 {{
    match r {{
        Ok(n) => n,
{nested}        Err(_) => 0,
    }}
}}
fn main() {{ BlockingIo.new().println(f"{{f(IoError.TimedOut)}} {{g(Err(IoError.InvalidUtf8))}} {{g(Ok(5))}}") }}
"##));
}

/// The shortest text that reads back as the same number.
#[test]
fn a_float_is_printed_so_that_it_reads_back() {
    check_cases(r##"
=== floats | 0.30000000000000004 0.1 3 -0 0.3333333333333333 100000,0.00001 1e-6 1234567890123456.8 1e16 1.2345678901234568e17 -2.5e-7,5e-324 1.7976931348623157e308 2.2250738585072014e-308 9007199254740992 9007199254740993e0,nan inf -inf 0.30 0.1 0.33333334 16777216 3.4028235e38 1e-45
fn main() {
    let io = BlockingIo.new()
    let zero = 0.0
    io.println(f"{0.1 + 0.2} {0.1} {3.0} {-zero} {1.0 / 3.0} {100000.0}")
    io.println(f"{0.00001} {0.000001} {1234567890123456.8} {10000000000000000.0} {123456789012345678.0} {-0.00000025}")
    io.println(f"{5e-324} {1.7976931348623157e308} {2.2250738585072014e-308} {9007199254740992.0} 9007199254740993e0")
    let third = 1.0f32 / 3.0f32
    io.println(f"{zero / zero} {1.0 / zero} {-1.0 / zero} {0.1 + 0.2:.2} {0.1f32} {third} {16777216.0f32} {3.4028235e38f32} {1e-45f32}")
}
"##);
    let src = r##"fn main() {
    let io = BlockingIo.new()
    var x = 0x9E3779B97F4A7C15u64
    var bad = 0
    for _ in 0..20000 {
        x = x ^ (x << 13u64)
        x = x ^ (x >> 7u64)
        x = x ^ (x << 17u64)
        let v = unsafe { ptr_of(&x).cast[f64]().read() }
        if v == v {
            match f"{v}".to_string().as_str().try_parse_f64() {
                Some(back) => { if back != v { bad += 1 } }
                None => { if v - v == 0.0 { bad += 1 } }
            }
        }
    }
    io.println(f"{bad}")
}
"##;
    check_cases(&format!("=== read_back | 0\n{src}"));
}

#[test]
fn debug_text_shows_every_control_character() {
    check_cases(r##"
=== escapes | "a\n\t\r\0\\\"'" "\u{1b}\u{7f}é" '\n' '\'' Some("\"")
fn main() {
    let io = BlockingIo.new()
    var codes = Bytes.new()
    let raw = [0x1bu8, 0x7fu8, 0xc3u8, 0xa9u8]
    for b in raw[..] { codes.push(b) }
    let odd = String.try_from_utf8(move codes).unwrap()
    let common = "a\n\t\r\0\\\"'"
    let quote: Option[String] = Some("\"".to_string())
    io.println(f"{common:?} {odd:?} {'\n':?} {'\'':?} {quote:?}".to_string().as_str())
}
"##);
}
