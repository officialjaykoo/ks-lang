//! A closure that is passed to another function may not store a view of its parameters in anything
//! it captured (E0026). In return, calling a closure parameter leaves no borrow in it.

#[path = "support/check.rs"]
mod support;

const PRELUDE: &str = r#"
use std.mem.Pool
use std.rc.Rc
type Named { name: Str, n: i64 }
fn text() -> String { "a string that is long enough for the heap".to_string() }
fn texts() -> List[String] {
    var xs = List[String].new()
    xs.push(text())
    xs.push(text())
    xs
}
fn once(kh: fn(String)) {
    let k = text()
    kh(k)
}
fn temp(kh: fn(Str)) { kh(text().as_str()) }
fn clears(inout xs: List[String], kh: fn(String)) {
    for x in xs {
        kh(x)
    }
    xs.clear()
}
fn overwrites(inout xs: List[String], kh: fn(String)) {
    for i in 0..xs.len() {
        kh(xs[i])
        xs[i] = text()
    }
}
fn slices(kh: fn(Slice[i64])) {
    let xs = List[i64].filled(8usize, 1)
    kh(xs.as_slice())
}
fn passes(kh: fn(String)) { once(kh) }
fn wraps(kh: fn(String)) { once(fn(x: String) { kh(x) }) }
fn each(xs: List[String], kh: fn(String)) {
    for x in xs {
        kh(x)
    }
}
fn save(inout names: List[Str], s: Str) { names.push(move s) }
fn same(s: Str) -> Str { s }
fn both(xs: List[String], s: Str) -> usize { if s.is_empty() { 0usize } else { xs.len() + 1usize } }
fn change(inout xs: List[String], s: Str) { if !s.is_empty() { xs.clear() } }
fn gives_back(kh: fn(Str) -> Str) {
    let r = kh("x")
    let _ = kh(r)
}
fn pick(xs: List[String], kh: fn(String) -> Str) -> Str requires 0usize < xs.len() { kh(xs[0usize]) }
fn sum_loop(kh: fn(String) -> u64) -> u64 {
    var sum = 0u64
    for i in 0..2 {
        let k = f"{i}".to_string()
        sum += kh(k)
    }
    sum
}
fn changes(kh: fn(String)) {
    var k = text()
    kh(k)
    k.push_str("b")
    kh(k)
}
fn nested(kh: fn(String)) {
    for i in 0..2 {
        let k = text()
        passes(fn(x: String) { kh(k) })
    }
}
"#;

fn check(src: &str) -> Result<(), (String, String)> {
    let src = format!("{PRELUDE}{src}");
    support::check(&src).map_err(|e| (e.code, e.message))
}

fn check_main(body: &str) -> Result<(), (String, String)> {
    check(&format!("fn main() {{\n{body}\n}}"))
}

#[test]
fn rejects_a_passed_closure_that_keeps_a_view_of_its_parameter() {
    let cases = [
        ("local value", "var saved: Str = \"\"\nonce(fn[&saved](x: String) { saved = x.as_str() })\nlet _ = saved.is_empty()"),
        ("temporary argument", "var saved: Str = \"\"\ntemp(fn[&saved](x: Str) { saved = x })\nlet _ = saved.is_empty()"),
        ("source is cleared", "var xs = texts()\nvar saved: Str = \"\"\nclears(&xs, fn[&saved](x: String) { saved = x.as_str() })\nlet _ = saved.is_empty()"),
        ("elements are overwritten", "var xs = texts()\nvar saved: Str = \"\"\noverwrites(&xs, fn[&saved](x: String) { saved = x.as_str() })\nlet _ = saved.is_empty()"),
        ("Map.update", "var m = Map[u64, String].new()\nlet _ = m.insert(1u64, text())\nvar saved: Str = \"\"\nm.update(1u64, text(), fn[&saved](s: String) -> String {\n saved = s.as_str()\n text()\n})\nlet _ = saved.is_empty()"),
        ("list", "var names = List[Str].new()\nonce(fn[&names](x: String) { names.push(x.as_str()) })\nlet _ = names.len()"),
        ("option", "var o: Option[Str] = None\nonce(fn[&o](x: String) { o = Some(x.as_str()) })\nlet _ = o.is_some()"),
        ("field", "var o = Named(name: \"\", n: 1)\nonce(fn[&o](x: String) { o.name = x.as_str() })\nlet _ = o.name.is_empty()"),
        ("slice", "let base = List[i64].new()\nvar o = base.as_slice()\nslices(fn[&o](x: Slice[i64]) { o = x })\nlet _ = o.len()"),
        ("part of a slice", "let base = List[i64].new()\nvar o = base.as_slice()\nslices(fn[&o](x: Slice[i64]) { o = x[0usize..x.len()] })\nlet _ = o.len()"),
        ("helper", "var names = List[Str].new()\nonce(fn[&names](x: String) { save(&names, x.as_str()) })\nlet _ = names.len()"),
        ("captured closure", "var names = List[Str].new()\nlet put = fn[&names](s: Str) { names.push(move s) }\nonce(fn(x: String) { put(x.as_str()) })\nlet _ = names.len()"),
        ("trim", "var saved: Str = \"\"\nonce(fn[&saved](x: String) { saved = x.as_str().trim() })\nlet _ = saved.is_empty()"),
        ("call result", "var saved: Str = \"\"\nonce(fn[&saved](x: String) { saved = same(x.as_str()) })\nlet _ = saved.is_empty()"),
        ("variable", "var saved: Str = \"\"\nlet g = fn[&saved](x: String) { saved = x.as_str() }\nonce(g)\nlet _ = saved.is_empty()"),
        ("passed on", "var saved: Str = \"\"\npasses(fn[&saved](x: String) { saved = x.as_str() })\nlet _ = saved.is_empty()"),
        ("called by another closure", "var saved: Str = \"\"\nwraps(fn[&saved](x: String) { saved = x.as_str() })\nlet _ = saved.is_empty()"),
        ("nested closure", "var saved: Str = \"\"\nonce(fn[&saved](x: String) {\n let y = x.as_str()\n temp(fn[&saved](z: Str) { saved = y })\n})\nlet _ = saved.is_empty()"),
        ("elements", "let xs = texts()\nvar saved: Str = \"\"\neach(xs, fn[&saved](x: String) { saved = x.as_str() })\nlet _ = saved.is_empty()"),
        ("iter map", "let xs = texts()\nvar saved: Str = \"\"\nlet n: usize = xs.iter().map(fn[&saved](x: String) -> usize {\n saved = x.as_str()\n 1usize\n}).sum()\nlet _ = n\nlet _ = saved.is_empty()"),
        ("in-place access", "var c = Rc[String].new(text())\nvar saved: Str = \"\"\nlet _ = c.get_mut(fn[&saved](inout v) { saved = v.as_str() })\nlet _ = saved.is_empty()"),
        ("pool", "var p = Pool[List[Str]].new()\nlet h = p.insert(List[Str].new())\nonce(fn[&p](x: String) { let _ = p.with_mut(h, fn(inout v) { v.push(x.as_str()) }) })\nlet _ = p.with_ref(h, fn(v) => v.len())"),
        ("map key", "var m = Map[Str, i64].new()\nonce(fn[&m](x: String) { let _ = m.insert(x.as_str(), 2) })\nlet _ = m.len()"),
        ("moved list", "var names = List[Str].new()\nonce(fn[move names](x: String) { names.push(x.as_str()) })"),
        ("boxed", "var names = List[Str].new()\nlet b: Box[fn(String)] = Box.new(fn[move names](x: String) { names.push(x.as_str()) })\nb(text())"),
        ("mutable view", "var names = List[Str].filled(1usize, \"\")\nlet d = names.as_slice_mut()\nonce(fn(x: String) { for i in 0..d.len() { d[i] = x.as_str() } })\nlet _ = names.len()"),
    ];
    for (name, body) in cases {
        let got = check_main(body);
        assert!(matches!(&got, Err((c, _)) if c == "E0026"), "`{name}`: {got:?}");
    }
    let (_, message) = check_main(cases[0].1).unwrap_err();
    assert!(message.contains("a view of its parameter `x` in `saved`"), "{message}");
}

#[test]
fn rejects_a_store_through_a_mutable_view_from_the_caller() {
    let set = "fn set(dst: SliceMut[Str], s: Str) {\nfor i in 0..dst.len() { dst[i] = s }\n}\n";
    for body in ["for i in 0..dst.len() { dst[i] = x.as_str() }", "set(dst, x.as_str())"] {
        let got = check(&format!(
            "{set}fn puts(dst: SliceMut[Str], xs: List[String]) {{\neach(xs, fn(x: String) {{ {body} }})\n}}\nfn main() {{}}"
        ));
        assert!(matches!(&got, Err((c, _)) if c == "E0026"), "`{body}`: {got:?}");
    }
}

#[test]
fn accepts_closures_that_keep_no_view_of_their_parameters() {
    let cases = [
        ("called with a local value in a loop", "assert(sum_loop(fn(x: String) => x.byte_len().to_u64()) == 2u64)"),
        ("argument changes between calls", "var n = 0usize\nchanges(fn[&n](x: String) { n += x.byte_len() })\nassert(n > 0usize)"),
        ("called inside a closure", "var n = 0usize\nnested(fn[&n](x: String) { n += x.byte_len() })\nassert(n > 0usize)"),
        ("stores a copy", "var o = String.new()\nonce(fn[&o](x: String) { o = x.clone() })\nassert(!o.is_empty())"),
        ("stores copies in a list", "var o = List[String].new()\ntemp(fn[&o](x: Str) { o.push(x.to_string()) })\nassert(o.len() == 1usize)"),
        ("called where it was made", "var names = List[Str].new()\nlet put = fn[&names](s: Str) { names.push(move s) }\nlet t = text()\nput(t.as_str())\nassert(names.len() == 1usize)"),
        ("result used while the source lives", "var xs = texts()\nif xs.len() > 0usize {\nlet v = pick(xs, fn(x: String) => x.as_str())\nassert(!v.is_empty())\n}"),
        ("view is gone when it returns", "var saved: Str = \"\"\nonce(fn[&saved](x: String) {\n saved = x.as_str()\n assert(!saved.is_empty())\n saved = \"\"\n})\nlet _ = saved.is_empty()"),
        ("view of a captured value", "let t = text()\nvar saved: Str = \"\"\nonce(fn[&saved](x: String) { saved = t.as_str() })\nlet _ = saved.is_empty()"),
        ("fold", "var xs = texts()\nlet v = xs.iter().fold(\"\", fn(a: Str, x: String) -> Str => x.as_str())\nassert(!v.is_empty())"),
        ("map and collect", "var xs = texts()\nlet v: List[Str] = xs.iter().map(fn(x: String) -> Str => x.as_str()).collect()\nassert(v.len() == 2usize)"),
        ("view stored in the parameter", "let t = text()\nvar c = Rc[List[Str]].new(List[Str].new())\nlet _ = c.get_mut(fn(inout v) { v.push(t.as_str()) })\nassert(c.with_ref(fn(v) => v.len()) == 1usize)"),
    ];
    for (name, body) in cases {
        let got = check_main(body);
        assert!(got.is_ok(), "`{name}`: {got:?}");
    }
}

#[test]
fn accepts_a_view_parameter_next_to_what_the_closure_captured() {
    let got = check_main("var n = texts()\ntemp(fn[&n](x: Str) {\nn.clear()\nassert(both(n, x) == 1usize)\nlet more = fn(y: Str) => x.byte_len() + y.byte_len()\nassert(more(\"a\") > 1usize)\n})");
    assert!(got.is_ok(), "{got:?}");
    // The callee can give back what it got.
    let got = check_main("var n = texts()\ngives_back(fn[&n](x: Str) -> Str {\nchange(&n, x)\nn[checked 0].as_str()\n})");
    assert!(matches!(&got, Err((c, _)) if c == "E0040"), "{got:?}");
    // A closure in it that keeps the parameter outside.
    let got = check_main("var o = List[Str].new()\ntemp(fn[&o](x: Str) {\nlet put = fn[&o]() { o.push(x) }\nput()\n})");
    assert!(matches!(&got, Err((c, _)) if c == "E0026"), "{got:?}");
}

#[test]
fn a_view_that_a_closure_returns_borrows_from_the_argument() {
    let got = check_main("var xs = texts()\nif xs.len() > 0usize {\nlet v = pick(xs, fn(x: String) => x.as_str())\nxs.clear()\nassert(!v.is_empty())\n}");
    assert!(matches!(&got, Err((c, _)) if c == "E0041"), "{got:?}");
}
