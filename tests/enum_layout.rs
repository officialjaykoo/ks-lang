//! Values of enums keep what is in them wherever their variant is stored: in a tag, or in values that a
//! field never has.

use std::process::Command;

fn run(name: &str, src: &str, flags: &[&str]) -> String {
    let dir = std::env::temp_dir().join("pado_test_enum_layout");
    std::fs::create_dir_all(&dir).expect("a directory");
    let file = dir.join(format!("{name}.pa"));
    std::fs::write(&file, src).expect("the program");
    let exe = dir.join(format!("{name}{}.exe", flags.concat()));
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("build").arg(&file).args(flags).arg("-o").arg(&exe).output().expect("run pado");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = Command::new(&exe).output().expect("run the program");
    assert!(out.status.success(), "{name}: {} {}", out.status, String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("text").replace("\r\n", "\n")
}

fn check(name: &str, src: &str, expected: &str) {
    for flags in [&[][..], &["-g"][..]] {
        assert_eq!(run(name, src, flags), expected, "{name} {flags:?}");
    }
}

const TYPES: &str = r#"use std.rc.Rc
use std.sync.Arc

type D { n: i64 }
extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
impl Drop for D { fn drop(inout self) { show(f"-{self.n} ".to_string().as_str()) } }
enum Tree { Leaf(i64), Node(Box[Tree], Box[Tree]), Named(String, Box[Tree]), Nothing }
enum Many { Num(f64), Text(String), Pair(u32, u32), Flag(bool), Nothing }
enum Outer { One(Many), Other(u32), None }
enum Small { A, B(u8), C(u16), D(bool, char) }
enum Alone { Only(u32, D) }
enum Wide { A(u128, u8), B(u8), C }
enum Owner { Two(D, String, D), One(u8, D), No }
enum Boxes { Three(Box[D], Box[D], Box[D]), Two(Box[D], u32), No }
enum Shares { Three(Rc[D], Arc[D], Rc[D]), Mixed(D, Arc[D], String), Two(Rc[D], u32), No }
"#;

#[test]
fn every_variant_comes_back() {
    let src = format!("{TYPES}{}", r#"
fn many(m: Many) -> String {
    match m {
        Many.Num(x) => f"num {x}".to_string(),
        Many.Text(s) => f"text {s}".to_string(),
        Many.Pair(a, b) => f"pair {a} {b}".to_string(),
        Many.Flag(b) => f"flag {b}".to_string(),
        Many.Nothing => "nothing".to_string(),
    }
}
fn outer(o: Outer) -> String {
    match o { Outer.One(m) => many(m), Outer.Other(n) => f"other {n}".to_string(), Outer.None => "none".to_string() }
}
fn deep(v: Option[Option[Outer]]) -> String {
    match v { Some(Some(o)) => outer(o), Some(None) => "some none".to_string(), None => "none at all".to_string() }
}
fn small(s: Option[Small]) -> String {
    match s {
        Some(Small.A) => "a".to_string(),
        Some(Small.B(n)) => f"b{n}".to_string(),
        Some(Small.C(n)) => f"c{n}".to_string(),
        Some(Small.D(b, c)) => f"d {b} {c}".to_string(),
        None => "-".to_string(),
    }
}
fn bools(v: Option[Option[Option[bool]]]) -> i64 {
    match v { None => 0, Some(None) => 1, Some(Some(None)) => 2, Some(Some(Some(false))) => 3, Some(Some(Some(true))) => 4 }
}
fn chars(v: Result[Option[char], bool]) -> i64 {
    match v { Ok(Some(c)) => c.to_u32().to_i64(), Ok(None) => -1, Err(true) => -2, Err(false) => -3 }
}
fn wide(w: Option[Wide]) -> i64 {
    match w { Some(Wide.A(n, k)) => (n >> 100u32).wrapping_to_i64() + k.to_i64(), Some(Wide.B(k)) => k.to_i64(), Some(Wide.C) => -1, None => -2 }
}
fn strs(v: Option[Str]) -> i64 { match v { Some(s) => s.byte_len().wrapping_to_i64(), None => -1 } }
fn text(v: Option[Option[String]]) -> i64 {
    match v { Some(Some(s)) => s.byte_len().wrapping_to_i64(), Some(None) => -1, None => -2 }
}
fn lists(v: Result[List[i64], String]) -> i64 {
    match v { Ok(l) => l.len().wrapping_to_i64(), Err(s) => -1 - s.byte_len().wrapping_to_i64() }
}
fn main() {
    let io = BlockingIo.new()
    let all = [
        deep(Some(Some(Outer.One(Many.Num(1.5))))), deep(Some(Some(Outer.One(Many.Text("abc".to_string()))))),
        deep(Some(Some(Outer.One(Many.Text(String.new()))))), deep(Some(Some(Outer.One(Many.Pair(7u32, 4294967295u32))))),
        deep(Some(Some(Outer.One(Many.Flag(true))))), deep(Some(Some(Outer.One(Many.Nothing)))),
        deep(Some(Some(Outer.Other(9u32)))), deep(Some(Some(Outer.None))), deep(Some(None)), deep(None),
        small(Some(Small.A)), small(Some(Small.B(255u8))), small(Some(Small.C(65535u16))), small(Some(Small.D(true, 'é'))), small(None),
    ]
    for s in all[..] { io.println(s.as_str()) }
    io.println(f"{bools(None)} {bools(Some(None))} {bools(Some(Some(None)))} {bools(Some(Some(Some(false))))} {bools(Some(Some(Some(true))))}")
    io.println(f"{chars(Ok(Some('a')))} {chars(Ok(None))} {chars(Err(true))} {chars(Err(false))}")
    io.println(f"{wide(Some(Wide.A(5u128 << 100u32, 3u8)))} {wide(Some(Wide.B(200u8)))} {wide(Some(Wide.C))} {wide(None)}")
    let empty = String.new()
    let (a, b) = (strs(Some(empty.as_str())), strs(Some("xy")))
    io.println(f"{a} {b} {strs(None)}")
    let c = text(Some(Some("abc".to_string())))
    io.println(f"{text(Some(Some(String.new())))} {c} {text(Some(None))} {text(None)}")
    let d = lists(Err("ab".to_string()))
    var three = List[i64].new()
    for i in 0..3 { three.push(i) }
    io.println(f"{lists(Ok(List[i64].new()))} {lists(Ok(three))} {lists(Err(String.new()))} {d}")
}
"#);
    let expected = "num 1.5\ntext abc\ntext \npair 7 4294967295\nflag true\nnothing\nother 9\nnone\nsome none\nnone at all\n\
        a\nb255\nc65535\nd true é\n-\n0 1 2 3 4\n97 -1 -2 -3\n8 200 -1 -2\n0 2 -1\n0 3 -1 -2\n0 3 -1 -3\n";
    check("variants", &src, expected);
}

#[test]
fn moves_and_drops() {
    let src = format!("{TYPES}{}", r#"
fn sum(t: Tree) -> i64 {
    match t {
        Tree.Leaf(n) => n,
        Tree.Node(a, b) => sum(a.value()) + sum(b.value()),
        Tree.Named(s, t) => s.byte_len().wrapping_to_i64() * 100 + sum(t.value()),
        Tree.Nothing => 0,
    }
}
fn eat(move o: Option[Owner]) -> i64 {
    match o {
        Some(Owner.Two(a, s, _)) => a.n * 10 + s.byte_len().wrapping_to_i64(),
        Some(Owner.One(k, d)) => d.n + k.to_i64(),
        Some(Owner.No) => -1,
        None => -2,
    }
}
fn opened(move d: Box[D]) -> i64 { d.value().n }
fn middle(move b: Boxes, yes: bool) -> i64 {
    match b {
        Boxes.Three(_, m, _) => if yes { opened(move m) } else { 0 },
        Boxes.Two(_, k) => k.to_i64(),
        Boxes.No => -1,
    }
}
fn half(move o: Option[(Box[D], Box[D])]) -> i64 { match o { Some((a, _)) => a.value().n, None => 0 } }
fn swap(inout o: Option[Box[D]], n: i64) { o = if n < 0 { None } else { Some(Box.new(D(n: n))) } }
fn main() {
    let io = BlockingIo.new()
    let leaf = fn(n: i64) -> Box[Tree] { Box.new(Tree.Leaf(n)) }
    let t = Tree.Node(Box.new(Tree.Named("ab".to_string(), leaf(3))), Box.new(Tree.Node(leaf(4), Box.new(Tree.Nothing))))
    io.println(f"{sum(t)}")
    let a = eat(Some(Owner.Two(D(n: 1), "abc".to_string(), D(n: 2))))
    let b = eat(Some(Owner.One(5u8, D(n: 3))))
    io.println(f"{a} {b} {eat(Some(Owner.No))} {eat(None)}")
    var o: Option[Box[D]] = None
    swap(&o, 4)
    swap(&o, 5)
    swap(&o, -1)
    swap(&o, 6)
    io.println(f"{o.is_some()}")
    let taken = o.take()
    io.println(f"{o.is_some()} {taken.is_some()}")
    let only = Alone.Only(8u32, D(n: 7))
    match only { Alone.Only(k, d) => io.println(f"{k} {d.n}") }
    let shared: Option[Rc[D]] = Some(Rc.new(D(n: 9)))
    let again: Option[Rc[D]] = match shared { Some(rc) => Some(rc.clone()), None => None }
    let across: Option[Arc[D]] = Some(Arc.new(D(n: 10)))
    io.println(f"{again.is_some()} {across.is_some()}")
    let box = fn(n: i64) -> Box[D] { Box.new(D(n: n)) }
    let m = middle(Boxes.Three(box(20), box(21), box(22)), true)
    let n = middle(Boxes.Three(box(23), box(24), box(25)), false)
    let k = middle(Boxes.Two(box(26), 5u32), true) + middle(Boxes.No, true)
    let h = half(Some((box(27), box(28)))) + half(None)
    io.println(f"{m} {n} {k} {h}")
    var r: Result[D, String] = Ok(D(n: 11))
    r = Err("x".to_string())
    r = Ok(D(n: 12))
    io.println(f"{r.is_ok()}")
}
"#);
    let expected = "207\n-1 -2 -3 13 8 -1 -2\n-4 -5 true\nfalse true\n8 7\ntrue true\n-21 -22 -20 -25 -24 -23 -26 -27 -28 21 0 4 27\n-11 true\n-12 -10 -9 -7 -6 ";
    check("drops", &src, expected);
}

#[test]
fn in_lists_maps_closures_and_tasks() {
    let src = format!("{TYPES}{}", r#"
fn value(o: Option[Many]) -> i64 {
    match o {
        Some(Many.Num(x)) => x.truncated_to_i64(),
        Some(Many.Text(s)) => s.byte_len().wrapping_to_i64(),
        Some(Many.Pair(a, b)) => (a + b).to_i64(),
        Some(Many.Flag(b)) => if b { 1 } else { 0 },
        Some(Many.Nothing) => 50,
        None => 100,
    }
}
fn make(i: i64) -> Option[Many] {
    match i % 6 {
        0 => Some(Many.Num(i.to_f64())),
        1 => Some(Many.Text("abcdefgh".to_string())),
        2 => Some(Many.Pair(i.wrapping_to_u32(), 1u32)),
        3 => Some(Many.Flag(true)),
        4 => Some(Many.Nothing),
        _ => None,
    }
}
fn main() {
    let io = BlockingIo.new()
    var list = List[Option[Many]].new()
    for i in 0..600 { list.push(make(i)) }
    var sum: i64 = 0
    for o in list { sum += value(o) }
    assert(list.len() > 6usize)
    list.swap(0usize, 5usize)
    let gone = list.pop()
    io.println(f"{sum} {value(list[checked 0usize])} {value(list[checked 5usize])} {gone.is_some()}")

    var map = Map[i64, Option[String]].new()
    for i in 0..300 { let _ = map.insert(i, if i % 3 == 0 { None } else { Some(f"{i}".to_string()) }) }
    var some: i64 = 0
    var none: i64 = 0
    for i in 0..301 {
        match map.get(i) {
            Some(o) => match o { Some(s) => { some += s.byte_len().wrapping_to_i64() }, None => { none += 1 } },
            None => { none += 1000 },
        }
    }
    io.println(f"{some} {none}")

    var calls = List[Option[Box[fn(i64) -> i64]]].new()
    for i in 0..4 { calls.push(if i % 2 == 0 { Some(Box.new(fn[move i](x: i64) -> i64 { x * 10 + i })) } else { None }) }
    for c in calls { match c { Some(f) => io.print(f"{f(3)} "), None => io.print("no ") } }
    io.println("")

    var parts = [make(5), make(5), make(5), make(5)]
    par for i in 0usize..4usize { parts[i] = make(i.wrapping_to_i64()) }
    var total: i64 = 0
    for p in parts[..] { total += value(p) }
    let across = task_group g {
        let a = g.start(fn() -> Option[Many] { make(1) })
        let b = g.start(fn() -> Result[Option[String], bool] { Ok(None) })
        let c = g.start(fn() -> Result[Option[String], bool] { Err(true) })
        let of_b = match b.wait(io) { Ok(None) => 1, _ => 0 }
        let of_c = match c.wait(io) { Err(true) => 1, _ => 0 }
        value(a.wait(io)) + of_b * 100 + of_c * 1000
    }
    io.println(f"{total} {across}")
}
"#);
    check("containers", &src, "75600 100 0 true\n528 1100\n30 no 32 no \n12 1108\n");
}

/// The drop of an `Rc` or `Arc` clears its pointer, which is where these variants are stored. The fields that
/// a `match` leaves are still dropped, and only once.
#[test]
fn partly_moved_shares() {
    let src = format!("{TYPES}{}", r#"
fn count(rc: Rc[D]) -> i64 { rc.strong_count().wrapping_to_i64() }
fn count_all(arc: Arc[D]) -> i64 { arc.strong_count().wrapping_to_i64() }
fn some(move s: Shares, which: i64) -> i64 {
    match s {
        Shares.Three(a, b, _) => if which == 0 { count(a) } else { count_all(b) * 10 },
        Shares.Mixed(_, b, _) => count_all(b) * 100,
        Shares.Two(a, k) => count(a) * 1000 + k.to_i64(),
        Shares.No => -1,
    }
}
fn last(move s: Shares) -> Option[Rc[D]] {
    match s { Shares.Three(_, _, c) => Some(c), Shares.Two(a, _) => Some(a), _ => None }
}
fn middle(move s: Shares) -> Option[Arc[D]] {
    match s { Shares.Three(_, b, _) => Some(b), Shares.Mixed(_, b, _) => Some(b), _ => None }
}
fn main() {
    let io = BlockingIo.new()
    let r = Rc.new(D(n: 1))
    let a = Arc.new(D(n: 2))
    var sum: i64 = 0
    for i in 0..3 {
        sum += some(Shares.Three(r.clone(), a.clone(), Rc.new(D(n: 10 + i))), i)
        sum += some(Shares.Mixed(D(n: 20 + i), a.clone(), "x".to_string()), i)
        sum += some(Shares.Two(r.clone(), 5u32), i) + some(Shares.No, i)
        let l = last(Shares.Three(Rc.new(D(n: 30 + i)), a.clone(), r.clone()))
        let m = middle(Shares.Three(r.clone(), a.clone(), Rc.new(D(n: 40 + i))))
        let k = middle(Shares.Mixed(D(n: 50 + i), Arc.new(D(n: 60 + i)), "y".to_string()))
        let no = last(Shares.Mixed(D(n: 70 + i), a.clone(), "z".to_string()))
        io.println(f"{l.is_some()} {m.is_some()} {k.is_some()} {no.is_some()} {r.strong_count()} {a.strong_count()}")
    }
    io.println(f"{sum} {r.strong_count()} {a.strong_count()}")
}
"#);
    let expected = "-10 -20 -30 -40 -50 -70 true true true false 2 2\n-60 -11 -21 -31 -41 -51 -71 true true true false 2 2\n-61 -12 -22 -32 -42 -52 -72 true true true false 2 2\n-62 6654 1 1\n-2 -1 ";
    check("shares", &src, expected);
}

/// Also of those whose variant stands in values that a field never has.
#[test]
fn sizes_are_the_ones_of_rust() {
    use std::rc::Rc;
    use std::sync::Arc;
    #[allow(dead_code)]
    mod rust {
        pub enum Small { A, B(u8), C(u16) }
        pub enum Gaps { A(u8, u32, u16), B(u64) }
        pub enum Words { A(u32, u64, u8), B(u64, u64), C }
        pub enum Tree { Leaf(i64), Node(Box<Tree>, Box<Tree>), Named(String, Box<Tree>) }
        pub enum Many { Num(f64), Text(String), Pair(u32, u32), Flag(bool), Nothing }
        pub enum Two { A(String, u64), B(u64), C(u32) }
        pub struct Holds { pub on: bool, pub many: Many }
        pub enum Outer { One(Many), Other(u32), None }
        pub enum Wide { A(u128, u8), B }
        pub enum Alone { Only(u32, u8) }
    }
    let src = r#"use std.cell.UnsafeCell
use std.rc.Rc
use std.sync.Arc
enum Small { A, B(u8), C(u16) }
enum Gaps { A(u8, u32, u16), B(u64) }
enum Words { A(u32, u64, u8), B(u64, u64), C }
enum Tree { Leaf(i64), Node(Box[Tree], Box[Tree]), Named(String, Box[Tree]) }
enum Many { Num(f64), Text(String), Pair(u32, u32), Flag(bool), Nothing }
enum Two { A(String, u64), B(u64), C(u32) }
type Holds { on: bool, many: Many }
enum Outer { One(Many), Other(u32), None }
enum Wide { A(u128, u8), B }
enum Alone { Only(u32, u8) }
fn size[T]() -> usize { unsafe { Ptr[T].from_addr(4096).offset(1).addr() - 4096 } }
fn main() {
    let io = BlockingIo.new()
    io.println(f"Small {size[Small]()}")
    io.println(f"Gaps {size[Gaps]()}")
    io.println(f"Words {size[Words]()}")
    io.println(f"Tree {size[Tree]()}")
    io.println(f"Many {size[Many]()}")
    io.println(f"Two {size[Two]()}")
    io.println(f"Outer {size[Outer]()}")
    io.println(f"Wide {size[Wide]()}")
    io.println(f"Alone {size[Alone]()}")
    io.println(f"Option[Holds] {size[Option[Holds]]()}")
    io.println(f"Option[Many] {size[Option[Many]]()}")
    io.println(f"Option[Outer] {size[Option[Outer]]()}")
    io.println(f"Option[u8] {size[Option[u8]]()}")
    io.println(f"Option[u32] {size[Option[u32]]()}")
    io.println(f"Option[u64] {size[Option[u64]]()}")
    io.println(f"Option[f64] {size[Option[f64]]()}")
    io.println(f"Option[bool] {size[Option[bool]]()}")
    io.println(f"Option[char] {size[Option[char]]()}")
    io.println(f"Option[Str] {size[Option[Str]]()}")
    io.println(f"Option[Option[bool]] {size[Option[Option[bool]]]()}")
    io.println(f"Option[Option[u32]] {size[Option[Option[u32]]]()}")
    io.println(f"Option[Box[i64]] {size[Option[Box[i64]]]()}")
    io.println(f"Option[Rc[i64]] {size[Option[Rc[i64]]]()}")
    io.println(f"Option[Arc[i64]] {size[Option[Arc[i64]]]()}")
    io.println(f"Option[UnsafeCell[bool]] {size[Option[UnsafeCell[bool]]]()}")
    io.println(f"Option[String] {size[Option[String]]()}")
    io.println(f"Option[List[i64]] {size[Option[List[i64]]]()}")
    io.println(f"Option[(u32, String)] {size[Option[(u32, String)]]()}")
    io.println(f"Option[Option[String]] {size[Option[Option[String]]]()}")
    io.println(f"Result[u32, String] {size[Result[u32, String]]()}")
    io.println(f"Result[String, String] {size[Result[String, String]]()}")
    io.println(f"Result[bool, char] {size[Result[bool, char]]()}")
    io.println(f"Result[Box[i64], i64] {size[Result[Box[i64], i64]]()}")
}
"#;
    let rust = [
        ("Small", size_of::<rust::Small>()),
        ("Gaps", size_of::<rust::Gaps>()),
        ("Words", size_of::<rust::Words>()),
        ("Tree", size_of::<rust::Tree>()),
        ("Many", size_of::<rust::Many>()),
        ("Two", size_of::<rust::Two>()),
        ("Outer", size_of::<rust::Outer>()),
        ("Wide", size_of::<rust::Wide>()),
        ("Alone", size_of::<rust::Alone>()),
        ("Option[Holds]", size_of::<Option<rust::Holds>>()),
        ("Option[Many]", size_of::<Option<rust::Many>>()),
        ("Option[Outer]", size_of::<Option<rust::Outer>>()),
        ("Option[u8]", size_of::<Option<u8>>()),
        ("Option[u32]", size_of::<Option<u32>>()),
        ("Option[u64]", size_of::<Option<u64>>()),
        ("Option[f64]", size_of::<Option<f64>>()),
        ("Option[bool]", size_of::<Option<bool>>()),
        ("Option[char]", size_of::<Option<char>>()),
        ("Option[Str]", size_of::<Option<&str>>()),
        ("Option[Option[bool]]", size_of::<Option<Option<bool>>>()),
        ("Option[Option[u32]]", size_of::<Option<Option<u32>>>()),
        ("Option[Box[i64]]", size_of::<Option<Box<i64>>>()),
        ("Option[Rc[i64]]", size_of::<Option<Rc<i64>>>()),
        ("Option[Arc[i64]]", size_of::<Option<Arc<i64>>>()),
        ("Option[UnsafeCell[bool]]", size_of::<Option<std::cell::UnsafeCell<bool>>>()),
        ("Option[String]", size_of::<Option<String>>()),
        ("Option[List[i64]]", size_of::<Option<Vec<i64>>>()),
        ("Option[(u32, String)]", size_of::<Option<(u32, String)>>()),
        ("Option[Option[String]]", size_of::<Option<Option<String>>>()),
        ("Result[u32, String]", size_of::<Result<u32, String>>()),
        ("Result[String, String]", size_of::<Result<String, String>>()),
        ("Result[bool, char]", size_of::<Result<bool, char>>()),
        ("Result[Box[i64], i64]", size_of::<Result<Box<i64>, i64>>()),
    ];
    let wanted: String = rust.iter().map(|(name, size)| format!("{name} {size}\n")).collect();
    assert_eq!(run("sizes", src, &[]), wanted);
}
