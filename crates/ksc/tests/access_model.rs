//! The access and loan model (`docs/design/stage4.3.md`, section 1): every rejected program has
//! an accepted twin that does the same thing safely.

const PRELUDE: &str = r#"
type Named { name: String, n: i64 }
fn list() -> List[i64] { List[i64].filled(8usize, 1) }
fn text() -> String { "abc".to_string() }
fn sum(xs: Slice[i64]) -> i64 { xs.iter().sum() }
fn bump(inout xs: List[i64]) -> i64 {
    xs.push(1)
    1
}
fn mix(inout xs: List[i64], s: Slice[i64]) { xs.push(s[0usize]) }
fn later(s: Slice[i64], n: i64) -> i64 { s[0usize] + n }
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
