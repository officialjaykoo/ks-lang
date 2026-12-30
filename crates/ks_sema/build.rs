//! Makes the index of the standard library: for each declaration its module, its name and where it is.
//! The checker looks names up there and parses a declaration when a program first needs it, so what a
//! program does not use costs it nothing. See `src/std_index.rs`.
//!
//! The files say it all: `src/std/core/*.ks` is always in scope, `src/std/time.ks` and
//! `src/std/net/*.ks` are the modules `std.time` and `std.net`. Files that end with `_windows`,
//! `_linux` or `_macos` are for that system only, and those with `_posix` for all but Windows. Of those for one CPU
//! it takes the ones for x86-64: only the KS compiler makes programs for ARM.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ks_syntax::{Attr, Item, ItemKind};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/std");
    let system = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("src/std");
    let (mut files, mut decls, mut impls) = (String::new(), Vec::new(), Vec::new());
    let mut source = String::new();
    let mut modules = vec!["core".to_string()];
    for path in ks_files(&root) {
        let name = path.strip_prefix(&root).unwrap().with_extension("").to_str().unwrap().replace('\\', "/");
        let is_for = |of: &str| if of == "posix" { system != "windows" } else { system == of.trim_end_matches("_x86") };
        if ["windows", "linux", "macos", "posix", "linux_x86", "linux_arm"].iter().any(|of| name.ends_with(&format!("_{of}")) && !is_for(of)) {
            continue;
        }
        let module = name.split('/').next().unwrap().to_string();
        let text = std::fs::read_to_string(&path).unwrap();
        println!("cargo:rerun-if-changed={}", path.display());
        writeln!(files, "    (\"std/{name}.ks\", include_str!({:?})),", path.to_str().unwrap()).unwrap();
        // As `ksc::diag` counts: one line break between two files.
        if !source.is_empty() {
            source.push('\n');
        }
        let items = ks_syntax::parse(&text).unwrap_or_else(|e| {
            let line = text[..e.span.start].matches('\n').count() + 1;
            panic!("std/{name}.ks:{line}: {}", e.message)
        });
        let starts: Vec<usize> = items.items.iter().map(|i| line_start(&text, i)).collect();
        for (i, item) in items.items.iter().enumerate() {
            let end = starts.get(i + 1).copied().unwrap_or(text.len());
            assert!(starts[i] < end, "std/{name}.ks: two items in one line");
            let at = format!("start: {}, end: {}", source.len() + starts[i], source.len() + end);
            add(item, &module, &at, &mut decls, &mut impls).unwrap_or_else(|e| panic!("std/{name}.ks: {e}"));
        }
        source.push_str(&text);
        if !modules.contains(&module) {
            let line = format!("use std.{module}\n");
            assert!(ks_syntax::parse(&line).is_ok(), "`{module}` is a word of the language, so `use` cannot name it");
            modules.push(module);
        }
    }
    decls.sort();
    decls.dedup_by(|a, b| a.0 == b.0 && a.0.0 == "ExternFn");
    if let Some(two) = decls.windows(2).find(|two| two[0].0 == two[1].0) {
        panic!("std declares {:?} twice", two[0].0);
    }
    let mut public = HashSet::new();
    for ((_, name), code) in &decls {
        assert!(!code.contains("is_pub: true") || public.insert(name), "std has two public items `{name}`");
    }
    // Those of one type together, in the order of the files.
    impls.sort_by(|a: &(String, String), b| a.0.cmp(&b.0));

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("std.ks"), source).unwrap();
    let mut code = format!("const FILES: &[(&str, &str)] = &[\n{files}];\n");
    writeln!(code, "const MODULES: &[&str] = &{modules:?};").unwrap();
    writeln!(code, "const DECLS: [Decl; {}] = [", decls.len()).unwrap();
    decls.iter().for_each(|(_, d)| writeln!(code, "    {d},").unwrap());
    writeln!(code, "];\nconst IMPLS: [Impl; {}] = [", impls.len()).unwrap();
    impls.iter().for_each(|(_, i)| writeln!(code, "    {i},").unwrap());
    code += "];\n";
    std::fs::write(out.join("std_index.rs"), code).unwrap();
}

fn ks_files(dir: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    let mut out = Vec::new();
    for path in entries {
        if path.is_dir() {
            out.extend(ks_files(&path));
        } else if path.extension().is_some_and(|e| e == "ks") {
            out.push(path);
        }
    }
    out
}

/// Where the line with the first attribute of `item`, or with the item, starts.
fn line_start(text: &str, item: &Item) -> usize {
    let first = item.attrs.iter().map(|a| a.span.start).fold(item.span.start, usize::min);
    text[..first].rfind('\n').map_or(0, |i| i + 1)
}

/// The kind and the name of a declaration, and its code.
type Entry = ((&'static str, String), String);

fn add(item: &Item, module: &str, at: &str, decls: &mut Vec<Entry>, impls: &mut Vec<(String, String)>) -> Result<(), String> {
    let (kind, name) = match &item.kind {
        ItemKind::Fn(f) => ("Fn", &f.name),
        ItemKind::ExternFn(f) => ("ExternFn", &f.name),
        ItemKind::Type(t) => ("Type", &t.name),
        ItemKind::Enum(e) => ("Enum", &e.name),
        ItemKind::Trait(t) => ("Trait", &t.name),
        ItemKind::ComptimeConst { name, .. } => ("Const", name),
        ItemKind::Impl(i) => {
            let method = |m: &ks_syntax::ImplMethod| {
                let on_value = m.def.params.first().is_some_and(|p| p.is_self);
                format!("Method {{ name: {:?}, is_pub: {}, on_value: {on_value} }}", m.def.name, m.is_pub)
            };
            let methods: Vec<String> = i.methods.iter().map(method).collect();
            let code = format!("Impl {{ target: {:?}, of: {:?}, {at}, methods: &[{}] }}", i.target, i.trait_name, methods.join(", "));
            impls.push((i.target.clone(), code));
            return Ok(());
        }
        ItemKind::Use(_) => return Err("std has no `use`: its files see each other".into()),
        ItemKind::ComptimeBlock(_) => return Err("the index has no `comptime` blocks".into()),
    };
    let (mut lang, mut align, mut is_noinline) = ("None".to_string(), None, false);
    for a in &item.attrs {
        match (a.name.as_str(), kind) {
            // Rust checks the names.
            ("lang", "Type" | "Enum" | "Trait") => lang = lang_code(a)?,
            ("align", "Type") => align = Some(a.args[0].parse::<u32>().map_err(|e| e.to_string())?),
            ("noinline", "Fn") => is_noinline = true,
            // The parser keeps it in the function.
            ("cold", "Fn") => {}
            (other, _) => return Err(format!("the index does not know `@{other}` on `{name}`")),
        }
    }
    let code = format!(
        "Decl {{ kind: Kind::{kind}, name: {name:?}, module: {module:?}, is_pub: {}, {at}, lang: {lang}, align: {align:?}, is_noinline: {is_noinline} }}",
        item.is_pub
    );
    decls.push(((kind, name.clone()), code));
    Ok(())
}

fn lang_code(a: &Attr) -> Result<String, String> {
    let (item, flags) = a.args.split_first().ok_or("`@lang` needs the name of an item")?;
    let all = ["interior", "second_class", "owns_memory", "region_ref"];
    if let Some(flag) = flags.iter().find(|f| !all.contains(&f.as_str())) {
        return Err(format!("`@lang` has no flag `{flag}`"));
    }
    let flags: Vec<String> = all.iter().map(|name| format!("{name}: {}", flags.iter().any(|f| f == name))).collect();
    Ok(format!("Some((LangItem::{item}, TypeFlags {{ {} }}))", flags.join(", ")))
}
