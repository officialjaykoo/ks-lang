//! Comptime tables, inferred method type arguments, moves out of tuples, `Option.take`, `Deque`.

use std::process::Command;

/// Runs `pado <args> t.pa` in a new folder; gives its success, its output and the LLVM IR if asked for.
fn pado(tag: &str, args: &[&str], src: &str) -> (bool, String, String) {
    let dir = std::env::temp_dir().join(format!("pado_usability_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pado"));
    cmd.current_dir(&dir).args(args).args(["--error-format=json", "t.pa"]);
    let out = cmd.output().expect("run pado");
    let ir = std::fs::read_to_string(dir.join("t.ll")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text.replace("\r\n", "\n"), ir)
}

fn prints(tag: &str, src: &str, expected: &str) {
    let (ok, text, _) = pado(tag, &["run"], src);
    assert!(ok, "{tag}: {text}");
    assert_eq!(text.trim(), expected.trim(), "{tag}");
}

fn rejects(tag: &str, src: &str, code: &str, message: &str) {
    let (ok, text, _) = pado(tag, &["check"], src);
    assert!(!ok && text.contains(code) && text.contains(message), "{tag}: {text}");
}

/// The name that the code of the exported function `name` has: the compiler in Pado gives it an alias.
fn inner_name<'a>(ir: &'a str, name: &'a str) -> &'a str {
    let line = ir.lines().find_map(|l| l.strip_prefix(&format!("@{name} = alias ptr, ptr @")));
    line.unwrap_or(name)
}

#[test]
fn a_comptime_array_is_a_table_in_read_only_memory() {
    prints("tables", r##"fn table() -> Array[u32, 256] {
    var t: Array[u32, 256] = Array.filled(0u32)
    for i in 0usize..256usize {
        var c = i.try_to_u32().unwrap()
        for _ in 0..8 { c = if (c & 1u32) != 0u32 { 0xEDB88320u32 ^ (c >> 1u32) } else { c >> 1u32 } }
        t[i] = c
    }
    t
}
comptime let CRC: Array[u32, 256] = table()
comptime let NAMES = ["zero", "one", "two"]
type R { b: bool, w: f64, name: Str, v: u16 }
comptime let BIG = [R(b: true, w: 1.5, name: "p", v: 1u16), R(b: false, w: 2.5, name: "q", v: 2u16), R(b: true, w: 3.5, name: "r", v: 3u16), R(b: true, w: 4.5, name: "s", v: 3u16)]
comptime let GRID = [[1, 2, 3], [4, 5, 6], [7, 8, 9]]
comptime let SQ = [0, 1, 4, 9]
comptime let LEN: usize = 2usize
comptime let T = [7u8, 8u8]
comptime let PAIRS = [(1, 2u8), (3, 4u8)]
fn get(i: usize) -> u32 requires i < 256 { CRC[i] }
fn crc(s: Str) -> u32 {
    var c = 0xFFFFFFFFu32
    for b in s.as_bytes() { c = CRC[checked ((c ^ b.to_u32()) & 0xFFu32).to_usize()] ^ (c >> 8u32) }
    c ^ 0xFFFFFFFFu32
}
fn main() {
    let io = BlockingIo.new()
    let k = io.args().len()
    let f = fn(i: usize) => NAMES[checked i].byte_len()
    let row = GRID[checked k]
    io.println(f"{f(k + 1usize)} {row[k]} {GRID[k][2usize]} {BIG[k].w} {BIG[k + 1usize].name} {SQ[3usize]} {SQ[LEN]} {T[checked k]} {NAMES[k].byte_len()}".to_string().as_str())
    io.println(f"{get(k)} {crc(\"123456789\"):x} {NAMES[k]} {PAIRS[k].0}".to_string().as_str())
}
"##, r##"3 5 6 2.5 r 9 4 8 3
1996959894 cbf43926 one 3"##);
    let src = "comptime let SQ: Array[i64, 6] = [0, 1, 4, 9, 16, 25]\n@export(\"at\")\npub fn at(i: usize) -> i64 { SQ[checked i] }\nfn main() { }\n";
    let (ok, text, ir) = pado("ir", &["build", "--emit-llvm", "-o", "t.exe"], src);
    assert!(ok, "{text}");
    let body = ir.split(&format!("@{}(", inner_name(&ir, "at"))).nth(1).and_then(|b| b.split("\n}").next()).unwrap_or_default();
    assert!(body.contains("getelementptr") && !body.contains("store"), "{ir}");
    // Of variants without fields too, alone and in a tuple.
    let src = "@derive(Copy, Eq)\nenum Kind { A, B, C }\nfn kinds() -> Array[Kind, 40] {\n    var t: Array[Kind, 40] = Array.filled(Kind.A)\n    t[2] = Kind.B\n    t[5] = Kind.B\n    t\n}\ncomptime let KINDS: Array[Kind, 40] = kinds()\n\
        comptime let NUMBERED = [(7, Kind.C), (8, Kind.A), (9, Kind.B)]\n\
        @export(\"at\")\npub fn at(i: usize) -> bool { KINDS[checked i] == Kind.B }\n\
        fn main() {\n    let k = BlockingIo.new().args().len()\n    assert(at(k + 1) && !at(k) && at(k + 4))\n    \
        let (n, kind) = NUMBERED[checked k]\n    assert(n == 8 && kind == Kind.A)\n}\n";
    let (ok, text, ir) = pado("enum_ir", &["build", "--emit-llvm", "-o", "t.exe"], src);
    assert!(ok, "{text}");
    let body = ir.split(&format!("@{}(", inner_name(&ir, "at"))).nth(1).and_then(|b| b.split("\n}").next()).unwrap_or_default();
    assert!(body.contains("icmp") && !body.contains("store") && !body.contains("alloca"), "{ir}");
    let (ok, text, _) = pado("enum_run", &["run"], src);
    assert!(ok, "{text}");
    rejects("oob", r##"comptime let SQ = [0, 1]
fn main() { let x = SQ[2usize] }
"##, "E00", "out of");
}

#[test]
fn type_arguments_of_methods_are_inferred() {
    prints("methods", r##"type Pair[A] { a: A, n: i64 }
trait Pick {
    fn pick[T: Copy](self, x: T, y: T) -> T
}
impl[A] Pair[A] {
    fn second[T](self, move x: T) -> T { x }
    fn both[T: Copy, U: Copy](self, x: T, y: U) -> (T, U) { (x, y) }
    fn make[T: Copy](move a: A, x: T) -> (Pair[A], T) { (Pair(a: a, n: 1), x) }
}
impl[A] Pick for Pair[A] {
    fn pick[T: Copy](self, x: T, y: T) -> T { if self.n > 0 { x } else { y } }
}
fn main() {
    let io = BlockingIo.new()
    let p = Pair(a: 1.5, n: 2)
    let r = p.second(7)
    io.println(f"{r}".to_string().as_str())
    let r = p.second("hi".to_string())
    io.println(f"{r}".to_string().as_str())
    let (a, b) = p.both(3, true)
    let r = a
    io.println(f"{r}".to_string().as_str())
    let r = b
    io.println(f"{r}".to_string().as_str())
    let r = p.pick(4, 5)
    io.println(f"{r}".to_string().as_str())
    let r = p.second[i64](9)
    io.println(f"{r}".to_string().as_str())
    let (q, z) = Pair.make(2, 'c')
    let r = q.a
    io.println(f"{r}".to_string().as_str())
    let r = z
    io.println(f"{r}".to_string().as_str())
}
"##, r##"7
hi
3
true
4
9
2
c"##);
    prints("callable_function", r##"fn ap[T: Clone, R](x: T, f: fn(T) -> R) -> R { f(x) }
fn main() {
    let io = BlockingIo.new()
    let r = ap(3, fn(v) => v + 1)
    io.println(f"{r}".to_string().as_str())
    let r = ap(3, fn(v: i64) => v > 1)
    io.println(f"{r}".to_string().as_str())
}
"##, r##"4
true"##);
    prints("callable_method", r##"type W { n: i64 }
impl W {
    fn ap[R](self, f: fn(i64) -> R) -> R { f(self.n) }
    fn ap2[T: Clone, R](self, x: T, f: fn(T) -> R) -> R { f(x) }
}
fn main() {
    let io = BlockingIo.new()
    let w = W(n: 4)
    let r = w.ap(fn(v) => v + 1)
    io.println(f"{r}".to_string().as_str())
    let r = w.ap2(2.5, fn(v) => v * 2.0)
    io.println(f"{r}".to_string().as_str())
    let r = w.ap2(2.5, fn(v: f64) => 7)
    io.println(f"{r}".to_string().as_str())
    let r = w.ap2[i64, bool](2, fn(v) => v > 1)
    io.println(f"{r}".to_string().as_str())
}
"##, r##"5
5
7
true"##);
    rejects("unknown", r##"type W { n: i64 }
impl W { fn mk[T](self) -> List[T] { List.new() } }
fn main() { let w = W(n: 4)
  let a: List[i64] = w.mk()
  let b = w.mk() }
"##, "E0014", "cannot infer type parameter `T` for `mk`");
}

#[test]
fn a_field_moves_out_of_a_tuple() {
    prints("tuple", r##"extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
type D { name: String }
impl Drop for D { fn drop(inout self) { show(f"drop {self.name}\n".to_string().as_str()) } }
fn d(s: Str) -> D { D(name: s.to_string()) }
fn eat(move x: D) { show(f"eat {x.name}\n".to_string().as_str()) }
type H { p: (D, (D, i64)), z: D }
fn cond(b: bool) {
    let t = (d("c0"), d("c1"))
    if b { eat(move t.0) } else { eat(move t.0) }
}
fn main() {
    let t = (d("a"), d("b"), 3)
    eat(move t.0)
    let io = BlockingIo.new()
    io.println(f"{t.2} {t.1.name}".to_string().as_str())
    let h = H(p: (d("h0"), (d("h1"), 7)), z: d("hz"))
    let k = h.p.1.0
    io.println("--")
    var v = (d("v0"), d("v1"))
    eat(move v.0)
    v.0 = d("v2")
    let w = v
    cond(true)
    io.println(w.0.name.as_str())
}
"##, r##"eat a
drop a
3 b
--
eat v0
drop v0
eat c0
drop c0
drop c1
v2
drop v2
drop v1
drop h1
drop h0
drop hz
drop b"##);
    rejects("whole", r##"fn main() { let t = ("a".to_string(), "b".to_string())
 let a = t.0
 let c = t }
"##, "E0011", "use of partially moved value `t` (field `t.0` was moved)");
    rejects("field", r##"fn main() { let t = ("a".to_string(), "b".to_string())
 let a = t.0
 let c = t.0.byte_len() }
"##, "E0011", "use of moved field `t.0`");
    rejects("in_loop", r##"fn main() { let t = ("a".to_string(), 1)
 for i in 0..2 { let a = t.0 } }
"##, "E0011", "inside a loop");
}

#[test]
fn deque_and_option_take() {
    prints("deque", r##"use std.collections.Deque
extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
type D { n: i64 }
impl Drop for D { fn drop(inout self) { show(f"drop {self.n}\n".to_string().as_str()) } }
type Node { next: Option[Box[i64]], tag: Option[String] }
fn main() {
    let io = BlockingIo.new()
    var q: Deque[i64] = Deque.new()
    for i in 0..5 { q.push_back(i) }
    for i in 0..3 { let _x = q.pop_front() }
    for i in 10..14 { q.push_back(i)
      q.push_front(-i) }
    var s = 0
    for x in q.iter() { s = s * 3 + x }
    assert(q.len() >= 3)
    io.println(f"{s} {q.len()} {q[0]} {q.front().unwrap()} {q.back().unwrap()} {q.get(99).is_none()}".to_string().as_str())
    q.value_mut(2) = 77
    let c = q.clone()
    io.println(f"{c[checked 2]} {c.capacity()} {q.capacity()}".to_string().as_str())
    var ds: Deque[D] = Deque.with_capacity(2)
    ds.push_back(D(n: 1))
    ds.push_front(D(n: 2))
    ds.push_front(D(n: 3))
    ds.value_mut(1).n = 22
    let p = ds.pop_back()
    io.println(f"{ds.value(checked 0).n} {ds.len()}".to_string().as_str())
    var n = Node(next: Some(Box.new(5)), tag: Some("x".to_string()))
    let b = n.next.take()
    let old = n.tag.replace("y".to_string())
    io.println(f"{n.next.is_none()} {b.unwrap().value()} {old.unwrap()} {n.tag.unwrap()}".to_string().as_str())
    var par_total: Deque[String] = Deque.new()
    par_total.push_back("a".to_string())
    io.println(f"{q} {q:?}".to_string().as_str())
    io.println(par_total[0].as_str())
}
"##, r##"-364487 10 -13 -13 13 true
77 10 16
3 2
true 5 x y
[-13, -12, 77, -10, 3, 4, 10, 11, 12, 13] [-13, -12, 77, -10, 3, 4, 10, 11, 12, 13]
a
drop 1
drop 3
drop 22"##);
    rejects("iter_push", r##"use std.collections.Deque
fn main() { var q: Deque[i64] = Deque.new()
  q.push_back(1)
  for x in q.iter() { q.push_back(x) } }
"##, "E0041", "but `q` changed");
}

#[test]
fn a_line_that_ends_in_an_operator_goes_on() {
    prints("operator", r##"fn main() {
    let a = 1 +
        2 *
        3
    let b = a > 1 &&
        a < 9
    BlockingIo.new().println(f"{a} {b}".to_string().as_str())
}
"##, r##"7 true"##);
    rejects("leading", r##"fn main() { let a = 1
 + 2 }
"##, "E0002", "end the line before it with the operator");
}

/// Printing an f-string gives the same text as printing `f"...".to_string()`, and allocates nothing.
#[test]
fn printing_an_f_string_allocates_nothing() {
    prints("print", r##"@derive(Show)
type P { x: i64 }
type Log { n: i64 }
fn say[I: Io](io: I, n: i64) { io.println(f"gen {n}") }
fn main() {
    let io = BlockingIo.new()
    let s = "héy".to_string()
    let t = (1, 'c', "q\"")
    io.println(f"{s} {s:?} {s:>6}|{s:*^7}|{\"ab\":<4}|{\"a\nb\":?}|{\"a\nb\":>8?}")
    io.print(f"")
    io.println(f"{-5} {255u8:x} {255:X} {5:08b} {-1i32:x} {3.14159:.2} {2.5} {1.5f32:>8.1}|{'x'} {'\n':?} {true:>6} {340282366920938463463374607431768211455u128:b}")
    io.println(f"{t} {t:?} {(7,)}")
    io.print(f"a{1}")
    io.println(f"")
    BlockingIo.new().println(f"tmp {s.byte_len()}")
    say(io, 9)
}
"##, r##"héy "héy"    héy|**héy**|ab  |"a\nb"|  "a\nb"
-5 ff FF 00000101 ffffffff 3.14 2.5      1.5|x '\n'   true 11111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111
(1, c, q") (1, 'c', "q\"") (7,)
a1
tmp 4
gen 9
"##);
    let src = r##"fn show[I: Io](io: I, s: String) {
    io.println(f"{s} {s:?} {s:>9} {1} {-2.5} {3.14159:.2} {255:x} {'c':?} {(1, true)}")
    io.print(f"{s:*<3000}")
    io.println(f"")
    io.println(f"{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}")
    io.eprintln(f"to stderr {s}")
}
fn main() {
    let io = BlockingIo.new()
    let s = "x".to_string()
    let long = "abcdefghij".to_string()
    let before = alloc_count()
    show(io, s)
    show(io, long)
    let after = alloc_count()
    io.println(f"{after - before}")
}
"##;
    let (ok, text, _) = pado("print_allocs", &["run", "--count-allocs"], src);
    assert!(ok, "{text}");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.iter().filter(|l| **l == "0").count(), 1, "{text}");
    assert!(lines.contains(&format!("abcdefghij{}", "*".repeat(2990)).as_str()), "{text}");
    assert!(lines.contains(&"abcdefghij".repeat(20).as_str()), "{text}");
    assert!(lines.contains(&"to stderr x"), "{text}");
    rejects("print_struct", "@derive(Show)\ntype P { x: i64 }\nfn main() { BlockingIo.new().println(f\"{P(x: 1)}\") }\n", "E0027", "cannot be printed without allocating its text");
    rejects("bare", "fn main() { let s = f\"a\" }\n", "E0027", "cannot be used directly as a value");
}

#[test]
fn a_plain_string_with_a_placeholder_is_an_error() {
    let program = |line: &str| {
        format!(
            "comptime let LIMIT: i64 = 7\nfn twice(x: i64) -> i64 {{ x * 2 }}\nfn main() {{\n    let io = BlockingIo.new()\n    \
             var s = String.new()\n    s.push_str(\"s\")\n    let x = 5\n    let _ = x\n    {line}\n}}\n"
        )
    };
    for (i, line) in [
        r#"io.println("{x}")"#,
        r#"io.print("a {x:>3}")"#,
        r#"io.eprintln("{twice(x + 1)}")"#,
        r#"io.eprint("{LIMIT}")"#,
        r#"io.println("{nope} {s.byte_len()}")"#,
        r#"io.println("{\"a\": {x}}")"#,
        r#"s.write_format("{x}")"#,
    ]
    .iter()
    .enumerate()
    {
        rejects(&format!("placeholder_{i}"), &program(line), "E0057", "stands in a plain string");
    }
    // Text with braces that is not one.
    let text = r#"{\"a\": 1} {} {3} { x } {x: 1} a { color: red } a{color:red} {nope} {nope.x} {twice} {{x}} ${ {"#;
    let printed = text.replace("\\\"", "\"");
    prints("placeholder_text", &program(&format!("io.println(\"{text}\")\n    io.println(f\"{{{{x}}}} {{x}}\")")), &format!("{printed}\n{{x}} 5\n"));
}

#[test]
fn pado_fix_makes_a_plain_string_an_f_string() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pado_usability_fix_placeholder");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.pa");
    let src = "fn main() {\n    let x = 5\n    BlockingIo.new().println(\"{x} set {1, 2} {nope} {x:>3}\")\n}\n";
    std::fs::write(&file, src).unwrap();
    let run = |cmd: &str| std::process::Command::new(env!("CARGO_BIN_EXE_pado")).arg(cmd).arg(&file).output().unwrap();
    assert!(run("fix").status.success());
    let fixed = std::fs::read_to_string(&file).unwrap();
    assert!(fixed.contains(r#"println(f"{x} set {{1, 2}} {{nope}} {x:>3}")"#), "{fixed}");
    assert_eq!(String::from_utf8_lossy(&run("run").stdout).trim_end(), "5 set {1, 2} {nope}   5");
}

#[test]
fn text_of_the_wrong_type_has_a_hint_and_a_fix() {
    let src = |body: &str| format!("type P {{ name: String }}\nfn f(s: Str) -> usize {{ s.byte_len() }}\n{body}\nfn main() {{}}\n");
    for (i, (body, hint)) in [
        ("fn a(t: String) -> usize { f(t) }", ".as_str()"),
        ("fn a(t: String) -> bool { t == \"x\" }", ".as_str()"),
        ("fn a(t: String) -> bool { \"x\" == t }", ".as_str()"),
        ("fn a(p: P) -> Str { p.name }", ".as_str()"),
        ("fn a(p: P) -> Str { return p.name }", ".as_str()"),
        ("fn a() -> String { \"x\" }", ".to_string()"),
        ("fn a(t: Str) { let s: String = t }", ".to_string()"),
    ]
    .iter()
    .enumerate()
    {
        rejects(&format!("text_{i}"), &src(body), "E0006", &format!("add `{hint}`"));
    }
}

#[test]
fn a_view_to_write_to_has_to_be_a_var() {
    rejects("view_sort", "fn f(v: SliceMut[i64]) { v.sort() }\nfn main() {}\n", "E0008", "after `var w = v`");
    rejects("list_push", "fn f(v: List[i64]) { v.push(1) }\nfn main() {}\n", "E0008", "a parameter has to be `inout`");
    prints(
        "view_var",
        "fn f(v: SliceMut[i64]) {\n    var w = v\n    w.sort()\n}\nfn main() {\n    var xs = List[i64].filled(3, 5)\n    xs[checked 2] = 1\n    f(xs.as_slice_mut())\n    BlockingIo.new().println(f\"{xs}\".to_string().as_str())\n}\n",
        "[1, 5, 5]",
    );
}

#[test]
fn a_reserved_word_is_no_name() {
    rejects("yield", "fn main() { let yield = 3 }\n", "E0002", "`yield` is a reserved word");
    rejects("task_group", "fn f(task_group: i64) {}\nfn main() {}\n", "E0002", "`task_group` is a reserved word");
}

#[test]
fn slices_compare_and_copy() {
    prints(
        "slices",
        r##"fn over(v: SliceMut[u8], xs: Slice[u8]) {
    assert(v.len() == xs.len())
    v.copy_from_slice(xs)
}
fn main() {
    let io = BlockingIo.new()
    let a = "ab".as_bytes()
    let abc = "abc".as_bytes()
    io.println(f"{a == abc[..2]} {a == abc} {a != abc} {a < abc} {abc < a} {abc[1..] > a} {a <= a}")
    var xs = List[u8].filled(4, 0u8)
    over(xs.as_slice_mut()[1..3], a)
    io.println(f"{xs}".to_string().as_str())
}
"##,
        "true false true true false true true\n[0, 97, 98, 0]",
    );
    rejects("slices_len", "fn f(v: SliceMut[u8], xs: Slice[u8]) { v.copy_from_slice(xs) }\nfn main() {}\n", "E0046", "cannot prove");
    rejects("slices_mut", "fn f(a: SliceMut[u8], b: SliceMut[u8]) -> bool { a == b }\nfn main() {}\n", "E0", "is not implemented for `SliceMut[u8]`");
}

#[test]
fn count_ones_is_one_instruction() {
    let src = "fn main() {\n    let io = BlockingIo.new()\n    for x in [0u64, 7u64, 1u64 << 63u64, 0xffffffffffffffffu64][..] { io.println(f\"{x.count_ones()}\") }\n    let n = io.read_all_bytes().unwrap().len().to_u64()\n    io.println(f\"{n.count_ones()}\")\n}\n";
    prints("ones", src, "0\n3\n1\n64\n0");
    let (ok, text, ir) = pado("ones_ir", &["build", "--emit-llvm"], src);
    assert!(ok && ir.contains("@llvm.ctpop.i64"), "{text}");
}
