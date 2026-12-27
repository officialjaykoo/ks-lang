//! The standard library as the checker sees it: an index of all declarations, made by `build.rs`, and
//! the declarations themselves, each parsed when something first asks for it.
//!
//! So a program pays for the parts of std that it reaches and for no others, however large std gets,
//! and the compiler finds its own helpers (the scheduler behind `par for`, the sorts behind methods of
//! slices) the same way as everything else. Which names a program may write is another question:
//! those of `std.core`, and what its `use` lines name. See `MonoContext::std_decl`.
//!
//! What is parsed stays for the life of the process, for all programs it checks.

use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

use ks_syntax::{EnumDef, ExternFnDef, FnDef, ImplDef, Item, ItemKind, Span, TraitDef, TypeDef};

use crate::check::expand_std_io;
use crate::derive::{tuple_impl, MAX_TUPLE, SUPPORTED_DERIVES};
use crate::hir::{LangItem, TypeFlags};

/// The place where `SOURCE` starts. No file of a program is that long, so each place says if it is one in std.
pub const STD_START: usize = 1 << 40;

pub fn is_in_std(span: Span) -> bool {
    span.end >= STD_START
}

/// All of std, one file after the other. Its first byte has the place `STD_START`.
pub static SOURCE: &str = include_str!(concat!(env!("OUT_DIR"), "/std.ks"));

/// The module whose names need no `use`.
pub(crate) const CORE: &str = "core";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Const,
    Enum,
    ExternFn,
    Fn,
    Trait,
    Type,
}

#[derive(Debug)]
pub(crate) struct Decl {
    pub kind: Kind,
    pub name: &'static str,
    /// `core`, or the `x` of `use std.x`.
    pub module: &'static str,
    pub is_pub: bool,
    start: usize,
    end: usize,
    pub lang: Option<(LangItem, TypeFlags)>,
    pub align: Option<u32>,
    pub is_noinline: bool,
}

#[derive(Debug)]
pub(crate) struct Impl {
    /// The name of the type, for `Named` ones, primitives, `Slice`, `SliceMut` and `Array`.
    pub target: &'static str,
    /// The trait.
    pub of: Option<&'static str>,
    start: usize,
    end: usize,
    pub methods: &'static [Method],
}

#[derive(Debug)]
pub(crate) struct Method {
    pub name: &'static str,
    pub is_pub: bool,
    /// It has `self`.
    pub on_value: bool,
}

include!(concat!(env!("OUT_DIR"), "/std_index.rs"));

static ALL_DECLS: [Decl; DECLS.len()] = DECLS;
static ALL_IMPLS: [Impl; IMPLS.len()] = IMPLS;

/// The files with their text, in the order of `SOURCE`, where a line break is between two.
pub fn files() -> &'static [(&'static str, &'static str)] {
    FILES
}

/// The names of the modules.
pub(crate) fn modules() -> &'static [&'static str] {
    MODULES
}

pub(crate) fn decls() -> &'static [Decl] {
    &ALL_DECLS
}

/// What the compiler knows about each item it knows.
pub(crate) fn lang_item(item: LangItem) -> (&'static str, TypeFlags) {
    static ITEMS: LazyLock<HashMap<LangItem, (&str, TypeFlags)>> =
        LazyLock::new(|| ALL_DECLS.iter().filter_map(|d| d.lang.map(|(item, flags)| (item, (d.name, flags)))).collect());
    ITEMS[&item]
}

pub(crate) fn find(kind: Kind, name: &str) -> Option<&'static Decl> {
    index_of(kind, name).map(|i| &ALL_DECLS[i])
}

fn index_of(kind: Kind, name: &str) -> Option<usize> {
    static PLACES: LazyLock<HashMap<(Kind, &str), usize>> =
        LazyLock::new(|| ALL_DECLS.iter().enumerate().map(|(i, d)| ((d.kind, d.name), i)).collect());
    PLACES.get(&(kind, name)).copied()
}

/// The item that the compiler knows by this name.
pub(crate) fn lang_named(name: &str) -> Option<LangItem> {
    static NAMES: LazyLock<HashMap<&str, LangItem>> =
        LazyLock::new(|| ALL_DECLS.iter().filter_map(|d| d.lang.map(|(item, _)| (d.name, item))).collect());
    NAMES.get(name).copied()
}

fn parse(start: usize, end: usize) -> &'static Item {
    let mut part = ks_syntax::parse_part(SOURCE, start, end, STD_START).expect("build.rs has parsed it");
    expand_std_io(&mut part);
    Box::leak(Box::new(part.items.pop().expect("an item")))
}

/// The declarations of one kind that were parsed, in the form of the tables of the checker.
type Cells<T> = [OnceLock<T>; DECLS.len()];

fn get<T>(kind: Kind, name: &str, cells: &'static Cells<T>, make: fn(&'static Decl, &'static Item) -> Option<T>) -> Option<&'static T> {
    let i = index_of(kind, name)?;
    let d = &ALL_DECLS[i];
    Some(cells[i].get_or_init(|| make(d, parse(d.start, d.end)).expect("the kind that the index says")))
}

pub(crate) fn type_def(name: &str) -> Option<&'static (bool, &'static TypeDef)> {
    static CELLS: Cells<(bool, &TypeDef)> = [const { OnceLock::new() }; DECLS.len()];
    get(Kind::Type, name, &CELLS, |d, item| if let ItemKind::Type(t) = &item.kind { Some((d.is_pub, t)) } else { None })
}

pub(crate) fn enum_def(name: &str) -> Option<&'static (bool, &'static EnumDef)> {
    static CELLS: Cells<(bool, &EnumDef)> = [const { OnceLock::new() }; DECLS.len()];
    get(Kind::Enum, name, &CELLS, |d, item| if let ItemKind::Enum(e) = &item.kind { Some((d.is_pub, e)) } else { None })
}

pub(crate) fn trait_def(name: &str) -> Option<&'static (bool, &'static TraitDef)> {
    static CELLS: Cells<(bool, &TraitDef)> = [const { OnceLock::new() }; DECLS.len()];
    get(Kind::Trait, name, &CELLS, |d, item| if let ItemKind::Trait(t) = &item.kind { Some((d.is_pub, t)) } else { None })
}

/// Whether it is public, whether it is a test, and the function.
pub(crate) fn fn_def(name: &str) -> Option<&'static (bool, bool, &'static FnDef)> {
    static CELLS: Cells<(bool, bool, &FnDef)> = [const { OnceLock::new() }; DECLS.len()];
    get(Kind::Fn, name, &CELLS, |d, item| if let ItemKind::Fn(f) = &item.kind { Some((d.is_pub, false, f)) } else { None })
}

pub(crate) fn extern_fn_def(name: &str) -> Option<&'static (bool, &'static ExternFnDef)> {
    static CELLS: Cells<(bool, &ExternFnDef)> = [const { OnceLock::new() }; DECLS.len()];
    get(Kind::ExternFn, name, &CELLS, |d, item| if let ItemKind::ExternFn(f) = &item.kind { Some((d.is_pub, f)) } else { None })
}

/// The `comptime let` item.
pub(crate) fn constant(name: &str) -> Option<&'static Item> {
    static CELLS: Cells<&Item> = [const { OnceLock::new() }; DECLS.len()];
    get(Kind::Const, name, &CELLS, |_, item| Some(item)).copied()
}

/// All `impl` blocks of std for `target`, in the order of the files. Tuples have others: see `tuple`.
pub(crate) fn impls(target: &str) -> &'static [Impl] {
    static OF_TARGET: LazyLock<HashMap<&str, &[Impl]>> =
        LazyLock::new(|| ALL_IMPLS.chunk_by(|a, b| a.target == b.target).map(|same| (same[0].target, same)).collect());
    OF_TARGET.get(target).copied().unwrap_or_default()
}

/// The module and the block, as the tables of the checker have them.
pub(crate) type FoundImpl = (usize, &'static ImplDef);

impl Impl {
    pub(crate) fn def(&'static self) -> &'static FoundImpl {
        static CELLS: [OnceLock<FoundImpl>; IMPLS.len()] = [const { OnceLock::new() }; IMPLS.len()];
        let i = ALL_IMPLS.element_offset(self).expect("one of the index");
        CELLS[i].get_or_init(|| as_impl(parse(self.start, self.end)))
    }
}

fn as_impl(item: &'static Item) -> FoundImpl {
    let ItemKind::Impl(i) = &item.kind else { unreachable!("not an `impl`") };
    (crate::check::PRELUDE_MOD, i)
}

/// The traits that tuples of `parts` parts have because std says so.
pub(crate) fn tuple_traits(parts: usize) -> &'static [&'static str] {
    if (1..=MAX_TUPLE).contains(&parts) { SUPPORTED_DERIVES } else { &[] }
}

/// The `impl` of one of them.
pub(crate) fn tuple_impl_of(parts: usize, of: &str) -> Option<&'static FoundImpl> {
    static CELLS: [[OnceLock<FoundImpl>; SUPPORTED_DERIVES.len()]; MAX_TUPLE] =
        [const { [const { OnceLock::new() }; SUPPORTED_DERIVES.len()] }; MAX_TUPLE];
    let which = tuple_traits(parts).iter().position(|t| *t == of)?;
    Some(CELLS[parts - 1][which].get_or_init(|| as_impl(Box::leak(Box::new(tuple_impl(parts, of))))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part of std alone reads as it does in its file, with the same positions.
    #[test]
    fn parts_are_what_the_whole_has() {
        let mut whole = ks_syntax::parse_part(SOURCE, 0, SOURCE.len(), STD_START).expect("std parses");
        expand_std_io(&mut whole);
        let mut places: Vec<(usize, usize)> =
            ALL_DECLS.iter().map(|d| (d.start, d.end)).chain(ALL_IMPLS.iter().map(|i| (i.start, i.end))).collect();
        places.sort();
        let all: Vec<String> = places.iter().map(|&(start, end)| format!("{:?}", parse(start, end))).collect();
        // The index has a repeated `extern` function once.
        let found = whole.items.iter().filter(|i| all.contains(&format!("{i:?}"))).count();
        let repeated = whole.items.iter().filter(|i| matches!(&i.kind, ItemKind::ExternFn(_))).count()
            - ALL_DECLS.iter().filter(|d| d.kind == Kind::ExternFn).count();
        assert_eq!(found, all.len());
        assert_eq!(found + repeated, whole.items.len());
    }

    #[test]
    fn std_has_each_item_that_the_compiler_knows() {
        for &item in LangItem::ALL {
            let decls: Vec<&Decl> = ALL_DECLS.iter().filter(|d| d.lang.is_some_and(|(i, _)| i == item)).collect();
            let [d] = decls[..] else { panic!("`@lang({})` is there {} times", item.text(), decls.len()) };
            let kind = match item.kind() {
                crate::hir::LangKind::Struct => Kind::Type,
                crate::hir::LangKind::Enum => Kind::Enum,
                crate::hir::LangKind::Trait => Kind::Trait,
            };
            assert_eq!(d.kind, kind, "{}", d.name);
            let (_, flags) = lang_item(item);
            assert!(!flags.owns_memory || !(flags.second_class || flags.region_ref), "{}: a view does not own its memory", d.name);
        }
    }
}
