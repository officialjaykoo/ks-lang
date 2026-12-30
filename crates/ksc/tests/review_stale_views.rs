//! Views used after the value they borrow from changed (E0041), and in-place accesses
//! (`get_mut`, `with_mut`, ...) whose closure can change the container itself (E0040, E0041).

const PRELUDE: &str = r#"
use std.mem.Pool
use std.rc.Rc
use std.sync.Arc
use std.sync.Mutex
use std.sync.RwLock
type S { a: List[i64], b: List[i64], n: i64 }
type Named { name: String, n: i64 }
fn list() -> List[i64] { List[i64].filled(8usize, 1) }
fn sum(xs: Slice[i64]) -> i64 { xs.iter().sum() }
fn grow(inout xs: List[i64]) { xs.push(1) }
fn eat(move xs: List[i64]) {}
"#;

fn check(src: &str) -> Result<(), (String, String)> {
    let ast = ks_syntax::parse(&format!("{PRELUDE}{src}")).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
    ks_sema::check_module(&ast)
        .map(|_| ())
        .map_err(|e| (e.code.to_string(), e.message))
}

/// Each case is the body of `main`.
fn expect_code(code: &str, cases: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (name, body) in cases {
        match check(&format!("fn main() {{\n{body}\n}}")) {
            Err((c, _)) if c == code => {}
            other => wrong.push(format!("`{name}`: expected {code}, got {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn expect_ok(cases: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (name, body) in cases {
        if let Err(e) = check(&format!("fn main() {{\n{body}\n}}")) {
            wrong.push(format!("`{name}` must compile, got {e:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn rejects_view_used_after_its_source_changed() {
    expect_code("E0041", &[
        ("method", "var xs = list()\nlet s = xs[0usize..2usize]\nxs.push(1)\nlet _ = s[0usize]"),
        ("closure that reads the source", "var xs = list()\nlet f = fn() -> usize { xs.len() }\nlet _ = f()\nxs.push(1)\nlet _ = f()"),
        ("closure used after an access", "var rc = Rc[i64].new(1)\nlet f = fn[&rc]() { rc = Rc[i64].new(2) }\nf()\nlet _ = rc.get_mut(fn(inout v) { v += 1 })\nf()"),
        ("replaced", "var xs = list()\nlet s = xs[0usize..2usize]\nxs = list()\nlet _ = s[0usize]"),
        ("element", "var xs = list()\nlet s = xs[0usize..2usize]\nxs[0usize] = 5\nlet _ = s[0usize]"),
        ("`&` argument", "var xs = list()\nlet s = xs[0usize..2usize]\ngrow(&xs)\nlet _ = sum(s)"),
        ("moved", "var xs = list()\nlet s = xs[0usize..2usize]\neat(move xs)\nlet _ = sum(s)"),
        ("array", "var xs = [1, 2, 3]\nlet s = xs[0usize..2usize]\nxs = [4, 5, 6]\nlet _ = s[0usize]"),
        ("closure call", "var xs = list()\nlet s = xs[0usize..2usize]\nlet f = fn[&xs]() { xs.push(1) }\nf()\nlet _ = s[0usize]"),
        ("field", "var v = S(a: list(), b: list(), n: 0)\nlet s = v.a[0usize..2usize]\nv.a.push(1)\nlet _ = s[0usize]"),
        ("whole struct", "var v = S(a: list(), b: list(), n: 0)\nlet s = v.a[0usize..2usize]\nv = S(a: list(), b: list(), n: 0)\nlet _ = s[0usize]"),
        ("slice of a slice", "var xs = list()\nlet s = xs[0usize..4usize]\nlet t = s[0usize..2usize]\nxs.push(1)\nlet _ = t[0usize]"),
        ("as_slice", "var xs = list()\nlet s = xs.as_slice()\nxs.push(1)\nlet _ = s.len()"),
        ("iterator", "var xs = list()\nvar it = xs.iter()\nxs.push(1)\nlet _ = it.next()"),
        ("string view", "var t = \"abc\".to_string()\nlet s = t.as_str()\nt.push_str(\"d\")\nlet _ = s.is_empty()"),
        ("held in a tuple", "var xs = list()\nlet p = (xs[0usize..2usize], 1)\nxs.push(1)\nlet _ = p.0[0usize]"),
        ("held in a closure", "var xs = list()\nlet s = xs[0usize..2usize]\nlet f = fn() -> i64 { s[0usize] }\nxs.push(1)\nlet _ = f()"),
        ("captured after the change", "var xs = list()\nlet s = xs[0usize..2usize]\nxs.push(1)\nlet f = fn() -> i64 { s[0usize] }"),
        ("write through a stale view", "var xs = list()\nvar s = xs.as_slice_mut()\nxs.push(1)\ns[0usize] = 1"),
    ]);
}

#[test]
fn rejects_stale_view_across_control_flow() {
    expect_code("E0041", &[
        ("one branch", "var xs = list()\nlet s = xs[0usize..2usize]\nif xs.len() > 3usize { xs.push(1) }\nlet _ = s[0usize]"),
        ("else branch", "var xs = list()\nlet s = xs[0usize..2usize]\nif xs.len() > 3usize { } else { xs.push(1) }\nlet _ = s[0usize]"),
        ("match arm", "var xs = list()\nlet s = xs[0usize..2usize]\nlet n = xs.len()\nmatch n {\n    8 => { xs.push(1) },\n    _ => {},\n}\nlet _ = s[0usize]"),
        ("short circuit", "var xs = list()\nlet s = xs[0usize..2usize]\nlet b = xs.len() > 1usize && xs.pop().is_some()\nlet _ = s[0usize]"),
        ("previous iteration", "var xs = list()\nlet s = xs[0usize..2usize]\nfor i in 0..3 {\n    let _ = s[0usize]\n    xs.push(1)\n}"),
        ("while condition", "var xs = list()\nlet s = xs[0usize..2usize]\nwhile s[0usize] > 0 { xs.push(1) }"),
        ("after a break", "var xs = list()\nlet s = xs[0usize..2usize]\nloop {\n    xs.push(1)\n    break\n}\nlet _ = s[0usize]"),
        ("after a continue", "var xs = list()\nlet s = xs[0usize..2usize]\nvar i = 0\nwhile i < 3 {\n    i += 1\n    if i == 1 {\n        xs.push(1)\n        continue\n    }\n    let _ = s[0usize]\n}"),
        ("loop over a local slice", "var xs = list()\nlet s = xs[0usize..2usize]\nfor v in s { xs.push(v) }"),
        ("loop over a local iterator", "var xs = list()\nlet it = xs.iter()\nfor v in it { xs.push(v) }"),
        ("element of a slice loop", "var ns = List[String].new()\nns.push(\"a\".to_string())\nlet s = ns[0usize..1usize]\nfor v in s {\n    ns.push(\"b\".to_string())\n    let _ = v.is_empty()\n    break\n}"),
        ("payload of a sliced element", "var ns = List[Option[String]].new()\nns.push(Some(\"a\".to_string()))\nlet s = ns[0usize..1usize]\nmatch s[0usize] {\n    Some(v) => {\n        ns.push(None)\n        let _ = v.is_empty()\n    },\n    None => {},\n}"),
        ("defer", "var xs = list()\nlet s = xs[0usize..2usize]\ndefer { let _ = s[0usize] }\nxs.push(1)"),
        ("inside a closure body", "var xs = list()\nlet f = fn[&xs]() -> i64 {\n    let s = xs[0usize..2usize]\n    xs.push(1)\n    s[0usize]\n}\nlet _ = f()"),
    ]);
}

#[test]
fn accepts_views_that_are_still_valid() {
    expect_ok(&[
        ("change without later use", "var xs = list()\nlet s = xs[0usize..2usize]\nlet _ = s[0usize]\nxs.push(1)"),
        ("scalar read before the change", "var xs = list()\nlet s = xs[0usize..2usize]\nlet v = s[0usize]\nxs.push(v)\nxs.push(v)"),
        ("made again", "var xs = list()\nvar s = xs[0usize..2usize]\nxs.push(1)\ns = xs[0usize..3usize]\nlet _ = s[0usize]"),
        ("made again under the same name", "var xs = list()\nlet s = xs[0usize..2usize]\nxs.push(1)\nlet s = xs[0usize..3usize]\nlet _ = s[0usize]"),
        ("made in each iteration", "var xs = list()\nfor i in 0..3 {\n    let s = xs[0usize..2usize]\n    let v = s[0usize]\n    xs.push(v)\n}"),
        ("re-made at the end of each iteration", "var xs = list()\nvar s = xs[0usize..2usize]\nwhile s.len() < 6usize {\n    xs.push(s[0usize])\n    s = xs[0usize..xs.len() - 5usize]\n}"),
        ("change in a returning branch", "var xs = list()\nlet s = xs[0usize..2usize]\nif s[0usize] > 3 {\n    xs.push(1)\n    return\n}\nlet _ = s[0usize]"),
        ("change right before a break", "var xs = list()\nlet s = xs[0usize..2usize]\nfor v in s {\n    if v > 0 {\n        xs.push(v)\n        break\n    }\n}"),
        ("change of another value", "var xs = list()\nvar ys = list()\nlet s = xs[0usize..2usize]\nfor v in s { ys.push(v) }\nlet _ = s[0usize]"),
        ("change of another field", "var v = S(a: list(), b: list(), n: 0)\nlet s = v.a[0usize..2usize]\nv.n += 1\nv.b.push(1)\nlet _ = s[0usize]"),
        ("closure made again after the change", "var xs = list()\nlet f = fn() -> usize { xs.len() }\nlet _ = f()\nxs.push(1)\nlet g = fn() -> usize { xs.len() }\nlet _ = g()"),
        ("copied data", "var xs = list()\nlet s = xs[0usize..2usize].iter().collect[List[i64]]()\nxs.push(1)\nlet _ = s[0usize]"),
        ("items of an iterator", "let t = \"a b\".to_string()\nvar it = t.as_str().split(\" \")\nlet a = it.next()\nlet b = it.next()\nlet _ = a.is_some() && b.is_some()"),
        ("counting iterator", "var xs = list()\nvar n = 0\nlet _ = xs.iter().map(fn[&n](v: i64) -> i64 {\n    n += 1\n    v\n}).sum()\nxs.push(n)"),
        ("writes through a mutable view", "var xs = list()\nvar s = xs.as_slice_mut()\ns[0usize] = 1\ns[1usize] = s[0usize] + 1\nlet _ = s[0usize]"),
        ("region slices", "region r {\n    var a = r.alloc_slice(4usize, 0)\n    var b = r.alloc_slice(4usize, 0)\n    a[0usize] = 1\n    b[0usize] = a[0usize]\n}"),
    ]);
}

#[test]
fn rejects_in_place_access_that_can_change_its_container() {
    expect_code("E0040", &[
        ("Rc.with_ref", "var rc = Rc[String].new(\"a\".to_string())\nlet f = fn[&rc]() { rc = Rc[String].new(\"b\".to_string()) }\nlet _ = rc.with_ref(fn(v) -> bool { f()\nv.is_empty() })"),
        ("Pool.with_ref", "var p = Pool[i64].new()\nlet h = p.insert(1)\nlet f = fn[&p]() { let _ = p.insert(2) }\nlet _ = p.with_ref(h, fn(v) -> i64 { f()\nv })"),
    ]);
    // The access changes what the closure captured, so the closure has already ended.
    expect_code("E0041", &[
        ("Rc.get_mut", "var rc = Rc[i64].new(1)\nlet f = fn[&rc]() { rc = Rc[i64].new(2) }\nlet _ = rc.get_mut(fn(inout v) { f()\nv += 1 })"),
        ("Rc.make_mut", "var rc = Rc[i64].new(1)\nlet f = fn[&rc]() { rc = Rc[i64].new(2) }\nrc.make_mut(fn(inout v) { f()\nv += 1 })"),
        ("Arc.get_mut", "var a = Arc[i64].new(1)\nlet f = fn[&a]() { a = Arc[i64].new(2) }\nlet _ = a.get_mut(fn(inout v) { f()\nv += 1 })"),
        ("Arc.make_mut", "var a = Arc[i64].new(1)\nlet f = fn[&a]() { a = Arc[i64].new(2) }\na.make_mut(fn(inout v) { f()\nv += 1 })"),
        ("Pool.with_mut", "var p = Pool[i64].new()\nlet h = p.insert(1)\nlet f = fn[&p]() { let _ = p.insert(2) }\nlet _ = p.with_mut(h, fn(inout v) { f()\nv += 1 })"),
        ("MutexGuard.value_mut", "let m = Mutex[i64].new(1)\nvar g = m.lock()\nlet f = fn[&g](inout v: i64) { g.value_mut() = 2\nv += 1 }\nf(&g.value_mut())"),
        ("RwLockWriteGuard.value_mut", "let m = RwLock[i64].new(1)\nvar g = m.write()\nlet f = fn[&g](inout v: i64) { g.value_mut() = 2\nv += 1 }\nf(&g.value_mut())"),
        ("RegionBox.with_mut", "region r {\n    var b = r.alloc(1)\n    let f = fn[&b]() { b.with_mut(fn(inout v) { v += 1 }) }\n    b.with_mut(fn(inout v) { f()\nv += 1 })\n}"),
        ("through another closure", "var rc = Rc[i64].new(1)\nlet f = fn[&rc]() { rc = Rc[i64].new(2) }\nlet g = fn() { f() }\nlet _ = rc.get_mut(fn(inout v) { g()\nv += 1 })"),
    ]);
}

#[test]
fn rejects_element_access_that_can_change_the_list() {
    let r = check(
        "fn main() {\nvar xs = List[Named].new()\nlet f = fn[&xs]() { let _ = xs.pop() }\nfor m in xs.iter_mut() {\n    m.with_mut(fn(inout v) { f()\nv.n += 1 })\n    break\n}\n}",
    );
    assert!(matches!(&r, Err((c, _)) if c == "E0041"), "{r:?}");
}

#[test]
fn accepts_in_place_access_with_unrelated_closures() {
    expect_ok(&[
        ("closure changes another value", "var rc = Rc[i64].new(1)\nvar n = 0\nlet f = fn[&n]() { n += 1 }\nlet _ = rc.get_mut(fn(inout v) { f()\nv += 1 })\nrc.make_mut(fn(inout v) { f()\nv += 1 })"),
        ("pool", "var p = Pool[i64].new()\nlet h = p.insert(1)\nvar n = 0\nlet f = fn[&n]() { n += 1 }\nlet _ = p.with_mut(h, fn(inout v) { f()\nv += 1 })"),
        ("guard", "let m = Mutex[i64].new(1)\nvar g = m.lock()\nvar n = 0\nlet f = fn[&n](inout v: i64) { n += 1\nv += 1 }\nf(&g.value_mut())"),
        ("region allocation inside the access", "region r {\n    var b = r.alloc(1)\n    let f = fn[&r]() -> i64 {\n        let t = r.alloc(2)\n        t.value()\n    }\n    b.with_mut(fn(inout v) { v += f() })\n}"),
        ("closure used before the access", "var rc = Rc[i64].new(1)\nlet f = fn[&rc]() { rc = Rc[i64].new(2) }\nf()\nlet _ = rc.get_mut(fn(inout v) { v += 1 })"),
    ]);
}

#[test]
fn a_drop_in_a_block_without_a_result_is_reported_at_its_variable() {
    let src = format!(
        "{PRELUDE}type Watch {{ on: Str }}\nimpl Drop for Watch {{ fn drop(inout self) {{}} }}\nfn main() {{\nvar t = \"a\".to_string()\nif t.is_empty() {{\nlet w = Watch(on: t.as_str())\nt = \"b\".to_string()\n}}\n}}"
    );
    let e = ks_sema::check_module(&ks_syntax::parse(&src).unwrap()).map(|_| ()).unwrap_err();
    assert_eq!((e.code.to_string().as_str(), &src[e.span.start as usize..e.span.end as usize]), ("E0041", "Watch(on: t.as_str())"));
}
