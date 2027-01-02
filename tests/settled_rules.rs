//! Rules that cannot change later without breaking programs (SPEC §2): moves in loops, types without a size,
//! names of a program before names of std, `use` lines, reserved words, the place of a `{`, `pub` fields,
//! `match` on errors of std, the text of floats and of `Debug`, names of arguments, methods of a bound,
//! declarations that nothing could reach, `break` outside of a loop, and `@derive(Copy)`.

use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

fn pado(args: &[&str], dir: &PathBuf) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(dir).args(args).output().expect("run pado")
}

fn folder(name: &str) -> PathBuf {
    // Two tests that run at the same time may have cases of one name.
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pado_settled_{name}_{}_{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `=== name | wanted`, then the program, then more files, each after `--- file.pa`. What is wanted is
/// an error (`E0011 & part of the message & another part`) or what the program prints, with `,` between lines.
fn check_cases(cases: &str) {
    let mut bad = String::new();
    for case in cases.split("=== ").skip(1) {
        let (head, text) = case.split_once('\n').unwrap();
        let (name, want) = head.split_once(" | ").unwrap();
        let dir = folder(name);
        let mut files = text.split("--- ");
        std::fs::write(dir.join("t.pa"), files.next().unwrap()).unwrap();
        for file in files {
            let (path, text) = file.split_once('\n').unwrap();
            std::fs::write(dir.join(path), text).unwrap();
        }
        let rejected = want.starts_with("E00");
        let out = pado(&[if rejected { "check" } else { "run" }, "--error-format=json", "t.pa"], &dir);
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
    std::fs::write(dir.join("t.pa"), before).unwrap();
    let out = pado(&["fix", "t.pa"], &dir);
    let fixed = std::fs::read_to_string(dir.join("t.pa")).unwrap();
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
fn a_type_cannot_store_a_function_through_a_recursive_enum() {
    check_cases(r##"
=== generic_first | E0024 & cannot be stored in struct `W`
type W[T] { a: T }
enum D { N, Y(fn(A)) }
type A { x: W[D] }
fn main() {}
=== generic_last | E0024 & cannot be stored in struct `W`
type A { x: W[D] }
enum D { N, Y(fn(A)) }
type W[T] { a: T }
fn main() {}
=== through_a_box | E0024 & cannot be stored in struct `B`
enum D { N, X(fn(i64)), Z(B) }
type B { y: Option[Box[D]] }
fn main() {}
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
=== larger_behind_a_pointer | E0061 & larger type arguments
type A[T] { p: *A[List[T]] }
fn f(a: A[i64]) {}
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
impl[K, V] Get for Map[K, V] { fn get(self, k: Str) -> i64 { 70 } }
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
--- a.pa
pub fn f() -> i64 { 1 }
--- b.pa
pub fn f() -> i64 { 2 }
=== module_and_item | E0007 & duplicate name `sync`
use std.sync
use a.sync
fn main() { sync() }
--- a.pa
pub fn sync() {}
=== one_and_the_module | 1 2
use a.f
use b
fn main() { BlockingIo.new().println(f"{f()} {b.f()}") }
--- a.pa
pub fn f() -> i64 { 1 }
--- b.pa
pub fn f() -> i64 { 2 }
"##);
    fixes("same_line", "use std.rc.Rc\nuse std.rc.Rc\nfn main() {\n    let _ = Rc.new(1)\n}\n", "use std.rc.Rc\n\nfn main() {\n    let _ = Rc.new(1)\n}\n");
}

#[test]
fn reserved_words_are_no_names() {
    for word in ["self", "Self", "task_group", "cancel_shield", "ensures", "async"] {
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
=== parameter | E0002 & `ensures`
fn f(ensures: i64) {}
fn main() {}
=== value | E0002 & `yield`
fn main() { let x = yield }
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
    let shapes = "--- shapes.pa\npub type P { pub x: i64, y: i64 }\nimpl P {\n    pub fn new(x: i64, y: i64) -> P { P(x: x, y: y) }\n    pub fn y(self) -> i64 { self.y }\n}\npub type Q { pub a: i64, pub b: i64 }\n";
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
    let kinds = ["NotFound", "PermissionDenied", "Failed", "AddrInUse", "ConnectionRefused", "ConnectionReset", "TimedOut", "Unsupported", "InvalidUtf8", "Canceled", "AlreadyExists"];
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

/// Only fields have names: a name that the compiler passed over could be wrong.
#[test]
fn arguments_have_no_names() {
    check_cases(r##"
=== own_method | E0009 & no names & clamp(low, high) & remove the names
type P { x: i64 }
impl P { fn clamp(self, low: i64, high: i64) -> i64 { low } }
fn main() { let _ = P(x: 1).clamp(low: 0, high: 9) }
=== swapped | E0009 & add(a, b)
type P { x: i64 }
impl P { fn add(self, a: i64, b: i64) -> i64 { a } }
fn main() { let _ = P(x: 1).add(b: 0, a: 9) }
=== function_of_a_type | E0009 & new(x)
type P { x: i64 }
impl P { fn new(x: i64) -> P { P(x: x) } }
fn main() { let _ = P.new(x: 1) }
=== trait_method | E0009
trait T { fn go(self, n: i64) -> i64 }
impl T for i64 { fn go(self, n: i64) -> i64 { n } }
fn main() { let _ = 5.go(n: 1) }
=== std_method | E0009 & push(val)
fn main() { var xs = List[i64].new()
 xs.push(item: 1) }
=== std_function | E0009
fn main() { let _ = List[i64].filled(n: 1, x: 2) }
=== array | E0009
fn main() { let a: Array[i64, 3] = Array.filled(value: 2)
 let _ = a.len() }
=== std_module_fn | E0009
use std.time
fn main() { let _ = time.Duration.from_secs(secs: 2) }
=== function | E0009 & add(a, b)
fn add(a: i64, b: i64) -> i64 { a + b }
fn main() { let _ = add(a: 1, b: 2) }
=== closure | E0009
fn main() { let f = fn(a: i64) => a
 let _ = f(a: 1) }
=== function_of_a_module | E0009 & add(a, b)
use m
fn main() { let _ = m.add(a: 1, b: 2) }
--- m.pa
pub fn add(a: i64, b: i64) -> i64 { a + b }
=== mixed_function_of_a_module | E0009
use m
fn main() { let _ = m.add(1, b: 2) }
--- m.pa
pub fn add(a: i64, b: i64) -> i64 { a + b }
=== par | E0009
fn main() { var xs = List.filled(8, 0)
 par for (i, c) in xs.chunks_mut(size: 4) { c[0] = 1 } }
=== variants_and_structs_have_names | 3 7 4
use m
enum S { R(w: i64, h: i64) }
fn w(s: S) -> i64 { match s { S.R(w, h) => w * h } }
fn main() { BlockingIo.new().println(f"{w(S.R(h: 1, w: 3))} {m.P(x: 7).x} {m.E.V(n: 4).n()}") }
--- m.pa
pub type P { pub x: i64 }
pub enum E { V(n: i64) }
impl E { pub fn n(self) -> i64 { match self { E.V(n) => n } } }
=== mixed_variant | E0009 & R(w: .., h: ..)
enum S { R(w: i64, h: i64) }
fn main() { let _ = S.R(1, h: 3) }
=== variant_twice | E0007 & duplicate field
enum S { R(w: i64, h: i64) }
fn main() { let _ = S.R(h: 1, h: 3) }
=== generic_body | E0009
trait T { fn go(self, n: i64) -> i64 }
fn f[X: T](x: X) -> i64 { x.go(n: 1) }
fn main() {}
=== closure_with_brackets | E0009
fn each(f: fn(i64) -> i64) -> i64 { f(x: 1) }
fn main() { let _ = each(fn(x) => x) }
"##);
}

#[test]
fn names_of_arguments_are_removed_if_they_are_right() {
    let decl = "type P { x: i64 }\nimpl P { fn add(self, inout a: i64, b: i64) { a += b } }\nfn sub(a: i64, b: i64) -> i64 { a - b }\n";
    fixes(
        "arg_names",
        &format!("{decl}fn main() {{\n    var n = 1\n    P(x: 1).add(a: &n, b : (1 + 2) * 3)\n    assert(sub(a: n, b: 4) == 6)\n}}\n"),
        &format!("{decl}fn main() {{\n    var n = 1\n    P(x: 1).add(&n, (1 + 2) * 3)\n    assert(sub(n, 4) == 6)\n}}\n"),
    );
}

/// `t.go()` on a `T: Q` is the `go` of `Q`, whatever else the type has.
#[test]
fn a_bound_decides_the_method() {
    check_cases(r##"
=== own_method_is_not_the_one_of_the_bound | 2 1 2
trait Q { fn go(self) -> i64 }
type A { x: i64 }
impl A { pub fn go(self) -> i64 { 1 } }
impl Q for A { fn go(self) -> i64 { 2 } }
fn g[T: Q](t: T) -> i64 { t.go() }
fn h[T: Q](ts: Slice[T]) -> i64 {
    var n = 0
    for t in ts { n += t.go() }
    n
}
fn main() {
    let a = A(x: 1)
    let xs = [A(x: 1)]
    BlockingIo.new().println(f"{g(a)} {a.go()} {h(xs[..])}")
}
=== a_field_with_a_function | 2 3
trait Q { fn go(self, n: i64) -> i64 }
type A { go: Box[fn(i64) -> i64] }
impl Q for A { fn go(self, n: i64) -> i64 { 2 } }
fn g[T: Q](t: T) -> i64 { t.go(3) }
fn main() {
    let f = A(go: Box.new(fn(x: i64) => x))
    BlockingIo.new().println(f"{g(f)} {f.go(3)}")
}
=== another_trait_with_the_method | 1 2
trait Q { fn go(self) -> i64 }
trait R { fn go(self) -> i64 }
impl Q for i64 { fn go(self) -> i64 { 1 } }
impl R for i64 { fn go(self) -> i64 { 2 } }
fn q[T: Q](t: T) -> i64 { t.go() }
fn r[T: R](t: T) -> i64 { t.go() }
fn main() { BlockingIo.new().println(f"{q(5)} {r(5)}") }
=== a_generic_function_calls_another | 1 2 12
trait Q { fn go(self) -> i64 }
trait R { fn go(self) -> i64 }
type A { x: i64 }
impl Q for A { fn go(self) -> i64 { 1 } }
impl R for A { fn go(self) -> i64 { 2 } }
fn q[T: Q](t: T) -> i64 { t.go() }
fn r[T: R](t: T) -> i64 { t.go() }
fn both[T: Q + R](t: T) -> i64 { q(t) * 10 + r(t) }
fn main() { let a = A(x: 1)
 BlockingIo.new().println(f"{q(a)} {r(a)} {both(a)}") }
=== two_bounds_with_the_method | E0006 & ambiguous & rename one of the methods
trait Q { fn go(self) -> i64 }
trait R { fn go(self) -> i64 }
fn q[T: Q + R](t: T) -> i64 { t.go() }
fn main() {}
=== a_bound_of_std | true false
type A { x: i64 }
trait P { fn hash(self) -> i64 }
impl P for A { fn hash(self) -> i64 { 3 } }
impl A { pub fn eq(self, o: Self) -> bool { false } }
impl Eq for A { fn eq(self, rhs: Self) -> bool { true } }
fn same[T: Eq](a: T, b: T) -> bool { a.eq(b) && a == b }
fn main() { let a = A(x: 1)
 BlockingIo.new().println(f"{same(a, a)} {a.eq(a)}") }
=== default_method_of_a_trait | 21 1
trait Q {
    fn go(self) -> i64
    fn twice(self) -> i64 { self.go() * 10 + 1 }
}
type A { x: i64 }
impl A { pub fn go(self) -> i64 { 1 } }
impl Q for A { fn go(self) -> i64 { 2 } }
fn main() { let a = A(x: 1)
 BlockingIo.new().println(f"{a.twice()} {a.go()}") }
=== generic_type_and_closure | 2 2
trait Q { fn go(self) -> i64 }
type A { x: i64 }
impl A { pub fn go(self) -> i64 { 1 } }
impl Q for A { fn go(self) -> i64 { 2 } }
type W[T] { t: T }
impl[T: Q] W[T] {
    fn a(self) -> i64 { self.t.go() }
    fn b(self) -> i64 { let f = fn(n: i64) => n + self.t.go()
     f(0) }
}
fn main() { let w = W(t: A(x: 1))
 BlockingIo.new().println(f"{w.a()} {w.b()}") }
=== arguments_with_closures_and_generics | 11 2
trait Q { fn go[U](self, u: U) -> i64
 fn add(self, o: Self) -> i64 }
type A { x: i64 }
impl A { pub fn go[U](self, u: U) -> i64 { 1 }
 pub fn add(self, o: Self) -> i64 { 100 } }
impl Q for A { fn go[U](self, u: U) -> i64 { 10 }
 fn add(self, o: Self) -> i64 { 1 } }
fn g[T: Q](a: T, b: T) -> i64 { a.go("x") + a.add(b) }
fn main() { let a = A(x: 1)
 BlockingIo.new().println(f"{g(a, a)} {A(x: 1).go(3) + a.go(a)}") }
=== private_method_of_the_type | 2
use m
trait Q { fn go(self) -> i64 }
impl Q for m.A { fn go(self) -> i64 { 2 } }
fn g[T: Q](t: T) -> i64 { t.go() }
fn main() { BlockingIo.new().println(f"{g(m.make())}") }
--- m.pa
pub type A { x: i64 }
pub fn make() -> A { A(x: 1) }
impl A { fn go(self) -> i64 { 1 } }
=== error_in_the_other_copy | E0004
trait Q { fn go(self) -> i64 }
type A { x: i64 }
impl A { pub fn go(self) -> Str { "" } }
impl Q for A { fn go(self) -> i64 { 2 } }
fn g[T: Q](t: T) -> i64 { let n: i64 = t.go()
 n + t.none() }
fn main() { let _ = g(A(x: 1)) }
=== the_other_method_has_other_types | 2
trait Q { fn go(self) -> i64 }
type A { x: i64 }
impl A { pub fn go(self) -> Str { "" } }
impl Q for A { fn go(self) -> i64 { 2 } }
fn g[T: Q](t: T) -> i64 { t.go() }
fn main() { BlockingIo.new().println(f"{g(A(x: 1))}") }
=== iterators | 12
trait It { fn next(self) -> i64 }
type C { n: i64 }
impl C { pub fn next(self) -> i64 { 1 } }
impl It for C { fn next(self) -> i64 { 5 } }
impl Iter for C { type Item = i64
 fn next(inout self) -> Option[i64] { if self.n > 3 { return None }
 self.n += 1
 Some(self.n) } }
fn sum[I: Iter, I.Item = i64](move it: I) -> i64 { var it = move it
 var s = 0
 loop { match it.next() { Some(x) => { s += x }
 None => { break } } }
 s }
fn main() { BlockingIo.new().println(f"{sum(C(n: 2)) + it(C(n: 1))}") }
fn it[T: It](t: T) -> i64 { t.next() }
"##);
}

/// The value of a call that changes something for its caller needs no `let _ =`, and goes away at once.
#[test]
fn a_value_that_may_be_ignored() {
    check_cases(r##"
=== ignored | 5,left 1 2,0 2 20 true 4 6 true
use std.collections.Deque
use std.collections.SortedMap
use std.collections.PriorityQueue
use std.mem.Handle
use std.mem.Pool
use std.random.Random
use std.sync.AtomicBool
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
use std.rc.Rc
type Loud { n: Rc[i64] }
type Stack { items: List[Loud] }
impl Stack { fn take(inout self) -> Option[Loud] { self.items.pop() } }
trait Source { fn give(inout self) -> i64 }
impl Source for Stack { fn give(inout self) -> i64 { self.items.len().wrapping_to_i64() } }
fn give_twice[S: Source](inout s: S) { s.give()
    s.give() }
fn cut[T](inout xs: List[T]) { xs.pop() }
fn last(inout s: Stack, n: Rc[i64], deep: bool) {
    if deep { s.take() } else { s.items.push(Loud(n: n.clone())) }
}
fn choose(inout s: Set[i64], x: Option[i64]) {
    match x {
        Some(v) => s.insert(v),
        None => s.remove(1),
    }
}
fn next(inout n: i64) -> i64 { n += 1
    n }
fn main() {
    let io = BlockingIo.new()
    var m = Map[String, String].new()
    m.insert("a".to_string(), "b".to_string())
    m.insert("a".to_string(), "c".to_string())
    m.remove("a")
    let shared = Rc.new(0)
    var stack = Stack(items: List.new())
    for i in 0..5 { stack.items.push(Loud(n: shared.clone())) }
    stack.take()
    io.println(f"{shared.strong_count()}")
    if stack.items.len() > 1 { stack.take() }
    stack.items.remove(checked 0)
    if stack.items.len() > 9 { stack.take() } else { stack.items.pop() }
    last(&stack, shared, true)
    last(&stack, shared, false)
    io.println(f"left {stack.items.len()} {shared.strong_count()}")
    cut(&stack.items)
    give_twice(&stack)
    var set = Set[i64].new()
    choose(&set, Some(1))
    choose(&set, Some(2))
    choose(&set, None)
    match set.len() { 1 => set.insert(7), _ => set.insert(8) }
    let a = AtomicI64.new(1)
    a.fetch_add(4, Ordering.Relaxed)
    a.swap(a.load(Ordering.Relaxed) * 2, Ordering.Relaxed)
    let flag = AtomicBool.new(false)
    flag.swap(true, Ordering.Relaxed)
    par for i in 0..10usize { a.fetch_add(1, Ordering.Relaxed) }
    var n = 0
    next(&n)
    defer next(&n)
    while n < 3 { next(&n) }
    var q = Deque[i64].new()
    q.push_back(1)
    q.pop_front()
    var sm = SortedMap[i64, String].new()
    sm.insert(1, "x".to_string())
    sm.pop_first()
    var pq = PriorityQueue[i64].new()
    pq.push(3)
    pq.pop_first()
    var pool = Pool[i64].with_capacity(4)
    let h = pool.insert(5)
    let _ = pool.with_mut(h, fn(inout x) { x += 1 })
    let got = pool.with_ref(h, fn(x) -> i64 { x }).unwrap()
    let _ = pool.remove(h)
    var ids = Pool[Handle[i64]].with_capacity(4)
    ids.insert(h)
    var by_id = Map[u32, Handle[i64]].new()
    by_id.insert(1, h)
    let lock = Mutex.new(3)
    lock.lock().swap(4)
    var r = Random.new(1)
    r.next_u64()
    var jobs = List[Box[fn(i64) -> i64]].new()
    jobs.push(Box.new(fn(x: i64) -> i64 { x }))
    jobs.remove(checked 0)
    var o = Some(3)
    o.take()
    region reg { reg.alloc_id(3) }
    unsafe { next(&n) }
    io.println(f"{m.len()} {set.len()} {a.load(Ordering.Relaxed)} {flag.load(Ordering.Relaxed)} {n} {got} {o.is_none()}")
}
=== ignored_result | E0049 & a failure would be lost
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    fails(&x)
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_result_inside | E0049
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    rs.pop()
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_exchange | E0049 & a failure would be lost
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    a.compare_exchange(1, 2, Ordering.Relaxed, Ordering.Relaxed)
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_result_of_arms | E0049 & a failure would be lost
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    match x { 1 => fails(&x), _ => {} }
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_load | E0049
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    a.load(Ordering.Relaxed)
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_guard | E0056
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    lock.lock()
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_reader | E0049
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    bump(a)
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_temporary | E0049
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    made().pop()
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_place | E0049
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    m.get_or_insert(1, 2)
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_view | E0049
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    xs.as_slice_mut()
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_part | E0049
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    xs.pop().is_some()
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== ignored_tuple | E0049
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn fails(inout x: i64) -> Result[i64, i64] { Ok(x) }
fn bump(a: AtomicI64) -> i64 { a.fetch_add(1, Ordering.Relaxed) }
fn made() -> List[i64] { List.new() }
fn main() {
    var x = 1
    var xs = List[i64].new()
    var rs = List[Result[i64, i64]].new()
    var m = Map[i64, i64].new()
    let a = AtomicI64.new(1)
    let lock = Mutex.new(3)
    (xs.pop(), 1)
    BlockingIo.new().println(f"{x} {xs.len()} {rs.len()} {m.len()} {bump(a)} {lock.lock().value()}")
}
=== pool_remove | E0049 & is not used
use std.mem.Pool
fn main() {
    var pool = Pool[i64].with_capacity(4)
    let h = pool.insert(5)
    pool.remove(h)
    assert(pool.is_alive(h))
}
=== pool_set | E0049 & is not used
use std.mem.Pool
fn main() {
    var pool = Pool[i64].with_capacity(4)
    let h = pool.insert(5)
    pool.set(h, 6)
    assert(pool.is_alive(h))
}
=== pool_with_mut | E0049 & is not used
use std.mem.Pool
fn main() {
    var pool = Pool[i64].with_capacity(4)
    let h = pool.insert(5)
    pool.with_mut(h, fn(inout x) { x += 1 })
    assert(pool.is_alive(h))
}
=== pool_last | E0049 & is not used
use std.mem.Pool
fn main() {
    var pool = Pool[i64].with_capacity(4)
    let h = pool.insert(5)
    if pool.is_alive(h) { pool.remove(h) }
}
=== pool_generic | E0049 & is not used
use std.mem.Handle
use std.mem.Pool
fn drop_it[T](inout pool: Pool[T], h: Handle[T]) { let n = 1
    pool.remove(h)
    assert(n == 1) }
fn main() {}
"##);
}

/// `region`, `vector`, `select` and `timeout` start something only in front of certain words.
#[test]
fn words_that_are_names_too() {
    for word in ["region", "vector", "select", "timeout"] {
        check_cases(&format!(r##"
=== {word} | 3 7 1 4
type Pair {{ {word}: i64 }}
fn {word}({word}: i64) -> i64 {{ {word} + 1 }}
fn main() {{
    let made = Pair({word}: {word}(2))
    let list = [1, 2, 4]
    var {word} = 0
    for x in list[..] {{ {word} += x }}
    let is_big = {word} > 3
    if is_big {{ BlockingIo.new().println(f"{{made.{word}}} {{{word}}} {{first(is_big)}} {{last(list)}}") }}
}}
fn first({word}: bool) -> i64 {{ if {word} {{ 1 }} else {{ 0 }} }}
fn last(list: Array[i64, 3]) -> i64 {{
    var found = 0
    for {word} in list[..] {{ found = match {word} {{ 4 => {word}, _ => 0 }} }}
    found
}}
"##));
    }
    check_cases(r##"
=== both | 5,6 8,28 11 3 9 1007,8 8 2
type Job { timeout: i64, region: i64, vector: i64, select: i64 }
enum Kind { A, B }
fn timeout(select: i64) -> i64 { select + 1 }
fn region(region: i64) -> i64 { region * 2 }
fn select[T: Copy](vector: Slice[T]) -> T requires vector.len() > 0 { vector[0] }
fn vector() -> bool { true }
fn heads(region: bool, select: Slice[i64], timeout: i64) -> i64 {
    var vector = 0
    if region { vector += 1 }
    while !region { vector += 100 }
    for select in select { vector += select }
    for region in 0..timeout { vector += region }
    match timeout { 3 => { vector += 1000 }, _ => {} }
    match region { true => {}, false => {} }
    vector
}
fn main() {
    let io = BlockingIo.new()
    let region = 8usize
    let j = Job(timeout: 1, region: 2, vector: 3, select: 4)
    let vector = j.vector + j.region + j.timeout + j.select
    let total = par for i in 0..region reduce(+: 0usize) { i }
    let timeout = fn(select: i64) => select + vector
    var xs: Array[i64, 8] = Array.filled(1)
    vector for i in 0..xs.len() { xs[i] = xs[i] + 1 }
    region region {
        let b = region.alloc(5)
        io.println(f"{b.value()}")
    }
    let last = region
    region
    r {
        let b = r.alloc(6)
        io.println(f"{b.value()} {last}")
    }
    var select = region
    let pair = [1, 2]
    select += 1
    vector for i in 0..xs.len() { xs[i] = xs[i] + 1 }
    io.println(f"{total} {timeout(1)} {xs[7]} {select} {heads(true, pair[..], 3)}")
    let v = if vector > 3 { region } else { select }
    let f = fn(region: i64) => region
    io.println(f"{v} {region} {f(2)}")
}
=== modules | 3
use select.a
use region
fn main() { BlockingIo.new().println(f"{a() + region.b()}") }
--- select.pa
pub fn a() -> i64 { 1 }
--- region.pa
pub fn b() -> i64 { 2 }
=== region_without_a_name | E0002 & a `region` block needs a name
fn main() { region { } }
=== region_not_on_the_line | E0002 & a `{` must be on the line
fn main() {
    region r
    { }
}
=== select_block | E0050 & found `LBrace`
fn main() {
    let select = 1
    select { }
}
=== timeout_block | E0050 & found `LBrace`
fn timeout(n: i64) {}
fn main() { timeout(3) { } }
=== vector_without_for | E0050 & expected a new line
fn main() {
    let vector = 1
    vector (width: 4) for i in 0..3 {}
}
"##);
}

/// Words and built-in types that may come later.
#[test]
fn words_and_types_for_later_are_no_names() {
    check_cases(r##"
=== words | E0002 & `async` is a reserved word
fn async() {}
fn main() {}
=== word_var | E0002 & `where` is a reserved
fn main() { let where = 1 }
=== word_field | E0002 & `as` is a reserved
type P { as: i64 }
fn main() {}
=== sink_is_a_name | 3
fn sink(sink: i64) -> i64 { sink }
fn main() { BlockingIo.new().println(f"{sink(3)}") }
=== f16 | E0007 & later version
type f16 { x: i64 }
fn main() {}
=== u256_param | E0007
fn f[u256](x: u256) {}
fn main() {}
=== const_still_helps | E0039
const X: i64 = 3
fn main() {}
=== try_word | E0002
fn main() { let x = try 3 }
"##);
}

/// A declaration that nothing could reach, or a part of one that meant nothing, is an error.
#[test]
fn no_declaration_is_passed_over() {
    check_cases(r##"
=== own_fn_Some | E0007 & Option
fn Some(x: i64) -> i64 { x }
fn main() { BlockingIo.new().println(f"{Some(3).is_some()}") }
=== own_type_None | E0007
type None { x: i64 }
fn main() { let a = None(x: 1) }
=== own_const_None | E0007
comptime let None = 3
fn main() { let a: Option[i64] = None
 let _ = a }
=== local_Some | E0007
fn main() { let Some = fn(x: i64) => x
 let a = Some(1)
 BlockingIo.new().println(f"{a}") }
=== param_None | E0007
fn f(None: i64) -> i64 { None }
fn main() { BlockingIo.new().println(f"{f(1)}") }
=== type_param_is_own_type | E0005 & is a type parameter here
type A { x: i64 }
impl A { fn make() -> i64 { 7 } }
fn f[A](a: A) -> i64 { A.make() }
fn main() { BlockingIo.new().println(f"{f(1)}") }
=== type_param_is_std_type | E0005
fn f[String](a: String) { let s = String.new()
 BlockingIo.new().println(s.as_str()) }
fn main() { f(1) }
=== type_param_struct_lit | E0005
type A { x: i64 }
fn f[A](a: A) -> i64 { let b = A(x: 1)
 b.x }
fn main() { BlockingIo.new().println(f"{f(1)}") }
=== type_param_enum | E0005
enum E { X, Y }
fn f[E](a: E) -> i64 { let b = E.X
 match b { E.X => 1, E.Y => 2 } }
fn main() { BlockingIo.new().println(f"{f(1)}") }
=== type_param_const | 5
comptime let N = 3usize
fn f[comptime N: usize](a: i64) -> usize { N }
fn main() { BlockingIo.new().println(f"{f[5](1)}") }
=== type_param_and_value_param | E0007
fn f[comptime n: usize](n: i64) -> i64 { n }
fn main() { BlockingIo.new().println(f"{f[5](1)}") }
=== type_and_fn | E0007 & declares it twice
type P { x: i64 }
fn P(x: i64) -> i64 { x }
fn main() { BlockingIo.new().println(f"{P(3)}{P(x: 1).x}") }
=== type_and_trait | E0007
type P { x: i64 }
trait P { fn go(self) }
fn main() {}
=== type_and_const | E0007
type P { x: i64 }
impl P { fn make() -> i64 { 1 } }
comptime let P = 3
fn main() { BlockingIo.new().println(f"{P.make()}") }
=== const_and_fn | E0007
fn P() -> i64 { 1 }
comptime let P = 3
fn main() { BlockingIo.new().println(f"{P} {P()}") }
=== callable_field_and_method | E0007 & calls the function in the field
type A { go: Box[fn(i64) -> i64] }
impl A { fn go(self, x: i64) -> i64 { 100 } }
fn main() { let a = A(go: Box.new(fn(x: i64) => x))
 BlockingIo.new().println(f"{a.go(1)}") }
=== two_impls_same_method | E0007 & another `impl` block
type A { x: i64 }
impl A { fn go(self) -> i64 { 1 } }
impl A { fn go(self) -> i64 { 2 } }
fn main() { BlockingIo.new().println(f"{A(x: 1).go()}") }
=== own_copy | E0007 & Clone
type A { x: i64 }
impl A { fn clone(self) -> i64 { 1 } }
fn main() { let a = A(x: 5)
 BlockingIo.new().println(f"{a.clone().x}") }
=== own_drop | E0007 & Drop
type A { x: i64 }
impl A { fn drop(self) -> i64 { 1 } }
fn main() { let a = A(x: 5)
 let _ = a }
=== trait_copy | E0007
trait C { fn clone(self) -> i64 }
impl C for i64 { fn clone(self) -> i64 { 1 } }
fn main() { BlockingIo.new().println(f"{5.clone()}") }
=== variant_and_fn | E0007 & is the variant
enum E { A(x: i64), B }
impl E { fn A(x: i64) -> i64 { 1 }
 fn B() -> i64 { 2 } }
fn main() { let e = E.A(1)
 let _ = e }
=== main_with_params | E0006 & `main` has no parameters
fn main(x: i64) { }
=== main_generic | E0006
fn main[T]() { }
=== main_returns | E0006
fn main() -> i64 { 3 }
=== use_module_and_fn | E0007 & `use m` brings it in
use m
fn m() -> i64 { 1 }
fn main() { BlockingIo.new().println(f"{m()} {m.f()}") }
--- m.pa
pub fn f() -> i64 { 2 }
=== inherent_in_two_modules | 2
use m
impl m.A { fn go(self) -> i64 { 2 } }
fn main() { BlockingIo.new().println(f"{m.make().go()}") }
--- m.pa
pub type A { x: i64 }
pub fn make() -> A { A(x: 1) }
impl A { pub fn go(self) -> i64 { 1 } }
=== main_result | E0006 & returns nothing
fn main() -> Result[(), i64] { Err(3) }
=== main_unit | ok
fn main() -> () { BlockingIo.new().println("ok") }
=== assoc_const_like | E0007
trait Q { type T
 fn go[T](self, t: T) -> i64 }
fn main() {}
=== pub_on_trait_impl | E0002 & `pub` has no meaning
trait Q { fn go(self) }
impl Q for i64 { pub fn go(self) {} }
fn main() {}
=== pub_on_impl | E0002 & methods that other modules may call
type A { x: i64 }
pub impl A { fn go(self) {} }
fn main() {}
=== pub_use | E0002
use m.A
fn main() {}
--- m.pa
pub use n.A
--- n.pa
pub type A { x: i64 }
=== generic_trait | E0002 & a trait takes no type arguments
trait C[T] { fn conv(self) -> T }
impl C[i64] for bool { fn conv(self) -> i64 { 3 } }
fn main() { BlockingIo.new().println(f"{true.conv()}") }
=== generic_trait_unused | E0014 & write `type T` in the trait
trait C[T] { fn conv(self, t: T) -> i64 }
fn main() { }
=== special_impl2 | E0016 & write `impl[T] A[T]
type A[T] { x: T }
impl A[i64] { fn go(self) -> i64 { 2 } }
fn main() { let a = A(x: true)
 BlockingIo.new().println(f"{a.go()}") }
=== special_trait | E0016 & write `impl[T] Q for A[T]
type A[T] { x: T }
trait Q { fn go(self) -> i64 }
impl Q for A[i64] { fn go(self) -> i64 { 2 } }
fn g[T: Q](t: T) -> i64 { t.go() }
fn main() { let a = A(x: true)
 BlockingIo.new().println(f"{a.go()} {g(a)}") }
=== partly | E0016
type A[K, V] { x: K, y: V }
impl[V] A[V, i64] { fn go(self) -> i64 { self.y } }
fn main() { let a = A(x: true, y: 3)
 BlockingIo.new().println(f"{a.go()}") }
=== swapped | E0016 & write `impl[K, V] A[K, V]
type A[K, V] { x: K, y: V }
impl[V, K] A[K, V] { fn go(self) -> K { self.x } }
fn main() { let a = A(x: true, y: 3)
 BlockingIo.new().println(f"{a.go()}") }
=== list_i64 | E0016 & write `impl[T] S for List[T]
trait S { fn total(self) -> i64 }
impl S for List[i64] { fn total(self) -> i64 { 5 } }
fn main() { let a = List.filled(3, true)
 BlockingIo.new().println(f"{a.total()}") }
=== use_of_an_own_name | E0007 & `use m.f` brings it in & write `use m` and then `m.f`
use m.f
fn f() -> i64 { 1 }
fn main() { let _ = f() }
--- m.pa
pub fn f() -> i64 { 2 }
=== two_modules_two_methods | E0007 & another `impl` block
use m
impl m.A { pub fn go(self) -> i64 { 2 } }
fn main() { let _ = m.make().go() }
--- m.pa
pub type A { x: i64 }
pub fn make() -> A { A(x: 1) }
impl A { pub fn go(self) -> i64 { 1 } }
"##);
}

/// The errors of std need a `_` arm, as `IoError` does. `Ordering` is complete.
#[test]
fn errors_of_std_can_grow() {
    check_cases(r##"
=== utf8 | E0012 & more kinds of `Utf8Error`
fn f(s: Slice[u8]) -> i64 { match Str.try_from_utf8(s) { Ok(_) => 1, Err(Utf8Error.InvalidUtf8) => 2 } }
fn main() { let _ = f("a".as_bytes()) }
=== recv | E0012 & more kinds of `TryRecvError`
use std.sync.TryRecvError
fn f(e: TryRecvError) -> i64 { match e { TryRecvError.Empty => 1, TryRecvError.Disconnected => 2 } }
fn main() { let _ = f(TryRecvError.Empty) }
=== recv_ok | 1
use std.sync.TryRecvError
fn f(e: TryRecvError) -> i64 { match e { TryRecvError.Empty => 1, TryRecvError.Disconnected => 2, _ => 3 } }
fn main() { BlockingIo.new().println(f"{f(TryRecvError.Empty)}") }
=== ordering_closed | 1
use std.sync.Ordering
fn f(e: Ordering) -> i64 { match e { Ordering.Relaxed => 1, Ordering.Acquire => 2, Ordering.Release => 3, Ordering.AcqRel => 4, Ordering.SeqCst => 5 } }
fn main() { BlockingIo.new().println(f"{f(Ordering.Relaxed)}") }
=== own_error | 1
enum MyError { A, B }
fn f(e: MyError) -> i64 { match e { MyError.A => 1, MyError.B => 2 } }
fn main() { BlockingIo.new().println(f"{f(MyError.A)}") }
"##);
}

/// `break` and `continue` outside of a loop, and a field moved just before a `break`.
#[test]
fn break_needs_a_loop() {
    check_cases(r##"
=== plain | E0062 & break
fn main() { break }
=== cont | E0062 & continue
fn main() { continue }
=== in_closure | E0062
fn main() { for i in 0..3 { let f = fn(x: i64) -> i64 { if x > 1 { break }
 x }
 let _ = f(i) } }
=== in_closure_plain | E0062
fn main() { let f = fn(x: i64) -> i64 { if x > 1 { break }
 x }
 let _ = f(1) }
=== in_defer | E0023
fn main() { for i in 0..3 { defer { break } } }
=== par_for | E0034
fn main() { var xs = List.filled(8, 0)
 par for i in 0..xs.len() { if i == 3 { break }
 xs[i] = 1 } }
=== par_for_continue | 7
fn main() { var xs = List.filled(8, 0)
 par for i in 0..xs.len() { if i == 3 { continue }
 xs[i] = 1 }
 BlockingIo.new().println(f"{xs.iter().sum()}") }
=== vector_for | E0036
fn main() { var xs = [0, 0, 0, 0, 0, 0, 0, 0]
 vector for i in 0..xs.len() { if i == 3 { break }
 xs[i] = 1 } }
=== par_in_loop | E0034
fn main() { var xs = List.filled(8, 0)
 for _ in 0..2 { par for i in 0..xs.len() { if i == 3 { break }
 xs[i] = 1 } } }
=== spawn | E0062
use std.thread.thread_scope
fn main() { for _ in 0..2 { thread_scope(fn(s) { s.spawn(fn() { break }) }) } }
=== region | 0
fn main() { for i in 0..3 { region r { if i == 1 { break }
 BlockingIo.new().println(f"{i}") } } }
=== region_outside | E0062
fn main() { region r { break } }
=== comptime | E0062
comptime { break }
fn main() {}
=== unsafe | E0062
fn main() { unsafe { break } }
=== match_arm | E0062
fn f(x: Option[i64]) -> i64 { match x { Some(v) => v, None => break } }
fn main() { let _ = f(None) }
=== generic | E0062
fn f[T](x: T) { break }
fn main() { f(1) }
=== while_cond | E0062
fn main() { while { break } { } }
=== field_then_break | ab b
type P { a: String, b: String }
fn take(io: Io, move s: String) { io.print(s.as_str()) }
fn main() { let io = BlockingIo.new()
 let p = P(a: "a".to_string(), b: "b".to_string())
 var n = 0
 loop { n += 1
 if n == 3 { take(io, move p.a)
 break } }
 io.println(f"{p.b} {p.b}") }
=== field_then_break_at_end | ab
type P { a: String, b: String }
fn take(io: Io, move s: String) { io.print(s.as_str()) }
fn main() { let io = BlockingIo.new()
 let p = P(a: "a".to_string(), b: "b".to_string())
 loop { take(io, move p.a)
 break }
 io.println(p.b.as_str()) }
=== field_used_after | E0011 & use of moved field
type P { a: String, b: String }
fn take(move s: String) { }
fn main() {
 let p = P(a: "a".to_string(), b: "b".to_string())
 loop { take(move p.a)
 break }
 BlockingIo.new().println(p.a.as_str()) }
=== field_two_breaks | E0011 & only some of the places
type P { a: String, b: String }
fn take(move s: String) { }
fn main() {
 let p = P(a: "a".to_string(), b: "b".to_string())
 var n = 0
 loop { n += 1
 if n == 5 { break }
 if n == 3 { take(move p.a)
 break } } }
=== field_two_breaks_same | b
type P { a: String, b: String }
fn take(move s: String) { }
fn main() {
 let p = P(a: "a".to_string(), b: "b".to_string())
 var n = 0
 loop { n += 1
 if n == 5 { take(move p.a)
 break }
 if n == 3 { take(move p.a)
 break } }
 BlockingIo.new().println(p.b.as_str()) }
=== field_continue | E0011
type P { a: String, b: String }
fn take(move s: String) { }
fn main() {
 let p = P(a: "a".to_string(), b: "b".to_string())
 var n = 0
 loop { n += 1
 if n == 3 { take(move p.a)
 continue }
 if n == 4 { break } } }
=== field_return | x
type P { a: String, b: String }
fn take(move s: String) { }
fn f() { let p = P(a: "a".to_string(), b: "b".to_string())
 for i in 0..3 { if i == 1 { take(move p.a)
 return } } }
fn main() { f()
 BlockingIo.new().println("x") }
=== drops_once | a;b;c;
type D { n: String }
impl Drop for D { fn drop(inout self) { let io = 1
 let _ = io } }
type P { a: String, b: String }
fn take(io: Io, move s: String) { io.print(f"{s};") }
fn main() { let io = BlockingIo.new()
 let p = P(a: "a".to_string(), b: "b".to_string())
 loop { take(io, move p.a)
 take(io, move p.b)
 break }
 io.print("c;") }
"##);
}

#[test]
fn a_type_is_copy_only_with_the_derive() {
    check_cases(r##"
=== reuse_after_move | E0011 & add `@derive(Copy)` to `P`
type P { x: i64 }
fn main() { let a = P(x: 1)
 let b = a
 BlockingIo.new().println(f"{a.x} {b.x}") }
=== derived | 1 1
@derive(Copy)
type P { x: i64 }
fn main() { let a = P(x: 1)
 let b = a
 let c = a.clone()
 let _ = c.x
 BlockingIo.new().println(f"{a.x} {b.x}") }
=== with_string | E0063 & the field `s`
@derive(Copy)
type P { x: i64, s: String }
fn main() {}
=== nested_underived | E0063 & add `@derive(Copy)` to `Q`
type Q { x: i64 }
@derive(Copy)
type P { q: Q }
fn main() {}
=== enum_variant | E0063 & the variant `A`
@derive(Copy)
enum E { A(List[i64]), B }
fn main() {}
=== drop | E0063 & implements `Drop`
@derive(Copy)
type P { x: i64 }
impl Drop for P { fn drop(inout self) {} }
fn main() {}
=== own_clone_too | E0017
@derive(Copy)
type P { x: i64 }
impl Clone for P { fn clone(self) -> P { P(x: self.x + 1) } }
fn main() {}
=== both_derives | 1
@derive(Clone, Copy, Eq)
type P { x: i64 }
fn main() { let a = P(x: 1)
 let b = a
 assert(a == b)
 BlockingIo.new().println(f"{a.x}") }
=== generic | 1 1 hi
@derive(Copy)
type B[T] { v: T }
fn main() { let a = B(v: 1)
 let b = a
 let s = B(v: "hi".to_string())
 let t = s.clone()
 let u = s
 let _ = u.v.as_str()
 BlockingIo.new().println(f"{a.v} {b.v} {t.v}") }
=== generic_not_copy | E0011
@derive(Copy)
type B[T] { v: T }
fn main() { let s = B(v: "hi".to_string())
 let u = s
 BlockingIo.new().println(f"{s.v} {u.v}") }
=== generic_list | E0063
@derive(Copy)
type B[T] { v: List[T] }
fn main() {}
=== generic_bounded_nested | E0063 & `Q`
trait Tr { fn go(self) }
type Q[T: Tr] { v: T }
@derive(Copy)
type B[T: Tr] { v: Q[T] }
fn main() {}
=== comptime_param | 4
@derive(Copy)
type B[comptime N: usize] { v: Array[i64, N] }
fn main() { let a = B[2](v: [4, 5])
 let b = a
 let _ = b.v[1]
 BlockingIo.new().println(f"{a.v[0]}") }
=== bound_Copy | E0015 & add `@derive(Copy)` to `P`
type P { x: i64 }
fn id[T: Copy](x: T) -> T { x }
fn main() { let _ = id(P(x: 1)).x }
=== option_of_plain | E0011
type P { x: i64 }
fn main() { let a = Some(P(x: 1))
 let b = a
 let _ = b.is_some()
 let _ = a.is_some() }
=== tuple_of_plain | E0011
type P { x: i64 }
fn main() { let a = (P(x: 1), 2)
 let b = a
 BlockingIo.new().println(f"{a.1} {b.1}") }
=== match_plain_stays | 3 3
type P { x: i64 }
enum E { A(P), B }
fn main() { let e = E.A(P(x: 3))
 let io = BlockingIo.new()
 let n = match e { E.A(p) => p.x, E.B => 0 }
 let m = match e { E.A(p) => p.x, E.B => 0 }
 io.println(f"{n} {m}") }
=== match_moves_out | E0011
type P { x: i64 }
enum E { A(P), B }
fn main() { let e = E.A(P(x: 3))
 let p = match e { E.A(p) => p, E.B => P(x: 0) }
 let q = match e { E.A(p) => p, E.B => P(x: 0) }
 BlockingIo.new().println(f"{p.x} {q.x}") }
=== match_temp_moves | 3
type P { x: i64 }
enum E { A(P), B }
fn mk() -> E { E.A(P(x: 3)) }
fn main() { let p = match mk() { E.A(p) => p, E.B => P(x: 0) }
 BlockingIo.new().println(f"{p.x}") }
=== lent_loop_elem | E0011
type P { x: i64 }
fn main() { let xs = [P(x: 1), P(x: 2)]
 var ys = List[P].new()
 for p in xs[..] { ys.push(move p) }
 for p in xs[..] { ys.push(move p) } }
=== list_iter_elem_keep | E0011
type P { x: i64 }
fn main() { var xs = List[P].new()
 xs.push(P(x: 1))
 var ys = List[P].new()
 for p in xs.iter() { ys.push(move p) } }
=== list_iter_sum | 3
type P { x: i64 }
fn main() { var xs = List[P].new()
 xs.push(P(x: 1))
 xs.push(P(x: 2))
 var n = 0
 for p in xs.iter() { n += p.x }
 BlockingIo.new().println(f"{n}") }
=== hand_written_copy_runs | 11 11
type P { x: i64 }
impl Clone for P { fn clone(self) -> P { P(x: self.x + 10) } }
fn main() { var xs = List[P].new()
 xs.push(P(x: 1))
 let ys = xs.clone()
 var zs = List[P].new()
 zs.extend_from_slice(xs[..])
 BlockingIo.new().println(f"{ys[checked 0].x} {zs[checked 0].x}") }
=== capture | E0011
type P { x: i64 }
fn main() { let p = P(x: 1)
 let f = fn[move p]() => p.x
 let _ = f()
 BlockingIo.new().println(f"{p.x}") }
=== unit_enum | E0011 & add `@derive(Copy)` to `C`
enum C { R, G }
fn main() { let a = C.R
 let b = a
 let n = match a { C.R => 1, C.G => 2 }
 let m = match b { C.R => 1, C.G => 2 }
 BlockingIo.new().println(f"{n}{m}") }
=== deque | E0011
use std.collections.Deque
type P { x: i64 }
fn main() { var q = Deque[P].new()
 q.push_back(P(x: 1))
 let a = q[checked 0]
 BlockingIo.new().println(f"{a.x}") }
=== swap_via_temp | 2 1
type P { x: i64 }
fn main() { var a = P(x: 1)
 var b = P(x: 2)
 let t = a
 a = b
 b = t
 BlockingIo.new().println(f"{a.x} {b.x}") }
=== other_module | E0011
use m
fn main() { let a = m.mk()
 let b = a
 BlockingIo.new().println(f"{a.x} {b.x}") }
--- m.pa
pub type P { pub x: i64 }
pub fn mk() -> P { P(x: 1) }
=== atomic_copy | E0011
use std.sync.AtomicI64
use std.sync.Ordering
fn main() { let a = AtomicI64.new(1)
 let b = a
 let _ = a.load(Ordering.Relaxed)
 let _ = b.load(Ordering.Relaxed) }
"##);
    fixes(
        "derive_copy",
        "@derive(Eq)\ntype Q { a: i64 }\n@derive(Eq)\ntype P { q: Q, b: i64 }\nfn main() {\n    let p = P(q: Q(a: 1), b: 2)\n    let r = p\n    assert(p.b == r.b)\n}\n",
        "@derive(Eq, Copy)\ntype Q { a: i64 }\n@derive(Eq, Copy)\ntype P { q: Q, b: i64 }\nfn main() {\n    let p = P(q: Q(a: 1), b: 2)\n    let r = p\n    assert(p.b == r.b)\n}\n",
    );
}

#[test]
fn arguments_for_a_type_without_parameters() {
    check_cases(r##"
=== primitive | E0006 & built-in type `i64` does not take type arguments
fn main() { let a: i64[Str] = 1
 let _ = a }
=== unknown_argument | E0006 & built-in type `Str` does not take type arguments
fn f(a: Str[Nope]) {}
fn main() { f("a") }
=== inside | E0006 & built-in type `bool` does not take type arguments
type P { a: List[bool[4]] }
fn main() {}
=== call | E0006 & built-in type `i64` does not take type arguments
fn main() { let a = i64[Str].max_value()
 let _ = a }
=== call_on_str | E0006 & built-in type `Str` does not take type arguments
fn main() { let a = Str[i64].try_from_utf8("a".as_bytes())
 let _ = a }
=== associated | E0006 & associated type `Item` does not take type arguments
trait T {
    type Item
    fn m(self) -> Self.Item
}
impl T for i64 {
    type Item = i64
    fn m(self) -> Self.Item[Nope] { 1 }
}
fn main() { let _ = 1.m() }
=== of_a_parameter | E0006 & associated type `Item` does not take type arguments
fn f[I: Iter](it: I, first: I.Item[Str]) {}
fn main() { f([1][..].iter(), 2) }
=== impl_target | E0016 & not for one with certain type arguments
trait T { fn m(self) }
impl T for i64[Str] { fn m(self) {} }
fn main() { 1.m() }
"##);
}

/// What the compiler knows itself, and what declares no type parameters.
#[test]
fn arguments_for_a_call_without_type_parameters() {
    check_cases(r##"
=== cast | E0006 & `to_f64` does not take type arguments
fn main() { let _ = 1.to_f64[Nope]() }
=== clone | E0006 & `clone` does not take type arguments
@derive(Clone)
type P { x: i64 }
fn main() { let _ = P(x: 1).clone[Nope]() }
=== clone_of_a_number | E0006 & `clone` does not take type arguments
fn main() {
    let x = 1
    let _ = x.clone[Nope]()
}
=== assert | E0006 & `assert` does not take type arguments
fn main() { assert[Nope](true) }
=== sqrt | E0006 & `sqrt` does not take type arguments
fn main() { let _ = sqrt[f64](2.0) }
=== null | E0006 & `null` does not take type arguments
fn main() { let _ = Ptr[i64].null[Nope]() }
=== simd | E0006 & `splat` does not take type arguments
fn main() { let _ = Simd[f32, 8].splat[Nope](1.0) }
=== simd_method | E0006 & `sum` does not take type arguments
fn main() { let _ = Simd[f32, 8].splat(1.0).sum[Nope]() }
=== primitive | E0006 & `try_parse` does not take type arguments
fn main() { let _ = i64.try_parse[Nope]("1".as_bytes()) }
=== array | E0004 & unknown method `.len()`
fn main() {
    let a = [1, 2]
    let _ = a.len[i64]()
}
=== variant | E0006 & `Some` does not take type arguments
fn main() { let _ = Option[i64].Some[Nope](1) }
=== new | E0006 & `new` does not take type arguments
fn main() { let _ = List[i64].new[Nope]() }
=== inside_an_argument | E0006 & `to_f64` does not take type arguments
fn id[T](move x: T) -> T { x }
fn main() { let _ = id[f64](1.to_f64[Nope]()) }
=== associated | E0014 & expects 1 type argument(s), got 2
type P { x: i64 }
impl P { fn f[T: Show](a: T) {} }
fn main() { P.f[i64, i64](1) }
=== read | 7
type P { x: i64 }
impl P { fn empty[T]() -> List[T] { List[T].new() } }
fn main() {
    var a = P.empty[i64]()
    a.push(7)
    let fs = [fn(x: i64) -> i64 => x]
    BlockingIo.new().println(f"{fs[0](a[0])}")
}
"##);
}

#[test]
fn types_in_a_trait_are_checked_without_a_use() {
    check_cases(r##"
=== result | E0005 & unknown type `Nope` & "line_start":2
trait T {
    fn m(self) -> Nope
}
fn main() {}
=== parameter_with_an_impl | E0005 & unknown type `Nope`
trait T { fn m(self, x: List[Nope]) -> i64 }
type P { x: i64 }
impl T for P { fn m(self, x: List[i64]) -> i64 { 1 } }
fn main() {}
=== beside_a_wrong_declaration | E0005 & unknown type `Nope` & unknown trait `Missing`
trait T { fn m(self) -> Nope }
type P { x: i64 }
impl Missing for P {}
fn main() {}
=== arguments | E0006 & built-in type `i64` does not take type arguments
trait T { fn m(self) -> i64[Str] }
fn main() {}
=== arguments_of_self | E0006 & type parameter `Self` does not take type arguments
trait T { fn m(self) -> Self[i64] }
fn main() {}
=== number_of_arguments | E00 & "line_start":1
trait T { fn m(self) -> Option[i64, i64] }
fn main() {}
=== private | E0021 & is private
use shapes
trait T { fn m(self) -> shapes.Hidden }
fn main() {}
--- shapes.pa
type Hidden { x: i64 }
pub fn f() -> i64 { 1 }
=== bound | E0005 & unknown trait `Nope`
trait T { fn m[U: Nope](self, x: U) }
fn main() {}
=== comptime_parameter | E0005 & unknown type `Nope`
trait T { fn m[comptime N: Nope](self) }
fn main() {}
=== of_a_wrong_trait | E0007 & duplicate associated type `A`
trait Eq { type A
    type A
    fn m(self) -> Nope }
fn main() {}
=== default_method | E0005 & unknown type `Nope`
trait T { fn m(self) -> Nope { 1 } }
fn main() {}
=== right | 4
trait Shape {
    type Part
    fn part(self, at: usize) -> Option[Part]
    fn parts(self) -> List[Self.Part]
    fn with[U: Show, comptime N: usize](self, x: U, xs: Array[Part, N]) -> (U, Self)
    fn stop(self) -> Never
    fn each(self, f: fn(Part) -> i64) -> i64
}
fn main() { BlockingIo.new().println("4") }
"##);
}

#[test]
fn a_method_has_the_signature_of_the_trait() {
    check_cases(r##"
=== result | E0016 & returns `i64`, trait expects `bool` & write `bool`
trait T { fn m(self) -> bool }
type P { x: i64 }
impl T for P { fn m(self) -> i64 { self.x } }
fn main() {}
=== no_result | E0016 & returns `()`, trait expects `i64` & write `-> i64`
trait T { fn m(self) -> i64 }
type P { x: i64 }
impl T for P { fn m(self) { } }
fn main() {}
=== result_too_much | E0016 & returns `i64`, trait expects `()`
trait T { fn m(self) }
type P { x: i64 }
impl T for P { fn m(self) -> i64 { 1 } }
fn main() {}
=== parameter | E0016 & parameter `b` in method `m` has type `List[i64]`, trait expects `List[bool]`
trait T { fn m(self, a: i64, b: List[bool]) }
type P { x: i64 }
impl T for P { fn m(self, a: i64, b: List[i64]) { } }
fn main() {}
=== self_type | E0016 & has type `i64`, trait expects `P`
trait T { fn m(self, other: Self) }
type P { x: i64 }
impl T for P { fn m(self, other: i64) { } }
fn main() {}
=== self_or_not | E0016 & stands where the trait expects `self`
trait T { fn m(self) -> i64 }
type P { x: i64 }
impl T for P { fn m(p: P) -> i64 { 1 } }
fn main() {}
=== associated | E0016 & returns `bool`, trait expects `i64`
trait T { type Item
    fn m(self) -> Item }
type P { x: i64 }
impl T for P { type Item = i64
    fn m(self) -> bool { true } }
fn main() {}
=== of_std | E0016 & returns `P`, trait expects `bool`
type P { x: i64 }
impl Eq for P { fn eq(self, rhs: P) -> P { rhs.clone() } }
impl Clone for P { fn clone(self) -> P { P(x: self.x) } }
fn main() {}
=== generic_type | E0016 & returns `Option[U]`, trait expects `Option[Pair[U]]`
trait T { fn m(self) -> Option[Self] }
type Pair[U] { a: U, b: U }
impl[U] T for Pair[U] { fn m(self) -> Option[U] { None } }
fn main() {}
=== own_parameters_swapped | E0016 & has type `B`, trait expects `A`
trait T { fn m[X, Y](self, x: X, y: Y) }
type P { x: i64 }
impl T for P { fn m[A, B](self, x: B, y: A) { } }
fn main() {}
=== number_of_type_parameters | E0016 & has 0 type parameter(s), trait expects 1
trait T { fn m[X](self, x: X) }
type P { x: i64 }
impl T for P { fn m(self, x: i64) { } }
fn main() {}
=== bounds | E0016 & type parameter `Y: Ord`, trait expects `Y: Show`
trait T { fn m[X: Show](self, x: X) }
type P { x: i64 }
impl T for P { fn m[Y: Ord](self, x: Y) { } }
fn main() {}
=== fewer_bounds | E0016 & type parameter `Y`, trait expects `Y: Show`
trait T { fn m[X: Show](self, x: X) }
type P { x: i64 }
impl T for P { fn m[Y](self, x: Y) { } }
fn main() {}
=== associated_bounds | E0016 & `I: Iter, I.Item: Show`, trait expects `I: Iter, I.Item = i64`
trait T { fn m[I: Iter, I.Item = i64](self, move x: I) }
type P { x: i64 }
impl T for P { fn m[I: Iter, I.Item: Show](self, move x: I) { } }
fn main() {}
=== kind | E0016 & type parameter `N`, trait expects `comptime N: usize`
trait T { fn m[comptime N: usize](self) }
type P { x: i64 }
impl T for P { fn m[N](self) { } }
fn main() {}
=== type_of_comptime | E0016 & `comptime N: i64`, trait expects `comptime N: usize`
trait T { fn m[comptime N: usize](self) }
type P { x: i64 }
impl T for P { fn m[comptime N: i64](self) { } }
fn main() {}
=== comptime_value | E0016 & has convention `Comptime`, trait expects `Let`
trait T { fn m(self, n: usize) }
type P { x: i64 }
impl T for P { fn m(self, comptime n: usize) { } }
fn main() {}
=== io | E0016 & has type `BlockingIo`, trait expects `Io`
trait T { fn m(self, io: Io) }
type P { x: i64 }
impl T for P { fn m(self, io: BlockingIo) { } }
fn main() {}
=== io_with_other_bound | E0016 & trait expects `J: Io`
trait T { fn m(self, io: Io) }
type P { x: i64 }
impl T for P { fn m[J: Show](self, io: J) { } }
fn main() {}
=== length | E0016 & `Array[i64, 5]`, trait expects `Array[i64, 4]`
comptime let N: usize = 4
trait T { fn m(self, a: Array[i64, N]) }
type P { x: i64 }
impl T for P { fn m(self, a: Array[i64, 5]) { } }
fn main() {}
=== length_with_parameter | E0016 & `Array[i64, N]`, trait expects `Array[i64, N + 1]`
trait T { fn m[comptime N: usize](self, a: Array[i64, N + 1]) }
type P { x: i64 }
impl T for P { fn m[comptime N: usize](self, a: Array[i64, N]) { } }
fn main() {}
=== length_of_each_use | 4,6,5,2,6
trait Grow { fn more[comptime N: usize](self, xs: Array[i64, N]) -> Array[i64, N + 1] }
type G { by: i64 }
impl Grow for G { fn more[comptime K: usize](self, xs: Array[i64, K]) -> Array[i64, K + 1] { Array.filled(self.by) } }
impl G { fn some(self, comptime n: usize) -> Array[i64, n + 1] { Array.filled(self.by) } }
type R[comptime N: usize] { a: Array[u8, N], b: Array[u8, wide(N, 3)] }
fn wide(a: usize, b: usize) -> usize { a * b }
fn twice(comptime n: usize) -> Array[i64, n * 2] { Array.filled(1) }
fn main() {
    let io = BlockingIo.new()
    let g = G(by: 7)
    let r = R[2](a: Array.filled(0u8), b: Array.filled(0u8))
    io.println(f"{g.more([1i64, 2, 3]).len()},{twice(3).len()},{g.some(4).len()},{r.a.len()},{r.b.len()}")
}
=== length_below_0 | E0029 & must evaluate to a non-negative integer
fn less[comptime N: usize](xs: Array[i64, N]) -> Array[i64, N - 2] { Array.filled(1) }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{less([1i64]).len()}")
}
=== view_that_is_not_stored | 5,1
enum P[T] { A(i64), B }
enum Q[T] { X(P[Slice[T]]), Y }
fn g[T](p: P[Slice[T]]) -> i64 { match p { P.A(n) => n, P.B => 0 } }
fn main() {
    let io = BlockingIo.new()
    let p: P[Slice[u8]] = P.A(5)
    let n = match Q[i64].X(P.A(1)) { Q.X(p) => g(p), Q.Y => 0 }
    io.println(f"{g(p)},{n}")
}
=== same_name_in_another_file | E0016 & has type `Q`, trait expects `shapes.Q`
use shapes
type Q { x: i64 }
impl shapes.T for Q { fn m(self, q: Q) { } }
fn main() {}
--- shapes.pa
pub type Q { x: i64 }
pub trait T { fn m(self, q: Q) }
=== function | E0016 & has type `fn(i64) -> bool`, trait expects `fn(i64) -> i64`
trait T { fn m(self, f: fn(i64) -> i64) }
type P { x: i64 }
impl T for P { fn m(self, f: fn(i64) -> bool) { } }
fn main() {}
=== place | E0024 & cannot return a second-class place
trait T { fn m(inout self) -> i64 }
type P { x: i64 }
impl T for P { fn m(inout self) -> inout i64 { self.x } }
fn main() {}
=== same_in_other_words | 1,2,9
use shapes
use shapes.Unit
comptime let FOUR: usize = 4
trait T {
    type Item
    fn a(self, x: Item, o: Self) -> Option[Self.Item]
    fn b[X: Show + Ord, comptime N: usize](self, x: X, a: Array[X, N], io: Io)
    fn c(self, a: Array[i64, FOUR]) -> ()
    fn d(self, u: shapes.Unit) -> Item
    fn e() -> Self
}
type P[U] { x: U }
impl[U: Clone + Show] T for P[U] {
    type Item = U
    fn a(self, x: U, o: P[U]) -> Option[Item] { Some(o.x.clone()) }
    fn b[Y: Ord + Show, comptime M: usize, I: Io](self, x: Y, a: Array[Y, M], io: I) { io.println(f"{x}") }
    fn c(self, a: Array[i64, 2 + 2]) { assert(a[2] == 7) }
    fn d(self, u: Unit) -> Self.Item { self.x.clone() }
    fn e() -> P[U] { loop { } }
}
fn main() {
    let io = BlockingIo.new()
    let p = P(x: 1)
    io.println(f"{p.a(3, P(x: 1)).unwrap()}")
    p.b(2, [4, 5], io)
    p.c([5, 6, 7, 8])
    io.println(f"{P(x: 9).d(shapes.unit())}")
}
--- shapes.pa
pub type Unit { x: i64 }
pub fn unit() -> Unit { Unit(x: 1) }
"##);
}

/// An associated type may name those in front of it, also if it is found by a name like `X.Item`, but not itself.
#[test]
fn an_associated_type_stands_for_another_type() {
    check_cases(
        r##"=== itself | E0016 & associated type `Item` of `L` stands for itself
trait A { type Item
    fn f(self) -> Item }
type L { a: i64 }
impl A for L { type Item = List[Self.Item]
    fn f(self) -> Item { loop {} } }
fn main() {}
=== two | E0016 & associated type `One` of `L` stands for itself
trait A { type One
    type Two
    fn f(self) -> One }
type L { a: i64 }
impl A for L { type One = Self.Two
    type Two = (i64, One)
    fn f(self) -> One { loop {} } }
fn main() {}
=== earlier | 3,3
trait A { type One
    type Two
    fn f(self) -> Two }
type L { a: i64 }
impl A for L { type One = i64
    type Two = List[One]
    fn f(self) -> Two { List.filled(3, self.a) } }
fn g[T: A](t: T) -> T.Two { t.f() }
impl A for i64 { type One = i64
    type Two = List[One]
    fn f(self) -> Self.Two { List.filled(3, self) } }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{L(a: 1).f().len()}")
    io.println(f"{g(L(a: 1)).len()}")
}
"##,
    );
}

#[test]
fn a_type_fixes_an_associated_type() {
    check_cases(
        r##"=== types | 4
type F[I: Iter, I.Item = i64] { i: Option[I.Item] }
enum E[I: Iter, I.Item = i64] { One(I)
    Two }
type C { n: i64 }
impl Iter for C { type Item = i64
    fn next(inout self) -> Option[i64] { None } }
impl[I: Iter, I.Item = i64] F[I] { fn get(self) -> i64 { self.i.unwrap_or(0) } }
fn main() {
    let io = BlockingIo.new()
    let f: F[C] = F(i: Some(4))
    let _e: E[C] = E.Two
    io.println(f"{f.get()}")
}
=== other | E0015 & `I.Item` is `i64` for `C`, but the bound `I.Item = u8` asks for `u8`
type F[I: Iter, I.Item = u8] { i: I }
type C { n: i64 }
impl Iter for C { type Item = i64
    fn next(inout self) -> Option[i64] { None } }
type G { f: F[C] }
fn main() {}
"##,
    );
}

/// The error of a part is there too if the part is looked at for `Copy` first.
#[test]
fn a_wrong_part_of_a_copy_type() {
    check_cases(
        r##"=== view | E0024 & `Slice[char]` is second-class and cannot be stored in enum `Option` variant `Some`
@derive(Copy)
type A { a: Option[Slice[char]] }
fn main() {}
"##,
    );
}

/// Also in a trait and in a body that nothing uses, where the values of comptime parameters are not known.
#[test]
fn a_type_is_no_comptime_value() {
    check_cases(
        r##"=== trait | E0029 & comptime generic parameter `N` requires a compile-time value, found type `i64`
type S[comptime N: usize] { a: Array[i64, N] }
trait Q { fn q(self) -> S[i64] }
fn main() {}
=== parameter | E0029 & comptime generic parameter `N` requires a compile-time value, found type `T`
type S[comptime N: usize] { a: Array[i64, N] }
fn f[T](a: S[T]) {}
fn main() {}
=== value | 3
type S[comptime N: usize] { a: Array[i64, N] }
trait Q { fn q[comptime M: usize](self, a: S[M]) -> usize }
impl Q for i64 { fn q[comptime M: usize](self, a: S[M]) -> usize { M } }
fn main() {
    let io = BlockingIo.new()
    let i = 1
    io.println(f"{i.q(S(a: [1, 2, 3]))}")
}
"##,
    );
}

/// `&` lends a variable to a function that changes it. A literal keeps its values, so nothing in it has one.
#[test]
fn a_value_of_a_literal_has_no_mark() {
    check_cases(
        r##"=== std_variant | E0009 & unexpected `&` on argument
fn main() {
    var x = 3
    let o = Some(&x)
    let _ = o
}
=== variant | E0009 & unexpected `&` on argument
enum E { A(i64), B }
fn main() {
    var x = 3
    let o = E.A(&x)
    let _ = o
}
"##,
    );
}

/// The name is what is missing, also in front of `new` with one value.
#[test]
fn a_missing_use_is_at_the_name() {
    check_cases(
        r##"=== one | E0020 & "col_start":21,"line_end":1,"col_end":23
fn main() { let _ = Rc.new(1) }
=== two | E0020 & "col_start":21,"line_end":1,"col_end":23
fn main() { let _ = Rc.new(1, 2) }
"##,
    );
}

/// Nothing is asked of a value of a variant, whatever its name is.
#[test]
fn checked_means_nothing_in_a_variant() {
    check_cases(
        r##"=== bare | E0047 & nothing about this value is checked
fn main() { let _: Option[i64] = Some(checked 1) }
=== with_type | E0047 & nothing about this value is checked
fn main() { let _: Option[i64] = Option.Some(checked 1) }
"##,
    );
}

/// No amount fits.
#[test]
fn a_char_cannot_be_shifted() {
    check_cases(
        r##"=== char | E0006 & binary operator `Shl` type mismatch: `char` vs `i64`
fn main() {
    let c = 'a'
    let _ = c << 127
}
"##,
    );
}

/// The branch that is left of an `if` with a known condition is still the whole argument.
#[test]
fn checked_goes_with_a_known_if() {
    check_cases(
        r##"=== both | ok
fn parted(a: i64, by: i64) -> i64 requires by != 0 { a / by }
fn main() {
    let x = 3
    let _ = parted(x, checked if true { x } else { 1 })
    let _ = parted(x, checked if false { 1 } else { x })
    BlockingIo.new().println("ok")
}
"##,
    );
}

/// `move` of a value that is no variable is the value itself, and `checked` still goes with it.
#[test]
fn checked_goes_with_a_moved_value() {
    check_cases(
        r##"=== both | ok
type P { n: i64 }
fn parted(a: i64, by: i64) -> i64 requires by != 0 { a / by }
fn main() {
    let p = P(n: 3)
    let _ = parted(1, checked move 128)
    let _ = parted(1, checked move p.n)
    BlockingIo.new().println("ok")
}
=== nothing_required | E0047 & requires nothing of this argument
fn parted(a: i64, by: i64) -> i64 requires by != 0 { a / by }
fn main() { let _ = parted(checked move 1, 2) }
"##,
    );
}

/// The digits of the smallest `i64` are those of a number that is too large.
#[test]
fn a_range_can_start_at_the_smallest_number() {
    check_cases(
        r##"=== up | ok
fn main() {
    var n = 0
    for i in -9223372036854775808..0 { n += 1
        if i < 0 && n > 2 { break } }
    if n == 3 { BlockingIo.new().println("ok") }
}
=== down | E0051 & this loop never runs: `0..-9223372036854775808` is empty
fn main() { for i in 0..-9223372036854775808 { let _ = i } }
"##,
    );
}

#[test]
fn errors_in_matches_are_right() {
    check_cases(
        r##"=== the_type | E0012 & non-exhaustive `match` on `Option[bool]`: missing `Some(false)`
fn f(x: Option[bool]) -> i64 { match x { None => 1, Some(true) => 2 } }
fn main() { let _ = f(None) }
=== no_such_path | E0006 & pattern `P` does not match scrutinee `P`
type P { a: i64 }
fn main() { match P(a: 1) { gone.Tone.P(a) => assert(a == 1) } }
"##,
    );
}

/// The first arm has an error, and a later one moves a part away: what is wrong there is an error too.
#[test]
fn an_error_in_a_match_hides_none_behind_a_move() {
    let dir = folder("behind_a_move");
    let text = "enum K { A, B(String), C(i64) }\nfn same(move s: String) -> String { s }\nfn f(move k: K) {\n    match k {\n        K.A => { let a: bool = 1 }\n        K.B(s) => match same(move s) { _ => { let b: char = 2 } }\n        K.C(n) => { let c: Str = n }\n    }\n}\nfn main() { f(K.A) }\n";
    std::fs::write(dir.join("t.pa"), text).unwrap();
    let out = pado(&["check", "--error-format=json", "t.pa"], &dir);
    let _ = std::fs::remove_dir_all(&dir);
    let all = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(["`bool`", "`char`", "`Str`"].iter().all(|ty| all.contains(ty)), "{all}");
}

/// `a` may be read in the branch that is left out, also if a `match` before it has an error.
#[test]
fn an_error_in_a_match_keeps_what_was_left_out() {
    let dir = folder("left_out");
    let text = "fn f(move s: List[i64], x: bool, a: i64) {\n    match x {\n        true => {\n            if false { }\n            match s { m => { 2\n                let q = 1 } }\n        }\n        false => { var a = 3 }\n    }\n}\nfn main() { f(List.new(), true, 1) }\n";
    std::fs::write(dir.join("t.pa"), text).unwrap();
    let out = pado(&["check", "--error-format=json", "t.pa"], &dir);
    let _ = std::fs::remove_dir_all(&dir);
    let all = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(all.contains("E0049") && !all.contains("E0052"), "{all}");
}

/// The head is the only error: neither the body nor a call says something about it.
#[test]
fn a_wrong_signature_is_one_error() {
    let dir = folder("one_error");
    let text = "trait T { fn m(self) -> bool }\ntype P { x: i64 }\nimpl T for P { fn m(self) -> i64 { true } }\nfn main() {\n    let b: bool = P(x: 1).m()\n    assert(b)\n}\n";
    std::fs::write(dir.join("t.pa"), text).unwrap();
    let out = pado(&["check", "--error-format=json", "t.pa"], &dir);
    let _ = std::fs::remove_dir_all(&dir);
    let all = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert_eq!(all.matches("\"E00").count(), 1, "{all}");
    assert!(all.contains("trait expects `bool`"), "{all}");
}

/// Both were accepted, and the suffix and the `&` meant nothing.
#[test]
fn suffixes_of_patterns_and_marks_mean_something() {
    check_cases(
        r##"=== pattern_suffix | E0006 & integer pattern `1u8` on a value of type `i64`
fn main() { let x = 1
    match x { 1u8 => {}
        _ => {} } }
=== pattern_suffix_in_option | E0006 & integer pattern `-1i32` on a value of type `i64`
fn main() { let x = Some(1)
    match x { Some(-1i32) => {}
        _ => {} } }
=== pattern_same_suffix | 2
fn main() { let x = 1u8
    let io = BlockingIo.new()
    match x { 1u8 => io.println("2")
        _ => {} } }
=== filled_with_mark | E0009 & unexpected `&`
fn main() { var x = 1
    let xs: Array[i64, 2] = Array.filled(&x)
    let _ = xs }
=== splat_with_mark | E0009 & unexpected `&`
fn main() { var x = 1.0f32
    let xs = Simd[f32, 4].splat(&x)
    let _ = xs }
"##,
    );
}

#[test]
fn a_defer_reads_nothing_by_itself() {
    check_cases(
        r##"=== assigned_in_defer | E0052 & `v` is assigned, but never read
fn main() { var v = 2
    defer { v += 100 } }
=== read_in_defer | 2
fn main() { let io = BlockingIo.new()
    let v = 2
    defer { io.println(f"{v}") } }
"##,
    );
}

/// The copy of a number is the number, so the mark was said to mean nothing.
#[test]
fn a_checked_argument_can_be_a_copy() {
    check_cases(
        r##"=== checked_copy | 1
fn below(i: usize, n: usize) -> usize requires i < n { i }
fn f(x: usize) -> usize { below(checked x.clone(), 2) }
fn main() { let io = BlockingIo.new()
    io.println(f"{f(1)}") }
"##,
    );
}

/// It changed `v` itself, without a word.
#[test]
fn a_copy_that_changes_is_a_new_value() {
    check_cases(
        r##"=== argument | E0006 & expression is not a mutable place
@derive(Copy)
type V { a: i64 }
fn bump(inout v: V) { v.a += 1 }
fn main() { var v = V(a: 1)
    bump(&v.clone()) }
=== field | E0006 & cannot mutate a temporary value; put it in a `var` first
@derive(Copy)
type V { a: i64 }
fn main() { var v = V(a: 1)
    v.clone().a = 2 }
=== returned | E0024 & but this is a new value
@derive(Copy)
type V { a: i64 }
fn f(inout v: V) -> inout V { v.clone() }
fn main() { var v = V(a: 1)
    f(&v).a = 2 }
=== receiver | 2 1
@derive(Copy)
type V { a: i64 }
impl V { fn next(inout self) -> i64 { self.a += 1
    self.a } }
fn main() { let io = BlockingIo.new()
    var v = V(a: 1)
    let next = v.clone().next()
    io.println(f"{next} {v.a}") }
"##,
    );
}

#[test]
fn raw_pointers_exports_and_references_are_checked() {
    check_cases(
        r#"
=== ptr_write_inout | E0009 & unexpected `&` on argument
fn f(p: *i64, inout x: i64) { unsafe { p.write(&x) } }
fn main() {}
=== ptr_offset_inout | E0009 & unexpected `&` on argument
fn f(p: *i64, inout n: i64) { let _ = unsafe { p.offset(&n) } }
fn main() {}
=== value_for_type | E0006 & generic parameter `T` requires a type, found a value
type Own[T] { n: i64 }
fn f(a: Own[4]) {}
fn main() {}
=== value_for_type_of_list | E0006 & generic parameter `T` requires a type, found a value
fn main() { let xs = List[4].new() }
=== print_of_std | E0004 & __io_print
fn main() { __io_print("a") }
=== export_comptime | E0006 & cannot have `inout`, `move`, or `comptime` parameters
@export("made")
fn f(comptime n: i64) -> i64 { n }
fn main() {}
=== export_fn | E0006 & cannot be applied to generic function
@export("made")
fn f(g: fn(i64) -> i64) -> i64 { g(1) }
fn main() {}
=== reference_requires | E0047 & cannot have `requires`
fn plain(n: usize) -> usize { n }
@reference(plain)
fn f(n: usize) -> usize requires n > 0 { n }
fn main() {}
=== reference_comptime | E0006 & cannot be generic
fn plain(comptime n: i64) -> i64 { n }
@reference(plain)
fn f(n: i64) -> i64 { n }
fn main() {}
=== two_references | E0006 & target function `a` not found & target function `b` not found
@reference(a)
fn f(n: i64) -> i64 { n }
@reference(b)
fn g(n: i64) -> i64 { n }
fn main() {}
"#,
    );
}

/// What moves in code that nothing gets to says nothing, a closure given as an argument takes its values
/// there and not earlier, and an error is at the use itself.
#[test]
fn moves_where_they_happen() {
    check_cases(
        r#"
=== after_a_branch_that_returns | 0
fn take(move s: String) {}
fn f(move s: String) { if true { take(move s)
 return }
 take(move s) }
fn main() { let io = BlockingIo.new()
 f("a".to_string())
 io.println("0") }
=== after_a_branch_that_may_return | E0011 & use of moved value `s`
fn so(n: i64) -> bool { n > 0 }
fn take(move s: String) {}
fn f(move s: String, n: i64) { if so(n) { take(move s) }
 take(move s) }
fn main() {}
=== closure_takes_after_a_read | 4
fn run(n: usize, f: fn() -> usize) -> usize { n + f() }
fn main() { let io = BlockingIo.new()
 let s = "ab".to_string()
 let n = run(s.byte_len(), fn[move s]() => s.byte_len())
 io.println(f"{n}") }
=== read_after_a_closure_takes | E0011 & use of moved value `s`
fn run(f: fn() -> usize, n: usize) -> usize { n + f() }
fn main() { let s = "ab".to_string()
 let n = run(fn[move s]() => s.byte_len(), s.byte_len()) }
=== list_of_a_for_in_a_loop | E0011 & use of moved value `xs`: an earlier iteration of the loop moved it
fn so() -> bool { true }
fn take(move x: List[i64]) {}
fn main() { let xs = List[i64].new()
 while so() { for x in xs { take(move xs)
 break } } }
=== text_that_names_a_broken_type | E0006 & expected `i64`, found `Str`
type Row { a: Nope }
fn f() { let x: i64 = "a Row is" }
fn main() {}
=== type_named_like_a_part_of_the_compiler | E0006 & expected `Str`, found `usize`
type Binary { a: Nope }
fn f(n: usize) { let x: Str = n + 3 }
fn main() {}
"#,
    );
}

/// A closure has a copy of the view, and writes what it borrows.
#[test]
fn a_closure_writes_through_a_view() {
    check_cases(
        r#"
=== write_through_a_view | 5
fn once(kh: fn(i64)) { kh(5) }
fn main() { let io = BlockingIo.new()
 var xs = List[i64].filled(1usize, 1)
 let d = xs.as_slice_mut()
 once(fn(x: i64) { d[checked 0] = x })
 io.println(f"{xs[checked 0]}") }
=== view_beside_the_closure | E0041
fn both(kh: fn(i64), xs: SliceMut[i64]) { kh(5) }
fn main() { var xs = List[i64].filled(1usize, 1)
 let d = xs.as_slice_mut()
 both(fn(x: i64) { d[checked 0] = x }, d) }
=== two_closures_with_the_view | E0041
fn both(a: fn(i64), b: fn(i64)) { a(5) }
fn main() { var xs = List[i64].filled(1usize, 1)
 let d = xs.as_slice_mut()
 both(fn(x: i64) { d[checked 0] = x }, fn(x: i64) { d[checked 0] = 1 }) }
"#,
    );
}

/// SPEC §4: a use of a `Copy` value copies it, so a call with a `move` parameter leaves the variable as it is, with `move` or without.
/// What is called may change its parameter: nothing else sees that.
#[test]
fn a_copy_goes_to_a_move_parameter() {
    check_cases(
        r#"
=== values | 8 8 8 1 1 1,6 6 1 1,17 1,true true true true,10 1,8 1 1,10 2,2 2,9 2,10 2,2 2,18 8 3 3,23 23 4,33 6 6,38 7,16 16 1,9 9 1,8,1 1,9 1,true true,17 17 1,8008 1,8 8 1,text text text
use std.sync.channel
use std.thread.thread_spawn

// Too big for registers, and `bump` changes what it was given.
@derive(Copy, Eq, Debug)
type Big { a: Array[i64, 40], n: i64 }

@derive(Copy)
type Pair[T] { x: T, y: T }

type Owner { big: Big, name: String }

fn big(n: i64) -> Big { Big(a: Array.filled(n), n: n) }

@cold
fn bump(move b: Big) -> i64 {
    b.n += 1
    for i in 0..40 { b.a[i] += b.n }
    b.a[0] + b.a[39] + b.n
}

impl Big { fn eat(move self) -> i64 { self.n += 5
    self.a[3] = 0
    self.n } }

fn twice[T: Copy](x: T, f: fn(T) -> i64) -> i64 { f(x) * 1000 + f(x) }
fn again[T: Copy](move x: T) -> (T, T) { let a = x
    (id(move x), id(a)) }
fn id[T](move x: T) -> T { x }
fn both[T: Copy](move x: T) -> Pair[T] { Pair(x: id(move x), y: id(move x)) }
fn param(b: Big) -> i64 { bump(b) + bump(move b) + b.n }

fn main() {
    let io = BlockingIo.new()
    let b = big(1)
    io.println(f"{bump(b)} {bump(move b)} {bump(b)} {b.n} {b.a[0]} {b.a[39]}")
    io.println(f"{b.eat()} {b.eat()} {b.n} {b.a[3]}")
    io.println(f"{param(b)} {b.a[7]}")
    let (p, q) = again(b)
    let r = both(p)
    io.println(f"{p == b} {q == b} {r.x == b} {r.y == b}")
    // In a loop, and one branch only.
    var sum = 0
    for i in 0..3 { sum += if i == 1 { bump(move b) } else { b.n } }
    io.println(f"{sum} {b.n}")
    // A view of it stays right.
    let v = b.a[..]
    let k = bump(move b)
    io.println(f"{k} {v[0]} {v[39]}")
    // A `var` that changes later does not change the copy.
    var w = big(2)
    var list = List[Big].new()
    list.push(w)
    w.n = 9
    list.push(move w)
    w.n = 10
    list.push(w)
    list.push(list[checked 0])
    list.insert(0, w)
    for x in list { io.println(f"{x.n} {x.a[5]}") }
    // Fields, tuples, arrays, enums.
    let o = Owner(big: big(3), name: "o".to_string())
    io.println(f"{bump(o.big)} {o.big.eat()} {o.big.n} {o.big.a[3]}")
    let t = (big(4), 5)
    io.println(f"{bump(t.0)} {bump(t.0)} {t.0.n}")
    let xs = [big(5), big(6)]
    io.println(f"{bump(xs[1])} {xs[1].n} {xs[1].a[0]}")
    let some = Some(big(7))
    io.println(f"{bump(some.unwrap())} {some.unwrap().n}")
    // Closures, a `defer`, threads, a channel, `par for`.
    let f = fn() => bump(b) + bump(b)
    io.println(f"{f()} {f()} {b.n}")
    let g = fn[move b]() => bump(b) + b.n
    io.println(f"{g()} {g()} {b.a[1]}")
    if true {
        defer io.println(f"{b.n} {b.a[0]}")
        io.println(f"{bump(move b)}")
    }
    let h = thread_spawn(fn[move b]() -> i64 { bump(b) + b.n })
    io.println(f"{h.join()} {b.n}")
    let (tx, rx) = channel[Big](4)
    let _ = tx.send(b)
    let _ = tx.send(move b)
    io.println(f"{rx.recv().unwrap() == b} {rx.recv().unwrap() == b}")
    var out: Array[i64, 64] = Array.filled(0)
    par for i in 0..64 { out[i] = bump(b) + bump(move b) + b.n }
    io.println(f"{out[0]} {out[63]} {b.n}")
    let mut_twice = twice(b, bump)
    io.println(f"{mut_twice} {b.a[0]}")
    match b { x => { io.println(f"{bump(x)} {bump(move x)} {x.n}") } }
    let s = "text"
    io.println(f"{id(s)} {id(move s)} {s}")
}
=== with_inout | 
@derive(Copy)
type Big { a: Array[i64, 40], n: i64 }
impl Big {
    fn add(inout self, move o: Big) { for i in 0..40 { self.a[i] = 7
        self.a[39 - i] = 7 }
        self.n = 0
        for i in 0..40 { self.n += o.a[i] } }
    fn look(inout self, o: Big) { self.n = 0
        self.n = o.n }
}
type W { b: Big, k: i64 }
impl W { fn eat(inout self, move o: Big) { self.b.n = 100
    for i in 0..40 { self.b.a[i] = 9 }
    self.k = o.n + o.a[3] } }
fn two(inout a: Big, move b: Big, move c: Big) -> i64 { a.n = 50
    b.n += 1
    c.n += 2
    a.n + b.n + c.n }
fn main() {
    var p = Big(a: Array.filled(1), n: 1)
    p.add(p)
    assert(p.n == 40 && p.a[0] == 7)
    p.add(move p)
    assert(p.n == 280)
    var w = W(b: Big(a: Array.filled(2), n: 3), k: 0)
    w.eat(w.b)
    assert(w.k == 5 && w.b.n == 100)
    p.n = 1
    assert(two(&p, p, move p) == 55)
    assert(p.n == 50)
}
=== generics | 60606 60606 60606 606 60606 60606,121212 121212 121212 1212 121212 121212
trait Bump { fn bump(move self, by: i64) -> i64 }
@derive(Copy, Eq)
type Big { a: Array[i64, 40], n: i64 }
@derive(Copy, Eq)
type Small { n: i64 }
impl Bump for Big { fn bump(move self, by: i64) -> i64 { self.n += by
    for i in 0..40 { self.a[i] += self.n }
    self.a[0] + self.a[39] } }
impl Bump for Small { fn bump(move self, by: i64) -> i64 { self.n += by
    self.n } }
fn free[T: Bump + Copy](move x: T) -> i64 { x.bump(1) }
fn moves[T: Bump + Copy](move x: T) -> i64 { free(move x) * 10000 + free(move x) * 100 + x.bump(1) }
fn plain[T: Bump + Copy](x: T) -> i64 { free(x) * 10000 + x.bump(1) * 100 + free(x) }
fn loops[T: Bump + Copy](move x: T) -> i64 { var s = 0
    for _ in 0..3 { s = s * 100 + free(move x) }
    s }
fn views[T: Bump + Copy](move x: Array[T, 2]) -> i64 { let v = x[..]
    let y = keep(move x)
    free(v[0]) * 100 + free(y[1]) }
fn keep[T](move x: T) -> T { x }
type Holder[T] { of: T }
impl[T: Bump + Copy] Holder[T] { fn go(self) -> i64 { let t = self.of
    free(t) * 10000 + free(move t) * 100 + free(self.of) } }
fn main() {
    let io = BlockingIo.new()
    let b = Big(a: Array.filled(1), n: 1)
    let s = Small(n: 11)
    io.println(f"{moves(b)} {plain(b)} {loops(b)} {views([b, b])} {Holder(of: b).go()} {moves(b)}")
    io.println(f"{moves(s)} {plain(s)} {loops(s)} {views([s, s])} {Holder(of: s).go()} {moves(s)}")
}
=== par_one | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 var xs = [1, 2, 3, 4]
 let p = P(x: 1, y: 2)
 par for i in 0..4 { xs[i] = take(p) }
 assert(xs[3] == 2 && p.x == 1) }
=== par_slice | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 var xs = [1, 2, 3, 4]
 let p = P(x: 1, y: 2)
 par for i in 0..4 { xs[i] = take(move p) }
 assert(xs[3] == 2 && p.x == 1) }
=== par_elements | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 var xs = [1, 2, 3, 4]
 let ps = [P(x: 1, y: 2), P(x: 5, y: 2), P(x: 1, y: 2), P(x: 7, y: 2)]
 par for (i, p) in ps[..] { xs[i] = take(p) + take(move p) }
 assert(xs[3] == 16) }
=== inout_capture | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 var p = P(x: 1, y: 2)
 var n = 0
 let f = fn[&p, &n]() { p.x += take(p)
 n += take(move p) }
 f()
 f()
 assert(p.x == 7 && n == 12) }
=== comptime | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
comptime let K: i64 = known()
fn known() -> i64 { let p = P(x: 1, y: 2)
 take(p) + take(move p) + p.x }
fn main() {
 assert(K == 5) }
=== errdefer | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn e(p: P) -> Result[i64, i64] { errdefer assert(p.x == 1)
 let _ = take(move p)
 Err(p.y) }
fn main() {
 assert(e(P(x: 1, y: 2)).is_err()) }
=== view_of_copy | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 let p = [1, 2]
 let v = p[..]
 let q = any(move p)
 assert(v[0] + q[0] == 2) }
=== while | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 let p = P(x: 1, y: 2)
 var s = 0
 while s < 10 { s += take(move p)
 if s == 4 { continue }
 if s > 7 { break } }
 assert(s == 8 && p.x == 1) }
=== match_opt | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 let o = Some(P(x: 1, y: 2))
 match o { Some(p) => { assert(take(p) + take(move p) == 4) }, None => {} }
 match any(o) { Some(p) => assert(take(p) == 2), None => {} }
 assert(o.is_some()) }
=== return | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn r(p: P) -> P { if p.x == 1 { return move p }
 p }
fn main() {
 let p = P(x: 1, y: 2)
 assert(r(p) == r(move p) && p.y == 2) }
=== move_self_std | 
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 let o = Some(4)
 assert(o.unwrap() + o.unwrap_or(1) == 8)
 let r: Result[i64, i64] = Ok(1)
 assert(r.is_ok() && r.unwrap() + r.unwrap() == 2) }
"#,
    );
}

/// Nothing changed for what is not `Copy`, or what only one may have.
#[test]
fn other_values_still_move() {
    check_cases(
        r#"
=== needs_move | E0009 & parameter is `move`; call site must mark moved variable with `move`
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 let n = M(n: 1)
 let _ = any(n) }
=== moved | E0011 & use of moved value
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 let n = M(n: 1)
 let _ = any(move n)
 let _ = n.n }
=== owner | E0009 & parameter is `move`; call site must mark moved variable with `move`
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 let n = N(s: "a".to_string())
 let _ = eatn(n) }
=== no_bound | E0009 & parameter is `move`; call site must mark moved variable with `move`
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn g[T](move x: T) -> T { any(x) }
fn main() {
 let _ = g(1) }
=== no_bound_moved | E0011 & use of moved value
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn g[T](move x: T) -> T { let _ = any(move x)
 any(move x) }
fn main() {
 let _ = g(1) }
=== option | E0011 & use of moved value
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 let n = Some("a".to_string())
 let _ = any(move n)
 let _ = any(move n) }
=== exclusive_moved | E0011 & use of moved value
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn w(move s: SliceMut[i64]) { s[checked 0] = 1 }
fn g(inout xs: List[i64]) { let s = xs.as_slice_mut()
 w(move s)
 w(move s) }
fn main() {
  }
=== exclusive | E0009 & parameter is `move`; call site must mark moved variable with `move`
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn w(move s: SliceMut[i64]) { s[checked 0] = 1 }
fn g(inout xs: List[i64]) { let s = xs.as_slice_mut()
 w(s) }
fn main() {
  }
=== both | E0011 & use of moved value
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 let p = P(x: 1, y: 2)
 let n = List[i64].new()
 let _ = any(p)
 let _ = any(move n)
 let _ = any(p)
 let _ = any(move n) }
=== view | E0041 & was moved: it borrows from `n`
@derive(Copy, Eq)
type P { x: i64, y: i64 }
type N { s: String }
type M { n: i64 }
fn take(move p: P) -> i64 { p.x += 1
 p.x }
fn any[T](move x: T) -> T { x }
fn eatn(move n: N) -> usize { n.s.byte_len() }
fn main() {
 let n = List[i64].new()
 let v = n[..]
 let _ = any(move n)
 assert(v.is_empty()) }
"#,
    );
}

/// These had no place.
#[test]
fn errors_in_code_for_lanes_and_at_comptime_have_a_place() {
    check_cases(
        r#"
=== loop_in_a_vector_for | E0036 & "line_start":2
fn f(inout xs: List[f32]) { vector for i in 0..8 {
 loop { break }
 xs[checked i] = 1.0 } }
fn main() {}
=== defer_in_a_vector_for | E0036 & "line_start":2
fn f(inout xs: List[f32]) { vector for i in 0..8 {
 defer { let a = 1 }
 xs[checked i] = 1.0 } }
fn main() {}
=== defer_at_comptime | E0029 & "line_start":2
fn f() -> i64 {
 defer { let a = 1 }
 4 }
comptime let A: i64 = f()
fn main() {}
"#,
    );
}
