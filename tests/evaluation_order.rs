//! Operands are evaluated left to right, and each one is read when it is evaluated.

use std::process::Command;

fn run(tag: &str, src: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("pado_order_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("t.pa");
    let exe_file = dir.join(if cfg!(windows) { "t.exe" } else { "t" });
    std::fs::write(&pado_file, src).unwrap();
    let build = Command::new(env!("CARGO_BIN_EXE_pado"))
        .arg("build")
        .arg(&pado_file)
        .arg("-o")
        .arg(&exe_file)
        .output()
        .expect("run pado build");
    assert!(build.status.success(), "`{tag}`:\n{}", String::from_utf8_lossy(&build.stderr));
    let out = Command::new(&exe_file).output().expect("run program");
    let _ = std::fs::remove_dir_all(&dir);
    (out.status.success(), String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"))
}

/// Binary operands, arguments, tuples, arrays, struct literals (in the order they are written),
/// `inout` elements, indices, slice bounds, f-strings, block values, assignments, moves, ranges.
#[test]
fn operands_are_read_in_order() {
    let src = r#"@derive(Copy)
type P { x: i64, y: i64 }
type Q { b: i64, a: i64, c: i64 }
type C { v: i64, p: P, k: usize }
type V { n: i64 }
impl Add for V { fn add(self, other: V) -> V { V(n: self.n * 10 + other.n) } }
impl C {
    fn bump(inout self) -> i64 { self.v += 10
        1 }
    fn swap_p(inout self) -> i64 { self.p = P(x: 90, y: 91)
        5 }
}
fn inc(inout x: i64) -> i64 { x += 10
 1 }
fn next(inout i: usize) -> usize { i += 1
 i }
fn add(a: i64, b: i64) -> i64 { a * 1000 + b }
fn set(inout a: i64, v: i64) -> i64 { a = v
 a }
fn px(p: P, k: usize) -> i64 { p.x * 10 + k.wrapping_to_i64() }
fn show(io: i64, s: i64) -> i64 { io * 100 + s }
fn sum(s: Slice[i64]) -> i64 { var t = 0
  for i in 0usize..s.len() { t += s[i] }
  t }
fn main() {
    var io = BlockingIo.new()
    var c = C(v: 1, p: P(x: 3, y: 4), k: 0usize)
    let binary = c.v + c.bump()
    let args = add(c.v, c.bump())
    var x = 1
    let local = x + inc(&x)
    let tup = (x, inc(&x), x)
    let arr = [x, inc(&x), x]
    io.println(f"{binary} {args} {local} {tup.0} {tup.2} {arr[0usize]} {arr[2usize]}".to_string().as_str())
    let pt = (c.p, c.swap_p())
    let q = Q(c: x, a: inc(&x), b: x)
    io.println(f"{pt.0.x} {q.c} {q.a} {q.b}".to_string().as_str())
    var xs: List[i64] = List.new()
    xs.push(10)
    xs.push(20)
    xs.push(30)
    xs.push(40)
    var i = 0usize
    let el = xs[i] + xs[checked next(&i)] * 100
    let r = set(&xs[checked i], xs[checked next(&i)])
    io.println(f"{el} {r} {xs[1usize]} {i}".to_string().as_str())
    let ps = [P(x: 1, y: 2), P(x: 3, y: 4)]
    var j = 0usize
    let bp = px(ps[j], next(&j))
    let grid = [[1, 2, 3], [4, 5, 6], [7, 8, 9]]
    var g = 0usize
    let gg = grid[g][checked next(&g)]
    var h = 0usize
    let sl = sum(xs[checked h..next(&h)])
    io.println(f"{bp} {gg} {sl} {x} {inc(&x)} {x}".to_string().as_str())
    let blk = { defer { x = 5 }
        x }
    let freed = { var ys: List[i64] = List.new()
        ys.push(7)
        ys[0usize] }
    let cmp = x < inc(&x)
    let neg = -x + inc(&x)
    let cst = (-x, inc(&x)).0
    io.println(f"{blk} {freed} {x} {cmp} {neg} {cst}".to_string().as_str())
    var vs = [V(n: 1), V(n: 2), V(n: 3)]
    var k = 0usize
    vs[checked next(&k)] += V(n: 7)
    io.println(f"{vs[0usize].n} {vs[1usize].n} {vs[2usize].n} {k}".to_string().as_str())
    vs[checked k] += V(n: next(&k).wrapping_to_i64())
    io.println(f"{vs[0usize].n} {vs[1usize].n} {vs[2usize].n} {k}".to_string().as_str())
    var a = [0, 0, 0]
    var m = 0usize
    a[checked next(&m)] = m.wrapping_to_i64()
    x = 1
    x += inc(&x)
    var s = "one".to_string()
    var s2 = "x".to_string()
    let mv = (move s, { s = "two".to_string()
        2 })
    io.println(f"{a[0usize]} {a[1usize]} {x} {mv.0} {s}".to_string().as_str())
    var n = 3
    var cnt = 0
    for z in n..{ n = 6
        n } { cnt += z }
    let an = x > 0 && inc(&x) == 1 && x > 20
    io.println(f"{cnt} {an}".to_string().as_str())
}
"#;
    let want = "\
2 11001 2 11 21 21 31
3 31 1 41
2010 30 30 2
11 2 10 41 1 51
51 7 35 false -14 -25
1 27 3 1
1 272 3 2
0 0 12 one two
12 true
";
    assert_eq!(run("order", src), (true, want.to_string()));
}

/// Container elements, place results, indices of an operator assignment, `match` and `if`.
#[test]
fn places_are_read_in_order() {
    let src = r#"type G { p: (i64, i64), xs: List[i64] }
impl G {
    fn at(inout self, i: usize) -> inout i64 { self.xs[checked i] }
    fn add(inout self, v: i64) -> usize { self.xs[checked 0usize] += v
        1usize }
}
type V { n: i64 }
impl Add for V { fn add(self, o: V) -> V { V(n: self.n * 10 + o.n) } }
type H { i: usize, runs: i64 }
impl H { fn idx(inout self) -> inout usize { self.runs += 1
        self.i } }
fn inc(inout x: i64) -> i64 { x += 10
 1 }
fn opt(inout x: i64) -> Option[i64] { x += 10
 Some(1) }
fn main() {
    var io = BlockingIo.new()
    var g = G(p: (1, 2), xs: List.new())
    g.xs.push(1)
    g.xs.push(2)
    let a = g.xs[0usize] * 100 + g.xs[checked g.add(5)]
    let b = g.at(0usize) * 100 + g.at(g.add(5))
    var vs = [V(n: 1), V(n: 2)]
    var h = H(i: 1usize, runs: 0)
    vs[checked h.idx()] += V(n: 3)
    var x = 1
    let m = x + (match opt(&x) { Some(v) => v, None => 0 })
    let i = x + (if inc(&x) == 1 { x } else { 0 })
    io.println(f"{a} {b} {vs[1usize].n} {h.runs} {m} {i}".to_string().as_str())
}
"#;
    assert_eq!(run("places", src), (true, "102 602 23 1 2 32\n".to_string()));
}

#[test]
fn comptime_uses_the_same_order() {
    let src = r#"type C { v: i64 }
type Q { b: i64, a: i64, c: i64 }
impl C { fn bump(inout self) -> i64 { self.v += 10
        1 } }
fn inc(inout x: i64) -> i64 { x += 10
 1 }
fn next(inout i: usize) -> usize { i += 1
 i }
fn add3(a: i64, b: i64, c: i64) -> i64 { a * 10000 + b * 100 + c }
fn all() -> i64 {
    var c = C(v: 1)
    var r = c.v + c.bump()
    var x = 1
    r = r * 1000000 + add3(x, inc(&x), x)
    let q = Q(c: x, a: inc(&x), b: x)
    r = r * 1000 + q.c * 1 + q.b * 10
    let blk = { let t = x
        x = 5
        t }
    r = r * 100 + blk
    var a = [1, 2, 3]
    var i = 0usize
    r = r * 100 + a[i] * 10 + a[checked next(&i)]
    a[i] += { i = 2usize
        7 }
    r * 100 + a[2usize]
}
fn main() {
    let k = comptime { all() }
    BlockingIo.new().println(f"{all()} {k}".to_string().as_str())
}
"#;
    assert_eq!(run("comptime", src), (true, "2010111221211210 2010111221211210\n".to_string()));
}

/// The address of an `inout` element is computed, and checked, before the next argument runs.
#[test]
fn bounds_check_comes_before_later_arguments() {
    let src = r#"fn say(io: Io) -> i64 {
    io.println("late")
    1
}
fn set(inout a: i64, v: i64) { a = v }
fn main() {
    var a = [1, 2, 3]
    var i = 1usize
    while i < 3usize { i += 5usize }
    set(&a[checked i], say(BlockingIo.new()))
}
"#;
    assert_eq!(run("bounds", src), (false, String::new()));
}

/// A block without a value is `()`, so the call that it is an argument of runs.
#[test]
fn a_block_without_a_value_is_an_argument() {
    let (ok, out) = run(
        "unit_block",
        r#"fn take(u: (), a: i64) -> i64 { a }
fn main() {
    let io = BlockingIo.new()
    var x = 1
    let y = take({ x += 1 }, 5)
    io.println(f"{y} {x}")
}
"#,
    );
    assert!(ok);
    assert_eq!(out, "5 2\n");
}
