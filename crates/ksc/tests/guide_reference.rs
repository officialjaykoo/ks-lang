//! `docs/guide/25-reference.md` lists all of std. These tests keep it that way: the signatures come from the
//! sources of std and from the compiler's tables, the notes behind them are written by hand.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const CHAPTER: &str = "25-reference.md";

/// `(type or trait, line)`, as in `("List[T]", "push(inout self, move val: T)")`. The line of a method of
/// `impl[T: Ord] List[T]` starts with `[T: Ord] `.
type Entries = BTreeSet<(String, String)>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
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
    let out = out.replace("inout at: usize", "inout at: INDEX");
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
    words.trim_end().replace("INDEX", "usize")
}

/// The public types, functions and traits of the sources of std.
fn from_std() -> Entries {
    let mut out = Entries::new();
    let dir = root().join("crates/ks_sema/src/std");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    for file in files {
        let text = read(file);
        // The `impl`, `trait` or `enum` the line is in, the bounds of the `impl`, and if all in it is public.
        let mut inside: Option<(String, String, bool)> = None;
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
                        Some((of, ty)) if !ty.starts_with("__") && !of.starts_with("Channel") && of != "Drop" => {
                            if !is_primitive(ty) && ty != "BlockingIo" {
                                out.insert((ty.into(), format!("is {of}")));
                            }
                        }
                        Some(_) => {}
                        None if !one_line => inside = Some((target.into(), bounds(generics), false)),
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
                    out.insert((name.trim_end_matches(['{', ' ']).into(), String::new()));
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
    let text = read(root().join("docs/guide").join(CHAPTER));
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
        if fence == "ks" {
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
        "docs/guide/{CHAPTER} is not what std has.\nIn std only:\n{missing}In the chapter only:\n{stale}"
    );
    assert!(doc.without_note.is_empty(), "no note after `//`: {:#?}", doc.without_note);
}

/// Traits, and types like `TcpStream` that have no methods.
fn std_heading(ty: &str) -> bool {
    ty.starts_with("trait ") || ["TcpListener", "TcpStream", "ThreadScope", "TaskGroup"].contains(&ty)
}

/// The strings of `const NAME: &[&str] = &[...]` in the compiler.
fn table(file: &str, name: &str) -> BTreeSet<String> {
    let text = read(root().join("crates/ks_sema/src/check").join(file));
    let start = text.find(&format!("const {name}: ")).unwrap_or_else(|| panic!("no `{name}` in {file}"));
    let list = text[start..].split_once("= &[").unwrap().1.split_once("];").unwrap().0;
    list.split('"').skip(1).step_by(2).map(String::from).collect()
}

#[test]
fn chapter_lists_what_the_compiler_makes() {
    let doc = chapter();
    let mut simd = table("similar.rs", "SIMD_METHODS");
    simd.extend(table("similar.rs", "SIMD_FUNCTIONS"));
    simd.extend(["load_unchecked", "store_unchecked"].map(String::from));
    assert_eq!(doc.built_in["Simd[T, N]"], simd);
    assert_eq!(doc.built_in["Mask[T, N]"], table("similar.rs", "MASK_METHODS"));
    assert_eq!(doc.built_in["any Iter"], table("methods/iter_dispatch.rs", "ITER_METHODS"));

    // `doc_examples` compiles the examples of the chapter, so what they call exists.
    let called: BTreeSet<&str> =
        doc.examples.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect();
    for (ty, names) in &doc.built_in {
        for name in names {
            assert!(called.contains(name.as_str()), "`{name}` of `{ty}` is in no example of docs/guide/{CHAPTER}");
        }
    }
}
