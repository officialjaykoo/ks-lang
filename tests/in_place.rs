//! Large values are made where they end up. What a program does stays the same: when values are dropped, what
//! `defer` sees, and which values are apart from each other.

use std::process::Command;

/// Builds and runs `src`, and returns the optimized LLVM IR and the output.
fn run(name: &str, src: &str, flags: &[&str]) -> (String, String) {
    let dir = std::env::temp_dir().join("pado_test_in_place");
    std::fs::create_dir_all(&dir).expect("a directory");
    let file = dir.join(format!("{name}.pa"));
    std::fs::write(&file, src).expect("the program");
    let exe = dir.join(format!("{name}{}.exe", flags.concat()));
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", "--emit-llvm"]).arg(&file).args(flags).arg("-o").arg(&exe).output().expect("run pado");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = Command::new(&exe).output().expect("run the program");
    assert!(out.status.success(), "{name}: {} {}", out.status, String::from_utf8_lossy(&out.stderr));
    let ir = std::fs::read_to_string(exe.with_extension("ll")).expect("the IR");
    (ir, String::from_utf8(out.stdout).expect("text").replace("\r\n", "\n"))
}

#[test]
fn programs_do_the_same() {
    let src = r#"type D { n: i64 }
extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
impl Drop for D { fn drop(inout self) { show(f"-{self.n} ".to_string().as_str()) } }

type Big { d: D, name: String, a: i64, b: i64, c: i64 }
type Pair { left: Big, right: Big, n: i64 }
enum Tree { One(Big), Two(Box[Tree], Box[Tree]), Both(Big, Big), Nothing }
@derive(Copy)
type Plain { a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64, h: i64, i: i64, j: i64 }

@cold
fn big(n: i64) -> Big { Big(d: D(n: n), name: f"n{n}".to_string(), a: n, b: n * 2, c: n * 3) }
@cold
fn tried(n: i64) -> Result[Big, String] { if n % 10 == 9 { Err(f"no {n}".to_string()) } else { Ok(big(n)) } }
@cold
fn maybe(n: i64) -> Option[Big] { if n % 10 == 9 { None } else { Some(big(n)) } }
@cold
fn grow(move b: Big) -> Big {
    var c = b
    c.a += 1
    c.name = f"{c.name}+".to_string()
    c
}
@cold
fn join(move x: Big, move y: Big) -> Big {
    Big(d: D(n: x.a + y.a), name: f"{x.name}{y.name}".to_string(), a: x.a + y.a, b: x.b, c: y.c)
}
@cold
fn text(b: Big) -> String { f"[{b.d.n} {b.name} {b.a} {b.b} {b.c}]".to_string() }

// The result lives through the loop, the errors of `?` and the drops of the others.
@cold
fn climb(from: i64, to: i64) -> Result[Big, String] {
    var all = tried(from)?
    for i in from + 1..to {
        let next = tried(i)?
        let other = grow(move next)
        all = join(move all, move other)
    }
    Ok(all)
}

// What runs on the way out sees the locals as they are, and the error comes after it.
@cold
fn guarded(n: i64, inout log: List[String]) -> Result[Big, String] {
    var out = tried(n)?
    defer { log.push(text(out)) }
    errdefer { out.a = -1 }
    let more = tried(n + 1)?
    out.name = f"{out.name}/{more.name}".to_string()
    let last = tried(n + 2)?
    out.b += last.b
    Ok(grow(big(out.b)))
}

@cold
fn first(move o: Option[Big], n: i64) -> Option[Big] {
    let b = o?
    if n == 0 { return Some(b) }
    let c = maybe(n)?
    Some(join(move b, move c))
}

// Its parts change places in it.
@cold
fn turned(move p: Pair) -> Pair { Pair(left: p.right, right: p.left, n: p.n + 1) }
@cold
fn turned_often(n: i64) -> Pair {
    var p = Pair(left: big(1), right: big(2), n: 0)
    for _ in 0..n {
        p = Pair(left: p.right, right: p.left, n: p.n + 1)
        p = turned(move p)
        p = Pair(left: p.right, right: p.left, n: p.n + 1)
    }
    p
}
@cold
fn swapped(yes: bool) -> (Big, Big) {
    var a = big(3)
    var b = big(4)
    if yes {
        let t = a
        a = b
        b = t
    }
    (a, b)
}

@cold
fn changed(move p: Plain) -> Plain {
    var q = p
    q.a = q.j
    q.j += 100
    q
}
@cold
fn sums(move p: Plain, move q: Plain) -> i64 { p.a * 1000 + q.a * 10 + p.j + q.j }
@cold
fn plain(n: i64) -> Plain { Plain(a: n, b: n, c: n, d: n, e: n, f: n, g: n, h: n, i: n, j: n + 1) }
// A copied value stays what it was.
@cold
fn plains(n: i64) -> Plain {
    let p = plain(n)
    let q = changed(p.clone())
    let r = changed(p.clone())
    var s = Plain(a: q.j, b: q.a, c: p.a, d: p.j, e: r.a, f: r.j, g: sums(p.clone(), p.clone()), h: sums(q.clone(), p.clone()), i: 0, j: 0)
    s = Plain(a: s.b, b: s.a, c: s.d, d: s.c, e: s.f, f: s.e, g: s.h, h: s.g, i: s.j, j: s.i + 1)
    s = changed(changed(move s))
    s
}

@cold
fn build(n: i64) -> Tree {
    match n % 4 {
        0 => Tree.One(grow(big(n))),
        1 => Tree.Two(Box.new(build(n / 4)), Box.new(build(n / 4 + 2))),
        2 => {
            let x = big(n)
            let y = big(n + 1)
            Tree.Both(y, x)
        }
        _ => Tree.Nothing,
    }
}
@cold
fn merged(move t: Tree) -> Option[Big] {
    match t {
        Tree.One(b) => Some(b),
        Tree.Two(l, r) => {
            let x = merged(l.into_inner())?
            let y = merged(r.into_inner())
            match y { Some(b) => Some(join(move x, move b)), None => Some(x) }
        }
        Tree.Both(x, _) => Some(x),
        Tree.Nothing => None,
    }
}

// A view of a value that is moved only later.
@cold
fn viewed(n: i64) -> Result[Big, String] {
    let one = big(n)
    let name = one.name.as_str()
    let two = big(n + 1)
    let both = f"{name}{two.name}{name}".to_string()
    let three = Big(d: D(n: 0), name: both, a: one.a, b: two.b, c: one.c)
    if n == 7 { return Err(three.name.clone()) }
    Ok(if n == 5 { one } else { three })
}

@cold
fn boxed(n: i64) -> Box[Pair] {
    let l = big(n)
    let r = grow(big(n + 1))
    Box.new(Pair(left: l, right: r, n: n))
}

fn shown(r: Result[Big, String]) -> String { match r { Ok(b) => text(b), Err(e) => e.clone() } }
fn shown_o(o: Option[Big]) -> String { match o { Some(b) => text(b), None => "none".to_string() } }

fn main() {
    let line = fn(s: String) { show(f"{s}\n".to_string().as_str()) }
    line(shown(climb(1, 4)))
    line(shown(climb(7, 12)))
    line(shown(climb(9, 12)))
    var log = List[String].new()
    let list0 = [1, 7, 8, 9]
    for n in list0[..] {
        let r = guarded(n, &log)
        line(shown(r))
    }
    for s in log { line(s.clone()) }
    line(shown_o(first(maybe(1), 0)))
    line(shown_o(first(maybe(1), 2)))
    line(shown_o(first(maybe(1), 9)))
    line(shown_o(first(maybe(9), 1)))
    let p = turned_often(3)
    line(f"{text(p.left)} {text(p.right)} {p.n}".to_string())
    let (a, b) = swapped(true)
    let (c, d) = swapped(false)
    line(f"{text(a)} {text(b)} {text(c)} {text(d)}".to_string())
    let q = plains(5)
    line(f"{q.a} {q.b} {q.c} {q.d} {q.e} {q.f} {q.g} {q.h} {q.i} {q.j}".to_string())
    let list1 = [4, 5, 9, 10, 18, 11]
    for n in list1[..] {
        line(shown_o(merged(build(n))))
    }
    let list2 = [5, 6, 7]
    for n in list2[..] { line(shown(viewed(n))) }
    let x = boxed(20)
    line(f"{text(x.value().left)} {text(x.value().right)}".to_string())
    line("end".to_string())
}
"#;
    let expected = "-2 -1 -3 -4 [8 n1n2+n3+ 8 2 9]\n\
        -8 -8 -7 -16 no 9\n\
        no 9\n\
        -3 -2 -1 [8 n8+ 9 16 24]\n\
        -8 -8 -7 no 9\n\
        -8 no 9\n\
        no 9\n\
        [1 n1/n2 1 8 3]\n\
        [7 n7/n8 -1 14 21]\n\
        [8 n8 -1 16 24]\n\
        [1 n1 1 2 3]\n\
        -1 -2 -1 [3 n1n2 3 2 6]\n\
        -3 -1 none\n\
        none\n\
        [2 n2 2 4 6] [1 n1 1 2 3] 9\n\
        [4 n4 4 8 12] [3 n3 3 6 9] [3 n3 3 6 9] [4 n4 4 8 12]\n\
        101 106 6 5 106 6 6162 5062 0 201\n\
        [4 n4+ 5 8 12]\n\
        -4 -2 -3 -0 [4 n0+n3 4 0 9]\n\
        -4 -2 -4 -3 [8 n3n4+ 8 6 12]\n\
        -8 -10 [11 n11 11 22 33]\n\
        -11 -18 [19 n19 19 38 57]\n\
        -19 none\n\
        -0 -6 [5 n5 5 10 15]\n\
        -5 -7 -6 [0 n6n7n6 6 14 18]\n\
        -0 -0 -8 -7 n7n8n7\n\
        [20 n20 20 40 60] [21 n21+ 22 42 63]\n\
        end\n\
        -20 -21 -4 -3 -3 -4 -2 -1 ";
    let (ir, out) = run("same", src, &[]);
    assert_eq!(out, expected);
    assert_eq!(run("same", src, &["-g"]).1, expected, "with -g");

    let start = ir.find("@climb(").expect("`climb`");
    let climb = &ir[start..start + ir[start..].find("\n}").expect("its end")];
    // `all` is the result, from its first `?` on, and what a call takes is not copied first.
    assert!(climb.contains("@tried(ptr %0,") || climb.contains("@tried(ptr %result,"), "`all` is copied:\n{climb}");
    let joined = climb.lines().find(|l| l.contains("@join(")).expect("a call of `join`");
    assert_eq!(joined.replace("%result", "%0").matches("ptr %0,").count(), 1, "`all` is copied:\n{joined}");
    assert_eq!(climb.matches("= alloca %").count(), 3, "more than what the three calls return:\n{climb}");
}

// `v[0]` is read after the new first element is made.
#[test]
fn an_array_made_of_its_own_elements() {
    let src = r#"
@cold
fn digits(v: Array[i64, 10]) -> i64 {
    var s = 0
    for e in v[..] { s = s * 10 + e }
    s
}
@cold
fn turned(n: i64) -> i64 {
    var v: Array[i64, 10] = [n, 2, 3, 4, 5, 6, 7, 8, 9, 10]
    v = [v[9], 3, v[0], n, v[1], 0, 0, v[0], v[2], v[0]]
    digits(v)
}
fn main() { BlockingIo.new().println(f"{turned(1)}") }
"#;
    assert_eq!(run("own_elements", src, &[]).1, "10311200131\n");
}

// The caller drops what a `let` parameter borrows, here after the assignment.
#[test]
fn what_a_call_borrows_is_still_a_value_after_it() {
    let src = r#"type D { n: i64 }
extern "C" fn putchar(c: i32) -> i32
impl Drop for D { fn drop(inout self) { unsafe { let _ = putchar(48i32 + self.n.wrapping_to_i32()) } } }
enum E { V0(D, i64), V1(String), V2 }
type T { a: (E, D), b: String }
@cold
fn look(t: T) -> i64 { 0 }
@cold
fn f(n: i64) {
    var v: E = E.V2
    v = E.V0(if look(T(a: (v, D(n: 1)), b: "".to_string())) < n { D(n: 2) } else { D(n: 3) }, 0)
}
fn main() { f(5) }
"#;
    assert_eq!(run("borrowed", src, &[]).1, "12");
}

// LLVM would split a load of a whole value into one for each number in it, and drop code written out
// at each place grows with the number of ways to a part. Both took minutes for a few KB.
#[test]
fn the_code_does_not_grow_with_the_size_of_a_value() {
    // `T{depth}` has `16 << depth` bytes.
    let moves = |depth: usize| {
        let mut src = "@derive(Copy)\ntype T0 { a: i64, b: i64 }\n".to_string();
        let mut made = "    let z0 = T0(a: n, b: n + 1)\n".to_string();
        for i in 1..=depth {
            src += &format!("@derive(Copy)\ntype T{i} {{ a: T{0}, b: T{0} }}\n", i - 1);
            made += &format!("    let z{i} = T{i}(a: z{0}, b: z{0})\n", i - 1);
        }
        let first = |v: &str| format!("{v}{}", ".a".repeat(depth + 1));
        let last = |v: &str| format!("{v}{}", ".b".repeat(depth + 1));
        src + &r#"type V { t: TT, n: i64 }
enum E { One(V), Two(i64, V), Nothing }
@cold
fn make(n: i64) -> TT {
MADE    zDEPTH
}
@cold
fn sum(t: TT) -> i64 { FIRST * 10 + LAST }
@cold
fn turned(move p: (TT, TT)) -> (TT, TT) {
    var q = p
    q = (q.1, q.0)
    q
}
@cold
fn maybe(t: TT, n: i64) -> Option[TT] { if n > 0 { Some(t) } else { None } }
@cold
fn again(t: TT, n: i64) -> Option[E] {
    let m = maybe(t, n)?
    var a = V(t: m, n: n)
    var b = V(t: make(n + 2), n: n + 1)
    swap(&a, &b)
    Some(if n > 1 { E.One(a) } else { E.Two(b.n, b) })
}
@cold
fn boxed(t: TT) -> Box[TT] { Box.new(t.clone()) }
@cold
fn kept(t: TT) -> Box[fn(i64) -> i64] {
    let own = t
    Box.new(fn[move own](i: i64) -> i64 => sum(own) + i)
}
fn main() {
    let p = turned((make(1), make(3)))
    let e = match again(p.0, 2) { Some(E.One(v)) => sum(v.t), Some(E.Two(n, v)) => n + v.n, _ => -1 }
    var l: List[TT] = List.new()
    l.push(p.1.clone())
    l.push(p.0.clone())
    l.swap(0, 1)
    let three: Array[TT, 3] = Array.filled(p.0)
    let f = kept(p.1)
    let b = boxed(l[1])
    BlockingIo.new().println(f"{sum(p.0)} {e} {sum(l[0])} {sum(b.value())} {sum(three[2])} {f(1)}")
}
"#
        .replace("MADE", &made)
        .replace("DEPTH", &depth.to_string())
        .replace("FIRST", &first("t"))
        .replace("LAST", &last("t"))
        .replace("TT", &format!("T{depth}"))
    };
    // A value with an owner, in `1 << depth` places.
    let drops = |depth: usize| {
        let mut src = "type D { n: i64 }\nimpl Drop for D { fn drop(inout self) { self.n = 0 } }\n\
                       enum N0 { A(D), B(D, i64), C }\n"
            .to_string();
        for i in 1..=depth {
            src += &format!("enum N{i} {{ A(N{0}, N{0}), B(N{0}), C(i64) }}\n", i - 1);
        }
        src + &format!(
            "@cold\nfn f(n: i64) -> i64 {{\n    let b = Box.new(N{depth}.C(n))\n    \
             match b.value() {{ N{depth}.C(n) => n, _ => 0 }}\n}}\n\
             fn main() {{ BlockingIo.new().println(f\"{{f(7)}}\") }}\n"
        )
    };
    let lines = |name: &str, src: String, wanted: &str| {
        let (ir, out) = run(name, &src, &[]);
        assert_eq!(out, wanted, "{name}");
        ir.lines().count()
    };
    let (small, large) = (lines("moves_1k", moves(6), "34 45 34 12 34 13\n"), lines("moves_16k", moves(10), "34 45 34 12 34 13\n"));
    assert!(large < small + small / 10, "{small} lines for 1 KB, {large} for 16 KB");
    let (small, large) = (lines("drops_6", drops(6), "7\n"), lines("drops_12", drops(12), "7\n"));
    assert!(large < small * 2, "{small} lines for 6 levels, {large} for 12");
}
