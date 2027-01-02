//! What users read: errors, `pado fix`, `pado test`, and why a program stops.

use std::process::Command;

use super::{build_and_stop, check_cases, errors_of};

/// Messages show types as they are written, and point at the code of the user.
#[test]
fn messages_show_types_as_written() {
    check_cases(
        r##"
=== shown_option | E0006 & found `Option[let String]` & copy it
fn main() {
    let l = List[String].new()
    let x: i64 = l.get(0usize)
}
=== shown_nested | E0006 & found `Map[String, List[Option[i64]]]`
fn main() { let x: i64 = Map[String, List[Option[i64]]].new() }
=== shown_guard | E0024 & a guard borrows its lock & `RwLockReadGuard[i64]`
use std.sync.RwLockReadGuard
type H { g: RwLockReadGuard[i64] }
fn main() {}
=== shown_soa | E0037 & `@soa` `List[P]` & ps[i].field & "file":"t.pa"
@soa
type P { x: i64, y: i64 }
fn main() {
    let ps = List[P].new()
    let p = ps.index(0usize)
}
=== receiver_of_a_cast_first | E0003 & a0
fn main() { let x = a0.to_i64(1) }
=== argument_of_a_cast | E0006 & `.to_i64()` takes no arguments
fn main() { let x = 5.to_i64(1) }
=== soa_in_place | 3
@soa
type P { x: i64, y: i64 }
fn main() {
    let io = BlockingIo.new()
    var ps = List[P].new()
    ps.push(P(x: 3, y: 4))
    io.println(f"{ps[0usize].x}")
}
"##,
    );
}

/// `pado test` names the test that failed and the line, also for a failure in another function.
#[test]
fn pado_test_shows_the_failing_line() {
    let dir = std::env::temp_dir().join(format!("pado_test_line_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let run = |src: &str| {
        std::fs::write(dir.join("t.pa"), src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["test", "t.pa"]).output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let good = "@test\nfn good() { assert(true) }\n";
    let (ok, out) = run(good);
    assert!(ok && out.contains("test good ... ok") && !out.contains("FAILED"), "{out}");

    let cases = [
        ("@test\nfn bad() {\n    let x = 1\n    assert(x == 2)\n}\n", "test bad ... FAILED at t.pa:6:5"),
        (
            "fn get(xs: List[i64], i: usize) -> i64 {\n    xs[checked i]\n}\n@test\nfn bad() { let n = get(List[i64].new(), 3usize) }\n",
            "test bad ... FAILED at t.pa:4:5",
        ),
        (
            "@test\nfn bad() {\n    let t = thread_spawn(fn() {\n        assert(false)\n    })\n    t.join()\n}\nuse std.thread.thread_spawn\n",
            "test bad ... FAILED at t.pa:6:9",
        ),
        (
            "@test\nfn bad() {\n    let o: Option[i64] = None\n    let n = o.unwrap()\n}\n",
            "test bad ... FAILED at t.pa:6:13: `unwrap` of a `None`",
        ),
    ];
    for (src, want) in cases {
        let (ok, out) = run(&format!("{good}{src}"));
        assert!(!ok && out.contains("test good ... ok") && out.contains(want), "wants {want}:\n{out}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program that stops says why and where, on one line. For std, that is where the program calls it.
#[test]
fn a_stop_says_why_and_where() {
    let src = r##"fn need(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let io = BlockingIo.new()
    let k = io.args()[checked 1usize].try_parse_i64().unwrap()
    let n = k.wrapping_to_usize()
    var xs = List[i64].filled(3, 1)
    io.println("before")
    if k == 1 { assert(k > 5 && n % 2usize == 0usize) }
    if k == 2 { io.println(f"{xs[checked n + 7usize]}") }
    if k == 3 { io.println(f"{xs[checked n..2usize].len()}") }
    if k == 4 { io.println(f"{10 / checked (k - 4)}") }
    if k == 5 {
        let o: Result[i64, i64] = Err(k)
        io.println(f"{o.unwrap()}")
    }
    if k == 6 { io.println(f"{need(xs, checked n)}") }
    if k == 7 { xs.reserve(0usize - n) }
    if k == 8 { let y = xs.remove(checked n) }
    if k == 9 { io.println("é"[checked 1usize..2usize]) }
    if k == 10 {
        for i in 0usize..n { xs[checked i] = 2 }
    }
    if k == 11 { thread_spawn(fn() { assert(false) }).join() }
    if k == 12 { xs.reserve(1usize << 59usize) }
}
use std.thread.thread_spawn
"##;
    let wants = [
        ("1", "t.pa:8:17: stopped: assert failed: k > 5 && n % 2usize == 0usize"),
        ("2", "t.pa:9:30: stopped: index 9 is out of bounds: the length is 3"),
        ("3", "t.pa:10:31: stopped: range 3..2 is out of bounds: the length is 3"),
        ("4", "t.pa:11:31: stopped: division by zero"),
        ("5", "t.pa:14:23: stopped: `unwrap` of an `Err`"),
        ("6", "t.pa:16:31: stopped: this call requires `i < xs.len()`"),
        ("7", "t.pa:17:17: stopped: an allocation of 18446744073709551612 elements with 8 bytes each is too large"),
        ("8", "t.pa:18:25: stopped: this call requires `idx < self.len()`"),
        ("9", "t.pa:19:28: stopped: byte 1 is inside a character, and a `Str` cannot start or end there"),
        ("10", "t.pa:21:30: stopped: an index is out of bounds"),
        ("11", "t.pa:23:38: stopped: assert failed: false"),
        ("12", "t.pa:24:18: stopped: out of memory: an allocation of 4611686018427387928 bytes failed"),
    ];
    let args: Vec<&str> = wants.iter().map(|w| w.0).collect();
    let mut wrong = Vec::new();
    for ((ok, out, err), (arg, want)) in build_and_stop("why", &[], src, &args).into_iter().zip(wants) {
        if ok || out != "before\n" || err != format!("{want}\n") {
            wrong.push(format!("{arg}: ok {ok}, stdout {out:?}\n  wants {want}\n  got   {err}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `--check-overflow` stops where `+ - *` or a negation does not fit. The `wrapping_` functions do not
/// stop, and neither does std.
#[test]
fn overflow_stops_if_asked() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    let k = io.args()[checked 1usize].try_parse_i64().unwrap()
    let big = 9223372036854775807 - 1 + (k - k)
    let small = 250u8 + (k - k).wrapping_to_u8()
    if k == 1 { io.println(f"{big + k + 1}") }
    if k == 2 { io.println(f"{k.wrapping_to_usize() - 3usize}") }
    if k == 3 { io.println(f"{small * k.wrapping_to_u8()}") }
    if k == 4 { io.println(f"{-(-big - k + 2)}") }
    if k == 5 {
        var s = big
        s += k
        io.println(f"{s}")
    }
    if k == 6 {
        io.println(f"{big.wrapping_add(k)} {small.wrapping_mul(2u8)} {0usize.wrapping_sub(1usize)} {(-big - 2).wrapping_neg()}")
        var m = Map[i64, i64].new()
        let _ = m.insert(k, 3)
        io.println(f"{m.get(k).unwrap()}")
    }
}
"##;
    let args = ["1", "2", "3", "4", "5", "6"];
    let wraps = build_and_stop("wrap", &[], src, &args);
    assert!(wraps.iter().all(|r| r.0), "{wraps:?}");
    let last = "-9223372036854775804 244 18446744073709551615 -9223372036854775808\n3\n";
    let wants = [
        "t.pa:6:31: stopped: integer overflow in 9223372036854775807 + 1",
        "t.pa:7:31: stopped: integer overflow in 2 - 3",
        "t.pa:8:31: stopped: integer overflow in 250 * 3",
        "t.pa:9:33: stopped: integer overflow in -9223372036854775806 - 4",
        "t.pa:12:9: stopped: integer overflow in 9223372036854775806 + 5",
    ];
    for flag in ["--check-overflow", "--check-overflow=all"] {
        let stops = build_and_stop("overflow", &[flag], src, &args);
        for ((ok, _, err), want) in stops.iter().zip(wants) {
            assert!(!ok && err.trim_end() == want, "{flag} wants {want}, got {err}");
        }
        assert_eq!((stops[5].0, stops[5].1.as_str()), (true, last), "{flag}: {}", stops[5].2);
    }
    assert_eq!(wraps[5].1, last);
}

/// Every mistake of all functions and modules in one run, in the order of the source, and nothing
/// that only follows from one.
#[test]
fn one_run_shows_every_mistake_once() {
    let main = r##"use util
fn a() -> i64 {
    let q: i64 = "text"
    let r = q + 1
    let s = nope(3)
    let t = missing + missing
    s + r + t + missing
}
fn index(xs: List[i64], i: usize) -> i64 { xs[i] }
fn divide(a: i64, b: i64) -> i64 { a / b }
fn after_a(xs: List[i64]) -> i64 { xs[a().wrapping_to_usize()] }
fn eat(move v: List[i64]) -> usize { v.len() }
fn moved() -> usize {
    let v = List[i64].new()
    let n = eat(move v)
    let m = v.len()
    n + m + v.len()
}
fn loan() {
    var xs = List[i64].filled(3, 1)
    for x in xs { xs.push(x) }
}
fn any[T: Copy](x: T) -> T {
    let y: i64 = true
    x
}
fn unknown(x: Nothing) -> i64 { 1 }
fn main() {
    let io = BlockingIo.new()
    let k = any(1) + any(2) + unknown(1)
    let _ = any(2.0)
    let _ = any("s")
    if k { io.println("a") }
    let c = 1
    c = 2
    c += 1
    while 3 { }
    io.println(f"{a()} {index(List[i64].new(), 0)} {divide(1, 2)} {after_a(List[i64].new())} {moved()}")
    loan()
}
"##;
    let util = "pub fn helper(x: i64) {\n    let y = zzz\n    let w: bool = 1\n}\n";
    let want = [
        "main:3 E0006", "main:5 E0004", "main:6 E0003", "main:9 E0046", "main:10 E0048", "main:16 E0011", "main:21 E0041",
        "main:24 E0006", "main:27 E0005", "main:35 E0008", "main:37 E0006", "util:2 E0003", "util:3 E0006",
    ];
    let got = errors_of("many", &[("main.pa", main), ("util.pa", util)]);
    assert_eq!(got, want);
}

#[test]
fn the_parser_goes_on_after_an_error() {
    let main = r##"use util
type P { x i64 }
fn f(a: i64) -> i64 {
    let mut x = 5;
    let y = = 3
    if a > 2 {
        let z = * / 2
        x += 1;
    }
    x
}
impl P {
    fn m(self -> i64 { 1 }
    fn n(self) -> i64 { let a = = 2 }
}
fn g() {
    if true {
        let a = 1
fn h() -> i64 {
    let q: List<i64> = 3
    1
}
"##;
    let want = [
        "main:2 E0002", "main:4 E0039", "main:4 E0039", "main:5 E0002", "main:7 E0002", "main:8 E0039", "main:13 E0002",
        "main:14 E0002", "main:19 E0002", "main:20 E0039", "util:1 E0002",
    ];
    assert_eq!(errors_of("parse", &[("main.pa", main), ("util.pa", "fn u( { }\n")]), want);
    // One bracket too many or too few is one error.
    let whole = "fn f(a: i64) -> i64 {\n    let g = [a, 2]\n    if a > 1 {\n        match a {\n            2 => { 1 },\n            _ => (3),\n        }\n    } else {\n        2\n    }\n}\nfn main() { let _ = f(1) }\n";
    assert_eq!(errors_of("whole", &[("main.pa", whole)]), [""; 0]);
    for (i, _) in whole.match_indices(['{', '}', '(', ')', '[', ']']) {
        let src = format!("{}{}", &whole[..i], &whole[i + 1..]);
        assert_eq!(errors_of("bracket", &[("main.pa", &src)]).len(), 1, "{src}");
    }
}

#[test]
fn many_errors_are_counted_and_fixed_in_one_pass() {
    let dir = std::env::temp_dir().join(format!("pado_many_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pado = |args: &[&str], rounds: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(args).env("PADO_FIX_MAX_ROUNDS", rounds).output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let wrong: String = (0..60).map(|i| format!("fn wrong{i}() -> i64 {{ \"a\" }}\n")).collect();
    std::fs::write(dir.join("t.pa"), wrong + "fn main() {}\n").unwrap();
    let (_, text) = pado(&["check", "t.pa"], "50");
    assert!(text.ends_with("and 10 more errors\n") && text.matches("E0006").count() == 50, "{text}");
    assert_eq!(pado(&["check", "t.pa", "--error-format=json"], "50").1.lines().count(), 60);
    std::fs::write(dir.join("t.pa"), "fn main() {\n    let mut a = 1;\n    let mut b = 2;\n    a += b;\n    b += a;\n}\n").unwrap();
    let (ok, text) = pado(&["fix", "t.pa"], "1");
    assert!(ok && text.contains("applied 6 fix(es) to 1 file(s)"), "{text}");
    let fixed = std::fs::read_to_string(dir.join("t.pa")).unwrap();
    assert_eq!(fixed, "fn main() {\n    var a = 1\n    var b = 2\n    a += b\n    b += a\n}\n");
    // Tests stop at an overflow, except with `off`.
    let src = "@test\nfn grows() {\n    var x: u8 = 250u8\n    for i in 0..9 { x += 1u8 }\n    assert(x == 3u8)\n}\nfn main() {}\n";
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let (ok, text) = pado(&["test", "t.pa"], "1");
    assert!(!ok && text.contains("t.pa:4:21: stopped: integer overflow in 255 + 1"), "{text}");
    let (ok, text) = pado(&["test", "--check-overflow=off", "t.pa"], "1");
    assert!(ok, "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A body that nothing uses is checked, and a name declared twice in one list is an error.
#[test]
fn nothing_wrong_is_silent() {
    let cases = [
        ("fn two(f: fn(i64) -> i64) -> i64 { nope }", "E0003"),
        ("type P { x: i64 }\nimpl P { fn two(self, f: fn(i64) -> i64) -> i64 { nope } }", "E0003"),
        ("fn two(f: fn(i64) -> Nope) -> i64 { let a = f(1)\n a }\nfn g() -> i64 { two(fn(k: i64) => k) }", "E0005"),
        ("trait T { fn a(self) -> i64\n fn a(self) -> bool }", "E0007"),
        ("trait T { type O }\ntype P { x: i64 }\nimpl T for P { type O = i64\n type O = bool }", "E0007"),
        ("enum E { A, B, A }", "E0007"),
        ("fn f(x: i64, x: i64) -> i64 { x }", "E0007"),
        ("fn f[T, T](x: T) -> i64 { 1 }", "E0007"),
        ("fn f() { let g = fn(a: i64, a: i64) => a }", "E0007"),
        ("fn f() { let (p, p) = (1, 2) }", "E0007"),
    ];
    for (src, code) in cases {
        let got = errors_of("silent", &[("main.pa", &format!("{src}\nfn main() {{}}\n"))]);
        assert!(got.len() == 1 && got[0].ends_with(code), "wants {code}, got {got:?}: {src}");
    }
    // A module without `main` is right, but not a program.
    let dir = std::env::temp_dir().join(format!("pado_no_main_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.pa"), "fn f() {}\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["build", "t.pa", "--error-format=json"]).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.lines().count() == 1 && err.contains("E0004"), "{err}");
    let right = "fn two(f: fn(i64) -> i64, _: i64, _: i64) -> i64 { f(1) }\nfn main() { let (_, _) = (1, 2) }\n";
    assert_eq!(errors_of("silent_ok", &[("main.pa", right)]), [""; 0]);
}

/// What compiled and quietly did something else.
#[test]
fn a_statement_that_does_nothing_is_an_error() {
    let cases: &[(&str, &[&str])] = &[
        // Values that nobody uses.
        ("r(1)", &["2 E0049"]),
        ("x == 5", &["2 E0049"]),
        ("x.wrapping_add(4)", &["2 E0049"]),
        ("xs.len()\nlet _ = xs.pop()\nxs.pop()", &["2 E0049"]),
        ("if x == 1 { xs.len() }", &["2 E0049"]),
        ("if x == 1 { xs.len() } else { xs.len() }\nx = 2", &["2 E0049"]),
        ("for i in 0..3 { xs.len() }\nwhile x < 0 { x + 1 }", &["2 E0049", "3 E0049"]),
        ("defer r(1)\ndefer { r(2) }", &["2 E0049", "3 E0049"]),
        ("par for i in 0..9usize { i + 1 }", &["2 E0049"]),
        ("r\nfn(a: i64) => a", &["2 E0049", "3 E0049"]),
        // Two things on one line.
        ("let y = x 2", &["2 E0050"]),
        ("x = 2 x = 3\nif x == 1 { x = 2 } x = 4", &["2 E0050", "3 E0050"]),
        ("match x { 1 => {} _ => {} }", &["2 E0050"]),
        // Code that never runs.
        ("match x { _ => {}, 1 => {} }", &["2 E0051"]),
        ("match x { 1 => {}, 1 => {}, _ => {} }", &["2 E0051"]),
        ("match (x, true) { (1, true) => {}, (_, true) => {}, (_, false) => {}, (2, _) => {} }", &["2 E0051"]),
        ("match Some(x) { Some(_) => {}, Some(3) => {}, None => {} }", &["2 E0051"]),
        ("return\nx = 2\nx = 3", &["3 E0051"]),
        ("loop { x += 1 }\nx = 2", &["3 E0051"]),
        ("while x < 3 {\nx += 1\ncontinue\nx += 2 }", &["5 E0051"]),
        // Variables that nobody reads.
        ("for i in 0..5 { let x = x + i }", &["2 E0052"]),
        ("while x < 5 { let (x, _) = (x + 1, 2) }", &["2 E0052"]),
        ("var p = (1, 2)\np.0 = x", &["2 E0052"]),
        // A value with itself.
        ("x = x\nxs[0] = xs[0]", &["2 E0054", "3 E0054"]),
        ("if x == x { x = 2 }\nwhile xs[0] < xs[0] { x = 2 }", &["2 E0054", "3 E0054"]),
        // A condition that was false, and empty ranges.
        ("if x == 1 { x = 2 } else if x == 2 { x = 3 } else if x == 1 { x = 4 }", &["2 E0051"]),
        ("let s = \"a\"\nif s == \"b\" { x = 2 } else if s == \"b\" { x = 3 }", &["3 E0051"]),
        ("let y = 3\nif y == 1 { x = 2 } else if xs.pop().is_some() { x = 3 } else if y == 1 { x = 4 }", &["3 E0051"]),
        ("for i in 10..0 { x += i }\nfor i in 0..-1 { x += i }", &["2 E0051", "3 E0051"]),
        ("par for i in 3usize..1usize { let _ = i }", &["2 E0051"]),
        // Shifts.
        ("let a = 1u8 << 8\nlet b = 1u64.shr(64u64)\nx <<= 64\nx = x >> -1", &["2 E0055", "3 E0055", "4 E0055", "5 E0055"]),
        // Lock guards.
        ("let m = Mutex[i64].new(1)\nlet _ = m.lock()\nm.lock()\nlet _ = m.try_lock()", &["3 E0056", "4 E0056", "5 E0056"]),
        ("let r = RwLock[i64].new(1)\nlet _ = r.read()\nlet _ = r.write()", &["3 E0056", "4 E0056"]),
        // Numbers that do not fit.
        ("let a: u8 = 256\nlet b = -129i8\nlet c = 9223372036854775808", &["2 E0053", "3 E0053", "4 E0053"]),
    ];
    let program = |body: &str| {
        format!("fn main() {{ var x = 1\n{body}\nassert(x != xs.len().wrapping_to_i64()) }}\nuse std.sync.Mutex\nuse std.sync.RwLock\n")
            .replacen("var x = 1\n", "var x = 1; var xs = List[i64].new()\n", 1)
            .replace("; ", "\n")
            + "fn r(n: i64) -> Result[i64, i64] { if n > 0 { Ok(n) } else { Err(n) } }\n"
    };
    for (body, wants) in cases {
        let got = errors_of("does_nothing", &[("main.pa", &program(body))]);
        // The body starts in the third line.
        let wants: Vec<String> = wants.iter().map(|w| w.split_once(' ').unwrap()).map(|(l, c)| format!("main:{} {c}", l.parse::<u32>().unwrap() + 1)).collect();
        assert_eq!(got, wants, "{body}");
    }
    let right = [
        "let _ = r(1)\nlet _ = x\nlet _ = { 3 }",
        "let y = if x == 1 { let x = x + 1\n x } else { return }\nassert(y == 2)",
        "match (x, true) { (1, _) => {}, (_, true) => {}, (_, false) => {} }",
        "let a: i8 = -128\nlet b = 255u8\nlet c = -9223372036854775808\nlet unread = 1",
        "x = 2 // a comment\nx = 3",
        "let y = (match x {\n1 => 2\n_ => 3 })\nassert(y == 2)\nmatch x { 1 => { return }, _ => {} }",
        "var p = (1, 2)\np.0 = x\nassert(p.0 == 1)",
        "let f = 1.0\nassert(!(f != f))\nxs = List[i64].filled(3, 1)\nxs[checked 0] = xs[checked 1]",
        "for i in 0..0 { x += i }\nlet n = 0\nfor i in 5..n { x += i }\nx = x << 63\nx = x << (n + 64)",
        "if x == 1 { x = 2 } else if xs.pop().is_some() { x = 3 } else if x == 2 { x = 4 } else if x == 1 { x = 5 }",
        "if xs.len() == 1 { x = 2 } else if xs.pop().is_some() { x = 3 } else if xs.len() == 1 { x = 4 }",
        "let m = Mutex[i64].new(1)\nlet g = m.lock()\nlet _ = g\nlet _h = m.lock()",
    ];
    for body in right {
        assert_eq!(errors_of("does_something", &[("main.pa", &program(body))]), [""; 0], "{body}");
    }
}

#[test]
fn a_fix_never_hides_a_failure() {
    let dir = std::env::temp_dir().join(format!("pado_discard_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = "fn size(xs: List[i64]) -> usize { xs.len() }\nfn r() -> Result[i64, i64] { Err(1) }\nfn main() {\n    let xs = List[i64].new()\n    size(xs)\n    1.wrapping_add(2)\n    r()\n}\nfn g() { r()\n assert(true) }\n";
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["fix", "t.pa", "--maybe-incorrect"]).output().unwrap();
    let fixed = std::fs::read_to_string(dir.join("t.pa")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(fixed, src.replace("    size(xs)", "    let _ = size(xs)"), "{}", String::from_utf8_lossy(&out.stderr));
}

/// What is wrong in one copy of a generic body may be right in another.
#[test]
fn a_generic_body_is_wrong_only_for_every_type() {
    let right = "fn is_nan[T: SimdElem](x: T) -> bool { x != x }\n\
        fn up[comptime N: usize](x: u64) -> u64 {\n    var y = if N < 64usize { x << N } else { 0u64 }\n    for i in 3usize..N { y += 1u64 }\n    y\n}\n\
        trait Same { fn same(self) -> bool\n fn twice(self) -> bool { self.same() } }\n\
        fn main() { assert(is_nan[i64](1) || is_nan[f64](1.0) || up[1](1u64) + up[70](1u64) > 0u64) }\n";
    assert_eq!(errors_of("generic_right", &[("main.pa", right)]), [""; 0]);
    let wrong = "fn f[T: Copy](x: T, n: i64) -> T {\n    if n == n { return x }\n    assert(n << 64 == 3)\n    for i in 9..1 { }\n    x\n}\n\
        fn main() { assert(f(1, 2) == 1 && f(1.0, 2) == 1.0) }\n";
    let got = errors_of("generic_wrong", &[("main.pa", wrong)]);
    assert!(got.contains(&"main:4 E0051".to_string()), "{got:?}");
    let got = errors_of("generic_wrong2", &[("main.pa", &wrong.replace("9..1", "1..9"))]);
    assert_eq!(got, ["main:2 E0054", "main:3 E0055"]);
}

/// An unknown type in a signature says nothing about the proofs in the functions that call it.
#[test]
fn an_unknown_type_in_a_signature_is_one_error() {
    let src = r#"fn mix(x: Nope) -> usize { 1usize }
fn main() {
    let n = BlockingIo.new().args().len()
    var xs = List[i64].filled(n, 1)
    for i in 0..n { let k = mix(3u64) }
    par for c in 0usize..n { let _ = xs[c + 1usize] }
    let f = fn[&xs](i: usize) -> i64 { xs[i] }
    xs.push(f(0usize))
}
fn g(xs: List[i64], i: usize) -> i64 { xs[i] }
"#;
    assert_eq!(errors_of("unknown_signature", &[("main.pa", src)]), ["main:1 E0005", "main:10 E0046"]);
}

/// An error in a type of std that the types of the program cause is where the program uses it, also
/// in a file so long that it has the place in std too. Uses at one place are one error.
#[test]
fn errors_of_std_types_are_at_their_use() {
    let bad = "fn f(s: Slice[i64]) {\n    let a = Some(s)\n}\n";
    let main = |rest: &str| format!("{rest}fn main() {{}}\n");
    let long = format!("{}{}", main(bad), "// A line that is only here for its length.\n".repeat(20_000));
    let cases = [
        ("short", main(bad), vec!["main:2 E0024"]),
        ("long", long, vec!["main:2 E0024"]),
        ("once", main("fn f(s: Slice[i64]) {\n    let a = Some(Some(s))\n    let b = Some(s)\n}\n"), vec!["main:2 E0024"]),
        ("field", main("type H {\n    o: Option[Slice[i64]]\n}\n"), vec!["main:2 E0024"]),
        ("list_slice", main("fn f(s: Slice[i64]) {\n    var xs = List[Slice[i64]].new()\n    xs.push(s)\n}\n"), vec!["main:2 E0024"]),
        ("box_slice", main("fn f(s: Slice[i64]) {\n    let b = Box.new(s)\n}\n"), vec!["main:2 E0024"]),
        ("rc_slice", main("use std.rc.Rc\nfn f(s: Slice[i64]) {\n    let r = Rc.new(s)\n}\n"), vec!["main:3 E0024"]),
        ("table_slice", main("use std.collections.Id\nuse std.collections.Table\n@derive(Copy, Eq, Id)\ntype I { n: u32 }\nfn f(s: Slice[i64]) {\n    var t = Table[I, Slice[i64]].new()\n    let _ = t.push(s)\n}\n"), vec!["main:6 E0024"]),
    ];
    for (name, src, expected) in cases {
        assert_eq!(errors_of(&format!("std_use_{name}"), &[("main.pa", &src)]), expected, "{name}");
    }
    let files = [("main.pa", "use b.g\nfn main() { g() }\n"), ("b.pa", "pub fn g() {}\n\nfn f(s: Slice[i64]) { let a = Some(s) }\n")];
    assert_eq!(errors_of("std_use_module", &files), ["b:3 E0024"]);
}
