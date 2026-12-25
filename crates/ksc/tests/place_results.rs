//! Functions that return a place: `-> let T` and `-> inout T`.

use std::process::Command;

/// Builds and runs `src`; returns its output and the optimized LLVM IR.
fn run(tag: &str, src: &str) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("ks_places_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("t.ks");
    let exe_file = dir.join(if cfg!(windows) { "t.exe" } else { "t" });
    std::fs::write(&ks_file, src).unwrap();
    let build = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["build", "--emit-llvm"])
        .arg(&ks_file)
        .arg("-o")
        .arg(&exe_file)
        .output()
        .expect("run ksc build");
    assert!(build.status.success(), "`{tag}`:\n{}", String::from_utf8_lossy(&build.stderr));
    let out = Command::new(&exe_file).output().expect("run program");
    assert!(out.status.success(), "`{tag}`:\n{}", String::from_utf8_lossy(&out.stderr));
    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");
    let _ = std::fs::remove_dir_all(&dir);
    (String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), ir)
}

const PROGRAMS: &[(&str, &str, &str)] = &[
    ("basics", r#"type P { x: i64, name: String, xs: List[i64], t: (i64, i64) }
type W { p: P, n: i64 }
impl P {
    fn x_ref(self) -> let i64 { self.x }
    fn x_mut(inout self) -> inout i64 { self.x }
    fn list(self) -> let List[i64] { self.xs }
    fn list_mut(inout self) -> inout List[i64] { self.xs }
    fn at(inout self, i: usize) -> inout i64 { self.xs[checked i] }
    fn nm(self) -> let String { self.name }
    fn nm_mut(inout self) -> inout String { self.name }
    fn tt(inout self) -> inout (i64, i64) { self.t }
}
impl W {
    fn pm(inout self) -> inout P { self.p }
    fn pr(self) -> let P { self.p }
    fn deep(inout self) -> inout i64 { self.pm().x_mut() }
    fn pick(inout self, c: bool) -> inout i64 {
        if c { return self.n }
        match self.n { 0 => self.p.x, _ => self.n }
    }
}
fn bump(inout x: i64) { x += 100 }
fn add(a: i64, b: i64) -> i64 { a + b }
fn choose(inout a: i64, inout b: i64, f: bool) -> inout i64 { if f { a } else { b } }
fn first(xs: Slice[i64]) -> let i64 { xs[checked 0usize] }
fn firstm(xs: SliceMut[i64]) -> inout i64 { xs[checked 0usize] }
fn main() {
    var io = BlockingIo.new()
    var l = List[i64].new()
    l.push(1)
    l.push(2)
    l.push(3)
    var p = P(x: 1, name: "ab".to_string(), xs: move l, t: (7, 8))
    var w = W(p: move p, n: 5)
    w.pm().x_mut() = 10
    w.pm().x_mut() += 5
    bump(&w.deep())
    io.println(f"{w.pr().x_ref()} {w.p.x}".to_string().as_str())
    w.pm().list_mut().push(9)
    w.pm().at(1usize) *= 7
    w.pm().list_mut()[checked 0usize] = 42
    io.println(f"{w.pr().list().len()} {w.pr().list()[checked 1usize]} {w.p.xs[checked 0usize]}".to_string().as_str())
    w.pm().nm_mut().push_str("cd")
    io.println(w.pr().nm().as_str())
    w.pm().nm_mut() = "new".to_string()
    let c = w.pr().nm().copy()
    io.println(c.as_str())
    w.pm().tt().1 = 80
    io.println(f"{w.p.t.0} {w.p.t.1} {w.pr().t.1}".to_string().as_str())
    w.pick(true) = 0
    w.pick(false) = 77
    io.println(f"{w.p.x} {w.n}".to_string().as_str())
    let y = w.pr().x_ref()
    w.pm().x_mut() = y + w.pr().x_ref()
    io.println(f"{y} {w.p.x} {add(w.pr().x_ref(), w.pr().x_ref())}".to_string().as_str())
    var a = 1
    var b = 2
    choose(&a, &b, false) = 20
    io.println(f"{a} {b}".to_string().as_str())
    var arr = [1, 2, 3]
    io.println(f"{first(arr[..])}".to_string().as_str())
}
"#, "115 115\n4 14 42\nabcd\nnew\n7 80 80\n77 0\n77 154 308\n1 20\n1\n"),
    ("evaluated_once", r#"use std.sync.Mutex
type V { a: i64 }
impl Add for V {
 fn add(self, rhs: V) -> V { V(a: self.a + rhs.a) } }
extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
type D { id: i64 }
impl Drop for D { fn drop(inout self) { show(f"drop {self.id}\n".to_string().as_str()) } }
type C { n: i64, v: i64, vs: V, o: Option[String], d: D, ls: List[V], tup: (i64, V) }
impl C {
    fn m(inout self) -> inout i64 { self.n += 1
        self.v }
    fn vv(inout self) -> inout V { self.n += 1
        self.vs }
    fn oo(inout self) -> inout Option[String] { self.n += 1
        self.o }
    fn dd(inout self) -> inout D { self.n += 1
        self.d }
    fn lss(inout self) -> inout List[V] { self.n += 1
        self.ls }
    fn tt(inout self) -> inout (i64, V) { self.n += 1
        self.tup }
    fn bump(inout self) -> i64 { self.v += 10
        1 }
}
fn gen[T](inout x: T) -> inout T { x }
fn big(inout c: C) -> i64 { c.v = 1000
 1 }
fn tail(m: Mutex[i64]) -> i64 { m.lock().value() }
fn say(io: Io, s: String) { io.println(s.as_str()) }
fn set(inout x: i64, v: i64) { x = v }
fn main() {
    let l = List[V].new()
    var c = C(n: 0, v: 1, vs: V(a: 1), o: Some("hey".to_string()), d: D(id: 1), ls: move l, tup: (1, V(a: 2)))
    c.m() = 5
    say(BlockingIo.new(), f"{c.n} {c.v}".to_string())
    c.m() += 5
    say(BlockingIo.new(), f"{c.n} {c.v}".to_string())
    c.vv() += V(a: 4)
    say(BlockingIo.new(), f"{c.n} {c.vs.a}".to_string())
    c.vv().a += 4
    say(BlockingIo.new(), f"{c.n} {c.vs.a}".to_string())
    match c.oo() { Some(s) => say(BlockingIo.new(), s.copy()), None => {} }
    say(BlockingIo.new(), f"{c.n}".to_string())
    if c.oo().is_some() { say(BlockingIo.new(), f"some {c.n}".to_string()) }
    c.dd() = D(id: 2)
    say(BlockingIo.new(), f"{c.n} {c.d.id}".to_string())
    c.lss().push(V(a: 7))
    c.lss()[checked 0usize].a += 1
    for x in c.lss().iter() { say(BlockingIo.new(), f"it {x.a}".to_string()) }
    for x in c.lss().iter_mut() { x.with_mut(fn(inout e) { e.a = 50 }) }
    say(BlockingIo.new(), f"{c.n} {c.ls[checked 0usize].a}".to_string())
    c.tt().1.a = 9
    say(BlockingIo.new(), f"{c.n} {c.tup.1.a} {c.tt().0}".to_string())
    let r1 = c.bump()
    let r2 = c.m() + c.bump()
    say(BlockingIo.new(), f"{r1} {r2} {c.v}".to_string())
    let r3 = gen[i64](&c.v) + big(&c)
    say(BlockingIo.new(), f"{r3}".to_string())
    let m = Mutex[i64].new(3)
    let t = m.lock().value()
    say(BlockingIo.new(), f"{t} {tail(m)}".to_string())
    let locked = {
        var g = m.lock()
        g.value_mut() += 4
        let gv = g.value()
        set(&g.value_mut(), gv * 2)
        f"{g.value()} {m.try_lock().is_none()}".to_string()
    }
    say(BlockingIo.new(), locked)
    var i = 0
    while c.m() > 990 { c.m() -= 1
 i += 1 }
    say(BlockingIo.new(), f"{i} {c.v}".to_string())
    let f = fn[&c]() { c.m() = 1 }
    f()
    say(BlockingIo.new(), f"{c.v}".to_string())
}
"#, "1 5\n2 10\n3 5\n4 9\nhey\n5\nsome 6\ndrop 1\n7 2\nit 8\n11 50\n12 9 1\n1 21 30\n31\n3 3\n14 true\n10 990\n1\ndrop 2\n"),
    ("value_read_before_later_operands", r#"type H { xs: List[i64] }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn wipe(inout self) -> i64 { self.xs = List[i64].new()
        1 }
}
fn add(a: i64, b: i64) -> i64 { a * 10 + b }
fn main() {
    var l = List[i64].new()
    l.push(5)
    var h = H(xs: move l)
    let q = add(h.at(0usize), h.wipe())
    var m = List[i64].new()
    m.push(6)
    h.xs = move m
    let z = h.at(0usize) + h.wipe()
    BlockingIo.new().println(f"{q} {z}".to_string().as_str())
}
"#, "51 7\n"),
    ("gen", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
type B[T] { v: T, w: T }
impl[T] B[T] { fn g(self) -> let T { self.v }
 fn m(inout self, first: bool) -> inout T { if first { self.v } else { self.w } } }
fn id[T](x: B[T]) -> let T { x.g() }
fn main() { var b = B[String](v: "a".to_string(), w: "b".to_string())
 b.m(false).push_str("zz")
 b.m(true) = "q".to_string()
 say(BlockingIo.new(), f"{b.g().as_str()} {id(b)} {b.w}".to_string())
 var c = B(v: 1, w: 2)
 c.m(true) += id(c)
 say(BlockingIo.new(), f"{c.v} {id(c)}".to_string()) }
"#, "q q bzz\n2 2\n"),
    ("clos", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 { self.xs[checked i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
fn run(f: fn() -> i64) -> i64 { f() }
fn main() { var h = mk()
 let a = run(fn() -> i64 { h.n_ref() + h.l()[checked 2usize] })
 let g = fn[&h](k: i64) { h.n_mut() += k
  h.at(1usize) = k }
 g(4)
 g(5)
 say(BlockingIo.new(), f"{a} {h.n} {h.xs[checked 1usize]}".to_string()) }
"#, "5 12 5\n"),
    ("defer", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
fn main() { var h = mk()
 defer { say(BlockingIo.new(), f"{h.n}".to_string()) }
 for i in 0..3 { defer { h.n_mut() += 1 }
  if i == 1 { continue }
  h.n_mut() += 10 } }
"#, "26\n"),
    ("early", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
fn f(inout h: H, c: bool) -> Option[i64] { defer { h.n_mut() += 1 }
 if c { return Some(h.n_ref()) }
 None }
fn main() { var h = mk()
 let a = f(&h, true).unwrap()
 let b = f(&h, false).is_none()
 say(BlockingIo.new(), f"{a} {b} {h.n}".to_string()) }
"#, "3 true 5\n"),
    ("loopit", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
type O { h: H }
impl O { fn hr(self) -> let H { self.h } }
fn main() { let o = O(h: mk())
 var t = 0
 for x in o.hr().xs.iter() { t += x }
 for x in o.hr().xs[checked 2usize..] { t += x }
 say(BlockingIo.new(), f"{t}".to_string()) }
"#, "55\n"),
    ("slices", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
fn sum(s: Slice[i64]) -> i64 { var t = 0
 for x in s { t += x }
 t }
fn main() { var h = mk()
 let a = sum(h.l()[checked 1usize..4usize])
 let b = sum(h.l().as_slice())
 h.lm()[checked 0usize] = 100
 let v = h.sr().as_str()
 say(BlockingIo.new(), f"{a} {b} {h.xs[checked 0usize]} {v}".to_string())
 for i in 0usize..h.l().len() { h.lm()[checked i] = 1 }
 say(BlockingIo.new(), f"{sum(h.l()[..])}".to_string()) }
"#, "6 28 100 abc\n8\n"),
    ("soa", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
@soa type Q { a: i64, b: f64 }
type S { q: List[Q] }
impl S { fn a(inout self, i: usize) -> inout i64 requires i < self.q.len() { self.q[i].a } }
fn main() { var l = List[Q].new()
 l.push(Q(a: 1, b: 2.0))
 var s = S(q: move l)
 s.a(0usize) = 9
 s.a(0usize) += 1
 say(BlockingIo.new(), f"{s.q[0usize].a} {s.a(0usize)}".to_string()) }
"#, "10 10\n"),
    ("swap", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
fn sw(inout a: List[i64], inout b: List[i64], i: usize) -> i64 requires i < a.len() && a.len() <= b.len() { let old = a[i] + b[i]
 two(&a, &b)
 old + a[checked i] * 10 + b[checked i] * 100 }
fn whole(inout a: List[i64]) -> inout List[i64] { a }
fn two(inout a: List[i64], inout b: List[i64]) { whole(&a)[checked 0usize] = 7
 var t = List[i64].new()
 t.push(3)
 whole(&b) = move t }
fn main() { var a = List[i64].new()
 a.push(1)
 var b = List[i64].new()
 b.push(2)
 say(BlockingIo.new(), f"{sw(&a, &b, 0usize)}".to_string()) }
"#, "373\n"),
    ("matchlet", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
fn pickm(m: Option[i64], inout d: i64) -> inout i64 { match m { Some(v) => { d = v
   d } , None => d } }
fn main() { var d = 1
 pickm(Some(4), &d) += 1
 say(BlockingIo.new(), f"{d}".to_string()) }
"#, "5\n"),
    ("unwrapm", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
type O { o: Option[String], r: (String, i64) }
impl O { fn oo(self) -> let Option[String] { self.o }
 fn rr(inout self) -> inout (String, i64) { self.r } }
fn main() { var o = O(o: Some("hi".to_string()), r: ("t".to_string(), 1))
 let n = match o.oo() { Some(s) => s.byte_len(), None => 0usize }
 o.rr().0.push_str("u")
 o.rr().1 = 5
 say(BlockingIo.new(), f"{n} {o.r.0} {o.rr().1}".to_string()) }
"#, "2 tu 5\n"),
    ("parr", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
fn main() { let h = mk()
 var out = [0, 0, 0, 0]
 par for i in 0usize..4usize { out[i] = h.n_ref() + h.l()[checked i] }
 say(BlockingIo.new(), f"{out[3usize]}".to_string()) }
"#, "6\n"),
    ("region", r#"use std.mem.RegionBox
type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
type N { v: i64 }
type HB { x: i64 }
fn main() { var h = mk()
 region r { var b = r.alloc(N(v: 4))
  h.n_mut() = b.with_ref(fn(x) -> i64 { x.v })
  h.n_mut() += pick(b) }
 say(BlockingIo.new(), f"{h.n}".to_string()) }
fn pick(b: RegionBox[N]) -> i64 { b.with_ref(fn(x) -> i64 { x.v }) }
"#, "8\n"),
    ("eqs", r#"type H { xs: List[i64], n: i64, s: String }
impl H {
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
    fn n_ref(self) -> let i64 { self.n }
    fn n_mut(inout self) -> inout i64 { self.n }
    fn l(self) -> let List[i64] { self.xs }
    fn lm(inout self) -> inout List[i64] { self.xs }
    fn sr(self) -> let String { self.s }
}
fn mk() -> H { var l = List[i64].new()
 for i in 0..8 { l.push(i) }
 H(xs: move l, n: 3, s: "abc".to_string()) }
fn say(io: Io, s: String) { io.println(s.as_str()) }
fn main() { let h = mk()
 let a = h.sr() == h.sr()
 let b = -h.n_ref()
 let c = h.n_ref().to_f64()
 let t = (h.n_ref(), h.n_ref())
 let r = [h.n_ref(), 2]
 say(BlockingIo.new(), f"{a} {b} {c} {t.1} {r[0usize]}".to_string()) }
"#, "true -3 3 3 3\n"),
];

#[test]
fn place_results_run() {
    for (tag, src, expected) in PROGRAMS {
        assert_eq!(run(tag, src).0, *expected, "`{tag}`");
    }
}

const TYPES: &str = r#"
type P { x: i64, name: String }
impl P {
    fn xr(self) -> let i64 { self.x }
    fn xm(inout self) -> inout i64 { self.x }
    fn nr(self) -> let String { self.name }
    fn nm(inout self) -> inout String { self.name }
}
type L { xs: List[i64] }
impl L {
    fn l(self) -> let List[i64] { self.xs }
    fn at(inout self, i: usize) -> inout i64 requires i < self.xs.len() { self.xs[i] }
}
@soa type Q { a: i64, b: f64 }
trait T { fn t(self) -> i64 }
type O { o: Option[String] }
impl O { fn oo(self) -> let Option[String] { self.o } }
fn two(inout a: i64, inout b: i64) { a = b }
fn eat(move s: String) {}
fn mk() -> P { P(x: 1, name: "a".to_string()) }
"#;

#[test]
fn place_results_are_checked() {
    let cases = [
        // Bodies that do not end in a place of a parameter.
        ("E0024", r##"fn f() -> let i64 { let a = 1
 a }"##),
        ("E0024", r##"fn f() -> let String { let a = "x".to_string()
 a }"##),
        ("E0024", r##"fn f(move p: P) -> let i64 { p.x }"##),
        ("E0024", r##"fn f(p: i64) -> let i64 { p }"##),
        ("E0024", r##"fn f(move p: i64) -> let i64 { p }"##),
        ("E0024", r##"fn f(p: Str) -> let Str { p }"##),
        ("E0024", r##"fn f() -> let i64 { mk().xr() }"##),
        ("E0024", r##"fn f(p: P) -> let i64 { p.x + 1 }"##),
        ("E0024", r##"fn f(p: P) -> let i64 { return 3 }"##),
        ("E0024", r##"fn f(c: bool, p: P) -> let i64 { let q = mk()
 if c { p.x } else { q.x } }"##),
        ("E0024", r##"fn f(m: Option[i64], p: P) -> let i64 { match m { Some(v) => v, None => p.x } }"##),
        ("E0037", r##"fn f(inout l: List[Q]) -> inout Q { l[0usize] }"##),
        ("E0006", r##"fn f(p: P) -> let i32 { p.x }"##),
        ("E0041", r##"fn f(inout p: P) -> inout i64 { defer { p.x = 9 }
 p.x }"##),
        // Read-only storage.
        ("E0008", r##"fn f(p: P) -> inout i64 { p.x }"##),
        ("E0008", r##"fn f(inout p: P) -> inout i64 { p.xr() }"##),
        ("E0006", r##"fn f(p: Slice[i64]) -> inout i64 { p[0usize] }"##),
        ("E0008", r##"fn main() { var p = mk()
 p.xr() = 3 }"##),
        ("E0008", r##"fn main() { let p = mk()
 p.xm() = 3 }"##),
        ("E0008", r##"fn main() { var p = mk()
 var y = 1
 two(&p.xr(), &y) }"##),
        ("E0008", r##"fn main() { var p = mk()
 p.nr().push_str("x") }"##),
        ("E0006", r##"fn f(s: Slice[P]) { var t = s
 t[0usize].x = 1 }"##),
        ("E0006", r##"fn f(s: Slice[P]) { var t = s
 var y = 1
 two(&t[0usize].x, &y) }"##),
        ("E0006", r##"fn f(s: Slice[P]) { var t = s
 t[0usize].name.push_str("x") }"##),
        // A place cannot be stored or moved out of.
        ("E0011", r##"fn main() { let p = mk()
 let s = p.nr() }"##),
        ("E0011", r##"fn main() { let p = mk()
 let s = move p.nr() }"##),
        ("E0011", r##"fn main() { let p = mk()
 eat(p.nr()) }"##),
        ("E0011", r##"fn main() { let p = mk()
 eat(move p.nr()) }"##),
        ("E0011", r##"fn main() { let p = mk()
 let q = P(x: 1, name: p.nr()) }"##),
        ("E0011", r##"fn main() { let o = O(o: None)
 let s = o.oo().unwrap() }"##),
        ("E0002", r##"type S { a: let i64 }"##),
        ("E0002", r##"fn main() { let a: let i64 = 1 }"##),
        ("E0002", r##"fn f(a: Option[let i64]) {}"##),
        // Uses after a change.
        ("E0041", r##"fn main() { var p = mk()
 let v = p.nr().as_str()
 p.name = "zz".to_string()
 let n = v.byte_len() }"##),
        ("E0041", r##"fn main() { let v = mk().nr().as_str()
 let n = v.byte_len() }"##),
        ("E0041", r##"fn main() { var p = mk()
 two(&p.xm(), &p.xm()) }"##),
        ("E0010", r##"fn main() { var p = mk()
 two(&p.xm(), &p.x) }"##),
        ("E0041", r##"fn set(inout a: i64, b: i64) { a = b }
fn main() { var p = mk()
 set(&p.xm(), p.xr()) }"##),
        ("E0041", r##"fn main() { var l = L(xs: List[i64].new())
 for x in l.l().iter() { l.at(0usize) += x } }"##),
        ("E0041", r##"type H { xs: List[Str] }
impl H { fn first(inout self) -> inout Str { self.xs[0usize] } }
fn main() { var a = List[Str].new()
 a.push("q")
 var h = H(xs: move a)
 if true { let s = "x".to_string()
 h.first() = s.as_str() }
 let n = h.xs[0usize].byte_len() }"##),
        ("E0034", r##"fn main() { var l = L(xs: List[i64].new())
 par for i in 0usize..8usize { l.at(i) = 1 } }"##),
        // Where a function that returns a place is not allowed.
        ("E0024", r##"fn g(p: P) -> let i64 { p.x }
fn main() { let h = g }"##),
        ("E0002", r##"fn main() { let h = fn(p: P) -> let i64 { p.x } }"##),
        ("E0002", r##"trait U { fn f(self) -> let i64 }"##),
        ("E0024", r##"impl T for P { fn t(self) -> let i64 { self.x } }"##),
        ("E0032", r##"@export("zz") fn f(p: *i64) -> let i64 { 1 }"##),
        ("E0006", r##"@test fn f() -> let i64 { 1 }"##),
        ("E0029", r##"comptime let K: i64 = mk2(L2(a: 3))
type L2 { a: i64 }
fn mk2(c: L2) -> let i64 { c.a }
fn main() { let k = K }"##),
        ("E0036", r##"fn main() { let p = mk()
 var out = [0, 0, 0, 0]
 vector for i in 0usize..4usize { out[i] = p.xr() } }"##),
    ];
    for (code, body) in cases {
        let src = format!("{TYPES}{body}\n");
        let result = match ks_syntax::parse(&src) {
            Err(e) => Err((e.code, e.message)),
            Ok(ast) => ks_sema::check_module(&ast).map(|_| ()).map_err(|e| (e.code, e.message)),
        };
        match result {
            Ok(()) => panic!("accepted:\n{body}"),
            Err((got, msg)) => assert_eq!(got, code, "{msg}\n{body}"),
        }
    }
}

const WAIT: &str = r#"
use std.sync.Condvar
use std.sync.Mutex
use std.thread.thread_scope
@cold fn wait_for(m: Mutex[i64], cv: Condvar, want: i64) -> i64 {
    var g = m.lock()
    while g.value() < want { cv.wait[i64](&g) }
    g.value()
}
fn main() {
    let m = Mutex[i64].new(0)
    let cv = Condvar.new()
    thread_scope(fn(s) {
        s.spawn(fn() {
            var i = 0
            while i < 1000 {
                var g = m.lock()
                g.value_mut() += 1
                i += 1
            }
            cv.notify_all()
        })
        let r = wait_for(m, cv, 1000)
        BlockingIo.new().println(f"{r}".to_string().as_str())
    })
}
"#;

/// `wait` lets other threads change the value, so it must be loaded again afterwards.
#[test]
fn value_is_reloaded_after_wait() {
    let (out, ir) = run("wait", WAIT);
    assert_eq!(out, "1000\n");
    let start = ir.find("@wait_for(").expect("wait_for is not inlined");
    let start = ir[..start].rfind("define ").unwrap();
    let body = &ir[start..start + ir[start..].find("\n}").unwrap()];
    // The last call that takes the lock again belongs to `wait`.
    let relock = body.rfind("@__ks_mutex_lock_contended").expect("no lock call");
    let after = &body[relock..];
    let compare = after.find("icmp slt i64").expect("no comparison after `wait`");
    assert!(after[..compare].contains("load i64, ptr"), "not reloaded after `wait`:\n{body}");
}
