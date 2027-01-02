//! `docs/guide/std` lists all of std. These tests keep it that way: the signatures come from the sources of std
//! and from the compiler's tables, the notes behind them are written by hand. `pado doc` has to find all of it, and
//! every link in the guide has to lead to a piece.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// `(type or trait, line)`, as in `("List[T]", "push(inout self, move val: T)")`. The line of a method of
/// `impl[T: Ord] List[T]` starts with `[T: Ord] `.
type Entries = BTreeSet<(String, String)>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())).replace("\r\n", "\n")
}

/// The text up to the bracket that closes the one `s` starts with, and the rest.
fn bracketed(s: &str) -> (&str, &str) {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return s.split_at(i + 1);
        }
    }
    panic!("unclosed bracket: {s}")
}

/// Where a `T` can have any type, `impl[T]` says nothing. `impl[T: Ord]` does. What the keys of every `Map` and
/// `Set` have to be is said once in the chapter.
fn bounds(generics: &str) -> String {
    // The trait that only `u8` has.
    if generics == "[T: __Byte]" {
        return "[T = u8] ".into();
    }
    if generics == "[T: __Text]" {
        return "[T = Str or String] ".into();
    }
    if generics.contains(':') && !generics.contains(": Hash + Eq") { format!("{generics} ") } else { String::new() }
}

fn is_primitive(ty: &str) -> bool {
    ty.starts_with(|c: char| c.is_ascii_lowercase())
}

/// A signature as the chapter writes it.
fn shown(sig: &str, ty: &str) -> String {
    let sig = sig.replace("__Lent[", "lent [");
    let mut out = String::new();
    let mut rest = sig.as_str();
    while let Some(at) = rest.find("lent [") {
        let (inner, after) = bracketed(&rest[at + 5..]);
        out += &rest[..at + 5];
        out += &inner[1..inner.len() - 1];
        rest = after;
    }
    out += rest;
    // The methods of the number types and of the atomics are the same but for the type.
    let same = match ty {
        "AtomicI64" => Some(("i64", "V")),
        "AtomicU64" => Some(("u64", "V")),
        "AtomicUsize" => Some(("usize", "V")),
        "AtomicBool" => Some(("bool", "V")),
        "AtomicPtr[T]" => Some(("*T", "V")),
        _ if is_primitive(ty) => Some((ty, "Self")),
        _ => None,
    };
    let Some((from, to)) = same else { return out };
    // `at: usize` of `usize.try_next` is an index, as it is for `i64`.
    let out = out.replace("inout at: usize", "inout at: INDEX").replace("exp: u32", "exp: COUNT");
    let mut words = String::new();
    let mut word = String::new();
    for c in out.chars().chain(['\n']) {
        if c.is_alphanumeric() || c == '_' || c == '*' {
            word.push(c);
        } else {
            words += if word == from { to } else { &word };
            words.push(c);
            word.clear();
        }
    }
    words.trim_end().replace("INDEX", "usize").replace("COUNT", "u32")
}

/// The public types, functions and traits of the sources of std.
fn from_std() -> Entries {
    let mut out = Entries::new();
    let mut files = vec![root().join("std")];
    while let Some(i) = files.iter().position(|p| p.is_dir()) {
        let dir = files.swap_remove(i);
        files.extend(std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()));
    }
    files.sort();
    for file in files {
        let text = read(file);
        // The `impl`, `trait` or `enum` the line is in, the bounds of the `impl`, and if all in it is public.
        let mut inside: Option<(String, String, bool)> = None;
        // The types with bounds of their own, whose `impl` only says them again.
        let mut bound: Vec<(String, String)> = Vec::new();
        for line in text.lines() {
            if line == "}" {
                inside = None;
                continue;
            }
            let indent = line.len() - line.trim_start().len();
            let code = line.split("//").next().unwrap().trim();
            if indent == 0 {
                let mut code = code;
                if code.starts_with("@lang(") {
                    code = code.split_once(") ").map_or("", |(_, rest)| rest);
                }
                let one_line = code.ends_with('}');
                if let Some(rest) = code.strip_prefix("impl") {
                    let (generics, rest) = if rest.starts_with('[') { bracketed(rest) } else { ("", rest) };
                    let target = rest.trim().trim_end_matches('}').trim_end_matches(['{', ' ']);
                    match target.split_once(" for ") {
                        Some((of, ty)) if !ty.starts_with("__") && !of.starts_with("__") && !of.starts_with("Channel") && of != "Drop" => {
                            if ty != "BlockingIo" {
                                out.insert((ty.into(), format!("is {of}")));
                            }
                        }
                        Some(_) => {}
                        None if !one_line => {
                            let says = if bound.contains(&(target.into(), generics.into())) { String::new() } else { bounds(generics) };
                            inside = Some((target.into(), says, false));
                        }
                        None => {}
                    }
                } else if let Some(name) = code.strip_prefix("pub trait ") {
                    let name = name.trim_end_matches('}').trim_end_matches(['{', ' ']);
                    out.insert((format!("trait {name}"), String::new()));
                    if !one_line {
                        inside = Some((format!("trait {name}"), String::new(), true));
                    }
                } else if let Some(name) = code.strip_prefix("pub enum ") {
                    let name = format!("enum {}", name.trim_end_matches(['{', ' ']));
                    inside = Some((name, String::new(), true));
                } else if let Some(name) = code.strip_prefix("pub type ") {
                    let mut name = name.trim_end_matches(['{', ' ']).to_string();
                    if name.contains(": ") {
                        let (first, generics) = name.split_at(name.find('[').unwrap());
                        let params: Vec<&str> = generics.trim_matches(['[', ']']).split(", ").map(|p| p.split(':').next().unwrap()).collect();
                        let without = format!("{first}[{}]", params.join(", "));
                        bound.push((without.clone(), generics.into()));
                        name = without;
                    }
                    out.insert((name, String::new()));
                } else if let Some(sig) = code.strip_prefix("pub ").filter(|c| c.contains("fn "))
                    && !sig.contains("fn __")
                {
                    let sig = sig.split(" {").next().unwrap();
                    out.insert(("functions".into(), shown(sig, "").replacen("fn ", "", 1)));
                }
                continue;
            }
            let Some((ty, bounds, all)) = &inside else { continue };
            if indent != 4 || code.is_empty() || code.starts_with("//") {
                continue;
            }
            if ty.starts_with("enum ") {
                out.insert((ty.clone(), code.trim_end_matches(',').into()));
                continue;
            }
            let sig = match code.strip_prefix("pub ") {
                Some(sig) => sig,
                None if *all => code,
                None => continue,
            };
            let sig = sig.split(" {").next().unwrap();
            if sig.contains("fn __") || !(sig.contains("fn ") || sig.starts_with("type ")) {
                continue;
            }
            let sig = if sig.starts_with("type ") { sig.into() } else { sig.replacen("fn ", "", 1) };
            out.insert((ty.clone(), format!("{bounds}{}", shown(&sig, ty))));
        }
    }
    // Types that std makes public for its own use, and iterators that have nothing but `next`.
    let types: BTreeSet<String> = out.iter().map(|(t, _)| t.clone()).collect();
    for ty in types {
        let lines: BTreeSet<&str> = out.iter().filter(|(t, _)| *t == ty).map(|(_, l)| l.as_str()).collect();
        if ty.starts_with("__") || lines == BTreeSet::from(["", "is Iter"]) {
            out.retain(|(t, _)| *t != ty);
        }
    }
    out
}

/// The names, without `.md`, and texts of the files in `dir`.
fn pieces(dir: &str) -> Vec<(String, String)> {
    let files = std::fs::read_dir(root().join(dir)).unwrap().map(|e| e.unwrap().path());
    let mut out: Vec<(String, String)> = files
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .map(|p| (p.file_stem().unwrap().to_str().unwrap().to_string(), read(p)))
        .collect();
    out.sort();
    out
}

struct Chapter {
    /// From blocks with the heading `built in: ...`.
    built_in: BTreeMap<String, BTreeSet<String>>,
    std: Entries,
    examples: String,
    without_note: Vec<String>,
}

/// Reads the `text` blocks. A line at the margin names a type, or several with the same methods; those below it
/// are its methods, each with a note after `//`. An enum or a trait may be one line: `enum E: A, B`, `trait T: f(); g()`.
fn chapter() -> Chapter {
    let text: String = pieces("docs/guide/std").into_iter().map(|(_, text)| text).collect();
    let mut out =
        Chapter { built_in: BTreeMap::new(), std: Entries::new(), examples: String::new(), without_note: Vec::new() };
    let mut fence = "";
    let mut heads: Vec<String> = Vec::new();
    for line in text.lines() {
        if let Some(lang) = line.strip_prefix("```") {
            fence = if fence.is_empty() { if lang.is_empty() { "none" } else { lang } } else { "" };
            heads.clear();
            continue;
        }
        if fence == "pado" {
            out.examples += line;
            out.examples.push('\n');
        }
        if fence != "text" || line.trim().is_empty() {
            continue;
        }
        let (code, note) = line.split_once("//").unwrap_or((line, ""));
        let code = code.trim();
        if !line.starts_with(' ') {
            let one_line = |(head, _): &(&str, &str)| head.starts_with("enum ") || head.starts_with("trait ");
            if let Some((head, items)) = code.split_once(": ").filter(one_line) {
                let items = match head.starts_with("enum ") {
                    true => split_top(items),
                    false => items.split("; ").map(String::from).collect(),
                };
                out.std.insert((head.into(), String::new()));
                out.std.extend(items.into_iter().map(|item| (head.to_string(), item)));
                continue;
            }
            heads = match code.starts_with("built in: ") {
                true => vec![code.into()],
                false => split_top(code),
            };
            for head in heads.iter().filter(|h| !h.starts_with("built in: ") && *h != "functions") {
                if !is_primitive(head) || head.starts_with("trait ") {
                    out.std.insert((head.clone(), String::new()));
                }
            }
            continue;
        }
        for head in &heads {
            if let Some(name) = head.strip_prefix("built in: ") {
                out.built_in.entry(name.into()).or_default().insert(name_of(code));
            } else if let Some(traits) = code.strip_prefix("is ") {
                for t in traits.split(", ") {
                    out.std.insert((head.clone(), format!("is {t}")));
                }
            } else {
                out.std.insert((head.clone(), code.into()));
            }
        }
        if note.trim().is_empty() && !code.starts_with("is ") {
            out.without_note.push(code.into());
        }
    }
    out
}

/// Splits at the commas outside of brackets.
fn split_top(s: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(String::new());
                continue;
            }
            _ => {}
        }
        out.last_mut().unwrap().push(c);
    }
    out.iter().map(|s| s.trim().to_string()).collect()
}

fn name_of(sig: &str) -> String {
    let end = sig.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(sig.len());
    sig[..end].to_string()
}

#[test]
fn chapter_lists_all_of_std() {
    let mut std = from_std();
    let mut doc = chapter();
    // The heading of an enum, or of the methods of `Option`, is no entry of its own.
    for entries in [&mut std, &mut doc.std] {
        entries.retain(|(t, l)| !l.is_empty() || std_heading(t));
    }
    let show = |missing: Vec<&(String, String)>| {
        missing.iter().map(|(t, l)| format!("  {t}: {l}\n")).collect::<String>()
    };
    let missing = show(std.difference(&doc.std).collect());
    let stale = show(doc.std.difference(&std).collect());
    assert!(
        missing.is_empty() && stale.is_empty(),
        "docs/guide/std is not what std has.\nIn std only:\n{missing}In docs/guide/std only:\n{stale}"
    );
    assert!(doc.without_note.is_empty(), "no note after `//`: {:#?}", doc.without_note);
}

/// Traits, and types like `TcpStream` that have no methods.
fn std_heading(ty: &str) -> bool {
    ty.starts_with("trait ") || ["TcpListener", "TcpStream", "UdpSocket", "FileStat", "DirEntry", "Output", "ThreadScope", "TaskGroup"].contains(&ty)
}

/// The strings of `comptime let NAME: Array[Str, N] = [...]` in the compiler.
fn table(name: &str) -> BTreeSet<String> {
    let text = read(root().join("compiler/check/diag/lane_reports.pa"));
    let start = text.find(&format!("comptime let {name}: ")).unwrap_or_else(|| panic!("no `{name}`"));
    let list = text[start..].split_once("= [").unwrap().1.split_once(']').unwrap().0;
    list.split('"').skip(1).step_by(2).map(String::from).collect()
}

/// The names that `is_iter_method` takes: those with the numbers from one constant of `names.pa` to another, and three more.
fn iter_methods() -> BTreeSet<String> {
    let text = read(root().join("compiler/base/names.pa"));
    let numbers: Vec<(&str, u32)> = text
        .lines()
        .filter_map(|l| l.strip_prefix("pub comptime let ")?.split_once(": u32 = "))
        .filter_map(|(name, number)| Some((name, number.parse().ok()?)))
        .collect();
    let of = |name: &str| numbers.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no `{name}`")).1;
    let parts = [of("FIRST_OF_ITER")..=of("LAST_OF_ITER"), of("POSITION")..=of("STEP_BY")];
    let named = numbers.iter().filter(|(name, n)| !name.contains("_OF_ITER") && parts.iter().any(|p| p.contains(n)));
    named.map(|(name, _)| name.trim_end_matches("_METHOD").to_lowercase()).chain(["find", "min", "max"].map(String::from)).collect()
}

#[test]
fn chapter_lists_what_the_compiler_makes() {
    let doc = chapter();
    let mut simd = table("METHODS");
    simd.extend(table("FUNCTIONS"));
    simd.extend(["load_unchecked", "store_unchecked"].map(String::from));
    assert_eq!(doc.built_in["Simd[T, N]"], simd);
    assert_eq!(doc.built_in["Mask[T, N]"], table("OF_MASKS"));
    assert_eq!(doc.built_in["any Iter"], iter_methods());

    // `doc_examples` compiles the examples there, so what they call exists.
    let called: BTreeSet<&str> =
        doc.examples.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
    for (ty, names) in &doc.built_in {
        for name in names {
            assert!(called.contains(name.as_str()), "`{name}` of `{ty}` is in no example of docs/guide/std");
        }
    }
}

fn doc(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pado")).arg("doc").args(args).output().unwrap()
}

fn stdout(args: &[&str]) -> String {
    let out = doc(args);
    assert!(out.status.success(), "pado doc: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

fn stderr(args: &[&str]) -> String {
    let out = doc(args);
    assert!(!out.status.success());
    String::from_utf8(out.stderr).unwrap()
}

/// `List` for `List[T]`, `trait Eq` and `enum Option[T]` without the first word.
fn plain(ty: &str) -> &str {
    let ty = ty.strip_prefix("trait ").or_else(|| ty.strip_prefix("enum ")).unwrap_or(ty);
    ty.split('[').next().unwrap()
}

#[test]
fn doc_finds_every_public_name() {
    let index = stdout(&[]);
    let words: BTreeSet<&str> = index.split(|c: char| !(c.is_alphanumeric() || c == '_')).collect();
    let (mut names, mut lines) = (BTreeSet::new(), Vec::new());
    for (ty, line) in from_std() {
        let of = plain(&ty).to_string();
        let sig = line.strip_prefix('[').and_then(|l| l.split_once("] ")).map_or(line.as_str(), |(_, sig)| sig);
        let name = name_of(sig.strip_prefix("unsafe ").unwrap_or(sig));
        if of == "functions" {
            assert!(words.contains(name.as_str()), "`{name}` is not in the list of `pado doc`");
            names.insert(name);
            lines.push(line);
            continue;
        }
        assert!(words.contains(of.as_str()), "`{of}` is not in the list of `pado doc`");
        if !line.is_empty() && !line.starts_with("is ") && !line.starts_with("type ") && !ty.starts_with("enum ") {
            names.insert(format!("{of}.{name}"));
            lines.push(format!("{of}: {line}"));
        }
        names.insert(of);
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let found = stdout(&names);
    let found: BTreeSet<&str> = found.lines().map(|l| l.split("  // ").next().unwrap()).collect();
    let missing: Vec<&String> = lines.iter().filter(|l| !found.contains(l.as_str())).collect();
    assert!(missing.is_empty(), "`pado doc` does not show: {missing:#?}");
}

#[test]
fn doc_looks_up_types_methods_and_topics() {
    let list = stdout(&["List"]);
    assert!(list.starts_with("List  // a growable array\n  new() -> List[T]"), "{list}");
    assert!(!list.contains("Deque") && list.contains("`pado doc proofs`"), "{list}");

    // One method, with what makes the value and the call.
    let update = stdout(&["Map.update"]);
    assert!(update.starts_with("Map: update(inout self, ") && update.contains("[G]"), "{update}");
    assert!(update.contains(", i64].new()\n  count") && update.contains(".update("), "{update}");
    assert!(stdout(&["List.clone"]).starts_with("List is Clone: clone(self) -> Self"));

    // A name alone: all types that have it.
    let get = stdout(&["get"]);
    for ty in ["List", "Map", "Pool", "Rc, Arc"] {
        assert!(get.contains(&format!("\n{ty}: get(")) || get.starts_with(&format!("{ty}: get(")), "{get}");
    }

    let topic = stdout(&["locks"]);
    assert!(topic.starts_with("# Locks\n") && !topic.contains("<!--") && !topic.contains(".md"), "{topic}");
    assert_eq!(stdout(&["utf8error"]).trim(), stdout(&["Utf8Error"]).trim());
    assert_eq!(stdout(&["HashMap"]), stdout(&["maps"]));

    // What two names share is printed once.
    let two = stdout(&["Map", "Set"]);
    assert_eq!(two.matches("The order in them is not fixed").count(), 1, "{two}");
    assert_eq!(two.matches("[A] allocates").count(), 1, "{two}");
}

#[test]
fn doc_suggests_names() {
    assert_eq!(stderr(&["Lst"]).trim(), "error: nothing about `Lst`: did you mean `List`?");
    assert_eq!(stderr(&["List.append"]).trim(), "error: `List` has no `append`: in Pado this is `push`");
    let digit = "in Pado this is `is_ascii_digit`, which is false for all that is not ASCII";
    assert_eq!(stderr(&["u8.is_digit"]).trim(), format!("error: `u8` has no `is_digit`: {digit}"));
    assert!(stderr(&["is_alphabetic"]).contains("this is `is_ascii_alphabetic`"));
    assert!(stderr(&["List.lock"]).contains("these have it: Mutex"));
    assert!(stderr(&["E0046"]).contains("`pado explain E0046`"));
    // The names that are found are shown all the same.
    let out = doc(&["zzzzzz", "locks"]);
    assert!(!out.status.success() && out.stdout.starts_with(b"# Locks"));
}

#[test]
fn every_link_leads_to_a_piece() {
    let topics = pieces("docs/guide");
    let mut bad = Vec::new();
    for dir in ["docs/guide", "docs/guide/std", "docs/errors", "."] {
        for (name, text) in pieces(dir) {
            for (at, _) in text.match_indices("](") {
                let target = text[at + 2..].split(')').next().unwrap();
                let label = text[..at].rsplit('[').next().unwrap().trim_matches('`');
                if !target.contains(".md") || target.starts_with("http") {
                    continue;
                }
                let path = root().join(dir).join(target);
                if !path.is_file() {
                    bad.push(format!("{dir}/{name}.md: {target} is no file"));
                } else if dir.starts_with("docs/guide") && !target.contains("errors/") {
                    // `pado doc` shows such a link as `pado doc LABEL`.
                    let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
                    let fits = match target.contains("std/") {
                        true => read(path).lines().any(|l| !l.starts_with(' ') && plain(l).contains(label)),
                        false => label == stem,
                    };
                    if !fits || !doc(&[label]).status.success() {
                        bad.push(format!("{dir}/{name}.md: `pado doc {label}` is not {target}"));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");

    // The list of `pado doc` has the first line of each topic. Other words for a topic belong to one only.
    let index = stdout(&[]);
    let mut words: BTreeSet<String> = topics.iter().map(|(name, _)| name.clone()).collect();
    for (name, text) in topics.iter().filter(|(name, _)| name != "README") {
        let mut lines = text.lines();
        assert!(lines.next().unwrap().starts_with("# ") && lines.next() == Some(""), "{name}: no title");
        let summary = lines.next().unwrap();
        assert!(summary.len() <= 80 && summary.ends_with('.') && lines.next() == Some(""), "{name}: {summary}");
        assert!(index.contains(summary), "{name}");
        let also = text.split_once("<!-- also: ").map_or("", |(_, also)| also.split(" -->").next().unwrap());
        for word in also.split(", ").filter(|w| !w.is_empty()) {
            assert!(words.insert(word.into()), "`{word}` of {name} is taken");
        }
    }
}

/// The errors name topics that exist, each once in a run. JSON has the topic in each error.
#[test]
fn errors_name_topics() {
    let topics: BTreeSet<String> = pieces("docs/guide").into_iter().map(|(name, _)| name).collect();
    let text = read(root().join("compiler/driver/show.pa"));
    let pairs: Vec<_> = text.split("(Code.").skip(1).filter_map(|p| p.split_once(", \"")).map(|(code, rest)| (code, rest.split('"').next().unwrap())).collect();
    assert!(pairs.len() > 10);
    for (code, topic) in pairs {
        assert!(topics.contains(topic), "{code} names `pado doc {topic}`, which does not exist");
    }

    let file = std::env::temp_dir().join(format!("pado_error_topics_{}.pa", std::process::id()));
    let src = "fn f(xs: Slice[i64], i: usize) -> i64 {\n    xs[i]\n}\nfn g(a: i64, b: i64) -> i64 {\n    a / b\n}\nfn main() {}\n";
    std::fs::write(&file, src).unwrap();
    let check = |format: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("check").arg(&file).arg(format).output().unwrap();
        assert!(!out.status.success());
        String::from_utf8(out.stderr).unwrap()
    };
    let human = check("--error-format=human");
    assert!(human.contains("E0046") && human.contains("E0048"), "{human}");
    assert_eq!(human.matches("`pado doc proofs`").count(), 1, "{human}");
    let json = check("--error-format=json");
    assert_eq!(json.matches("\"topic\":\"proofs\"").count(), 2, "{json}");
    let _ = std::fs::remove_file(&file);
}

/// What the start page says exists can be looked up, and it stays short.
#[test]
fn start_page_names_what_doc_finds() {
    let page = read(root().join("docs/guide/start.md"));
    assert!(page.len() < 12_000, "{} bytes", page.len());
    let list = page.split("\n## What exists\n").nth(1).unwrap().split("\n## ").next().unwrap();
    let names: Vec<&str> =
        list.lines().filter(|l| l.starts_with("- ")).flat_map(|l| l.split_once(": ").unwrap().1.split(", ")).map(|n| n.trim_matches('`')).collect();
    assert!(names.len() > 40, "{names:?}");
    stdout(&names);
    assert!(stdout(&[]).contains("`pado doc start`"));
}

#[test]
fn doc_keeps_code_and_finds_other_names() {
    // Code with `](` is no link.
    let start = stdout(&["start"]);
    assert!(start.contains("fn largest[T: Ord + Copy](xs: Slice[T])") && start.contains("fn[&n](x: i64)"), "{start}");
    // Two words, with or without quotes.
    assert_eq!(stdout(&["par", "for"]), stdout(&["par-for"]));
    assert_eq!(stdout(&["vector for"]), stdout(&["vector-for"]));
    assert_eq!(stdout(&["tail", "call"]), stdout(&["missing"]));
    // Conversions between all types, though the reference has one of each kind.
    assert!(stdout(&["to_f32"]).starts_with("numbers: to_f32(self) -> f32  // "));
    assert!(stdout(&["i64.wrapping_to_u8"]).starts_with("numbers: wrapping_to_u8(self) -> u8  // "));
    assert!(stdout(&["u8.to_char"]).contains("-> char"));
    assert!(stdout(&["overflow"]).starts_with("# Numbers"));
    // Those of a `char`, which has fewer.
    assert!(stdout(&["char.to_u32"]).starts_with("char: to_u32(self) -> u32  // "));
    assert!(stdout(&["char.to_i64"]).starts_with("char: to_i64(self) -> i64  // "));
    assert!(stderr(&["char.to_u8"]).contains("`char` has no `to_u8`"));
    assert!(stdout(&["char.hash"]).starts_with("char is Hash: hash(self) -> u64"));
}

#[test]
fn doc_shows_examples_of_values_without_a_type() {
    // `let line = "..".to_string()`, a literal, and an example of the type that is listed with it.
    let split = stdout(&["String.split_once"]);
    assert!(split.contains(".to_string()\n") && split.contains("line.split_once("), "{split}");
    assert!(stdout(&["Str.split"]).contains(".split("));
    assert!(stdout(&["char.is_ascii_hexdigit"]).contains("let c = 'F'"));
    assert!(stdout(&["String.char_indices"]).contains("text.char_indices()"));
}
