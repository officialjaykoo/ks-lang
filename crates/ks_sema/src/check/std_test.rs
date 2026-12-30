//! Checks all of std at once. A program only parses and checks what it uses of std, so nothing else
//! would see a mistake in the rest.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};

use ks_syntax::{ItemKind, Module};

use crate::std_index::STD_START;

use super::generic_bodies::check_generic_bodies;
use super::modules::{ModScope, PRELUDE_MOD};
use super::mono::MonoContext;
use super::{comptime_eval, expand_std_io, items};

fn files_of(dir: &Path, ending: &str) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    let mut files: Vec<PathBuf> = entries.flat_map(|p| if p.is_dir() { files_of(&p, ending) } else { vec![p] }).collect();
    files.retain(|p| p.to_str().unwrap().ends_with(ending));
    files.sort();
    files
}

fn parse(text: &str) -> &'static Module {
    let mut module = ks_syntax::parse_part(text, 0, text.len(), STD_START).unwrap_or_else(|e| panic!("{}: {}", e.span.start, e.message));
    expand_std_io(&mut module);
    Box::leak(Box::new(module))
}

/// Checks each `impl` against its trait and each body, the generic ones with stand-ins for their type
/// parameters (see `generic_bodies`). Gives the function and the message of each error. `module` is
/// std, or files that take the place of parts of it.
fn check(mut mono: MonoContext<'static>, module: &'static Module, text: &str) -> Vec<(String, String)> {
    for item in &module.items {
        if let ItemKind::Impl(imp) = &item.kind
            && imp.trait_name.is_some()
        {
            let checked = mono.check_trait_impl(PRELUDE_MOD, imp).and_then(|(of, target)| {
                for m in &imp.methods {
                    let was_compared = mono.check_signature(PRELUDE_MOD, imp, &of, &target, &m.def)?;
                    assert!(was_compared, "`{}` of `{}` for `{}`", m.def.name, of.1, imp.target);
                }
                Ok(())
            });
            if let Err(e) = checked {
                mono.record(PRELUDE_MOD, e);
            }
        }
        if let Err(e) = items::seed_concrete_roots(&mut mono, PRELUDE_MOD, std::slice::from_ref(item)) {
            mono.record(PRELUDE_MOD, e);
        }
    }
    let _ = comptime_eval::drain_worklist(&mut mono);
    let stubs = Box::leak(Box::new(OnceCell::new()));
    let mut errors = std::mem::take(&mut mono.errors);
    errors.extend(check_generic_bodies(&mut mono, &[(PRELUDE_MOD, module)], stubs, true, false));
    errors.iter().map(|e| (function_at(text, e.span.start - STD_START), format!("{} {}", e.code, e.message))).collect()
}

/// `Type.name` or `name` of the function that has the place `at`.
fn function_at(text: &str, at: usize) -> String {
    let end = text[at..].find('\n').map_or(text.len(), |n| at + n);
    let mut name = None;
    for line in text[..end].lines().rev() {
        if name.is_none() {
            name = line.split_once("fn ").map(|(_, rest)| (rest.split(['(', '[']).next().unwrap(), line.starts_with(' ')));
        }
        match name {
            Some((name, false)) => return name.into(),
            Some((name, true)) if line.starts_with("impl") || line.contains("trait ") && !line.starts_with(' ') => {
                let of = line.split_once(" for ").or(line.split_once("] ")).or(line.split_once(' ')).unwrap().1;
                return format!("{}.{name}", of.split(['[', ' ']).next().unwrap());
            }
            _ => {}
        }
    }
    text[at..end].into()
}

fn with_much_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, f).unwrap().join().unwrap())
}

fn new_mono() -> MonoContext<'static> {
    let mut mono = MonoContext::new();
    mono.mod_scopes.push(ModScope::new("prelude".into()));
    mono
}

/// These use more of their types than their bounds say. The compiler only calls them with types that
/// fit, so no stand-in is right for them, and `USES` has a call of each.
const NEED_REAL_TYPES: &[&str] = &[
    "ChainAdapter.next", "FilterAdapter.next", "MapAdapter.next",
    "Mutex.drop", "Mutex.into_inner", "Mutex.lock", "Mutex.new", "Mutex.try_lock",
    "RwLock.drop", "RwLock.into_inner", "RwLock.new", "RwLock.read", "RwLock.write",
    "SliceMut.fill", "SoaIter.next", "SoaRevIter.next", "TrustedKey.get", "__iter_all", "__iter_any",
    "__iter_collect_list", "__iter_collect_map", "__iter_collect_set", "__iter_collect_string", "__iter_find", "__iter_fold",
    "__iter_sum_f32", "__iter_sum_f64", "__iter_sum_i32", "__iter_sum_i64", "__iter_sum_u64", "__iter_sum_usize",
    "__soa_first", "__soa_get", "__soa_last", "__vq_sort2", "__vq_sort_4_rows", "__vq_sort_in_row",
];

/// The same for iterators that only the compiler in KS makes and calls.
const NEED_REAL_TYPES_IN_KS: &[&str] = &["FilterMapAdapter.next", "TakeWhileAdapter.next", "__iter_position"];

const USES: &str = r#"
use std.sync.Mutex
use std.sync.RwLock
@derive(Clone, Copy)
@soa type P { x: i64, y: f64 }
fn iterators(xs: List[i64], text: Str) {
    let _ = xs.iter().map(fn(x) => x + 1).filter(fn(x) => x > 2).chain(xs.iter().map(fn(x) => x)).sum()
    let _ = xs.iter().all(fn(x) => x > 0) && xs.iter().any(fn(x) => x > 0)
    let _ = xs.iter().find(fn(x) => x > 0)
    let _ = xs.iter().fold(0, fn(a: i64, x: i64) => a + x)
    let _: List[i64] = xs.iter().map(fn(x) => x).collect()
    let _: Set[i64] = xs.iter().map(fn(x) => x).collect()
    let _: Map[i64, i64] = xs.iter().map(fn(x) => (x, x)).collect()
    let _: String = text.chars().collect()
    let _ = xs.iter().map(fn(x) => x.to_f64()).sum() + xs.clone().into_iter().map(fn(x) => 0.5).sum()
    let _ = xs.iter().map(fn(x) => 1.5f32).sum()
    let _ = xs.iter().map(fn(x) => 1i32).sum()
    let _ = xs.iter().map(fn(x) => 1u64).sum()
    let _ = xs.iter().map(fn(x) => 1usize).sum()
}
fn locks() {
    let m = Mutex.new(1)
    { let g = m.lock() }
    { let g = m.try_lock() }
    let _ = m.into_inner()
    let l = RwLock.new(1)
    { let g = l.read() }
    { let g = l.write() }
    let _ = l.into_inner()
}
fn sorts(inout a: List[i64], inout b: List[f64], inout c: List[i32], inout d: List[f32], inout e: List[u64], ps: List[P]) {
    a.sort_unstable()
    b.sort_unstable()
    c.sort_unstable()
    d.sort_unstable()
    e.sort_unstable()
    a.as_slice_mut().fill(0)
    let _ = ps.iter().map(fn(p) => p.x).sum()
    let _ = ps.iter().rev().next()
    let _ = ps.first()
    let _ = ps.last()
}
fn keys(k: TrustedKey[i64]) -> i64 { k.get() }
fn main() {}
"#;

#[test]
fn all_of_std_is_right() {
    let text = crate::std_index::SOURCE;
    let errors = with_much_stack(|| check(new_mono(), parse(text), text));
    let wrong: Vec<_> = errors.iter().filter(|(f, _)| !NEED_REAL_TYPES.contains(&f.as_str()) && !NEED_REAL_TYPES_IN_KS.contains(&f.as_str())).map(|(f, e)| format!("{f}: {e}")).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let fine: Vec<_> = NEED_REAL_TYPES.iter().filter(|f| !errors.iter().any(|(g, _)| g == *f)).collect();
    assert!(fine.is_empty(), "bounds are enough for {fine:?}: take them out of the list");

    let hir = with_much_stack(|| super::check_module(&ks_syntax::parse(USES).unwrap()));
    let hir = hir.unwrap_or_else(|e| panic!("{} {}", e.code, e.message));
    let unused = |f: &&&str| {
        let (of, name) = f.split_once('.').unwrap_or(("", f));
        !hir.functions.iter().any(|h| h.name.contains(of) && h.name.contains(name))
    };
    let unused: Vec<_> = NEED_REAL_TYPES.iter().filter(unused).collect();
    assert!(unused.is_empty(), "`USES` does not call {unused:?}");
}

/// The files of another system, in the place of those of this one, with the rest of std.
#[test]
fn the_files_of_the_other_platform_are_right() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/std");
    let (windows, linux) = (vec!["_windows.ks"], vec!["_posix.ks", "_linux.ks", "_linux_x86.ks"]);
    let (this, other) = if cfg!(windows) { (windows, linux) } else { (linux, windows) };
    let of = |endings: &[&str]| endings.iter().flat_map(|e| files_of(&root, e)).collect::<Vec<_>>();
    let read = |files: Vec<PathBuf>| files.iter().map(|f| std::fs::read_to_string(f).unwrap()).collect::<Vec<_>>().join("\n");
    let common = read(files_of(&root, ".ks").into_iter().filter(|p| !this.iter().chain(&other).chain(&["_linux_arm.ks"]).any(|e| p.to_str().unwrap().ends_with(e))).collect());
    let (this_text, text) = (read(of(&this)), read(of(&other)));
    let (this, module) = (parse(&this_text), parse(&text));

    // What the shared files take from this platform is there on the other one, with the same signature.
    let is_in = |text: &str, name: &str| text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == name);
    let head = |text: &str, name: &str| {
        let line = text.lines().find(|l| l.trim_start_matches("pub ").trim_start_matches("unsafe ").strip_prefix("fn ").is_some_and(|r| r.split(['(', '[']).next() == Some(name)));
        line.map(|l| l.split(" {").next().unwrap().to_string())
    };
    let mut wrong = Vec::new();
    for item in &this.items {
        let ItemKind::Fn(f) = &item.kind else { continue };
        let (here, there) = (head(&this_text, &f.name), head(&text, &f.name));
        if is_in(&common, &f.name) && here != there || there.is_none() && is_in(&text, &f.name) {
            wrong.push(format!("`{}` is {here:?} here and {there:?} there", f.name));
        }
    }

    let mut mono = new_mono();
    mono.fn_defs.std_comes_last();
    mono.extern_fn_defs.std_comes_last();
    for item in &module.items {
        match &item.kind {
            ItemKind::Fn(f) => mono.fn_defs.insert((PRELUDE_MOD, f.name.clone()), (item.is_pub, false, f)),
            ItemKind::ExternFn(f) => mono.extern_fn_defs.insert((PRELUDE_MOD, f.name.clone()), (item.is_pub, f)),
            _ => wrong.push("only functions depend on the platform".into()),
        }
    }
    wrong.extend(with_much_stack(|| check(mono, module, &text)).into_iter().map(|(f, e)| format!("{f}: {e}")));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
