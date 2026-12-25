//! The access and loan model (`docs/design/stage4.3.md`, section 1): every rejected program has
//! an accepted twin that does the same thing safely.

const PRELUDE: &str = r#"
use std.mem.Pool
use std.rc.Rc
use std.sync.Mutex
use std.sync.MutexGuard
type Named { name: String, n: i64 }
fn list() -> List[i64] { List[i64].filled(8usize, 1) }
fn text() -> String { "abc".to_string() }
fn sum(xs: Slice[i64]) -> i64 { xs.iter().sum() }
fn bump(inout xs: List[i64]) -> i64 {
    xs.push(1)
    1
}
fn mix(inout xs: List[i64], s: Slice[i64]) { xs.push(s[checked 0usize]) }
fn later(s: Slice[i64], n: i64) -> i64 { s[checked 0usize] + n }
fn add(inout xs: List[Str], s: Str) { xs.push(move s) }
fn head(s: Str) -> Str { s }
fn call(f: fn(i64) -> i64) -> i64 { f(1) }
"#;

fn check(src: &str) -> Result<(), (String, String)> {
    let ast = ks_syntax::parse(&format!("{PRELUDE}{src}")).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
    ks_sema::check_module(&ast)
        .map(|_| ())
        .map_err(|e| (e.code.to_string(), e.message))
}

struct Pair {
    name: &'static str,
    code: &'static str,
    reject: &'static str,
    accept: &'static str,
}

/// Sources are the body of `main`, or whole programs if they define `main` themselves.
fn check_pairs(pairs: &[Pair]) {
    let run = |src: &str| {
        if src.contains("fn main()") {
            check(src)
        } else {
            check(&format!("fn main() {{\n{src}\n}}"))
        }
    };
    let mut wrong = Vec::new();
    for Pair { name, code, reject, accept } in pairs {
        match run(reject) {
            Err((c, _)) if c == *code => {}
            other => wrong.push(format!("`{name}`: expected {code}, got {other:?}")),
        }
        if let Err(e) = run(accept) {
            wrong.push(format!("`{name}`: the accepted twin must compile, got {e:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn arguments_of_one_call() {
    check_pairs(&[
        Pair {
            name: "`&xs` and an inline view of xs",
            code: "E0010",
            reject: "var xs = list()\nmix(&xs, xs[0usize..2usize])",
            accept: "var xs = list()\nlet ys = list()\nmix(&xs, ys[0usize..2usize])",
        },
        Pair {
            name: "`&xs` and a named view of xs",
            code: "E0010",
            reject: "var xs = list()\nlet s = xs[0usize..2usize]\nmix(&xs, s)",
            accept: "var xs = list()\nlet c = xs.copy()\nlet s = c[0usize..2usize]\nmix(&xs, s)",
        },
        Pair {
            name: "a later argument changes what an earlier one views",
            code: "E0041",
            reject: "var xs = list()\nlet _ = later(xs[0usize..2usize], bump(&xs))",
            accept: "var xs = list()\nlet n = bump(&xs)\nlet _ = later(xs[0usize..2usize], n)",
        },
        Pair {
            name: "a later argument moves what an earlier one views",
            code: "E0041",
            reject: "fn eat(s: Str, move t: String) {}\nfn main() {\n    let t = text()\n    eat(t.as_str(), move t)\n}",
            accept: "fn eat(s: Str, move t: String) {}\nfn main() {\n    let t = text()\n    let u = text()\n    eat(u.as_str(), move t)\n}",
        },
        Pair {
            name: "a field and a view of the same field",
            code: "E0010",
            reject: "type Two { a: List[i64], b: List[i64] }\nfn main() {\n    var p = Two(a: list(), b: list())\n    mix(&p.a, p.a.as_slice())\n}",
            accept: "type Two { a: List[i64], b: List[i64] }\nfn main() {\n    var p = Two(a: list(), b: list())\n    mix(&p.a, p.b.as_slice())\n}",
        },
        Pair {
            name: "a list extended from itself",
            code: "E0010",
            reject: "var xs = list()\nxs.extend_from_slice(xs.as_slice())",
            accept: "var xs = list()\nlet c = xs.copy()\nxs.extend_from_slice(c.as_slice())",
        },
        Pair {
            name: "a list extended from a named view of itself",
            code: "E0010",
            reject: "var xs = list()\nlet s = xs[0usize..2usize]\nxs.extend_from_slice(s)",
            accept: "var xs = list()\nlet ys = list()\nlet s = ys[0usize..2usize]\nxs.extend_from_slice(s)",
        },
    ]);
}

#[test]
fn view_outlives_its_source() {
    check_pairs(&[
        Pair {
            name: "inner scope",
            code: "E0041",
            reject: "let o = list()\nvar s = o[0usize..1usize]\nif o.len() > 1usize {\n    let xs = list()\n    s = xs[0usize..2usize]\n}\nlet _ = sum(s)",
            accept: "let o = list()\nlet xs = list()\nvar s = o[0usize..1usize]\nif o.len() > 1usize {\n    s = xs[0usize..2usize]\n}\nlet _ = sum(s)",
        },
        Pair {
            name: "block value",
            code: "E0041",
            reject: "let s = {\n    let xs = list()\n    xs[0usize..2usize]\n}\nlet _ = sum(s)",
            accept: "let xs = list()\nlet s = {\n    let n = 2usize\n    xs[0usize..n]\n}\nlet _ = sum(s)",
        },
        Pair {
            name: "slice of a temporary",
            code: "E0041",
            reject: "let s = list()[0usize..2usize]\nlet _ = sum(s)",
            accept: "let _ = sum(list()[0usize..2usize])",
        },
        Pair {
            name: "as_slice of a temporary",
            code: "E0041",
            reject: "let s = list().as_slice()\nlet _ = sum(s)",
            accept: "let _ = sum(list().as_slice())",
        },
        Pair {
            name: "as_str of a temporary",
            code: "E0041",
            reject: "let s = \"abc\".to_string().as_str()\nlet _ = s.is_empty()",
            accept: "let _ = \"abc\".to_string().as_str().is_empty()",
        },
        Pair {
            name: "view passed through a function",
            code: "E0041",
            reject: "let s = head(text().as_str())\nlet _ = s.is_empty()",
            accept: "let t = text()\nlet s = head(t.as_str())\nlet _ = s.is_empty()",
        },
    ]);
}

#[test]
fn views_stored_in_containers() {
    check_pairs(&[
        Pair {
            name: "list of names",
            code: "E0041",
            reject: "var names = List[Str].new()\nfor i in 0..2 {\n    let t = text()\n    names.push(t.as_str())\n}\nlet _ = names[0usize].is_empty()",
            accept: "var names = List[Str].new()\nlet t = text()\nfor i in 0..2 {\n    names.push(t.as_str())\n}\nlet _ = names[0usize].is_empty()",
        },
        Pair {
            name: "map keys",
            code: "E0041",
            reject: "var m = Map[Str, i64].new()\nvar t = text()\nlet _ = m.insert(t.as_str(), 1)\nt.push_str(\"d\")\nlet _ = m.len()",
            accept: "var m = Map[Str, i64].new()\nvar t = text()\nlet _ = m.insert(t.as_str(), 1)\nlet _ = m.len()\nt.push_str(\"d\")",
        },
        Pair {
            name: "stored through a helper",
            code: "E0041",
            reject: "var names = List[Str].new()\nvar t = text()\nadd(&names, t.as_str())\nt.push_str(\"d\")\nlet _ = names[0usize].is_empty()",
            accept: "var names = List[Str].new()\nvar t = text()\nadd(&names, t.as_str())\nlet _ = names[0usize].is_empty()\nt.push_str(\"d\")",
        },
        Pair {
            name: "stored by a closure through `&out`",
            code: "E0041",
            reject: "var out = List[Str].new()\nlet put = fn[&out](s: Str) { out.push(move s) }\nif true {\n    let t = text()\n    put(t.as_str())\n}\nlet _ = out[0usize].is_empty()",
            accept: "var out = List[Str].new()\nlet put = fn[&out](s: Str) { out.push(move s) }\nlet t = text()\nput(t.as_str())\nlet _ = out[0usize].is_empty()",
        },
        Pair {
            name: "copied data has no loan",
            code: "E0041",
            reject: "var t = text()\nlet kept = Some(t.as_str())\nt.push_str(\"d\")\nlet _ = kept.is_some()",
            accept: "var t = text()\nlet kept = Some(t.as_str().to_string())\nt.push_str(\"d\")\nlet _ = kept.is_some()",
        },
    ]);
}

#[test]
fn writes_through_views() {
    check_pairs(&[
        Pair {
            name: "a write through a mutable view frees a viewed string",
            code: "E0041",
            reject: "var ns = List[String].new()\nns.push(text())\nvar m = ns.as_slice_mut()\nlet s = m[0usize].as_str()\nm[0usize] = text()\nlet _ = s.is_empty()",
            accept: "var ns = List[String].new()\nns.push(text())\nvar m = ns.as_slice_mut()\nm[0usize] = text()\nlet s = m[0usize].as_str()\nlet _ = s.is_empty()",
        },
    ]);
}

#[test]
fn closures() {
    check_pairs(&[
        Pair {
            name: "returns a view of a capture that then changes",
            code: "E0041",
            reject: "var xs = list()\nlet f = fn() -> Slice[i64] { xs[0usize..2usize] }\nlet s = f()\nxs.push(1)\nlet _ = sum(s)",
            accept: "var xs = list()\nlet f = fn() -> Slice[i64] { xs[0usize..2usize] }\nlet s = f()\nlet _ = sum(s)\nxs.push(1)",
        },
        Pair {
            name: "a callee runs a closure that changes a viewed capture",
            code: "E0041",
            reject: "var xs = list()\nlet s = xs[0usize..2usize]\nlet _ = call(fn[&xs](v: i64) -> i64 {\n    xs.push(v)\n    v\n})\nlet _ = sum(s)",
            accept: "var xs = list()\nlet _ = call(fn[&xs](v: i64) -> i64 {\n    xs.push(v)\n    v\n})\nlet s = xs[0usize..2usize]\nlet _ = sum(s)",
        },
    ]);
}

#[test]
fn returned_views() {
    check_pairs(&[
        Pair {
            name: "Str of a local",
            code: "E0024",
            reject: "fn f() -> Str {\n    let t = text()\n    t.as_str()\n}\nfn main() { let _ = f().is_empty() }",
            accept: "fn f(t: String) -> Str { t.as_str() }\nfn main() {\n    let t = text()\n    let _ = f(t).is_empty()\n}",
        },
        Pair {
            name: "List[Str] of a local",
            code: "E0024",
            reject: "fn f() -> List[Str] {\n    let t = text()\n    var out = List[Str].new()\n    out.push(t.as_str())\n    out\n}\nfn main() { let _ = f().len() }",
            accept: "fn f(t: Str) -> List[Str] {\n    var out = List[Str].new()\n    out.push(move t)\n    out\n}\nfn main() {\n    let t = text()\n    let _ = f(t.as_str()).len()\n}",
        },
        Pair {
            name: "view of a local left in an `inout` parameter",
            code: "E0024",
            reject: "fn f(inout out: List[Str]) {\n    let t = text()\n    out.push(t.as_str())\n}\nfn main() {\n    var out = List[Str].new()\n    f(&out)\n}",
            accept: "fn f(inout out: List[Str], t: Str) {\n    out.push(move t)\n}\nfn main() {\n    var out = List[Str].new()\n    let t = text()\n    f(&out, t.as_str())\n}",
        },
    ]);
}

#[test]
fn drops_that_use_a_view() {
    check_pairs(&[
        Pair {
            name: "guard dropped after its mutex",
            code: "E0041",
            reject: "var gg: Option[MutexGuard[i64]] = None\nlet m = Mutex[i64].new(1)\ngg = Some(m.lock())",
            accept: "let m = Mutex[i64].new(1)\nvar gg: Option[MutexGuard[i64]] = None\ngg = Some(m.lock())",
        },
        Pair {
            name: "old guard dropped when it is replaced",
            code: "E0041",
            reject: "var gg: Option[MutexGuard[i64]] = None\nif true {\n    let m = Mutex[i64].new(1)\n    gg = Some(m.lock())\n}\ngg = None",
            accept: "let m = Mutex[i64].new(1)\nvar gg: Option[MutexGuard[i64]] = None\nif true {\n    gg = Some(m.lock())\n}\ngg = None",
        },
        Pair {
            name: "a container of views only frees its own buffer",
            code: "E0041",
            reject: "var names = List[Str].new()\nif true {\n    let t = text()\n    names.push(t.as_str())\n}\nlet _ = names.len()",
            accept: "var names = List[Str].new()\nlet t = text()\nnames.push(t.as_str())",
        },
    ]);
}

#[test]
fn file_contents_are_owned() {
    check_pairs(&[Pair {
        name: "contents outlive the path but not themselves",
        code: "E0041",
        reject: "let io = BlockingIo.new()\nvar data = io.read_file(\"a\").unwrap()\nlet s = data.as_str()\ndata.push_str(\"x\")\nlet _ = s.is_empty()",
        accept: "let io = BlockingIo.new()\nvar path = text()\nlet data = io.read_file(path.as_str()).unwrap()\npath.push_str(\"x\")\nlet _ = data.as_str().is_empty()",
    }]);
}

#[test]
fn exclusive_views() {
    check_pairs(&[
        Pair {
            name: "one view passed twice",
            code: "E0010",
            reject: "fn muts(a: SliceMut[i64], b: SliceMut[i64]) { a[0usize] = b[0usize] }\nfn main() {\nvar xs = list()\nlet m = xs.as_slice_mut()\nmuts(m, m)\n}",
            accept: "fn muts(a: SliceMut[i64], b: SliceMut[i64]) { a[0usize] = b[0usize] }\nfn main() {\nvar xs = list()\nvar ys = list()\nmuts(xs.as_slice_mut(), ys.as_slice_mut())\n}",
        },
        Pair {
            name: "a view and a shared view of it",
            code: "E0010",
            reject: "fn mutread(a: SliceMut[i64], b: Slice[i64]) { a[0usize] = b[0usize] }\nfn main() {\nvar xs = list()\nlet m = xs.as_slice_mut()\nmutread(m, m.as_slice())\n}",
            accept: "fn mutread(a: SliceMut[i64], b: Slice[i64]) { a[0usize] = b[0usize] }\nfn main() {\nvar xs = list()\nlet ys = list()\nlet m = xs.as_slice_mut()\nmutread(m, ys.as_slice())\n}",
        },
        Pair {
            name: "a view and its source",
            code: "E0041",
            reject: "fn mutread(a: SliceMut[i64], b: Slice[i64]) { a[0usize] = b[0usize] }\nfn main() {\nvar xs = list()\nlet m = xs.as_slice_mut()\nmutread(m, xs[0usize..2usize])\n}",
            accept: "fn mutread(a: SliceMut[i64], b: Slice[i64]) { a[0usize] = b[0usize] }\nfn main() {\nvar xs = list()\nlet c = xs.copy()\nlet m = xs.as_slice_mut()\nmutread(m, c[0usize..2usize])\n}",
        },
        Pair {
            name: "a copied region slice",
            code: "E0041",
            reject: "fn muts(a: SliceMut[i64], b: SliceMut[i64]) { a[0usize] = b[0usize] }\nfn main() {\nregion r {\n    let a = r.alloc_slice(4usize, 0)\n    let b = a\n    muts(a, b)\n}\n}",
            accept: "fn muts(a: SliceMut[i64], b: SliceMut[i64]) { a[checked 0usize] = b[checked 0usize] }\nfn main() {\nregion r {\n    let a = r.alloc_slice(4usize, 0)\n    let b = r.alloc_slice(4usize, 0)\n    muts(a, b)\n    muts(b, a)\n}\n}",
        },
        Pair {
            name: "the source is read between writes",
            code: "E0041",
            reject: "var xs = list()\nvar m = xs.as_slice_mut()\nlet v = xs[0usize]\nm[0usize] = v",
            accept: "var xs = list()\nvar m = xs.as_slice_mut()\nm[0usize] = 2\nlet _ = xs[0usize]",
        },
        Pair {
            name: "a lent view is used after its owner",
            code: "E0041",
            reject: "var xs = list()\nvar m = xs.as_slice_mut()\nvar b = m\nm[0usize] = 1\nb[0usize] = 2",
            accept: "var xs = list()\nvar m = xs.as_slice_mut()\nvar b = m\nb[0usize] = 2\nm[0usize] = 1",
        },
        Pair {
            name: "a list is read while it is iterated mutably",
            code: "E0041",
            reject: "var xs = list()\nfor e in xs.iter_mut() { e.set(xs[0usize]) }",
            accept: "var xs = list()\nlet k = xs[0usize]\nfor e in xs.iter_mut() { e.set(e.get() + k) }",
        },
        Pair {
            name: "a closure writes a view between uses of another",
            code: "E0041",
            reject: "var xs = list()\nvar m = xs.as_slice_mut()\nlet put = fn[&m](i: usize) { m[i] = 0 }\nlet s = m.as_slice()\nput(0usize)\nlet _ = s[0usize]",
            accept: "var xs = list()\nvar m = xs.as_slice_mut()\nlet get = fn(i: usize) -> i64 { m[i] }\nlet _ = get(0usize) + m[1usize] + get(1usize)",
        },
        Pair {
            name: "a callee holds a view while its closure reads the list",
            code: "E0040",
            reject: "fn go(m: SliceMut[i64], f: fn() -> i64) { m[0usize] = f() }\nfn main() {\nvar xs = list()\ngo(xs.as_slice_mut(), fn() -> i64 { xs[0usize] })\n}",
            accept: "fn go(m: SliceMut[i64], f: fn() -> i64) { m[0usize] = f() }\nfn main() {\nvar xs = list()\nlet ys = list()\ngo(xs.as_slice_mut(), fn() -> i64 { ys[0usize] })\n}",
        },
    ]);
}

#[test]
fn scoped_access() {
    check_pairs(&[
        Pair {
            name: "guard's value",
            code: "E0040",
            reject: "fn add_to(inout v: i64, f: fn() -> i64) { v += f() }\nfn main() {\nlet m = Mutex[i64].new(1)\nvar g = m.lock()\nadd_to(&g.value_mut(), fn() -> i64 { g.value() })\n}",
            accept: "fn add_to(inout v: i64, f: fn() -> i64) { v += f() }\nfn main() {\nlet m = Mutex[i64].new(1)\nvar g = m.lock()\nlet n = g.value()\nadd_to(&g.value_mut(), fn() -> i64 { n })\n}",
        },
        Pair {
            name: "guard's value, closure made earlier",
            code: "E0041",
            reject: "fn add_to(inout v: i64, f: fn() -> i64) { v += f() }\nfn main() {\nlet m = Mutex[i64].new(1)\nvar g = m.lock()\nlet f = fn() -> i64 { g.value() }\nadd_to(&g.value_mut(), f)\n}",
            accept: "fn add_to(inout v: i64, f: fn() -> i64) { v += f() }\nfn main() {\nlet m = Mutex[i64].new(1)\nvar g = m.lock()\nvar h = Box.new(2)\nlet f = fn() -> i64 { h.value() }\nadd_to(&g.value_mut(), f)\n}",
        },
        Pair {
            name: "place result given to a closure",
            code: "E0041",
            reject: "fn add_to(inout v: i64, f: fn() -> i64) { v += f() }\nfn main() {\nvar b = Box.new(1)\nlet f = fn(inout v: i64) { v += b.value() }\nf(&b.value_mut())\n}",
            accept: "fn add_to(inout v: i64, f: fn() -> i64) { v += f() }\nfn main() {\nvar b = Box.new(1)\nlet c = Box.new(1)\nlet f = fn(inout v: i64) { v += c.value() }\nf(&b.value_mut())\n}",
        },
        Pair {
            name: "Rc",
            code: "E0040",
            reject: "var rc = Rc[i64].new(1)\nlet _ = rc.get_mut(fn(inout v) { v += rc.get() })",
            accept: "var rc = Rc[i64].new(1)\nlet _ = rc.with_ref(fn(v) -> i64 { v + rc.get() })",
        },
        Pair {
            name: "pool",
            code: "E0040",
            reject: "var p = Pool[i64].new()\nlet h = p.insert(1)\nlet _ = p.with_mut(h, fn(inout v) { v += p.len().wrapping_to_i64() })",
            accept: "var p = Pool[i64].new()\nlet h = p.insert(1)\nlet n = p.len().wrapping_to_i64()\nlet _ = p.with_mut(h, fn(inout v) { v += n })",
        },
        Pair {
            name: "region box",
            code: "E0041",
            reject: "region r {\n    var b = r.alloc(1)\n    let c = b\n    b.with_mut(fn(inout v) { v += c.get() })\n}",
            accept: "region r {\n    var b = r.alloc(1)\n    let c = r.alloc(2)\n    b.with_mut(fn(inout v) { v += c.get() })\n}",
        },
        Pair {
            name: "view of shared data after a write",
            code: "E0041",
            reject: "var rc = Rc[String].new(text())\nlet s = rc.with_ref(fn(v) -> Str { v.as_str() })\nrc = Rc[String].new(text())\nlet _ = s.is_empty()",
            accept: "var rc = Rc[String].new(text())\nlet s = rc.with_ref(fn(v) -> Str { v.as_str() })\nlet _ = s.is_empty()\nrc = Rc[String].new(text())",
        },
        Pair {
            name: "view of data behind a temporary handle",
            code: "E0041",
            reject: "let s = Rc[String].new(text()).with_ref(fn(v) -> Str { v.as_str() })\nlet _ = s.is_empty()",
            accept: "var rc = Rc[String].new(text())\nlet s = rc.with_ref(fn(v) -> Str { v.as_str() })\nlet _ = s.is_empty()",
        },
        Pair {
            name: "view made inside the access",
            code: "E0041",
            reject: "let m = Mutex[List[i64]].new(list())\nvar g = m.lock()\nlet s = g.value()[0usize..2usize]\ng.value_mut().push(1)\nlet _ = s[0usize]",
            accept: "let m = Mutex[List[i64]].new(list())\nvar g = m.lock()\nlet s = g.value()[0usize..2usize]\nlet k = s[0usize]\ng.value_mut().push(k)",
        },
    ]);
}

#[test]
fn one_lock_per_capture() {
    check_pairs(&[
        Pair {
            name: "loop",
            code: "E0041",
            reject: "var xs = list()\nlet run = fn[&xs]() {\n    for x in xs { xs.push(x) }\n}\nrun()",
            accept: "let xs = list()\nvar total = 0\nlet run = fn[&total]() {\n    for x in xs { total += x }\n}\nrun()",
        },
        Pair {
            name: "match",
            code: "E0041",
            reject: "var o = Some(text())\nlet run = fn[&o]() {\n    match o {\n        Some(s) => {\n            o = None\n            let _ = s.is_empty()\n        },\n        None => {},\n    }\n}\nrun()",
            accept: "let o = Some(text())\nvar n = 0\nlet run = fn[&n]() {\n    match o {\n        Some(s) => { if s.is_empty() { n += 1 } },\n        None => {},\n    }\n}\nrun()",
        },
    ]);
}

#[test]
fn cleared_containers() {
    check_pairs(&[
        Pair {
            name: "list reused in a loop",
            code: "E0041",
            reject: "var names = List[Str].new()\nfor i in 0..3 {\n    names.clear()\n    let t = text()\n    names.push(t.as_str())\n}\nlet _ = names[0usize].is_empty()",
            accept: "var names = List[Str].new()\nfor i in 0..3 {\n    let t = text()\n    names.clear()\n    names.push(t.as_str())\n    let _ = names[0usize].is_empty()\n}",
        },
    ]);
}

#[test]
fn moves_inside_one_call() {
    check_pairs(&[
        Pair {
            name: "view of a moved argument",
            code: "E0011",
            reject: "fn two(move t: String, s: Str) {}\nfn main() {\n    let t = text()\n    two(move t, t.as_str())\n}",
            accept: "fn two(move t: String, s: Str) {}\nfn main() {\n    let t = text()\n    let c = t.copy()\n    two(move t, c.as_str())\n}",
        },
        Pair {
            name: "read of a moved argument",
            code: "E0011",
            reject: "fn two(move t: String, b: bool) {}\nfn main() {\n    let t = text()\n    two(move t, t.is_empty())\n}",
            accept: "fn two(b: bool, move t: String) {}\nfn main() {\n    let t = text()\n    two(t.is_empty(), move t)\n}",
        },
    ]);
}

/// A task may still be running until its scope or group ends, so what it uses must not change.
#[test]
fn running_tasks_hold_what_they_capture() {
    const HELPERS: &str = r#"
use std.task.TaskGroup
use std.thread.ThreadScope
use std.thread.thread_scope
fn go(s: ThreadScope, v: Slice[i64]) { s.spawn(fn() { assert(v[checked 0usize] == 1) }) }
fn start(g: TaskGroup, v: Slice[i64]) { g.start(fn() { assert(v[checked 0usize] == 1) }) }
fn with(s: ThreadScope, f: fn(ThreadScope)) { f(s) }
"#;
    let program = |body: &str| format!("{HELPERS}fn main() {{\n{body}\n}}");
    let cases = [
        (
            "a list used by a scoped thread",
            "var xs = list()\nthread_scope(fn[&xs](s: ThreadScope) {\ns.spawn(fn() { assert(xs[0usize] == 1) })\nxs.push(1)\n})",
            "var xs = list()\nthread_scope(fn[&xs](s: ThreadScope) {\nxs.push(1)\ns.spawn(fn() { assert(xs[0usize] == 1) })\n})\nxs.push(1)",
        ),
        (
            "a view handed to a thread by a helper",
            "var xs = list()\nthread_scope(fn[&xs](s: ThreadScope) {\ngo(s, xs.as_slice())\nxs.push(1)\n})",
            "var xs = list()\nvar ys = list()\nthread_scope(fn[&ys](s: ThreadScope) {\ngo(s, xs.as_slice())\ngo(s, xs.as_slice())\nys.push(1)\n})",
        ),
        (
            "a thread started by a closure given the scope",
            "var xs = list()\nthread_scope(fn[&xs](s: ThreadScope) {\nwith(s, fn(t: ThreadScope) { t.spawn(fn() { assert(xs[0usize] == 1) }) })\nxs.push(1)\n})",
            "var xs = list()\nthread_scope(fn(s: ThreadScope) {\nwith(s, fn(t: ThreadScope) { t.spawn(fn() { assert(xs[0usize] == 1) }) })\n})\nxs.push(1)",
        ),
        (
            "a list that dies before the thread is joined",
            "thread_scope(fn(s: ThreadScope) { { let xs = list()\ngo(s, xs.as_slice()) } })",
            "let xs = list()\nthread_scope(fn(s: ThreadScope) { { go(s, xs.as_slice()) } })",
        ),
        (
            "an element used by a task",
            "var xs = list()\ntask_group g {\ng.start(fn() { assert(xs[0usize] == 1) })\nxs[0usize] = 2\n}",
            "var xs = list()\ntask_group g { g.start(fn() { assert(xs[0usize] == 1) }) }\nxs[0usize] = 2",
        ),
        (
            "a view handed to a task by a helper",
            "var xs = list()\ntask_group g {\nstart(g, xs.as_slice())\nxs.push(1)\n}",
            "var xs = list()\ntask_group g { start(g, xs.as_slice()) }\nxs.push(1)",
        ),
    ];
    for (name, reject, accept) in cases {
        match check(&program(reject)) {
            Err((code, _)) if code == "E0033" => {}
            other => panic!("{name}: expected E0033, got {other:?}"),
        }
        if let Err(e) = check(&program(accept)) {
            panic!("{name}: the accepted twin must compile, got {e:?}");
        }
    }
}

/// Views that leave a function, sit in a struct or a tuple, or come out of a guard.
#[test]
fn returned_and_stored_views() {
    const HELPERS: &str = r#"
@derive(Copy)
type P { name: Str, n: i64 }
type W { xs: List[i64] }
impl W {
    fn all(self) -> Slice[i64] { self.xs[..] }
    fn merge(inout self, b: W) { self.xs.push(b.xs[checked 0usize]) }
}
fn front(xs: List[i64]) -> Slice[i64] { xs[checked 0usize..2usize] }
fn grow(inout xs: List[i64]) -> Slice[i64] {
    xs.push(1)
    xs[..]
}
fn parts(xs: List[i64]) -> (Slice[i64], Slice[i64]) { (xs[checked 0usize..1usize], xs[checked 1usize..2usize]) }
fn person(s: String) -> P { P(name: s.as_str(), n: 1) }
fn both(a: SliceMut[i64], b: SliceMut[i64]) { a[checked 0usize] = b[checked 0usize] }
fn reset(inout s: String, g: fn() -> usize) -> usize {
    s = "x".to_string()
    g()
}
fn take(a: List[i64], move b: List[i64]) {}
fn put(a: SliceMut[P], s: Str) { a[checked 0usize].name = s }
fn people() -> List[P] {
    var ps = List[P].new()
    ps.push(P(name: "a", n: 1))
    ps
}
"#;
    let cases = [
        ("slice of a `let` parameter", "E0041",
            "var xs = list()\nlet s = front(xs)\nxs.push(1)\nlet _ = sum(s)",
            "var xs = list()\nlet s = front(xs)\nlet _ = sum(s)\nxs.push(1)"),
        ("slice of an `inout` parameter", "E0041",
            "var xs = list()\nlet s = grow(&xs)\nxs.push(1)\nlet _ = sum(s)",
            "var xs = list()\nlet s = grow(&xs)\nlet _ = sum(s)\nxs.push(1)"),
        ("slice from a method", "E0041",
            "var w = W(xs: list())\nlet s = w.all()\nw.xs.push(1)\nlet _ = sum(s)",
            "var w = W(xs: list())\nlet s = w.all()\nlet _ = sum(s)\nw.xs.push(1)"),
        ("tuple of slices", "E0041",
            "var xs = list()\nlet (a, b) = parts(xs)\nxs.push(1)\nlet _ = sum(b)",
            "var xs = list()\nlet (a, b) = parts(xs)\nlet _ = sum(a) + sum(b)\nxs.push(1)"),
        ("struct that holds a `Str`", "E0041",
            "var t = text()\nlet p = person(t)\nt = text()\nassert(p.name.is_empty())",
            "var t = text()\nlet p = person(t)\nassert(!p.name.is_empty())\nt = text()"),
        ("view out of a guard", "E0041",
            "let m = Mutex.new(text())\nvar g = m.lock()\nlet s = g.value().as_str()\ng.value_mut() = text()\nassert(s.is_empty())",
            "let m = Mutex.new(text())\nvar g = m.lock()\nlet s = g.value().as_str()\nassert(!s.is_empty())\ng.value_mut() = text()"),
        ("halves and their list", "E0041",
            "var xs = list()\nlet (a, b) = xs.as_slice_mut().split_at_mut(2usize)\nxs.push(1)\na[0usize] = 1",
            "var xs = list()\nlet (a, b) = xs.as_slice_mut().split_at_mut(2usize)\nboth(a, b)\nb[0usize] = 2\na[0usize] = 1\nxs.push(1)"),
        ("half and a part of it", "E0041",
            "var xs = list()\nlet (a, b) = xs.as_slice_mut().split_at_mut(2usize)\nboth(a, a[0usize..1usize])",
            "var xs = list()\nlet (a, b) = xs.as_slice_mut().split_at_mut(2usize)\nboth(a, b[0usize..1usize])"),
        ("view stored by an in-place access", "E0041",
            "var t = text()\nvar rc = Rc.new(P(name: \"a\", n: 1))\nrc.make_mut(fn(inout p) { p.name = t.as_str() })\nt = text()\nassert(rc.with_ref(fn(p) => p.name.is_empty()))",
            "var t = text()\nvar rc = Rc.new(P(name: \"a\", n: 1))\nrc.make_mut(fn(inout p) { p.name = t.as_str() })\nassert(rc.with_ref(fn(p) => !p.name.is_empty()))\nt = text()"),
        ("view stored in a region box", "E0041",
            "var t = text()\nregion r {\n    var b = r.alloc(P(name: \"a\", n: 1))\n    b.with_mut(fn(inout p) { p.name = t.as_str() })\n    t = text()\n    assert(b.with_ref(fn(p) => p.name.is_empty()))\n}",
            "var t = text()\nregion r {\n    var b = r.alloc(P(name: \"a\", n: 1))\n    b.with_mut(fn(inout p) { p.name = t.as_str() })\n    assert(b.with_ref(fn(p) => !p.name.is_empty()))\n    t = text()\n}"),
        ("view stored through a `SliceMut`", "E0041",
            "var t = text()\nvar ps = people()\nlet a = ps.as_slice_mut()\na[0usize].name = t.as_str()\nt = text()\nassert(ps[0usize].name.is_empty())",
            "var t = text()\nvar ps = people()\nlet a = ps.as_slice_mut()\na[0usize].name = t.as_str()\nassert(!ps[0usize].name.is_empty())\nt = text()"),
        ("view stored by a callee through a `SliceMut`", "E0041",
            "var t = text()\nvar ps = people()\nput(ps.as_slice_mut(), t.as_str())\nt = text()\nassert(ps[0usize].name.is_empty())",
            "var t = text()\nvar ps = people()\nput(ps.as_slice_mut(), t.as_str())\nassert(!ps[0usize].name.is_empty())\nt = text()"),
        ("closure that captured a struct with a view", "E0010",
            "var t = text()\nlet p = person(t)\nlet _ = reset(&t, fn() -> usize { p.name.byte_len() })",
            "var t = text()\nlet u = text()\nlet p = person(u)\nlet _ = reset(&t, fn() -> usize { p.name.byte_len() })"),
        ("owned values that overlap", "E0010",
            "var w = W(xs: list())\nw.merge(w)",
            "var w = W(xs: list())\nlet v = W(xs: list())\nw.merge(v)"),
        ("owned value read and moved", "E0041",
            "let xs = list()\ntake(xs, move xs)",
            "let xs = list()\nlet ys = list()\ntake(xs, move ys)"),
        ("loop over a list that a closure clears", "E0041",
            "var ts = List[String].new()\nlet f = fn[&ts]() { ts.clear() }\nfor t in ts { f() }",
            "var ts = List[String].new()\nvar n = 0usize\nlet f = fn[&n]() { n += ts.len() }\nfor t in ts { f() }"),
        ("boxed closure that captured a `Str`", "E0026",
            "let t = text()\nlet s = t.as_str()\nlet f: Box[fn() -> usize] = Box.new(fn[move s]() -> usize { s.byte_len() })",
            "let t = text()\nlet f: Box[fn() -> usize] = Box.new(fn[move t]() -> usize { t.byte_len() })"),
    ];
    let program = |body: &str| format!("{HELPERS}fn main() {{\n{body}\n}}");
    let mut wrong = Vec::new();
    for (name, code, reject, accept) in cases {
        match check(&program(reject)) {
            Err((c, _)) if c == code => {}
            other => wrong.push(format!("`{name}`: expected {code}, got {other:?}")),
        }
        if let Err(e) = check(&program(accept)) {
            wrong.push(format!("`{name}`: the accepted twin must compile, got {e:?}"));
        }
    }
    for (name, src) in [
        ("move parameter", "fn bad(move xs: List[i64]) -> Slice[i64] { xs[..] }"),
        ("local in a tuple", "fn bad() -> (Slice[i64], i64) { let xs = list()\n(xs[..], 1) }"),
        ("local in a struct", "type P { s: Str }\nfn bad() -> P { let t = text()\nP(s: t.as_str()) }"),
        ("mutable view", "fn bad(inout xs: List[i64]) -> SliceMut[i64] { xs.as_slice_mut() }"),
    ] {
        match check(&format!("{src}\nfn main() {{}}")) {
            Err((c, _)) if c == "E0024" => {}
            other => wrong.push(format!("return of a `{name}`: expected E0024, got {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
