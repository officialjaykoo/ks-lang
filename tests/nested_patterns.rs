//! Patterns inside variants, tuples and structs.

use std::process::Command;

/// Runs `pado <cmd>` and returns its success, stdout and stderr.
fn pado(tag: &str, cmd: &str, src: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("pado_nested_{tag}_{}", std::process::id()));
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

const HEAD: &str = r#"@derive(Copy)
type P { x: i64, y: i64 }
extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
type D { n: i64 }
impl Drop for D { fn drop(inout self) { show(f"drop {self.n}\n".to_string().as_str()) } }
@soa type Q { x: i64, name: String, y: i64 }
type Pair { a: D, b: D }
enum Shape { Dot(at: P), Line(from: P, to: P), Tagged(name: String, inner: Option[i64]), Empty }
enum Tree { Leaf(n: i64), Node(kids: Option[(i64, bool)]) }
enum Loud { One(d: i64, s: String), Two }
impl Drop for Loud { fn drop(inout self) { show("loud\n") } }
fn eat(move d: D) -> i64 { d.n }
fn say(io: Io, n: i64) { io.println(f"{n}".to_string().as_str()) }
"#;

#[test]
fn nested_patterns_match_and_bind() {
    let src = format!("{HEAD}{}", r#"fn area(s: Shape) -> i64 {
    match s {
        Shape.Dot(P(x: 0, y)) => y,
        Shape.Dot(P(x, ..)) => 100 + x,
        Shape.Line(P(x: a, y: 1), P(x: b, ..)) => a * 10 + b,
        Shape.Line(_, to) => to.x,
        Shape.Tagged(name, Some(7)) => name.byte_len().wrapping_to_i64(),
        Shape.Tagged(_, Some(n)) => n,
        Shape.Tagged(name, None) => 0 - name.byte_len().wrapping_to_i64(),
        Shape.Empty => -1,
    }
}
fn tree(t: Tree) -> i64 {
    match t {
        Tree.Leaf(-3) => 1,
        Tree.Leaf(n) => n,
        Tree.Node(Some((n, true))) => n * 2,
        Tree.Node(Some((n, false))) => n * 3,
        Tree.Node(None) => 4,
    }
}
fn flat(v: Option[Result[i64, Option[char]]]) -> i64 {
    match v { Some(Ok(n)) => n, Some(Err(Some('x'))) => 1, Some(Err(_)) => 2, None => 3 }
}
fn pick(v: Option[(i64, P)]) -> i64 {
    match v { Some((1, P(x, ..))) => x, Some((n, P(y, x: _))) => n + y, None => 0 }
}
fn main() {
    let p = P(x: 0, y: 5)
    say(BlockingIo.new(), area(Shape.Dot(at: p)))
    say(BlockingIo.new(), area(Shape.Dot(at: P(x: 3, y: 5))))
    say(BlockingIo.new(), area(Shape.Line(from: P(x: 4, y: 1), to: P(x: 2, y: 9))))
    say(BlockingIo.new(), area(Shape.Line(from: P(x: 4, y: 0), to: P(x: 6, y: 9))))
    say(BlockingIo.new(), area(Shape.Tagged(name: "abc".to_string(), inner: Some(7))))
    say(BlockingIo.new(), area(Shape.Tagged(name: "abc".to_string(), inner: Some(8))))
    say(BlockingIo.new(), area(Shape.Tagged(name: "abc".to_string(), inner: None)))
    say(BlockingIo.new(), area(Shape.Empty))
    say(BlockingIo.new(), tree(Tree.Leaf(n: -3)) + tree(Tree.Leaf(n: 10)))
    say(BlockingIo.new(), tree(Tree.Node(kids: Some((10, true)))) + tree(Tree.Node(kids: Some((100, false)))) + tree(Tree.Node(kids: None)))
    say(BlockingIo.new(), flat(Some(Ok(50))) + flat(Some(Err(Some('x')))) * 1000 + flat(Some(Err(None))) * 100 + flat(None))
    let c = comptime { pick(Some((1, P(x: 8, y: 9)))) }
    let d = comptime { pick(Some((2, P(x: 8, y: 9)))) }
    say(BlockingIo.new(), c * 100 + d)
    var qs = List[Q].new()
    for i in 0..3 { qs.push(Q(x: i, name: "abc".to_string(), y: i * 10)) }
    for i in 0usize..3usize {
        say(BlockingIo.new(), match qs[checked i] { Q(x: 1, y, ..) => y, Q(x, name, y) => x * 100 + y + name.byte_len().wrapping_to_i64() })
    }
    say(BlockingIo.new(), match p { P(x: 1, ..) => 1, P(x: _, y) => y })
}
"#);
    let want = "5\n103\n42\n6\n3\n8\n-3\n-1\n11\n324\n1253\n811\n3\n10\n223\n5\n";
    assert_eq!(pado("bind", "run", &src), (true, want.to_string()));
}

/// Every part is dropped once: taken by the arm, ignored, or in a value that failed halfway.
#[test]
fn nested_patterns_drop_each_part_once() {
    for (tag, body, want) in [
        ("take", "match Some(Pair(a: D(n: 1), b: D(n: 2))) { Some(Pair(a, ..)) => say(BlockingIo.new(), eat(move a)), None => {} }", "drop 1\n1\ndrop 2\n"),
        ("local", "let v = Some((D(n: 1), Some(D(n: 2))))\nmatch v { Some((a, Some(b))) => say(BlockingIo.new(), eat(move b)), Some((a, None)) => say(BlockingIo.new(), 0), None => {} }\nsay(BlockingIo.new(), 9)", "drop 2\n2\ndrop 1\n9\n"),
        ("read", "let v = Some(Pair(a: D(n: 1), b: D(n: 2)))\nmatch v { Some(Pair(a, b)) => say(BlockingIo.new(), a.n + b.n), None => {} }\nsay(BlockingIo.new(), 9)", "3\n9\ndrop 1\ndrop 2\n"),
        ("halfway", "match (D(n: 1), Some(5), D(n: 2)) { (a, Some(4), _) => say(BlockingIo.new(), eat(move a)), (_, None, b) => say(BlockingIo.new(), b.n), (_, _, c) => say(BlockingIo.new(), eat(move c)) }", "drop 2\n2\ndrop 1\n"),
        ("nothing_taken", "match (Some(D(n: 1)), 5) { (Some(_), 4) => say(BlockingIo.new(), 4), (None, _) => say(BlockingIo.new(), 0), (_, n) => say(BlockingIo.new(), n) }", "5\ndrop 1\n"),
        ("copy_only", "match Some((D(n: 1), 5)) { Some((_, n)) => say(BlockingIo.new(), n), None => {} }", "5\ndrop 1\n"),
        ("whole_loud", "match (Loud.One(d: 1, s: \"a\".to_string()), D(n: 3)) { (Loud.One(1, _), d) => say(BlockingIo.new(), eat(move d)), (_, d) => say(BlockingIo.new(), d.n) }", "loud\ndrop 3\n3\n"),
        ("loud_local", "let l = Loud.One(d: 6, s: \"a\".to_string())\nmatch l { Loud.One(n, _) => say(BlockingIo.new(), n), Loud.Two => {} }", "6\nloud\n"),
        ("loop", "for i in 0..3 { match Some(Pair(a: D(n: i), b: D(n: 7))) { Some(Pair(a: D(n: 1), ..)) => continue, Some(Pair(b, ..)) => say(BlockingIo.new(), eat(move b)), None => {} } }", "drop 7\n7\ndrop 0\ndrop 1\ndrop 7\ndrop 7\n7\ndrop 2\n"),
    ] {
        assert_eq!(pado(tag, "run", &format!("{HEAD}fn main() {{\n{body}\n}}\n")), (true, want.to_string()), "`{tag}`");
    }
}

#[test]
fn wrong_nested_patterns_are_rejected() {
    for (tag, code, text, body) in [
        ("inner_variant", "E0012", "missing `Some(None)`", "match Some(Some(1)) { Some(Some(_)) => 1, None => 2 }"),
        ("inner_literal", "E0012", "missing `Some(_)`", "match Some(1) { Some(1) => 1, None => 2 }"),
        ("inner_struct", "E0012", "missing `P(x: _, y: _)`", "match P(x: 1, y: 2) { P(x: 1, ..) => 1 }"),
        ("inner_enum", "E0012", "missing `(false, Tree.Leaf(_))`", "match (true, Tree.Leaf(n: 1)) { (true, _) => 1, (false, Tree.Node(_)) => 2 }"),
        ("left_out", "", "pattern for `P` leaves out `y`", "match P(x: 1, y: 2) { P(x) => x }"),
        ("no_field", "", "no field `z` on `P`", "match P(x: 1, y: 2) { P(z, ..) => z }"),
        ("by_position", "", "pattern for `P` without a field name", "match P(x: 1, y: 2) { P(1, _) => 1, _ => 2 }"),
        ("twice", "E0007", "duplicate name `a`", "match (1, 2) { (a, a) => a }"),
        ("field_twice", "E0007", "duplicate field `x`", "match P(x: 1, y: 2) { P(x, x: b, ..) => b }"),
        ("rest_in_variant", "", "`..` in a pattern for variant `Line`", "match Shape.Empty { Shape.Line(a, ..) => a.x, _ => 2 }"),
        ("other_struct", "", "pattern `D` does not match scrutinee `P`", "match P(x: 1, y: 2) { D(n) => n }"),
        ("unqualified", "E0013", "must be qualified", "match Some(Tree.Leaf(n: 1)) { Some(Leaf(n)) => n, _ => 2 }"),
        ("std_field", "E0021", "is private", "match \"a\".to_string() { String(buf, ..) => 1 }"),
        ("loud_parts", "E0011", "because it implements `Drop`", "match Loud.One(d: 1, s: \"a\".to_string()) { Loud.One(n, _) => n, Loud.Two => 2 }"),
        ("loud_inside", "E0011", "because it implements `Drop`", "match Some(D(n: 1)) { Some(D(n)) => n, None => 2 }"),
        ("moved", "E0011", "use of moved", "let v = Some(Pair(a: D(n: 1), b: D(n: 2)))\nlet n = match v { Some(Pair(a, ..)) => eat(move a), None => 0 }\nmatch v { Some(_) => n, None => 2 }"),
    ] {
        let (ok, out) = pado(tag, "check", &format!("{HEAD}fn f() -> i64 {{\n{body}\n}}\nfn main() {{ say(BlockingIo.new(), f()) }}\n"));
        assert!(!ok && out.contains(code) && out.contains(text), "`{tag}` wants {code} {text}:\n{out}");
    }
}
