use std::collections::{HashMap, HashSet};

use ks_syntax::{GenericParam, Item, ItemKind, Param, ParamConv, Span};

use crate::hir::{BuiltinType, MvTarget, Ty};

use super::modules::{ImportedMod, TargetKey, PRELUDE_MOD};
use super::mono::MonoContext;
use super::{err, SemaError};

/// Pass 1: register all top-level items (types, enums, traits, functions) per module.
pub(super) fn register_module_items<'a>(
    mono: &mut MonoContext<'a>,
    mod_id: usize,
    items: &'a [Item],
) -> Result<(), SemaError> {
    for item in items {
        check_no_useless_pub(item)?;
        check_declared_names(&item.kind, item.span)?;
        check_no_name_twice(&item.kind)?;
        let is_pub = item.is_pub;
        let mut is_repr_c = false;
        let mut is_soa = false;
        let mut explicit_align: Option<u32> = None;
        let mut export_name: Option<String> = None;
        let mut mv_attr: Option<(Vec<MvTarget>, ks_syntax::Span)> = None;
        let mut ref_attr: Option<(String, Option<f64>, ks_syntax::Span)> = None;
        let mut ref_cases: Vec<(&'a [ks_syntax::Expr], ks_syntax::Span)> = Vec::new();
        for a in &item.attrs {
            match a.name.as_str() {
                "c" => {
                    if !matches!(item.kind, ItemKind::Type(_)) {
                        return Err(err("`@c` is only supported on `type` struct definitions", a.span));
                    }
                    if !a.args.is_empty() {
                        return Err(err("`@c` takes no arguments", a.span));
                    }
                    is_repr_c = true;
                }
                "soa" => {
                    if !matches!(item.kind, ItemKind::Type(_)) {
                        return Err(err("`@soa` is only supported on `type` struct definitions", a.span));
                    }
                    if !a.args.is_empty() {
                        return Err(err("`@soa` takes no arguments", a.span));
                    }
                    is_soa = true;
                }
                "align" => {
                    if !matches!(item.kind, ItemKind::Type(_)) {
                        return Err(err("`@align(N)` is only supported on `type` struct definitions", a.span));
                    }
                    if a.args.len() != 1 {
                        return Err(err("`@align(N)` requires a single power-of-two byte alignment", a.span));
                    }
                    let Ok(n) = a.args[0].parse::<u32>() else {
                        return Err(err("`@align(N)` requires a positive integer power of two", a.span));
                    };
                    if n == 0 || !n.is_power_of_two() || n > 4096 {
                        return Err(err("`@align(N)` must be a power of two between 1 and 4096", a.span));
                    }
                    explicit_align = Some(n);
                }
                "export" => {
                    if !matches!(item.kind, ItemKind::Fn(_)) {
                        return Err(err("`@export` is only supported on top-level `fn` definitions", a.span));
                    }
                    if a.args.len() != 1 || a.args[0].is_empty() {
                        return Err(err("`@export(\"symbol\")` requires a single non-empty symbol name string", a.span));
                    }
                    export_name = Some(a.args[0].clone());
                }
                "cold" => {
                    if !matches!(item.kind, ItemKind::Fn(_)) {
                        return Err(err("`@cold` is only supported on `fn` definitions", a.span));
                    }
                    if !a.args.is_empty() {
                        return Err(err("`@cold` takes no arguments", a.span));
                    }
                }
                "link" => {
                    if a.args.len() != 1 || a.args[0].is_empty() {
                        return Err(err("`@link(\"lib\")` requires a single non-empty library name string", a.span));
                    }
                    if !mono.link_libs.contains(&a.args[0]) {
                        mono.link_libs.push(a.args[0].clone());
                    }
                }
                "reference" => {
                    if !matches!(item.kind, ItemKind::Fn(_)) {
                        return Err(err(
                            "`@reference` is only supported on top-level `fn` definitions",
                            a.span,
                        ));
                    }
                    if ref_attr.is_some() {
                        return Err(err(
                            "duplicate `@reference` attribute on function",
                            a.span,
                        ));
                    }
                    if a.args.is_empty() || a.args.len() > 2 {
                        return Err(err(
                            "`@reference` expects `(plain_fn)` or `(plain_fn, tol = <float>)`",
                            a.span,
                        ));
                    }
                    let target = a.args[0].clone();
                    if target.contains('=') {
                        return Err(err(
                            "`@reference` first argument must be the reference function name",
                            a.span,
                        ));
                    }
                    let mut tol = None;
                    if let Some(opt) = a.args.get(1) {
                        if let Some(val_str) = opt.strip_prefix("tol=") {
                            let Ok(v) = val_str.parse::<f64>() else {
                                return Err(err(
                                    format!("`@reference` invalid tolerance `{val_str}`"),
                                    a.span,
                                ));
                            };
                            if !v.is_finite() || v < 0.0 {
                                return Err(err(
                                    "`@reference` tolerance must be finite and non-negative",
                                    a.span,
                                ));
                            }
                            tol = Some(v);
                        } else {
                            return Err(err(
                                format!(
                                    "`@reference` unknown option `{opt}`; expected `tol = <float>`"
                                ),
                                a.span,
                            ));
                        }
                    }
                    ref_attr = Some((target, tol, a.span));
                }
                "reference_case" => {
                    if !matches!(item.kind, ItemKind::Fn(_)) {
                        return Err(err(
                            "`@reference_case` is only supported on top-level `fn` definitions",
                            a.span,
                        ));
                    }
                    ref_cases.push((a.expr_args.as_slice(), a.span));
                }
                "multiversion" => {
                    if !matches!(item.kind, ItemKind::Fn(_)) {
                        return Err(err(
                            "`@multiversion` is only supported on top-level `fn` definitions",
                            a.span,
                        ));
                    }
                    if mv_attr.is_some() {
                        return Err(err(
                            "duplicate `@multiversion` attribute on function",
                            a.span,
                        ));
                    }
                    if a.args.is_empty() {
                        return Err(err(
                            "`@multiversion` requires at least one target feature set (e.g. `@multiversion(avx2, avx512)`)",
                            a.span,
                        ));
                    }
                    let mut targets = Vec::with_capacity(a.args.len());
                    for arg in &a.args {
                        let t = match arg.as_str() {
                            "avx2" => MvTarget::Avx2,
                            "avx512" => MvTarget::Avx512,
                            other => {
                                return Err(err(
                                    format!(
                                        "unknown `@multiversion` target `{other}`; supported targets are `avx2`, `avx512`"
                                    ),
                                    a.span,
                                ));
                            }
                        };
                        if targets.contains(&t) {
                            return Err(err(
                                format!("duplicate `@multiversion` target `{arg}`"),
                                a.span,
                            ));
                        }
                        targets.push(t);
                    }
                    mv_attr = Some((targets, a.span));
                }
                "test" | "fast_math" => {
                    if !matches!(item.kind, ItemKind::Fn(_)) {
                        return Err(err(
                            format!("`@{}` is only supported on `fn` definitions", a.name),
                            a.span,
                        ));
                    }
                    if !a.args.is_empty() {
                        return Err(err(format!("`@{}` takes no arguments", a.name), a.span));
                    }
                }
                // Already expanded.
                "derive" => {}
                name => return Err(err(format!("only the standard library may use `@{name}`"), a.span)),
            }
        }
        match &item.kind {
            ItemKind::Type(t) => {
                let key = (mod_id, t.name.clone());
                if mono.type_defs.contains_key(&key) || mono.enum_defs.contains_key(&key) {
                    return Err(err(format!("duplicate type `{}`", t.name), t.span));
                }
                if is_repr_c && is_soa {
                    return Err(err(
                        format!(
                            "`@soa` cannot be used on `@c` struct `{}`: `@c` requires C AoS layout",
                            t.name
                        ),
                        t.span,
                    ));
                }
                if is_repr_c {
                    mono.type_is_repr_c.insert(key.clone());
                }
                if is_soa {
                    mono.type_is_soa.insert(key.clone());
                }
                if let Some(al) = explicit_align {
                    mono.type_align.insert(key.clone(), al);
                }
                mono.declared_copies.insert(key.clone(), super::copies::declared(item));
                mono.type_defs.insert(key, (is_pub, t));
            }
            ItemKind::Enum(e) => {
                let key = (mod_id, e.name.clone());
                if mono.type_defs.contains_key(&key) || mono.enum_defs.contains_key(&key) {
                    return Err(err(format!("duplicate type `{}`", e.name), e.span));
                }
                for v in &e.variants {
                    mono.user_variant_owner
                        .entry((mod_id, v.name.clone()))
                        .or_insert_with(|| e.name.clone());
                }
                mono.declared_copies.insert(key.clone(), super::copies::declared(item));
                mono.enum_defs.insert(key, (is_pub, e));
            }
            ItemKind::Trait(tr) => {
                if let Some(g) = tr.generics.first() {
                    let mut e = err(format!("trait `{}` cannot have type parameters", tr.name), g.span);
                    e.code = "E0014";
                    e.hint = Some(format!("write `type {}` in the trait: each `impl` gives it a type", g.name));
                    return Err(e);
                }
                let on_value = |m: &&ks_syntax::TraitMethod| m.params.first().is_some_and(|p| p.is_self) && is_word_method(&m.name);
                if let Some(m) = tr.methods.iter().find(on_value) {
                    no_word_method(&m.name, m.span)?;
                }
                let key = (mod_id, tr.name.clone());
                if mono.trait_defs.contains_key(&key) {
                    return Err(err(format!("duplicate trait `{}`", tr.name), tr.span));
                }
                mono.impls.add_program_trait(tr);
                mono.trait_defs.insert(key, (is_pub, tr));
            }
            ItemKind::Fn(f) => {
                if mod_id == 1 && f.name == "main" {
                    check_main(f)?;
                }
                let key = (mod_id, f.name.clone());
                if mono.fn_defs.contains_key(&key) || mono.extern_fn_defs.contains_key(&key) {
                    return Err(err(format!("duplicate function `{}`", f.name), f.span));
                }
                let is_test = item.attrs.iter().any(|a| a.name == "test");
                let has_export = export_name.is_some();
                if let Some(exp) = export_name {
                    mono.fn_export_names.insert(key.clone(), exp);
                }
                if let Some((targets, mv_span)) = mv_attr {
                    if !f.generics.is_empty() || f.params.iter().any(|p| p.conv == ParamConv::Comptime) {
                        return Err(err(
                            format!(
                                "`@multiversion` is not supported on generic or `comptime`-parameterized function `{}`",
                                f.name
                            ),
                            mv_span,
                        ));
                    }
                    if has_export {
                        return Err(err(
                            format!(
                                "`@multiversion` cannot be combined with `@export` on function `{}`",
                                f.name
                            ),
                            mv_span,
                        ));
                    }
                    mono.fn_multiversion.insert(key.clone(), targets);
                }
                if let Some((ref_name, tol, attr_span)) = ref_attr {
                    if !f.generics.is_empty() || fn_has_comptime_param(f) || fn_has_fn_param(f) {
                        return Err(err(
                            format!("`@reference` is not supported on generic function `{}`", f.name),
                            attr_span,
                        ));
                    }
                    mono.reference_specs.push(super::mono::ReferenceSpec {
                        mod_id,
                        fast_name: f.name.clone(),
                        ref_name,
                        tol,
                        attr_span,
                        cases: ref_cases,
                    });
                } else if let Some((_, cspan)) = ref_cases.first() {
                    return Err(err(
                        "`@reference_case` requires `@reference(plain_fn)` on the same function",
                        *cspan,
                    ));
                }
                mono.fn_defs.insert(key, (is_pub, is_test, f));
            }
            ItemKind::ExternFn(ef) => {
                if ef.abi != "C" {
                    return Err(err(
                        format!("FFI error: unsupported extern ABI `\"{}\"`; only `\"C\"` is supported", ef.abi),
                        ef.span,
                    ));
                }
                let key = (mod_id, ef.name.clone());
                if mono.fn_defs.contains_key(&key) {
                    return Err(err(format!("duplicate function `{}`", ef.name), ef.span));
                }
                // Identical duplicate `extern "C" fn` declarations are allowed; conflicting
                // signatures are checked in `check_and_instantiate_extern_fn_def` (E0038).
                mono.extern_fn_defs.insert_first(key, (is_pub, ef));
            }
            ItemKind::ComptimeConst { name, .. } => {
                let key = (mod_id, name.clone());
                if mono.comptime_const_vis.contains_key(&key) {
                    return Err(err(format!("duplicate comptime constant `{name}`"), item.span));
                }
                mono.comptime_const_vis.insert(key, is_pub);
            }
            ItemKind::Impl(_) | ItemKind::Use(_) | ItemKind::ComptimeBlock(_) => {}
        }
    }
    Ok(())
}

/// Built-in types that may come later.
const LATER_TYPES: [&str; 5] = ["f16", "bf16", "f128", "i256", "u256"];

/// Rejects items and type parameters that take the name of a built-in type: the built-in would win
/// in some places and the declaration in others.
fn check_declared_names(item: &ItemKind, span: Span) -> Result<(), SemaError> {
    let check = |name: &str, span: Span| {
        if LATER_TYPES.contains(&name) {
            let mut e = err(format!("duplicate definition of `{name}`: the name is kept for a built-in type of a later version"), span);
            e.hint = Some("choose another name".into());
            return Err(e);
        }
        if BuiltinType::parse(name).is_none() && Ty::from_primitive_name(name).is_none() && name != "Self" {
            return Ok(());
        }
        let mut e = err(format!("duplicate definition of the built-in type `{name}`"), span);
        e.hint = Some("choose another name; built-in types cannot be declared again".into());
        Err(e)
    };
    let check_generics =
        |generics: &[GenericParam]| generics.iter().try_for_each(|g| check(&g.name, g.span));
    match item {
        ItemKind::Type(t) => {
            check(&t.name, t.span)?;
            check_not_variant_of_std(&t.name, t.span)?;
            check_generics(&t.generics)
        }
        ItemKind::Enum(e) => {
            check(&e.name, e.span)?;
            check_not_variant_of_std(&e.name, e.span)?;
            check_generics(&e.generics)
        }
        ItemKind::Trait(t) => {
            check(&t.name, t.span)?;
            check_not_variant_of_std(&t.name, t.span)?;
            check_generics(&t.generics)?;
            t.assoc_types.iter().try_for_each(|a| check(a, t.span))?;
            t.methods.iter().try_for_each(|m| check_generics(&m.generics))
        }
        ItemKind::Impl(i) => {
            check_generics(&i.generics)?;
            i.methods.iter().try_for_each(|m| check_generics(&m.def.generics))
        }
        ItemKind::Fn(f) => {
            check(&f.name, f.span)?;
            check_not_variant_of_std(&f.name, f.span)?;
            check_generics(&f.generics)
        }
        ItemKind::ComptimeConst { name, .. } => check(name, span).and_then(|()| check_not_variant_of_std(name, span)),
        ItemKind::ExternFn(f) => check_not_variant_of_std(&f.name, f.span),
        ItemKind::Use(_) | ItemKind::ComptimeBlock(_) => Ok(()),
    }
}

/// Rejects `Some`, `None`, `Ok` and `Err` as the name of an item or a variable: they mean the variants of std
/// wherever they are written without the enum.
fn check_not_variant_of_std(name: &str, span: Span) -> Result<(), SemaError> {
    let Some((item, _)) = super::prelude::prelude_variant(name) else {
        return Ok(());
    };
    let mut e = err(format!("duplicate definition of `{name}`: it is a variant of `{}` everywhere", item.text()), span);
    e.hint = Some("choose another name; only a variant of an `enum` can have this one".into());
    Err(e)
}

/// The name of a new variable.
pub(super) fn check_variable_name(name: &str, span: Span) -> Result<(), SemaError> {
    check_not_variant_of_std(name, span)
}

/// Rejects a name that is declared twice in one list, where one of the two would win silently.
pub(super) fn check_names<'n>(what: &str, names: impl IntoIterator<Item = (&'n str, Span)>) -> Result<(), SemaError> {
    let mut seen = std::collections::HashSet::new();
    for (name, span) in names {
        if matches!(what, "parameter" | "name") {
            check_variable_name(name, span)?;
        }
        if name != "_" && !seen.insert(name) {
            return Err(err(format!("duplicate {what} `{name}`"), span));
        }
    }
    Ok(())
}

fn check_no_name_twice(item: &ItemKind) -> Result<(), SemaError> {
    let generics = |all: &[&[GenericParam]]| {
        check_names("type parameter", all.iter().flat_map(|g| g.iter()).map(|g| (g.name.as_str(), g.span)))
    };
    // `n` in `fn f[comptime n: usize](n: i64)` could be either.
    let params = |generics: &[GenericParam], params: &[Param]| {
        let values = generics.iter().filter(|g| g.is_comptime).map(|g| (g.name.as_str(), g.span));
        check_names("parameter", values.chain(params.iter().map(|p| (p.name.as_str(), p.span))))
    };
    match item {
        ItemKind::Type(t) => generics(&[&t.generics]),
        ItemKind::Enum(e) => {
            generics(&[&e.generics])?;
            check_names("variant", e.variants.iter().map(|v| (v.name.as_str(), v.span)))
        }
        ItemKind::Trait(t) => {
            check_names("associated type", t.assoc_types.iter().map(|a| (a.as_str(), t.span)))?;
            check_names("method", t.methods.iter().map(|m| (m.name.as_str(), m.span)))?;
            t.methods.iter().try_for_each(|m| {
                let assoc = t.assoc_types.iter().map(|a| (a.as_str(), t.span));
                check_names("type parameter", assoc.chain(m.generics.iter().map(|g| (g.name.as_str(), g.span))))?;
                params(&m.generics, &m.params)
            })
        }
        ItemKind::Impl(i) => {
            check_names("associated type", i.assoc_types.iter().map(|(a, _, span)| (a.as_str(), *span)))?;
            i.methods.iter().try_for_each(|m| {
                generics(&[&i.generics, &m.def.generics])?;
                let assoc = i.assoc_types.iter().map(|(a, _, span)| (a.as_str(), *span));
                check_names("type parameter", assoc.chain(m.def.generics.iter().map(|g| (g.name.as_str(), g.span))))?;
                params(&[&i.generics[..], &m.def.generics].concat(), &m.def.params)
            })
        }
        ItemKind::Fn(f) => {
            generics(&[&f.generics])?;
            params(&f.generics, &f.params)
        }
        ItemKind::ExternFn(_) | ItemKind::ComptimeConst { .. } | ItemKind::Use(_) | ItemKind::ComptimeBlock(_) => Ok(()),
    }
}

/// Two `use` lines with the same last name, where one of the two would win silently.
fn name_brought_in_twice(name: &str, first: &[String], second: &[String], span: Span) -> SemaError {
    let (first, second) = (first.join("."), second.join("."));
    if first == second {
        let fix = ks_syntax::Fix::single("remove this line", ks_syntax::Applicability::MachineApplicable, span, "");
        let mut e = super::err_with_fix(format!("duplicate `use {second}`"), span, fix);
        e.hint = Some("remove this line".into());
        return e;
    }
    let mut e = err(format!("duplicate name `{name}`: `use {first}` brings it in too"), span);
    e.hint = Some(match second.rsplit_once('.') {
        Some((module, _)) if module != "std" => {
            let alias = module.rsplit('.').next().unwrap_or(module);
            format!("keep one of the two lines; for the other, write `use {module}` and then `{alias}.{name}`")
        }
        _ => "keep one of the two lines, or rename the module".into(),
    });
    e
}

/// The name that an item declares in its file, and where. A `use` line brings one in.
fn declared_name(item: &Item) -> Option<(&str, Span)> {
    Some(match &item.kind {
        ItemKind::Type(t) => (&t.name, t.span),
        ItemKind::Enum(e) => (&e.name, e.span),
        ItemKind::Trait(t) => (&t.name, t.span),
        ItemKind::Fn(f) => (&f.name, f.span),
        ItemKind::ExternFn(f) => (&f.name, f.span),
        ItemKind::ComptimeConst { name, .. } => (name, item.span),
        ItemKind::Use(segments) => (segments.last()?, item.span),
        ItemKind::Impl(_) | ItemKind::ComptimeBlock(_) => return None,
    })
}

/// A name stands for one thing in a file. Of a type and a constant called `P`, only one could have `P.f()`.
pub(super) fn check_brought_in_once(mono: &mut MonoContext<'_>, mod_id: usize, items: &[Item]) {
    let mut known: HashMap<&str, &Item> = HashMap::new();
    for item in items {
        let Some((name, span)) = declared_name(item) else { continue };
        let Some(first) = known.insert(name, item) else { continue };
        let e = match (&first.kind, &item.kind) {
            (ItemKind::Use(a), ItemKind::Use(b)) => name_brought_in_twice(name, a, b, span),
            (ItemKind::Use(segments), _) => declared_and_brought_in(name, segments, first.span),
            (_, ItemKind::Use(segments)) => declared_and_brought_in(name, segments, span),
            (ItemKind::ExternFn(_), ItemKind::ExternFn(_)) => continue,
            _ => {
                let mut e = err(format!("duplicate name `{name}`: this file declares it twice"), span);
                e.hint = Some("rename one of the two".into());
                e
            }
        };
        mono.record(mod_id, e);
    }
}

/// `use m.f` in a file with a `fn f`: every `f` would mean the one of the file, and the line do nothing.
fn declared_and_brought_in(name: &str, segments: &[String], span: Span) -> SemaError {
    let mut e = err(format!("duplicate name `{name}`: this file declares it, and `use {}` brings it in", segments.join(".")), span);
    e.hint = Some(match segments {
        [module @ .., _] if module.len() > 1 || module.first().is_some_and(|m| m != "std") => {
            format!("remove the line; for the other one, write `use {}` and then `{}.{name}`", module.join("."), module[module.len() - 1])
        }
        _ => "rename the declaration, or remove the line".into(),
    });
    e
}

/// `pub` in front of what has no visibility of its own.
fn check_no_useless_pub(item: &Item) -> Result<(), SemaError> {
    let (what, hint) = match &item.kind {
        ItemKind::Impl(_) => ("an `impl`", "write `pub` in front of the methods that other modules may call"),
        ItemKind::Use(_) => ("a `use` line", "a name can be used only from the module that declares it"),
        ItemKind::ComptimeBlock(_) => ("a `comptime` block", "remove `pub`"),
        _ => return Ok(()),
    };
    if !item.is_pub {
        return Ok(());
    }
    let mut e = err(format!("`pub` has no meaning in front of {what}"), item.span);
    (e.code, e.hint) = ("E0002", Some(hint.into()));
    Err(e)
}

/// `main` is called without arguments, and nothing would look at what it returns.
fn check_main(f: &ks_syntax::FnDef) -> Result<(), SemaError> {
    let returns = f.ret_ty.as_ref().filter(|t| {
        !matches!(&t.kind, ks_syntax::TypeExprKind::Unit) && !matches!(&t.kind, ks_syntax::TypeExprKind::Named { name, .. } if name == "Never")
    });
    if f.params.is_empty() && f.generics.is_empty() && returns.is_none() {
        return Ok(());
    }
    let span = returns.map_or(f.span, |t| t.span);
    let mut e = err("`main` has no parameters and returns nothing", span);
    e.code = "E0006";
    e.hint = Some("write `fn main() { ... }`; read the arguments with `io.args()`, and handle an error in `main`".into());
    Err(e)
}

/// Rejects the methods of an `impl` that no call could reach.
fn check_reachable(mono: &MonoContext<'_>, mod_id: usize, imp: &ks_syntax::ImplDef, target: &TargetKey) -> Result<(), SemaError> {
    use ks_syntax::TypeExprKind;
    let name = target.display_name();
    let is_method = |m: &ks_syntax::ImplMethod| m.def.params.first().is_some_and(|p| p.is_self);
    let fails = |message: String, hint: String, span: Span| {
        let mut e = err(message, span);
        (e.code, e.hint) = ("E0007", Some(hint));
        Err(e)
    };
    if let Some(m) = imp.methods.iter().find(|m| is_method(m) && is_word_method(&m.def.name)) {
        return no_word_method(&m.def.name, m.def.span);
    }
    let TargetKey::Named(owner, type_name) = target else {
        return check_blocks(mono, mod_id, imp, target);
    };
    let key = (*owner, type_name.clone());
    if let Some((_, def)) = mono.enum_defs.get(&key)
        && let Some(m) = imp.methods.iter().find(|m| !is_method(m) && def.variants.iter().any(|v| v.name == m.def.name))
    {
        let f = &m.def.name;
        return fails(format!("duplicate name `{f}`: `{name}.{f}(..)` is the variant of the enum"), "rename the function or the variant".into(), m.def.span);
    }
    let holds_fn = |t: &ks_syntax::TypeExpr| match &t.kind {
        TypeExprKind::Fn { .. } => true,
        TypeExprKind::Named { qualifier: None, name, args } if name == "Box" => {
            matches!(&args[..], [ks_syntax::TypeArg::Type(t)] if matches!(t.kind, TypeExprKind::Fn { .. }))
        }
        _ => false,
    };
    if let Some((_, def)) = mono.type_defs.get(&key)
        && let Some(m) = imp.methods.iter().find(|m| is_method(m) && def.fields.iter().any(|f| f.name == m.def.name && holds_fn(&f.ty)))
    {
        let f = &m.def.name;
        return fails(format!("duplicate name `{f}`: `x.{f}(..)` calls the function in the field `{f}` of `{name}`"), "rename the method or the field".into(), m.def.span);
    }
    check_blocks(mono, mod_id, imp, target)
}

/// A method of the same type in another `impl` block. One that only its own module sees is no obstacle.
fn check_blocks(mono: &MonoContext<'_>, mod_id: usize, imp: &ks_syntax::ImplDef, target: &TargetKey) -> Result<(), SemaError> {
    for m in &imp.methods {
        let name = &m.def.name;
        let clashes = |(other, block): &(usize, &ks_syntax::ImplDef)| {
            *other != PRELUDE_MOD
                && block.methods.iter().any(|o| o.def.name == *name && (*other == mod_id || (o.is_pub && m.is_pub)))
        };
        if mono.impls.with_method(target, name).iter().any(clashes) {
            return Err(err(format!("duplicate method `{name}` on `{}`: another `impl` block has it", target.display_name()), m.def.span));
        }
    }
    Ok(())
}

/// `x.copy()` and `x.drop()` always mean `Copyable` and `Drop`.
fn is_word_method(name: &str) -> bool {
    matches!(name, "copy" | "drop")
}

fn no_word_method(name: &str, span: Span) -> Result<(), SemaError> {
    let of = if name == "copy" { "Copyable" } else { "Drop" };
    let mut e = err(format!("duplicate name `{name}`: `x.{name}()` always means the `{name}` of the trait `{of}`"), span);
    e.hint = Some(format!("write `impl {of} for ...`, or choose another name"));
    Err(e)
}

/// Pass 2: resolve `use` declarations across modules and enforce `pub` visibility on item imports.
pub(super) fn resolve_module_imports(
    mono: &mut MonoContext<'_>,
    mod_id: usize,
    items: &[Item],
    name_to_mod: &HashMap<String, usize>,
) -> Result<(), SemaError> {
    for item in items {
        let ItemKind::Use(segments) = &item.kind else {
            continue;
        };
        if segments[0] == "std" {
            let (module, name) = super::modules::std_import(segments, item.span)?;
            let scope = &mut mono.mod_scopes[mod_id];
            match name {
                None => drop(scope.imported_mods.insert(module.to_string(), ImportedMod::Std(module))),
                Some(name) => drop(scope.imported_items.insert(name.to_string(), (PRELUDE_MOD, name.to_string()))),
            }
            continue;
        }
        let full = segments.join(".");
        if let Some(&target_mod) = name_to_mod.get(&full) {
            let alias = segments.last().unwrap().clone();
            mono.mod_scopes[mod_id].imported_mods.insert(alias, ImportedMod::Own(target_mod));
            continue;
        }
        if segments.len() >= 2 {
            let prefix = segments[..segments.len() - 1].join(".");
            let item_name = segments.last().unwrap();
            if let Some(&target_mod) = name_to_mod.get(&prefix) {
                let key = (target_mod, item_name.clone());
                let found_vis = if let Some(&(is_pub, _)) = mono.type_defs.get(&key) {
                    Some(("type", is_pub))
                } else if let Some(&(is_pub, _)) = mono.enum_defs.get(&key) {
                    Some(("enum", is_pub))
                } else if let Some(&(is_pub, _)) = mono.trait_defs.get(&key) {
                    Some(("trait", is_pub))
                } else if let Some(&(is_pub, _, _)) = mono.fn_defs.get(&key) {
                    Some(("function", is_pub))
                } else if let Some(&(is_pub, _)) = mono.extern_fn_defs.get(&key) {
                    Some(("extern function", is_pub))
                } else if let Some(&is_pub) = mono.comptime_const_vis.get(&key) {
                    Some(("comptime constant", is_pub))
                } else {
                    None
                };
                match found_vis {
                    Some((kind, is_pub)) => {
                        mono.check_visibility(mod_id, target_mod, is_pub, kind, item_name, item.span)?;
                        mono.mod_scopes[mod_id]
                            .imported_items
                            .insert(item_name.clone(), (target_mod, item_name.clone()));
                        continue;
                    }
                    None => {
                        return Err(err(
                            format!("no item `{item_name}` in module `{prefix}`"),
                            item.span,
                        ));
                    }
                }
            }
        }
        return Err(err(format!("cannot find module `{full}`"), item.span));
    }
    Ok(())
}

/// Pass 3: register all `impl` blocks (both inherent and `impl Trait for Type`, enforcing
/// coherence and orphan rules).
pub(super) fn register_module_impls<'a>(
    mono: &mut MonoContext<'a>,
    mod_id: usize,
    items: &'a [Item],
) -> Result<(), SemaError> {
    for item in items {
        let ItemKind::Impl(imp) = &item.kind else {
            continue;
        };
        let mut seen = HashSet::new();
        for m in &imp.methods {
            if !seen.insert(m.def.name.as_str()) {
                return Err(err(
                    format!("duplicate method `{}` on `{}`", m.def.name, imp.target),
                    m.def.span,
                ));
            }
        }
        if imp.trait_name.is_some() {
            mono.register_trait_impl(mod_id, imp)?;
        } else {
            if imp.is_unsafe {
                return Err(super::traits::misplaced_unsafe_impl(imp));
            }
            let target_key = mono.resolve_target_key(
                mod_id,
                imp.target_mod.as_deref(),
                &imp.target,
                imp.span,
            )?;
            mono.check_covers_type(imp, &target_key)?;
            check_reachable(mono, mod_id, imp, &target_key)?;
            mono.impls.add_inherent(target_key, (mod_id, imp));
        }
    }
    Ok(())
}

/// Pass 4: seed concrete non-generic roots from user modules onto the monomorphization worklist.
pub(super) fn seed_concrete_roots<'a>(
    mono: &mut MonoContext<'a>,
    mod_id: usize,
    items: &'a [Item],
) -> Result<(), SemaError> {
    for item in items {
        match &item.kind {
            ItemKind::Fn(f) if takes_fn_and_comptime(f) => mono.record(mod_id, comptime_and_fn_params(f)),
            // Only a use would make it, and C cannot give it such an argument.
            ItemKind::Fn(f) if f.generics.is_empty() && (fn_has_fn_param(f) || fn_has_comptime_param(f)) => {
                if let Some(exp) = mono.fn_export_names.get(&(mod_id, f.name.clone())) {
                    let what = if fn_has_fn_param(f) {
                        format!("`@export(\"{exp}\")` cannot be applied to generic function `{}`", f.name)
                    } else {
                        format!("`@export(\"{exp}\")` function `{}` cannot have `inout`, `move`, or `comptime` parameters; use `*T` for pointers", f.name)
                    };
                    mono.record(mod_id, err(what, f.span));
                }
            }
            ItemKind::Type(t) if t.generics.is_empty() => {
                mono.instantiate_struct(mod_id, &t.name, Vec::new(), t.span)?;
            }
            ItemKind::Enum(e) if e.generics.is_empty() => {
                mono.instantiate_enum(mod_id, &e.name, Vec::new(), e.span)?;
            }
            ItemKind::Fn(f)
                if f.generics.is_empty() && !fn_has_fn_param(f) && !fn_has_comptime_param(f) =>
            {
                mono.instantiate_fn(mod_id, &f.name, Vec::new(), f.span)?;
            }
            ItemKind::ExternFn(ef) => {
                mono.check_and_instantiate_extern_fn_def(mod_id, ef)?;
            }
            ItemKind::Impl(imp) => {
                let target_key = mono.resolve_target_key(
                    mod_id,
                    imp.target_mod.as_deref(),
                    &imp.target,
                    imp.span,
                )?;
                for m in &imp.methods {
                    if imp.trait_name.is_none() && takes_fn_without_self(&m.def) {
                        let name = &m.def.name;
                        let mut e = err(format!("`{name}` has no `self`, so it cannot take `fn(..)` parameters"), m.def.span);
                        e.code = "E0009";
                        e.hint = Some(format!("write it as a free function, `fn {name}(..)`, or as a method with `self`"));
                        mono.record(mod_id, e);
                    } else if imp.trait_name.is_none() && takes_fn_and_comptime(&m.def) {
                        mono.record(mod_id, comptime_and_fn_params(&m.def));
                    }
                }
                if !imp.generics.is_empty() {
                    continue;
                }
                let target_ty = match &target_key {
                    TargetKey::Named(tm, tn) => {
                        if mono.type_defs.contains_key(&(*tm, tn.clone())) {
                            if !mono.type_defs[&(*tm, tn.clone())].1.generics.is_empty() {
                                continue;
                            }
                            Ty::Struct(mono.instantiate_struct(*tm, tn, Vec::new(), imp.span)?)
                        } else {
                            if !mono.enum_defs[&(*tm, tn.clone())].1.generics.is_empty() {
                                continue;
                            }
                            Ty::Enum(mono.instantiate_enum(*tm, tn, Vec::new(), imp.span)?)
                        }
                    }
                    TargetKey::Primitive(p) => match Ty::from_primitive_name(p) {
                        Some(ty) => ty,
                        None => continue,
                    },
                    TargetKey::Slice | TargetKey::SliceMut | TargetKey::Tuple(_) | TargetKey::Array => continue,
                };
                if let Some(tname) = &imp.trait_name {
                    let tkey = mono.resolve_trait_target(
                        mod_id,
                        imp.trait_mod.as_deref(),
                        tname,
                        imp.span,
                    )?;
                    for m in &imp.methods {
                        if m.def.generics.is_empty() && !fn_has_fn_param(&m.def) {
                            let made = mono.instantiate_trait_method(
                                &tkey,
                                &target_ty,
                                &m.def.name,
                                Vec::new(),
                                m.def.span,
                            );
                            if let Err(e) = made {
                                mono.record(mod_id, e);
                            }
                        }
                    }
                } else {
                    for m in &imp.methods {
                        if m.def.generics.is_empty()
                            && !fn_has_fn_param(&m.def)
                            && !fn_has_comptime_param(&m.def)
                        {
                            let made = mono.instantiate_inherent_method(
                                mod_id,
                                &target_key,
                                &target_ty,
                                Vec::new(),
                                &m.def.name,
                                Vec::new(),
                                m.def.span,
                            );
                            if let Err(e) = made {
                                mono.record(mod_id, e);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn eval_module_comptimes<'a>(
    mono: &mut MonoContext<'a>,
    mod_id: usize,
    items: &'a [Item],
) -> Result<(), SemaError> {
    let empty_subst = HashMap::new();
    for item in items {
        let is_pub = item.is_pub;
        match &item.kind {
            ItemKind::ComptimeConst { name, ty, value } => {
                let expected = match ty {
                    Some(t) => Some(mono.resolve_type(mod_id, t, &empty_subst)?),
                    None => None,
                };
                let (val_ty, val) = super::comptime_eval::eval_comptime_expr(
                    mono,
                    mod_id,
                    &empty_subst,
                    value,
                    expected.as_ref(),
                )?;
                if let Some(exp) = &expected
                    && &val_ty != exp
                {
                    return Err(err(
                        format!(
                            "comptime error: constant `{name}` has type `{}`, expected `{}`",
                            val_ty.display(&mono.structs, &mono.enums),
                            exp.display(&mono.structs, &mono.enums)
                        ),
                        value.span,
                    ));
                }
                mono.comptime_consts
                    .insert((mod_id, name.clone()), (is_pub, val_ty, val));
            }
            ItemKind::ComptimeBlock(b) => {
                super::comptime_eval::eval_comptime_block(mono, mod_id, &empty_subst, b, None)?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn fn_has_fn_param(f: &ks_syntax::FnDef) -> bool {
    f.params
        .iter()
        .any(|p| matches!(p.ty.kind, ks_syntax::TypeExprKind::Fn { .. }))
}

/// True for a function of a type that takes functions and no `self`: that is an error where it is declared.
pub(super) fn takes_fn_without_self(f: &ks_syntax::FnDef) -> bool {
    fn_has_fn_param(f) && !f.params.first().is_some_and(|p| p.is_self)
}

/// True for a function that nothing can call: that is an error where it is declared.
pub(super) fn takes_fn_and_comptime(f: &ks_syntax::FnDef) -> bool {
    fn_has_fn_param(f) && fn_has_comptime_param(f)
}

fn comptime_and_fn_params(f: &ks_syntax::FnDef) -> SemaError {
    let mut e = err(format!("`{}` cannot be called: no function takes both `comptime` and `fn(..)` parameters", f.name), f.span);
    e.code = "E0009";
    e.hint = Some("write the comptime value as a type parameter, as in `[comptime N: usize]`".into());
    e
}

pub(super) fn fn_has_comptime_param(f: &ks_syntax::FnDef) -> bool {
    f.params
        .iter()
        .any(|p| p.conv == ks_syntax::ParamConv::Comptime)
}

/// Marks what `item` declares as wrong.
pub(super) fn mark_broken(mono: &mut MonoContext<'_>, item: &Item) {
    let names: Vec<&String> = match &item.kind {
        ItemKind::Type(t) => vec![&t.name],
        ItemKind::Enum(e) => vec![&e.name],
        ItemKind::Trait(t) => vec![&t.name],
        ItemKind::Fn(f) => vec![&f.name],
        ItemKind::ExternFn(f) => vec![&f.name],
        ItemKind::ComptimeConst { name, .. } => vec![name],
        ItemKind::Use(path) => path.last().into_iter().collect(),
        ItemKind::Impl(i) => {
            let target = Ty::from_primitive_name(&i.target).is_none().then_some(&i.target);
            target.into_iter().chain(&i.trait_name).chain(i.methods.iter().map(|m| &m.def.name)).collect()
        }
        ItemKind::ComptimeBlock(_) => Vec::new(),
    };
    mono.broken_names.extend(names.into_iter().cloned());
}
